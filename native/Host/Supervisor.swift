// Life cycle of the engine and the notch helper. All the logic runs on a serial queue, never on the main thread.
//
// Engine:  host-engine socketpair, --client-fd N.
// Helper:  engine-helper socketpair, --notch-fd M for the engine, --engine-fd K for the helper.
//
// The host keeps its copy of the "helper" end of the second socket, without ever reading or writing on it. This is what allows
// restarting the helper alone after a crash: the engine keeps the same socket and does not restart, which would cut the
// agents it drives. When the engine dies, the helper sees end-of-file and stops; everything starts again from zero.
import Darwin
import Foundation

struct HelperPaths {
    var engine: String
    var notchExecutable: String
    var notchBundle: String
    var hook: String
    var mcp: String
    /// False if the path comes from a fake test engine, outside the bundle.
    var verifySignatures: Bool

    static func current() -> HelperPaths {
        let contents = Bundle.main.bundleURL.appendingPathComponent("Contents", isDirectory: true)
        let helpers = contents.appendingPathComponent("Helpers", isDirectory: true)
        let notchName = "\(Product.name) Notch"
        let notchBundle = helpers.appendingPathComponent("\(notchName).app", isDirectory: true)
        var paths = HelperPaths(
            engine: helpers.appendingPathComponent("shelltown-engine").path,
            notchExecutable: notchBundle.appendingPathComponent("Contents/MacOS/\(notchName)").path,
            notchBundle: notchBundle.path,
            hook: helpers.appendingPathComponent("shelltown-hook").path,
            mcp: helpers.appendingPathComponent("shelltown-mcp").path,
            verifySignatures: true)
        #if SHELLTOWN_TEST_BUILD
        // Test build only: fake engine and fake helper, outside the bundle.
        let env = ProcessInfo.processInfo.environment
        if let engine = env["SHELLTOWN_TEST_ENGINE"] {
            paths.engine = engine
            paths.verifySignatures = false
        }
        if let notch = env["SHELLTOWN_TEST_NOTCH"] {
            paths.notchExecutable = notch
            paths.notchBundle = notch
            paths.verifySignatures = false
        }
        #endif
        return paths
    }
}

final class Supervisor {
    enum EngineState: String {
        /// Binary missing from the bundle: nothing to restart.
        case absent
        case starting
        case up
        /// Gone, restart scheduled.
        case down
        /// Invalid signature: it is given no socket.
        case refused
        case stopped

        /// Started again after each stop (where a crash streak means anything).
        var isRetried: Bool { self == .starting || self == .up || self == .down }
    }

    struct Status {
        var state: EngineState
        var generation: Int
        var restarts: Int
        var retryInMs: Int?
        /// The engine keeps stopping (`CrashLoop`): the page says so and offers to report the problem.
        var crashing = false
        /// The notch helper failed its signature check: nothing can be decided on the notch until the app is reinstalled.
        var notchRefused = false

        var hostEvent: [String: Any] {
            var event: [String: Any] = ["type": "engine", "state": state.rawValue, "generation": generation, "restarts": restarts,
                                        "crashing": crashing, "notchRefused": notchRefused]
            if let retryInMs { event["retryInMs"] = retryInMs }
            return event
        }
    }

    private struct Child {
        let pid: pid_t
        let generation: Int
        let startedAt: CFAbsoluteTime
        var expected = false
    }

    private enum Kind: String {
        case engine = "engine"
        case notch = "helper"
    }

    static let terminateGrace: TimeInterval = 1.5
    static let killGrace: TimeInterval = 1.5
    static let lastWordsDelay: TimeInterval = 0.2
    /// Time left to the helper to leave on its own after the engine ends.
    static let notchExitGrace: TimeInterval = 1

    private let queue = DispatchQueue(label: "app.shelltown.host.supervisor", qos: .userInitiated)
    private let paths: HelperPaths
    private var engine: Child?
    private var notch: Child?
    private var channel: SocketChannel? { didSet { shareEngineUp() } }
    private var hostChannel: SocketChannel?
    private var notchEndFD: Int32 = -1
    private var generation = 0
    private var notchGeneration = 0
    private var engineFailures = 0
    private var notchFailures = 0
    private var engineRestarts = 0
    private var notchRestarts = 0
    private var crashes = CrashLoop()
    private var notchRefused = false
    private var stopping = false
    private var stopCompletion: (() -> Void)?
    private var engineRetry: DispatchWorkItem?
    private var notchRetry: DispatchWorkItem?
    private var readingPaused = false
    private var droppedWhileDown = 0
    private var lastStatus = Status(state: .starting, generation: 0, restarts: 0, retryInMs: nil) { didSet { shareEngineUp() } }
    /// `isEngineUp`'s answer, kept by the queue and read under the lock: the main thread never waits for the queue, which may be
    /// verifying the bundle's seal or starting a child.
    private let engineUpLock = NSLock()
    private var engineUpShared = false

    /// Lines coming from the engine, on the channel queue.
    var onEngineLines: (([String]) -> Void)?
    var onHostLines: (([String]) -> Void)?
    /// On the main thread.
    var onStatus: ((Status) -> Void)?

    #if SHELLTOWN_TEST_BUILD
    private(set) var exitLog = [[String: Any]]()
    #endif

    init(paths: HelperPaths) {
        self.paths = paths
    }

    // MARK: Inputs

    func start() {
        queue.async { self.startEngine() }
    }

    /// A validated line, from any thread. Engine absent: line dropped, the client resynchronizes on reconnection.
    func send(line: Data) {
        queue.async {
            if let channel = self.channel {
                channel.send(line: line)
            } else {
                self.droppedWhileDown += 1
            }
        }
    }

    /// Host control traffic is independent of the page's handshake, visibility and backpressure.
    func sendHost(line: Data) {
        queue.async { self.hostChannel?.send(line: line) }
    }

    func reportPower(_ event: String) {
        guard event == "sleep" || event == "wake" else { return }
        sendHost(line: Data("{\"type\":\"request\",\"id\":\"host-power-\(UUID().uuidString)\",\"method\":\"host.power\",\"params\":{\"event\":\"\(event)\"}}".utf8))
    }

    func setReadingPaused(_ paused: Bool) {
        queue.async {
            self.readingPaused = paused
            self.channel?.setReadingPaused(paused)
        }
    }

    /// Quit: end of the descriptor, then SIGTERM, then SIGKILL as a last resort. `completion` on the supervisor queue.
    func stop(completion: @escaping () -> Void) {
        queue.async {
            self.stopping = true
            self.stopCompletion = completion
            self.engineRetry?.cancel()
            self.notchRetry?.cancel()
            self.hostChannel?.close()
            self.hostChannel = nil
            self.channel?.close()
            self.channel = nil
            self.closeNotchEnd()
            self.publish(state: .stopped)
            self.finishStopIfDone()
            self.queue.asyncAfter(deadline: .now() + Self.terminateGrace) { self.signalRemaining(SIGTERM) }
            self.queue.asyncAfter(deadline: .now() + Self.terminateGrace + Self.killGrace) { self.signalRemaining(SIGKILL) }
        }
    }

    private func signalRemaining(_ signal: Int32) {
        if let engine { kill(engine.pid, signal) }
        if let notch { kill(notch.pid, signal) }
    }

    private func finishStopIfDone() {
        guard stopping, engine == nil, notch == nil, let completion = stopCompletion else { return }
        stopCompletion = nil
        completion()
    }

    // MARK: Engine

    private func publish(state: EngineState, retry: TimeInterval? = nil) {
        let status = Status(state: state, generation: generation, restarts: engineRestarts, retryInMs: retry.map { Int($0 * 1000) },
                            crashing: crashes.saysCrashing(retried: state.isRetried), notchRefused: notchRefused)
        lastStatus = status
        DispatchQueue.main.async { self.onStatus?(status) }
    }

    /// The same state again, with what changed beside it: the crash streak ended, the helper was refused or started.
    private func republish() {
        var status = lastStatus
        status.crashing = crashes.saysCrashing(retried: status.state.isRetried)
        status.notchRefused = notchRefused
        lastStatus = status
        DispatchQueue.main.async { self.onStatus?(status) }
    }

    /// Checked once, at the engine's first launch, on the supervisor queue.
    private lazy var sealIsValid = CodeIdentity.verifyOwnSeal()

    private func notchIsAvailable() -> Bool {
        access(paths.notchExecutable, X_OK) == 0
    }

    private func startEngine() {
        guard !stopping else { return }
        guard access(paths.engine, X_OK) == 0 else {
            hostLog.notice("engine missing from the bundle")
            publish(state: .absent)
            return
        }
        // The previous generation's helper must be gone: never two panels.
        guard notch == nil else {
            queue.asyncAfter(deadline: .now() + 0.05) { self.startEngine() }
            return
        }
        // Bundle seal first: a file modified anywhere in the app, and no child starts.
        if paths.verifySignatures, !sealIsValid {
            hostLog.error("sceau de l'app invalide")
            publish(state: .refused)
            return
        }
        if paths.verifySignatures, !CodeIdentity.verify(path: paths.engine, identifier: Product.engineIdentifier) {
            hostLog.error("engine signature refused")
            publish(state: .refused)
            return
        }
        generation += 1
        publish(state: .starting)

        guard let (hostEnd, engineEnd) = Descriptors.makeSocketPair() else {
            scheduleEngineRestart()
            return
        }
        guard let (hostControl, engineControl) = Descriptors.makeSocketPair() else {
            close(hostEnd); close(engineEnd); scheduleEngineRestart(); return
        }
        var notchPair: (engineSide: Int32, notchSide: Int32)?
        if notchIsAvailable(), let (a, b) = Descriptors.makeSocketPair() {
            notchPair = (a, b)
        }
        var arguments = ["--client-fd", String(engineEnd), "--host-fd", String(engineControl)]
        var inherited = [engineEnd, engineControl]
        if let notchPair {
            arguments += ["--notch-fd", String(notchPair.engineSide)]
            inherited.append(notchPair.engineSide)
        }

        #if SHELLTOWN_TEST_BUILD
        // Test build only: engine options (--no-local, --data-dir…), separated by spaces.
        if let extra = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_ENGINE_ARGS"] {
            arguments += extra.split(separator: " ").map(String.init)
        }
        #endif
        let spawned = spawn(kind: .engine, path: paths.engine, arguments: arguments, inherited: inherited, generation: generation)
        close(engineEnd)
        close(engineControl)
        if let notchPair { close(notchPair.engineSide) }

        guard let pid = spawned else {
            close(hostEnd)
            close(hostControl)
            if let notchPair { close(notchPair.notchSide) }
            scheduleEngineRestart()
            return
        }
        engine = Child(pid: pid, generation: generation, startedAt: CFAbsoluteTimeGetCurrent())

        Descriptors.setNonBlocking(hostEnd)
        let link = SocketChannel(fd: hostEnd, label: "app.shelltown.host.engine.\(generation)")
        link.onLines = { [weak self] lines in self?.onEngineLines?(lines) }
        channel = link
        link.start()
        if readingPaused { link.setReadingPaused(true) }
        Descriptors.setNonBlocking(hostControl)
        let control = SocketChannel(fd: hostControl, label: "app.shelltown.host.control.\(generation)")
        control.onLines = { [weak self] lines in self?.onHostLines?(lines) }
        hostChannel = control
        control.start()
        publish(state: .up)
        // Still running after a healthy run's length: an engine that kept stopping is said to be fine again.
        let running = generation
        queue.asyncAfter(deadline: .now() + Backoff.stableAfter) { [weak self] in
            guard let self, !self.stopping, self.engine?.generation == running, self.crashes.healthy() else { return }
            self.republish()
        }

        if let notchPair {
            notchEndFD = notchPair.notchSide
            notchFailures = 0
            startNotch()
        }
    }

    /// The engine stopped after running `ran` seconds, or could not start: it starts again after a growing delay, for ever, and the
    /// page is told when it keeps stopping (`CrashLoop`).
    private func scheduleEngineRestart(ran: TimeInterval = 0) {
        guard !stopping else { return }
        crashes.stopped(at: ProcessInfo.processInfo.systemUptime, ran: ran)
        engineFailures += 1
        let delay = Backoff.delay(failures: engineFailures)
        engineRestarts += 1
        publish(state: .down, retry: delay)
        let work = DispatchWorkItem { [weak self] in self?.startEngine() }
        engineRetry = work
        queue.asyncAfter(deadline: .now() + delay, execute: work)
    }

    private func engineExited(_ child: Child, status: Int32) {
        engine = nil
        // Less than the first backoff: the engine's last lines always go out before those of the next one.
        hostChannel?.closeAfterDraining(timeout: Self.lastWordsDelay)
        hostChannel = nil
        channel?.closeAfterDraining(timeout: Self.lastWordsDelay)
        channel = nil
        closeNotchEnd()
        if stopping {
            publish(state: .stopped)
            finishStopIfDone()
            return
        }
        hostLog.notice("engine gone (status \(status, privacy: .public))")
        let ran = CFAbsoluteTimeGetCurrent() - child.startedAt
        if ran >= Backoff.stableAfter { engineFailures = 0 }
        // The helper's socket has just closed on the engine side: it must leave on its own, otherwise we help it.
        if var running = notch {
            running.expected = true
            notch = running
            let pid = running.pid
            let target = running.generation
            queue.asyncAfter(deadline: .now() + Self.notchExitGrace) { [weak self] in
                if let self, let current = self.notch, current.generation == target { kill(pid, SIGTERM) }
            }
            queue.asyncAfter(deadline: .now() + Self.notchExitGrace + Self.killGrace) { [weak self] in
                if let self, let current = self.notch, current.generation == target { kill(pid, SIGKILL) }
            }
        }
        scheduleEngineRestart(ran: ran)
    }

    // MARK: Notch helper

    private func closeNotchEnd() {
        if notchEndFD >= 0 {
            close(notchEndFD)
            notchEndFD = -1
        }
    }

    private func startNotch() {
        guard !stopping, notchEndFD >= 0, notch == nil else { return }
        #if SHELLTOWN_TEST_BUILD
        // Test build only: a helper refused as a bad signature would be, to see what the page says of it.
        let forced = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_NOTCH_REFUSED"] == "1"
        #else
        let forced = false
        #endif
        if forced || (paths.verifySignatures && !CodeIdentity.verify(path: paths.notchBundle, identifier: Product.notchBundleIdentifier)) {
            // Without a helper, no decision is possible: Claude Code's normal prompt resumes. Nothing is approved. The page says
            // so, since only reinstalling the app repairs it.
            hostLog.error("helper signature refused")
            closeNotchEnd()
            setNotchRefused(true)
            return
        }
        notchGeneration += 1
        let spawned = spawn(kind: .notch, path: paths.notchExecutable, arguments: ["--engine-fd", String(notchEndFD)],
                            inherited: [notchEndFD], generation: notchGeneration, disclaim: true)
        guard let pid = spawned else {
            scheduleNotchRestart()
            return
        }
        notch = Child(pid: pid, generation: notchGeneration, startedAt: CFAbsoluteTimeGetCurrent())
        setNotchRefused(false)
    }

    private func setNotchRefused(_ refused: Bool) {
        guard notchRefused != refused else { return }
        notchRefused = refused
        republish()
    }

    private func scheduleNotchRestart() {
        guard !stopping, notchEndFD >= 0 else { return }
        notchFailures += 1
        notchRestarts += 1
        let work = DispatchWorkItem { [weak self] in self?.startNotch() }
        notchRetry = work
        queue.asyncAfter(deadline: .now() + Backoff.delay(failures: notchFailures), execute: work)
    }

    private func notchExited(_ child: Child, status: Int32) {
        notch = nil
        if stopping {
            finishStopIfDone()
            return
        }
        if child.expected { return }
        hostLog.notice("helper gone (status \(status, privacy: .public))")
        if CFAbsoluteTimeGetCurrent() - child.startedAt >= Backoff.stableAfter { notchFailures = 0 }
        scheduleNotchRestart()
    }

    // MARK: Launch

    private func spawn(kind: Kind, path: String, arguments: [String], inherited: [Int32], generation: Int, disclaim: Bool = false) -> pid_t? {
        let environment = Self.childEnvironment()
        let pipe = Descriptors.makePipe()
        let request = SpawnRequest(path: path, arguments: arguments, environment: environment, inherited: inherited,
                                   stderrWriteFD: pipe?.write, disclaimResponsibility: disclaim)
        let result = ChildSpawner.spawn(request)
        if let pipe { close(pipe.write) }
        switch result {
        case .failure(let failure):
            if let pipe { close(pipe.read) }
            hostLog.error("\(kind.rawValue, privacy: .public): posix_spawn failed (\(failure.code, privacy: .public))")
            return nil
        case .success(let pid):
            if let pipe { ChildStderrPump(fd: pipe.read, label: "\(kind.rawValue)-\(generation)") }
            waitForExit(pid: pid, kind: kind, generation: generation)
            return pid
        }
    }

    /// One thread per child, blocked in waitpid. No race possible with a very fast exit, and no zombie.
    private func waitForExit(pid: pid_t, kind: Kind, generation: Int) {
        let thread = Thread { [weak self] in
            var status: Int32 = 0
            while waitpid(pid, &status, 0) == -1 && errno == EINTR {}
            self?.queue.async { self?.childExited(kind: kind, pid: pid, generation: generation, status: status) }
        }
        thread.name = "wait-\(kind.rawValue)"
        thread.stackSize = 64 * 1024
        thread.start()
    }

    private func childExited(kind: Kind, pid: pid_t, generation: Int, status: Int32) {
        #if SHELLTOWN_TEST_BUILD
        exitLog.append(["kind": kind.rawValue, "pid": Int(pid), "generation": generation, "status": Int(status), "at": CFAbsoluteTimeGetCurrent()])
        #endif
        switch kind {
        case .engine:
            if let child = engine, child.generation == generation { engineExited(child, status: status) }
        case .notch:
            if let child = notch, child.generation == generation { notchExited(child, status: status) }
        }
    }

    private static func childEnvironment() -> [String] {
        SpawnEnvironment.entries(home: userHome(), localeIdentifier: Locale.current.identifier)
    }

    /// HOME comes from the user database, not from the inherited environment, which can be forged.
    private static func userHome() -> String {
        #if SHELLTOWN_TEST_BUILD
        if let fixed = ProcessInfo.processInfo.environment["CFFIXED_USER_HOME"] { return fixed }
        #endif
        var entry = passwd()
        var result: UnsafeMutablePointer<passwd>?
        var buffer = [CChar](repeating: 0, count: 16 * 1024)
        if getpwuid_r(getuid(), &entry, &buffer, buffer.count, &result) == 0, result != nil, let dir = entry.pw_dir {
            return String(cString: dir)
        }
        return NSHomeDirectory()
    }

    // MARK: State

    /// The engine is running and connected, as the queue last said: from any thread, without waiting for the queue (a quit that is
    /// waiting for an answer runs a nested event loop, and the queue may be busy verifying the bundle's seal).
    func isEngineUp() -> Bool {
        engineUpLock.lock()
        defer { engineUpLock.unlock() }
        return engineUpShared
    }

    /// On the queue, each time the status or the channel changes.
    private func shareEngineUp() {
        let up = lastStatus.state == .up && channel != nil
        engineUpLock.lock()
        engineUpShared = up
        engineUpLock.unlock()
    }

    /// Current state, for a page that has just started. On the calling thread: the read goes through the queue.
    func currentStatus(_ completion: @escaping (Status) -> Void) {
        queue.async {
            let status = self.lastStatus
            DispatchQueue.main.async { completion(status) }
        }
    }

    #if SHELLTOWN_TEST_BUILD
    func testSnapshot(_ completion: @escaping ([String: Any]) -> Void) {
        queue.async {
            let snapshot: [String: Any] = [
                "state": self.lastStatus.state.rawValue,
                "generation": self.generation,
                "enginePid": self.engine.map { Int($0.pid) } ?? 0,
                "notchPid": self.notch.map { Int($0.pid) } ?? 0,
                "engineRestarts": self.engineRestarts,
                "notchRestarts": self.notchRestarts,
                "exits": self.exitLog,
                "droppedOutgoing": self.channel?.droppedOutgoing ?? 0,
                "droppedWhileDown": self.droppedWhileDown,
                "notchEndOpen": self.notchEndFD >= 0,
                "crashing": self.crashes.looping,
                "notchRefused": self.notchRefused,
            ]
            DispatchQueue.main.async { completion(snapshot) }
        }
    }
    #endif
}
