// Signals independent of the CGEvent. A process of the same user that has accessibility can
// rewrite the source pid of a click in an active interception (tested: see ARCHITECTURE.md, "Why a click on the notch counts").
// InputSignals is only for measuring: a click sent to the HID tap fools it. TapGuard and HIDWitness
// are the two layers to rely on.
import AppKit
import IOKit.hid
import Security

/// Event interceptions installed in the session (public API, no permission).
struct TapInfo {
    let id: UInt32
    let pid: pid_t
    let targetPid: pid_t
    let isActiveFilter: Bool
    let isEnabled: Bool
    let seesLeftButton: Bool
    let path: String
    /// Who holds it, from its code signature: filled in by `TapGuard.rewriters()` only.
    var owner: TapOwner = .other

    var name: String { (path as NSString).lastPathComponent }
    var fields: [String: Any] {
        ["id": Int(id), "pid": Int(pid), "ciblePid": Int(targetPid), "actif": isActiveFilter, "enService": isEnabled, "boutons": seesLeftButton, "nom": name]
    }
}

/// Who holds an interception. Decided from the code signature of the running process, never from its name or its path alone:
/// anyone can name a binary `AXVisualSupportAgent`. Why the exemption is safe enough, and what it leaves: ARCHITECTURE.md.
enum TapOwner {
    /// One of `agents`, at its place on the sealed system volume and signed by Apple with its identifier: its interception does
    /// not refuse a click (layers 1 and 3 still apply).
    case exempt
    /// Signed by Apple, under /System/Library and not in `agents`: refused, and the person is told to turn off the macOS feature that
    /// uses it, never to quit it (launchd starts such an agent again). Only the message differs from `other`.
    case macOS
    /// Anything else, or a signature that could not be checked: refused, and the person is told to quit it.
    case other

    /// Apple's accessibility agents allowed to hold an active interception on the left button. Short on purpose: an entry is added
    /// only once the agent has been seen holding one and its identity has been read on a real Mac (`codesign -dvv`).
    /// AXVisualSupportAgent backs Zoom, Hover Text, speaking items under the pointer and typing feedback (issue 130).
    static let agents: [(path: String, identifier: String)] = [
        ("/System/Library/PrivateFrameworks/UniversalAccess.framework/Versions/A/Resources/AXVisualSupportAgent.app/Contents/MacOS/AXVisualSupportAgent",
         "com.apple.accessibility.AXVisualSupportAgent"),
    ]

    /// The decision, given the executable's path and whether its code satisfies a code requirement. Pure but for `satisfies`:
    /// checked by the helper's self-test against real signatures.
    static func of(path: String, satisfies: (String) -> Bool) -> TapOwner {
        if let agent = agents.first(where: { $0.path == path }), satisfies("anchor apple and identifier \"\(agent.identifier)\"") {
            return .exempt
        }
        // An interpreter of Apple's (/usr/bin, /bin) runs someone's script: that one is quit.
        return path.hasPrefix("/System/Library/") && satisfies("anchor apple") ? .macOS : .other
    }

    /// Whether the running process `pid` satisfies `requirement`: its signature, checked by the system, and the code it runs now.
    static func running(_ pid: pid_t, satisfies requirement: String) -> Bool {
        var code: SecCode?, compiled: SecRequirement?
        guard SecCodeCopyGuestWithAttributes(nil, [kSecGuestAttributePid: pid] as CFDictionary, [], &code) == errSecSuccess, let code,
              SecRequirementCreateWithString(requirement as CFString, [], &compiled) == errSecSuccess, let compiled else { return false }
        return SecCodeCheckValidity(code, [], compiled) == errSecSuccess
    }

    /// When the process `pid` started (microseconds): with the pid, it names one process, so a pid that a new process takes over is
    /// never mistaken for the old one. nil when it cannot be read (the process ended, or belongs to another user).
    static func started(_ pid: pid_t) -> UInt64? {
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else { return nil }
        return info.pbi_start_tvsec &* 1_000_000 &+ info.pbi_start_tvusec
    }

    private static let lock = NSLock()
    /// The owner of each process seen holding an interception, by pid and start time: the watcher asks every 4 ms.
    private static var known: [pid_t: (started: UInt64, owner: TapOwner)] = [:]

    /// The owner of the process `pid`. Its path and signature are checked once per process, outside the lock (it takes a few
    /// milliseconds); a process that ended or was replaced during the check counts as `other`.
    static func of(pid: pid_t) -> TapOwner {
        guard let before = started(pid) else { return .other }
        lock.lock()
        let cached = known[pid]
        lock.unlock()
        if let cached, cached.started == before { return cached.owner }
        guard let path = TapGuard.path(of: pid) else { return .other }
        let owner = of(path: path) { running(pid, satisfies: $0) }
        guard started(pid) == before else { return .other }
        lock.lock()
        if known.count > 64 { known = [:] }
        known[pid] = (before, owner)
        lock.unlock()
        return owner
    }
}

enum TapGuard {
    static func list() -> [TapInfo] {
        var count: UInt32 = 0
        guard CGGetEventTapList(0, nil, &count) == .success, count > 0 else { return [] }
        var raw = [CGEventTapInformation](repeating: CGEventTapInformation(), count: Int(count))
        guard CGGetEventTapList(count, &raw, &count) == .success else { return [] }
        let buttons = (CGEventMask(1) << CGEventType.leftMouseDown.rawValue) | (CGEventMask(1) << CGEventType.leftMouseUp.rawValue)
        return raw.prefix(Int(count)).map { tap in
            TapInfo(id: tap.eventTapID, pid: tap.tappingProcess, targetPid: tap.processBeingTapped,
                    isActiveFilter: tap.options == .defaultTap, isEnabled: tap.enabled,
                    seesLeftButton: tap.eventsOfInterest & buttons != 0,
                    path: path(of: tap.tappingProcess) ?? "?")
        }
    }

    /// The executable of the process `pid`, nil if it ended.
    static func path(of pid: pid_t) -> String? {
        var buffer = [CChar](repeating: 0, count: 4096)
        return proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0 ? String(cString: buffer) : nil
    }

    /// What can rewrite a click: an active filter, in service, subscribed to the left button, with its owner (`TapOwner`; an
    /// `exempt` one is listed too, for the log, and refuses nothing). A listen-only interception cannot modify anything. An
    /// interception that is out of service does not touch the click in progress, but it can be put back in service: the panel
    /// reports it in its log without refusing, so as not to punish a mouse utility.
    static func rewriters() -> [TapInfo] {
        list().filter { $0.isActiveFilter && $0.isEnabled && $0.seesLeftButton }.map { tap in
            var tap = tap
            tap.owner = TapOwner.of(pid: tap.pid)
            return tap
        }
    }

    static func dormant() -> [TapInfo] {
        list().filter { $0.isActiveFilter && !$0.isEnabled && $0.seesLeftButton }
    }
}

/// Fast monitoring while the panel is open. An interception that lives only for the
/// duration of a click is not always seen: 2 trials out of 5 went through at 4 ms. It raises the
/// cost of the attack, it does not block it: it is HIDWitness that refuses it. An exempt owner is kept for the log: the verdict ignores it.
final class TapWatcher {
    private var timer: DispatchSourceTimer?
    private(set) var seen: [UInt32: TapInfo] = [:]
    private let queue = DispatchQueue(label: "surveillance-interceptions", qos: .userInteractive)
    private let lock = NSLock()
    private var scans = 0

    func start(intervalMs: Int = 4) {
        stop()
        let source = DispatchSource.makeTimerSource(queue: queue)
        source.schedule(deadline: .now(), repeating: .milliseconds(intervalMs), leeway: .milliseconds(1))
        source.setEventHandler { [weak self] in
            guard let self else { return }
            let found = TapGuard.rewriters()
            self.lock.lock()
            self.scans += 1
            // A record that refuses is never replaced by an exempt one for the same tap.
            for tap in found where self.seen[tap.id].map({ $0.owner == .exempt }) ?? true { self.seen[tap.id] = tap }
            self.lock.unlock()
        }
        source.resume()
        timer = source
    }

    func stop() {
        timer?.cancel()
        timer = nil
    }

    /// Any trace since the panel opened counts: an approval never needs one.
    func tracesSinceStart() -> (traces: [TapInfo], scans: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (Array(seen.values), scans)
    }

    func reset() {
        lock.lock()
        seen = [:]
        scans = 0
        lock.unlock()
    }
}

/// Hardware witness: the IOHID stack sees the real buttons, never CGEvents (tested: zero seen
/// during all the attacks). It only looks at the Button page of pointing devices,
/// so never the keyboard. Asks for the "Input Monitoring" permission.
final class HIDWitness {
    static let shared = HIDWitness()
    private let lock = NSLock()
    private var downs: [TimeInterval] = []
    private var ups: [TimeInterval] = []
    /// Under `lock`: when a press was last heard, on the clock of the clicks (`CACurrentMediaTime`).
    private var lastPress: TimeInterval?
    /// Which start is the current one; `stop` ends its thread.
    private let gate = RunLoopGate()
    private var timebase = mach_timebase_info_data_t()
    /// Main thread only.
    private(set) var running = false
    /// Last opening failure (permission withdrawn, or granted but not yet taken into account): no new attempt before 10 s.
    private var failedAt: TimeInterval = -.infinity

    static var isGranted: Bool { IOHIDCheckAccess(kIOHIDRequestTypeListenEvent) == kIOHIDAccessTypeGranted }

    func start() -> Bool {
        guard !running, HIDWitness.isGranted, ProcessInfo.processInfo.systemUptime - failedAt > 10 else { return running }
        mach_timebase_info(&timebase)
        running = true
        let current = gate.begin()
        let thread = Thread { [weak self] in self?.runManager(current) }
        thread.name = "temoin-hid"
        thread.qualityOfService = .userInteractive
        thread.start()
        return true
    }

    /// Input Monitoring taken away: the manager hears no button any more, so the witness stops rather than stay "running" and refuse
    /// every click. Allow is then inactive until `start` opens a new manager. Its thread ends.
    func stop() {
        guard running else { return }
        running = false
        gate.end()
        Log.event("temoin-arrete")
    }

    /// A manager that may have stopped hearing (the access taken away and given back while no request was open) is replaced.
    /// Only when `WitnessRestart` says it can help.
    func restart() {
        stop()
        _ = start()
    }

    /// When the manager last heard a press (`CACurrentMediaTime`'s clock), nil if never.
    var lastPressAt: TimeInterval? {
        lock.lock()
        defer { lock.unlock() }
        return lastPress
    }

    private func runManager(_ start: Int) {
        let manager = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(kIOHIDOptionsTypeNone))
        let devices: [[String: Int]] = [
            [kIOHIDDeviceUsagePageKey: kHIDPage_GenericDesktop, kIOHIDDeviceUsageKey: kHIDUsage_GD_Mouse],
            [kIOHIDDeviceUsagePageKey: kHIDPage_GenericDesktop, kIOHIDDeviceUsageKey: kHIDUsage_GD_Pointer],
            [kIOHIDDeviceUsagePageKey: kHIDPage_Digitizer, kIOHIDDeviceUsageKey: kHIDUsage_Dig_TouchPad],
        ]
        IOHIDManagerSetDeviceMatchingMultiple(manager, devices as CFArray)
        IOHIDManagerSetInputValueMatching(manager, [kIOHIDElementUsagePageKey: kHIDPage_Button] as CFDictionary)
        let context = Unmanaged.passUnretained(self).toOpaque()
        IOHIDManagerRegisterInputValueCallback(manager, { context, _, _, value in
            guard let context else { return }
            Unmanaged<HIDWitness>.fromOpaque(context).takeUnretainedValue().record(value)
        }, context)
        IOHIDManagerScheduleWithRunLoop(manager, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue)
        defer { IOHIDManagerUnscheduleFromRunLoop(manager, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue) }
        let opened = IOHIDManagerOpen(manager, IOOptionBits(kIOHIDOptionsTypeNone))
        let count = (IOHIDManagerCopyDevices(manager) as? Set<IOHIDDevice>)?.count ?? 0
        Log.event("temoin-hid", ["ouverture": Int(opened), "appareils": count])
        guard Self.hears(opening: opened) else {
            // Without an opening, no button would be seen: Allow must stay inactive, not refuse every click silently. A witness stopped
            // and started again meanwhile is another one, which this failure does not concern.
            DispatchQueue.main.async {
                guard self.gate.isCurrent(start) else { return }
                self.running = false
                self.failedAt = ProcessInfo.processInfo.systemUptime
            }
            return
        }
        defer { IOHIDManagerClose(manager, IOOptionBits(kIOHIDOptionsTypeNone)) }
        gate.run(start)
    }

    /// Whether a manager whose opening returned `result` may hear buttons. The manager returns the failure of one device even when
    /// the others opened: one that another program holds exclusively (a key or mouse remapper seizes it and usually reports through
    /// its own virtual device), one unplugged meanwhile. Taken as a failure, it refused every click (issue 130). Only a missing access
    /// stops it; a manager that runs but hears nothing refuses and restarts (`WitnessRestart`). It gives an agent nothing: a click
    /// still needs a button press heard here. Pure: checked by the helper's self-test.
    static func hears(opening result: IOReturn) -> Bool {
        result != kIOReturnNotPermitted && result != kIOReturnNotPrivileged
    }

    private func record(_ value: IOHIDValue) {
        let element = IOHIDValueGetElement(value)
        guard IOHIDElementGetUsagePage(element) == UInt32(kHIDPage_Button), IOHIDElementGetUsage(element) == 1 else { return }
        let time = Double(IOHIDValueGetTimeStamp(value)) * Double(timebase.numer) / Double(timebase.denom) / 1_000_000_000
        let isDown = IOHIDValueGetIntegerValue(value) != 0
        lock.lock()
        if isDown {
            downs.append(time)
            lastPress = time
        } else {
            ups.append(time)
        }
        lock.unlock()
        Log.event("hid-bouton", ["appui": isDown])
    }

    /// A real press and release, close to the received click. Each is used only once. `downAt` and `upAt` are the times the click
    /// is matched at: when AppKit delivered each event, and when it took place (`NSEvent.timestamp`, the HID's own clock). A main
    /// thread busy as the click arrives delivers it late, past the tolerance, though the press was real (issue 109).
    /// How far a hardware press or release may be from the click's times. Shared with `TrackpadWitness`.
    static let tolerance: TimeInterval = 0.15

    func confirmClick(downAt: [TimeInterval], upAt: [TimeInterval], tolerance: TimeInterval = HIDWitness.tolerance) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard let downIndex = Self.match(downs, near: downAt, tolerance: tolerance),
              let upIndex = Self.match(ups, near: upAt, tolerance: tolerance) else { return false }
        downs.removeSubrange(0...downIndex)
        ups.removeSubrange(0...upIndex)
        return true
    }

    /// The last of `times` within `tolerance` of one of `candidates`. Pure: checked by the helper's self-test.
    static func match(_ times: [TimeInterval], near candidates: [TimeInterval], tolerance: TimeInterval) -> Int? {
        times.lastIndex { t in candidates.contains { abs(t - $0) <= tolerance } }
    }

    var counts: (downs: Int, ups: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (downs.count, ups.count)
    }
}

/// The run loop of a worker thread that another thread ends, whenever it asks: before the loop runs, while it runs, twice in a row.
/// Core Foundation drops a `CFRunLoopStop` sent to a run loop that is not running yet, so the stop is a block queued on the loop,
/// which runs it as soon as it runs; and the loop runs only while its start is the current one.
final class RunLoopGate {
    private let lock = NSLock()
    /// Under `lock`: the current start's number, and the run loop of its thread once it has one.
    private var generation = 0
    private var loop: CFRunLoop?

    /// A new start (any previous one is ended): its number, for `run` and `isCurrent`.
    func begin() -> Int {
        end()
        lock.lock()
        defer { lock.unlock() }
        return generation
    }

    /// Ends the current start: its thread leaves `run`, or never enters its loop.
    func end() {
        lock.lock()
        generation += 1
        let loop = self.loop
        self.loop = nil
        lock.unlock()
        guard let loop else { return }
        CFRunLoopPerformBlock(loop, CFRunLoopMode.defaultMode.rawValue) { CFRunLoopStop(CFRunLoopGetCurrent()) }
        CFRunLoopWakeUp(loop)
    }

    func isCurrent(_ start: Int) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return generation == start
    }

    /// On the worker thread, its sources scheduled in the default mode: runs its run loop until `end` (or a newer `begin`), and
    /// returns at once if that already happened. `beforeEachRun` lets the self-test end it at the worst moment.
    func run(_ start: Int, beforeEachRun: () -> Void = {}) {
        lock.lock()
        let current = generation == start
        if current { loop = CFRunLoopGetCurrent() }
        lock.unlock()
        guard current else { return }
        defer {
            // Left on its own (no source left): a later `end` has no loop of a gone thread to post to.
            lock.lock()
            if generation == start { loop = nil }
            lock.unlock()
        }
        while isCurrent(start) {
            beforeEachRun()
            if CFRunLoopRunInMode(.defaultMode, 1.0e10, false) == .finished { break }
        }
    }
}
