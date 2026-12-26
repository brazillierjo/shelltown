// Assembles the host and holds its life cycle.
// Closing the window: engine and helper keep running, WebKit stops rendering. Reopening: same window, same page, no reload.
// Quitting: end of the descriptor, then SIGTERM. The host exits only once its children are gone. If that would stop work that
// Shelltown is running (sessions it drives, a meeting), the person is asked first (QuitPolicy).
import AppKit
import WebKit

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var webHost: WebHost!
    private var settingsWindow: SettingsWindowController?
    private var windowController: MainWindowController!
    private var supervisor: Supervisor!
    private let delivery = PageDelivery()
    private let placementStore = WindowPlacementStore()
    private var terminating = false
    private let quitProbe = QuitProbe()
    /// The tools' dock's browser: a web view of its own over the room the page keeps for it.
    private let browser = BrowserPane()
    /// The tools' dock's iOS Simulator: the screen of a simulator, read with `simctl` while the pane shows it.
    private let simulator = SimulatorPane()
    /// A question to the engine or a confirmation is under way: a second quit request does not start another one.
    private var quitReviewing = false
    /// SIGTERM (session close, kill): the person asked for the end, nothing to confirm.
    private var forcedQuit = false
    /// Counts the quit questions: an answer (the engine's, the person's) to one that a forced or system quit ended is ignored.
    private var quitQuestion = 0
    /// The quit confirmation on screen, and whether it is a sheet (else an application-modal alert).
    private var quitAlert: (alert: NSAlert, sheet: Bool)?
    /// When the system announced a power off; a shutdown the person cancels must not leave later quits unconfirmed.
    private var powerOffAnnouncedAt: Date?
    private var pageLoads = 0
    private var termSignal: DispatchSourceSignal?
    private var nativeInputs = 0
    private var lastNativeInput: [NativeInput.Attests: TimeInterval] = [:]
    /// When the person last gave the page an input, whether or not the engine was told of it (a dictation starts only right after one).
    private var lastPageInput: TimeInterval?
    /// The last press of the main button landed on the page (not on one of the dock's native views): its drag is the page's input.
    private var pressOnPage = false
    /// The microphone beside a conversation's terminal.
    private let dictation = Dictation()
    /// The screen kept awake while the page's cup is on (`caffeinate -d`).
    private let displayAwake = DisplayAwake()
    /// When the page's "Send feedback…" or "Report a Problem…" last opened the issues (`ProblemReport.due`).
    private var lastFeedback: TimeInterval?
    /// The engine generation last reported up: its screen is told once, not again when only its health changes.
    private var reportedGeneration = 0
    private var inputMonitor: Any?
    #if SHELLTOWN_TEST_BUILD
    private var testControl: TestControl?
    /// The inputs AppKit delivered to the page, by kind, for a trial.
    private(set) var testInputs: [String: Int] = [:]
    /// The project's pages opened (its issues, its source); with `SHELLTOWN_TEST_NO_BROWSER=1` they are only recorded.
    private(set) var testProjectPages: [String] = []
    #endif

    /// Something AppKit delivered to the main window's page: the engine is told, never what (`NativeInput`). Only then does it write
    /// the page's keys where they could answer a hosted CLI's dialog. Every source counts, as in a terminal app.
    private func reportNativeInput(_ kind: NativeInput.Kind) {
        let window = windowController.window
        guard let responder = window.firstResponder as? NSView, responder.isDescendant(of: webHost.webView) else { return }
        #if SHELLTOWN_TEST_BUILD
        testInputs[kind.rawValue, default: 0] += 1
        #endif
        let now = ProcessInfo.processInfo.systemUptime
        lastPageInput = now
        guard NativeInput.due(now: now, last: lastNativeInput[kind.attests]) else { return }
        lastNativeInput[kind.attests] = now
        attestNativeInput(kind.attests)
    }

    /// Over the host's own connection, which the page cannot reach. Used by the test command `input-attest` too.
    func attestNativeInput(_ kind: NativeInput.Attests = .key) {
        nativeInputs += 1
        supervisor.sendHost(line: NativeInput.requestLine(sequence: nativeInputs, kind: kind))
    }

    func applicationWillFinishLaunching(_ notification: Notification) {
        enforceSingleInstance()
        NSWindow.allowsAutomaticWindowTabbing = false
        NSApp.mainMenu = buildMenu()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        // SIGTERM (session close, kill) follows the same path as Quit.
        signal(SIGTERM, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        source.setEventHandler {
            Self.performOnMainRunLoop {
                self.forcedQuit = true
                // A question already up (a quit waiting for the engine or the person) ends: the app shuts down now.
                if self.quitReviewing { self.endQuitReviewAndShutDown() } else { NSApp.terminate(nil) }
            }
        }
        source.resume()
        termSignal = source

        webHost = WebHost()
        windowController = MainWindowController(webView: webHost.webView, store: placementStore)
        windowController.attachPane("browser", browser.pane)
        // A page that asks for a password, or a download it refused: the person's own browser, through the link prompt.
        browser.onOpenElsewhere = { [weak self] url in self?.webHost.links.request(url) }
        windowController.attachPane("simulator", simulator.view) { [weak self] shown in self?.simulator.setVisible(shown) }
        webHost.links.window = windowController.window
        delivery.webView = webHost.webView
        windowController.onVisibilityChange = { [weak self] visible in
            self?.delivery.setPageVisible(visible)
            self?.simulator.setWindowShown(visible)
        }

        supervisor = Supervisor(paths: .current())
        supervisor.onEngineLines = { [weak self] lines in
            guard let self else { return }
            self.delivery.append(lines: lines)
        }
        supervisor.onHostLines = { [weak self] lines in _ = self?.quitProbe.filter(lines) }
        supervisor.onStatus = { [weak self] status in
            guard let self else { return }
            self.delivery.append(hostEvent: status.hostEvent)
            if status.state == .up, status.generation != self.reportedGeneration {
                self.reportedGeneration = status.generation
                self.reportWindowScreenSoon()
            }
        }
        delivery.onBackpressure = { [weak self] paused in self?.supervisor.setReadingPaused(paused) }
        webHost.bridge.sink = { [weak self] line in self?.supervisor.send(line: line) }
        // The person's inputs to the page, from any source: keys, clicks, the wheel, text the input system inserts, menu and
        // Services actions. A click answers a full-screen CLI's dialog, a drag selects its text, the wheel scrolls its transcript
        // (Claude Code's `tui: fullscreen` takes the mouse); a pointer that only moves tells nothing.
        let watched: NSEvent.EventTypeMask = [.keyDown, .leftMouseDown, .leftMouseDragged, .leftMouseUp, .rightMouseDown, .otherMouseDown, .scrollWheel]
        inputMonitor = NSEvent.addLocalMonitorForEvents(matching: watched) { [weak self] event in
            guard let self, event.window === self.windowController.window else { return event }
            // A drag goes where its press went (issue 155): it counts when the press landed on the page, wherever the pointer is.
            if event.type == .leftMouseDragged {
                if self.pressOnPage { self.reportNativeInput(.pointer) }
                return event
            }
            // A click or a turn of the wheel counts for the page only where it lands on it: never on the dock's native views (the
            // browser, whose web page is not the person's input to Shelltown, the simulator's screen).
            if event.type != .keyDown, let content = event.window?.contentView,
               let hit = content.hitTest(content.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow),
               self.windowController.inPane(hit) {
                if event.type == .leftMouseDown { self.pressOnPage = false }
                return event
            }
            // Only a press on the page itself starts a drag of the page's (not one on the window's title bar or edges).
            if event.type == .leftMouseDown, let content = event.window?.contentView {
                let point = content.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow
                self.pressOnPage = content.hitTest(point)?.isDescendant(of: self.webHost.webView) ?? false
            } else if event.type == .leftMouseUp {
                self.pressOnPage = false
            }
            self.reportNativeInput(event.type == .keyDown ? .key : event.type == .scrollWheel ? .wheel : .pointer)
            return event
        }
        webHost.webView.onInsertedText = { [weak self] in self?.reportNativeInput(.insertedText) }
        // Before the action runs, so the engine hears of it before the page's keys; not while another window (Settings) is key.
        NotificationCenter.default.addObserver(forName: NSMenu.willSendActionNotification, object: nil, queue: .main) { [weak self] _ in
            guard let self, NSApp.keyWindow == nil || NSApp.keyWindow === self.windowController.window else { return }
            self.reportNativeInput(.menuAction)
        }

        windowController.onScreenChange = { [weak self] in self?.reportWindowScreenSoon() }
        webHost.signals.onFirstFrame = { [weak self] in
            self?.windowController.pageReportedFirstFrame()
            self?.reportWindowScreenSoon()
            // A page that has just loaded (the first one, or after a language change) can describe the settings: an open Settings
            // window reads them again.
            self?.settingsWindow?.pageReady()
        }
        webHost.signals.onOpenSettings = { [weak self] in self?.showSettings(nil) }
        webHost.signals.onSettingsChanged = { [weak self] in self?.settingsWindow?.contentChanged() }
        webHost.signals.onFeedback = { [weak self] in self?.pageAskedIssues() }
        webHost.signals.onLanguage = { [weak self] code in self?.languageChanged(code) }
        webHost.signals.onDragHoles = { [weak self] holes in self?.windowController.setDragHoles(holes) }
        webHost.signals.onBrowser = { [weak self] command in self?.browser.run(command) }
        webHost.signals.onPane = { [weak self] kind, rect in self?.windowController.placePane(kind, rect) }
        browser.onState = { [weak self] state in self?.delivery.append(hostEvent: state) }
        webHost.signals.onSimulator = { [weak self] command in self?.simulator.run(command) }
        simulator.onState = { [weak self] state in self?.delivery.append(hostEvent: state) }
        webHost.signals.onDictation = { [weak self] op in self?.dictation.run(op) }
        webHost.signals.onZoom = { [weak self] zoom in self?.webHost.webView.pageZoom = zoom }
        webHost.signals.onAwake = { [weak self] on in self?.displayAwake.set(on) }
        webHost.signals.onWeather = { Weather.shared.wanted() }
        Weather.shared.onEvent = { [weak self] event in self?.delivery.append(hostEvent: event) }
        Weather.shared.onSettingsChanged = { [weak self] in self?.settingsWindow?.contentChanged() }
        Weather.shared.start()
        dictation.lastInput = { [weak self] in self?.lastPageInput }
        dictation.onEvent = { [weak self] event in self?.delivery.append(hostEvent: event) }
        webHost.onPageWillLoad = { [weak self] in self?.pageWillLoad() }
        webHost.onPageDidCommit = { [weak self] in self?.pageDidCommit() }

        // Shutdown, restart and logout must never wait for a dialog: the system announces them before asking apps to quit.
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.willPowerOffNotification, object: nil, queue: .main) { [weak self] _ in
            self?.powerOffAnnouncedAt = Date()
            // A quit question already up would hold the logout back: it ends, and the app shuts down.
            self?.endQuitReviewAndShutDown()
        }

        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.willSleepNotification, object: nil, queue: .main) { [weak self] _ in
            self?.supervisor.reportPower("sleep")
        }
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            self?.supervisor.reportPower("wake")
            self?.reportWindowScreenSoon()
        }

        // The page and the notch follow "Reduce Motion" (animation bible, section 18). Takes effect live.
        delivery.append(hostEvent: MotionPreference.hostEvent)
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification,
                                                          object: nil, queue: .main) { [weak self] _ in
            self?.delivery.append(hostEvent: MotionPreference.hostEvent)
        }
        // The Manhattan view's clock follows the Mac's 12/24-hour choice and temperature unit, which the page's `Intl` cannot see.
        delivery.append(hostEvent: ClockPreference.current)
        NotificationCenter.default.addObserver(forName: NSLocale.currentLocaleDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            self?.delivery.append(hostEvent: ClockPreference.current)
        }

        #if SHELLTOWN_TEST_BUILD
        testControl = TestControl.startIfRequested(webHost: webHost, windowController: windowController, supervisor: supervisor,
                                                   delivery: delivery, store: placementStore)
        #endif

        windowController.prepareForPageLoad()
        windowController.show()
        // The engine starts on its own queue: launch does not wait.
        supervisor.start()
        loadFirstPage()
    }

    private var screenReports = 0
    private var screenReportWork: [DispatchWorkItem] = []

    /// Tells the engine which screen holds the main window (decision 0031), now and again a few times: it ignores the request until the page has
    /// connected, and it starts without it after a restart.
    private func reportWindowScreenSoon() {
        screenReportWork.forEach { $0.cancel() }
        screenReportWork = HostScreenReport.retryDelays.map { delay in
            let work = DispatchWorkItem { [weak self] in
                guard let self else { return }
                self.screenReports += 1
                self.supervisor.sendHost(line: HostScreenReport.requestLine(display: self.windowController.displayID, sequence: self.screenReports))
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
            return work
        }
    }

    private func loadFirstPage() {
        #if SHELLTOWN_TEST_BUILD
        // Lengthens the interval between the window appearing and the load, to check that no blank shows in it.
        if let delay = Double(ProcessInfo.processInfo.environment["SHELLTOWN_TEST_LOAD_DELAY_MS"] ?? ""), delay > 0 {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay / 1000) { [weak self] in self?.webHost.load() }
            return
        }
        #endif
        webHost.load()
    }

    /// A load or reload is starting: the window gets ready. The old document is still running.
    private func pageWillLoad() {
        windowController.prepareForPageLoad()
        windowController.hidePanes()
        dictation.cancel()
        pageLoads += 1
    }

    /// The new document has replaced the old one: it must learn the engine's current state.
    /// Not earlier: the state handed over at the start of navigation was received by the old page, still alive, and the new one stayed
    /// at "Connecting…" (language change). Between validation and the installation of its receiver, delivery retries.
    private func pageDidCommit() {
        // On the first load, nothing has been handed to anyone: above all, do not throw away what the engine has already sent.
        guard pageLoads > 1 else { return }
        supervisor.currentStatus { [weak self] status in
            guard let self else { return }
            self.delivery.resetForNewPage(initialEvents: [status.hostEvent, MotionPreference.hostEvent, ClockPreference.current, Weather.shared.hostEvent,
                                                          self.browser.state, self.simulator.state])
        }
    }

    // MARK: Reopening and closing

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        // Shutting down: the window stays away.
        guard !terminating else { return false }
        windowController.show()
        return false
    }

    /// Shelltown › Settings… (⌘,) or the page's ⚙ button: the native Settings window.
    /// The Settings language has changed (or the page has just reported it at startup): menus and the Settings window follow.
    private func languageChanged(_ code: String?) {
        guard Language.chosen != code else { return }
        Language.chosen = code
        NSApp.mainMenu = buildMenu()
        settingsWindow?.languageChanged()
    }

    /// The standard About panel, with the app's version and that it is independent of the makers of the CLIs it shows.
    @objc func showAbout(_ sender: Any?) {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = .center
        let credits = NSAttributedString(string: L("about.text"), attributes: [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize), .foregroundColor: NSColor.secondaryLabelColor, .paragraphStyle: paragraph,
        ])
        NSApp.activate(ignoringOtherApps: true)
        NSApp.orderFrontStandardAboutPanel(options: [.credits: credits])
    }

    /// The page's "Send feedback…" (an idea or a bug) and its "Report a Problem…" (where it says the engine keeps stopping); the page
    /// asks only on a real click, host.ts: what Help › Report a Problem does. At most once every 2 s, and only with the window on
    /// screen; nothing else runs.
    private func pageAskedIssues() {
        let now = ProcessInfo.processInfo.systemUptime
        guard windowController.window.isVisible, ProblemReport.due(now: now, last: lastFeedback) else { return }
        lastFeedback = now
        reportProblem(nil)
    }

    /// Help > Report a Problem: the diagnostic goes to the clipboard (the same filtered summary as in Settings: versions and counts,
    /// never a conversation or a path), and the project's issues open in the person's browser, for them to write one: the diagnostic
    /// leaves the Mac only if they paste it there.
    @objc func reportProblem(_ sender: Any?) {
        #if SHELLTOWN_TEST_BUILD
        // A trial leaves the person's clipboard alone.
        if webHost.links.testNoBrowser { openProjectPage(ProblemReport.issuesURL(repository: Product.repository)); return }
        #endif
        settings()?.copyDiagnostic { [weak self] _ in self?.openProjectPage(ProblemReport.issuesURL(repository: Product.repository)) }
    }

    @objc func openRepository(_ sender: Any?) {
        openProjectPage(StrictValue.isRepository(Product.repository) ? URL(string: Product.repository) : nil)
    }

    /// One of the project's own pages, in the person's browser.
    private func openProjectPage(_ url: URL?) {
        guard let url else { NSSound.beep(); return }
        #if SHELLTOWN_TEST_BUILD
        testProjectPages.append(url.absoluteString)
        if webHost.links.testNoBrowser { return }
        #endif
        NSWorkspace.shared.open(url)
    }

    @objc func showAcknowledgements(_ sender: Any?) { openBundledText("Acknowledgements") }

    /// A text file that ships inside the app, opened in the person's text viewer: a read-only copy in the app's caches, never the
    /// bundle's own file (an edit saved there would break the app's seal, and the next launch would refuse the engine).
    private func openBundledText(_ name: String) {
        guard let source = Bundle.main.url(forResource: name, withExtension: "txt"), let bytes = try? Data(contentsOf: source),
              let copy = Self.readOnlyCopy(of: bytes, named: source.lastPathComponent) else { NSSound.beep(); return }
        NSWorkspace.shared.open(copy)
    }

    /// `bytes` in a fresh folder of the app's caches that only this user can enter (mkdtemp, 0700), in a file created there and
    /// then (O_CREAT | O_EXCL | O_NOFOLLOW) and made read-only (0444) before it is closed: nothing put in place beforehand, a link
    /// or a file, is followed or reused, and the path opened is the file just written. Copies a few minutes old (and the fixed
    /// `legal` folder of earlier versions) go first; a newer one may still be opening in the viewer.
    private static func readOnlyCopy(of bytes: Data, named fileName: String) -> URL? {
        guard !fileName.isEmpty, !fileName.contains("/") else { return nil }
        let fm = FileManager.default
        let caches = fm.urls(for: .cachesDirectory, in: .userDomainMask).first ?? fm.temporaryDirectory
        let parent = caches.appendingPathComponent(Bundle.main.bundleIdentifier ?? "shelltown", isDirectory: true)
        guard (try? fm.createDirectory(at: parent, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])) != nil else { return nil }
        let old = Date().addingTimeInterval(-600)
        for entry in (try? fm.contentsOfDirectory(atPath: parent.path)) ?? [] where entry == "legal" || entry.hasPrefix("legal-") {
            let item = parent.appendingPathComponent(entry)
            let made = (try? fm.attributesOfItem(atPath: item.path))?[.modificationDate] as? Date
            if entry == "legal" || (made ?? .distantPast) < old { try? fm.removeItem(at: item) }
        }
        var template = Array(parent.appendingPathComponent("legal-XXXXXXXX").path.utf8CString)
        guard let folder = template.withUnsafeMutableBufferPointer({ mkdtemp($0.baseAddress) }).map({ String(cString: $0) }) else { return nil }
        let path = folder + "/" + fileName
        let fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
        guard fd >= 0 else { return nil }
        var written = 0
        let complete = bytes.withUnsafeBytes { raw -> Bool in
            while written < raw.count {
                let n = write(fd, raw.baseAddress! + written, raw.count - written)
                if n < 0, errno == EINTR { continue }
                guard n > 0 else { return false }
                written += n
            }
            return true
        }
        let sealed = complete && fchmod(fd, 0o444) == 0
        close(fd)
        guard sealed else { unlink(path); return nil }
        return URL(fileURLWithPath: path)
    }

    @objc func showSettings(_ sender: Any?) {
        settings()?.show()
    }

    /// The Settings window's controller, made the first time it is needed.
    private func settings() -> SettingsWindowController? {
        guard let webHost else { return nil }
        if settingsWindow == nil { settingsWindow = SettingsWindowController(webView: webHost.webView) }
        return settingsWindow
    }

    #if SHELLTOWN_TEST_BUILD
    var testBrowser: BrowserPane { browser }

    func testSettingsSet(_ key: String, _ value: Any) {
        showSettings(nil)
        settingsWindow?.testSet(key, value)
    }

    var testSettingsState: [String: Any] { settingsWindow?.testState ?? [:] }

    /// A Settings pane drawn into a bitmap, the window never shown (`SettingsWindowController.testShot`).
    func testSettingsShot(_ pane: String, _ done: @escaping (NSBitmapImageRep?) -> Void) {
        guard let controller = settings() else { return done(nil) }
        controller.testShot(pane: pane, done)
    }
    #endif

    /// Go menu: the command goes to the page as an argument and never in the script text. A name outside the list is not sent.
    @objc func pageCommand(_ sender: NSMenuItem) {
        guard let webHost, let name = sender.representedObject as? String, PageCommand(rawValue: name) != nil else { return }
        windowController.show()
        webHost.webView.callAsyncJavaScript("if (typeof window.__shelltownMenu === 'function') window.__shelltownMenu(nom)", arguments: ["nom": name], in: nil, in: .page) { _ in }
    }

    /// The menu bar; its Go shortcuts are the page's only while `pageHasKeys` (`MainMenuBar`).
    private func buildMenu() -> NSMenu {
        MainMenu.build(showMainWindowAction: #selector(showMainWindow(_:)), showSettingsAction: #selector(showSettings(_:)),
                       commandAction: #selector(pageCommand(_:)), target: self, pageHasKeys: { [weak self] in self?.pageHasKeys() ?? true })
    }

    /// Whether Shelltown's page has the keys now, for the Go menu's shortcuts (`MenuKeys`).
    func pageHasKeys() -> Bool {
        let (keyWindow, focus) = menuKeyFocus(KeyState.keyWindow)
        return MenuKeys.pageCommandsEnabled(keyWindow: keyWindow, focus: focus)
    }

    /// Who has the keys in the key window `key`, for the Go menu's shortcuts (`MenuKeys`).
    private func menuKeyFocus(_ key: NSWindow?) -> (MenuKeys.KeyWindow, MenuKeys.Focus) {
        guard let key else { return (.none, .other) }
        guard let windowController, key === windowController.window else { return (.other, .other) }
        let responder = key.firstResponder
        if let view = responder as? NSView, windowController.inPane(view) { return (.main, .pane) }
        // A field being edited has the field editor (an NSTextView, an NSText) as first responder.
        if responder is NSText || responder is NSTextField { return (.main, .textField) }
        if let view = responder as? NSView, let webHost, view.isDescendant(of: webHost.webView) { return (.main, .page) }
        return (.main, .other)
    }

    @objc func showMainWindow(_ sender: Any?) {
        windowController.show()
    }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        // A logout, a shutdown or a kill while a quit question is up: the question ends and the app shuts down. Another plain quit
        // request waits for the answer already asked.
        if quitReviewing, forcedQuit || Self.quitReasonIsSystem() { endQuitReviewAndShutDown() }
        guard !terminating, !quitReviewing else { return .terminateLater }
        #if SHELLTOWN_TEST_BUILD
        // Test build only: the host tests quit against a fake engine that cannot answer the question.
        if ProcessInfo.processInfo.environment["SHELLTOWN_TEST_QUIT_CONFIRM"] == "never" {
            beginShutdown()
            return .terminateLater
        }
        #endif
        let powerOff = powerOffAnnouncedAt.map { Date().timeIntervalSince($0) < 60 } ?? false
        let systemQuit = powerOff || Self.quitReasonIsSystem()
        guard QuitPolicy.needsProbe(systemQuit: systemQuit, forced: forcedQuit, engineUp: supervisor.isEngineUp()) else {
            beginShutdown()
            return .terminateLater
        }
        // Does this quit stop work? The engine counts; the answer comes back through `quitProbe` (see QuitPolicy).
        quitReviewing = true
        quitQuestion += 1
        let question = quitQuestion
        quitProbe.ask(send: { [weak self] line in self?.supervisor.sendHost(line: line) }, timeout: QuitPolicy.probeTimeout,
                      deliver: Self.performOnMainRunLoop) { [weak self] impact in
            guard let self, question == self.quitQuestion, self.quitReviewing else { return }
            self.reviewQuit(QuitPolicy.decision(for: impact), question: question)
        }
        return .terminateLater
    }

    private func reviewQuit(_ decision: QuitPolicy.Decision, question: Int) {
        let finish: (Bool) -> Void = { [weak self] proceed in
            guard let self, question == self.quitQuestion, self.quitReviewing else { return }
            self.quitReviewing = false
            self.quitAlert = nil
            if proceed { self.beginShutdown() } else { NSApp.reply(toApplicationShouldTerminate: false) }
        }
        guard let alert = makeQuitAlert(for: decision) else {
            finish(true)
            return
        }
        // Stopping work is the second button: the answer is "proceed" for it only.
        present(alert) { finish($0 == .alertSecondButtonReturn) }
    }

    /// The confirmation, or nil when nothing needs asking. Cancel is the default button (Return, Escape): a ⌘Q reflex followed by
    /// Return must not stop work. Stopping is a deliberate click.
    private func makeQuitAlert(for decision: QuitPolicy.Decision) -> NSAlert? {
        let alert = NSAlert()
        alert.alertStyle = .warning
        let stopTitle: String
        switch decision {
        case .quitNow:
            return nil
        case .confirm(let impact):
            alert.messageText = String(format: L("quit.title"), Product.name)
            let lines = impact.lines.map { String(format: L($0.key), $0.count) }
            alert.informativeText = ([L("quit.intro")] + lines).joined(separator: "\n") + "\n\n" + L("quit.outro")
            stopTitle = L("quit.confirm")
        case .confirmUnknown:
            alert.messageText = String(format: L("quit.unknown.title"), Product.name)
            alert.informativeText = L("quit.unknown.body")
            stopTitle = L("quit.confirmUnknown")
        }
        alert.addButton(withTitle: L("quit.cancel"))
        alert.addButton(withTitle: stopTitle).hasDestructiveAction = true
        return alert
    }

    /// A sheet on the main window, brought forward first (the app may be in the background, the window on another Space or
    /// minimized: a sheet nobody sees made Quit look dead); an application-modal alert if the window still cannot show.
    /// Another sheet on the window (a link's confirmation) ends first, as cancelled: the question must not wait behind it.
    private func present(_ alert: NSAlert, completion: @escaping (NSApplication.ModalResponse) -> Void) {
        let window = windowController.window
        NSApp.activate(ignoringOtherApps: true)
        windowController.show()
        if let other = window.attachedSheet { window.endSheet(other, returnCode: .cancel) }
        if window.isVisible, !window.isMiniaturized {
            quitAlert = (alert, true)
            alert.beginSheetModal(for: window, completionHandler: completion)
        } else {
            quitAlert = (alert, false)
            completion(alert.runModal())
        }
    }

    /// A forced or system quit while the quit question is up (waiting for the engine, or on screen): the question ends without
    /// an answer and the app shuts down, which answers the quit request already pending. Nothing when no question is up.
    private func endQuitReviewAndShutDown() {
        guard quitReviewing, !terminating else { return }
        quitQuestion += 1
        quitReviewing = false
        if let shown = quitAlert {
            quitAlert = nil
            if shown.sheet { windowController.window.endSheet(shown.alert.window, returnCode: .abort) } else { Self.endModalNow() }
        }
        beginShutdown()
    }

    /// Ends the application-modal quit alert from outside its own events (a run-loop block: SIGTERM, a logout's quit event).
    /// `stopModal` alone takes effect only when `runModal` handles its next event, which may not come: the alert would stay up and
    /// hold a logout. An empty event is posted so it comes now. (Not `abortModal`: it raises an Objective-C exception through Swift.)
    private static func endModalNow() {
        NSApp.stopModal(withCode: .abort)
        if let wake = NSEvent.otherEvent(with: .applicationDefined, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
                                         context: nil, subtype: 0, data1: 0, data2: 0) {
            NSApp.postEvent(wake, atStart: true)
        }
    }

    private func beginShutdown() {
        terminating = true
        // To the system and to a new launch, the app is leaving: no Dock icon, no menu bar (`enforceSingleInstance`).
        NSApp.setActivationPolicy(.prohibited)
        windowController.savePlacement(synchronously: true)
        windowController.window.orderOut(nil)
        supervisor.stop {
            Self.performOnMainRunLoop { NSApp.reply(toApplicationShouldTerminate: true) }
        }
    }

    /// The quit Apple event says why: a shutdown, a restart, a logout or "quit all" (⌘Q and the menu carry no reason).
    private static func quitReasonIsSystem() -> Bool {
        guard let reason = NSAppleEventManager.shared().currentAppleEvent?.attributeDescriptor(forKeyword: AEKeyword(kAEQuitReason)) else { return false }
        return [kAEShutDown, kAERestart, kAEReallyLogOut, kAEQuitAll].contains { OSType($0) == reason.enumCodeValue }
    }

    /// terminate: runs a nested event loop until the reply. If that loop starts inside a block of
    /// the main queue, GCD no longer drains that queue: a reply sent through DispatchQueue.main would never arrive,
    /// and the app would not quit (observed with SIGTERM). The run loop, for its part, also serves nested loops.
    private static func performOnMainRunLoop(_ block: @escaping () -> Void) {
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue, block)
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }

    // MARK: Single instance

    /// Two hosts would want two engines. The second launch hands over to the first, unless the first is shutting down (it dropped
    /// its Dock icon, `beginShutdown`): then this launch waits for it to end, a few seconds at most, and goes on; if it is still
    /// there after that, an alert says Shelltown is still quitting, and this launch ends.
    /// The test build is exempt: several agents may launch one in parallel.
    private func enforceSingleInstance() {
        #if !SHELLTOWN_TEST_BUILD
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: Product.bundleIdentifier)
            .filter { $0.processIdentifier != getpid() && !$0.isTerminated }
        if let alive = others.first(where: { $0.activationPolicy != .prohibited }) {
            alive.activate(options: [])
            exit(0)
        }
        // Its shutdown ends within 3 s (Supervisor.stop): a little more, then a last look.
        let stillThere = { others.contains(where: { kill($0.processIdentifier, 0) == 0 }) }
        let deadline = Date().addingTimeInterval(5)
        while stillThere(), Date() < deadline { usleep(100_000) }
        guard stillThere() else { return }
        // Still quitting: it cannot be brought forward (no Dock icon, no menu bar), so this launch says why it does not open
        // rather than vanish.
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = String(format: L("launch.stillQuitting.title"), Product.name)
        alert.informativeText = String(format: L("launch.stillQuitting.body"), Product.name, Product.name)
        alert.addButton(withTitle: L("launch.stillQuitting.ok"))
        alert.runModal()
        exit(0)
        #endif
    }
}
