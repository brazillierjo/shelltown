// The window: full frame, transparent title bar, content underneath, discreet buttons, never a white flash.
import AppKit
import ColorSync
import WebKit

final class MainWindow: NSWindow {
    #if SHELLTOWN_TEST_BUILD
    private(set) var testSilencedKeys = 0
    #endif

    /// WKWebView returns the keys the page did not handle: without this, every arrow key would make the Mac beep.
    override func noResponder(for eventSelector: Selector) {
        if eventSelector == #selector(NSResponder.keyDown(with:)) {
            #if SHELLTOWN_TEST_BUILD
            testSilencedKeys += 1
            #endif
            return
        }
        super.noResponder(for: eventSelector)
    }
}

/// Whether the app is active and which window has the keys, as the host's own decisions read them (a browsed page's dialog, the Go
/// menu's shortcuts). A test build can treat the app as active and its frontmost window as key (test command `assume-active`): a
/// trial app running in the background never is, and those decisions could not be tried otherwise.
enum KeyState {
    #if SHELLTOWN_TEST_BUILD
    static var assumeActive = false
    #endif

    static var appActive: Bool {
        #if SHELLTOWN_TEST_BUILD
        if assumeActive { return true }
        #endif
        return NSApp.isActive
    }

    static var keyWindow: NSWindow? {
        #if SHELLTOWN_TEST_BUILD
        if assumeActive { return NSApp.orderedWindows.first { $0.isVisible } }
        #endif
        return NSApp.keyWindow
    }
}

/// Invisible area above the window buttons: hovering it brings them out. Never receives a click.
private final class TrafficLightHoverView: NSView {
    var onHover: ((Bool) -> Void)?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self, userInfo: nil))
    }

    override func mouseEntered(with event: NSEvent) { onHover?(true) }
    override func mouseExited(with event: NSEvent) { onHover?(false) }
}

/// Drag strip under the title bar. Without it, WKWebView receives the clicks of this area (observed: the page sees
/// mousedown at y = 12) and the window can no longer be moved. The page's own controls that reach into this area are
/// holes in the strip: the page reports their rectangles (`DragHoles`), and a click inside one goes through to the web view.
private final class TitlebarDragView: NSView {
    weak var webView: NSView?
    /// Rectangles in the page's coordinates (top-left origin), as validated by `DragHoles`.
    var holes = [CGRect]()

    override func hitTest(_ point: NSPoint) -> NSView? {
        // `point` is in the superview's coordinates.
        if !holes.isEmpty, let webView, let superview {
            let local = webView.convert(point, from: superview)
            if DragHoles.contains(holes, point: local, flipped: webView.isFlipped, height: webView.bounds.height) { return nil }
        }
        return super.hitTest(point)
    }

    /// The action of the Window menu's Fill item (macOS 15 and later), which has no public counterpart.
    private static let fill = Selector(("_zoomFill:"))

    override var mouseDownCanMoveWindow: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        guard let window else { return }
        if event.clickCount == 2 {
            // The system setting for double-clicking a title bar (System Settings › Desktop & Dock). AppKit ignores double-clicks
            // on a transparent title bar, so the strip sends the same commands. Fill is the Window menu's own Fill item: the
            // system places the window, with the margins of tiled windows when they are on (performZoom fills edge to edge).
            switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
            case "Minimize": window.performMiniaturize(nil)
            case "None": break
            case "Fill" where window.responds(to: Self.fill): NSApp.sendAction(Self.fill, to: window, from: self)
            default: window.performZoom(nil)
            }
        } else {
            window.performDrag(with: event)
        }
    }
}

final class MainWindowController: NSObject, NSWindowDelegate {
    private static let idleButtonAlpha: CGFloat = 0.35
    private static let revealDuration: TimeInterval = 0.18
    private static let revealFallback: TimeInterval = 4

    let window: MainWindow
    private let webView: WKWebView
    private let store: WindowPlacementStore
    private var revealed = false
    private var revealFallbackWork: DispatchWorkItem?
    private var saveWork: DispatchWorkItem?
    private let dragStrip = TitlebarDragView(frame: .zero)

    /// True when the window is shown and at least partly visible.
    var onVisibilityChange: ((Bool) -> Void)?
    /// The window moved to another screen, or the screens changed (the notch opens where the window is, decision 0031).
    var onScreenChange: (() -> Void)?

    /// `CGDirectDisplayID` of the screen that holds the window, wherever it is (another Space, full screen, minimized); nil without a screen.
    var displayID: UInt32? {
        (window.screen?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
    }

    #if SHELLTOWN_TEST_BUILD
    private(set) var firstFrameAt: CFAbsoluteTime = 0
    private(set) var revealedByFallback = false
    private let testNoGuard = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_NO_ALPHA_GUARD"] == "1"
    #endif

    init(webView: WKWebView, store: WindowPlacementStore) {
        self.webView = webView
        self.store = store
        window = MainWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
                            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                            backing: .buffered, defer: false)
        super.init()

        window.title = Product.name
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        // An empty toolbar in the compact style makes the title bar as tall as the page's top bar (web/src/core/stage.ts, TOP_BAR:
        // 38 pt) and centres the window buttons in it; the page draws the bar itself, under the transparent title bar.
        window.toolbar = NSToolbar(identifier: "ShelltownFrame")
        window.toolbarStyle = .unifiedCompact
        window.titlebarSeparatorStyle = .none
        window.appearance = NSAppearance(named: .darkAqua)
        window.backgroundColor = SceneColor.background
        window.isOpaque = true
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.tabbingMode = .disallowed
        window.collectionBehavior = [.fullScreenPrimary]
        window.minSize = WindowPlacement.minimumSize
        window.delegate = self

        // The window and the container have the scene background: as long as the page has drawn nothing, only that shows.
        let container = NSView(frame: .zero)
        container.wantsLayer = true
        container.layer?.backgroundColor = SceneColor.background.cgColor
        container.autoresizingMask = [.width, .height]
        window.contentView = container
        webView.frame = container.bounds
        webView.autoresizingMask = [.width, .height]
        container.addSubview(webView)
        window.initialFirstResponder = webView

        let titlebarHeight = window.frame.height - window.contentLayoutRect.height
        dragStrip.frame = NSRect(x: 0, y: container.bounds.height - titlebarHeight, width: container.bounds.width, height: titlebarHeight)
        dragStrip.autoresizingMask = [.width, .minYMargin]
        dragStrip.webView = webView
        container.addSubview(dragStrip)

        let hover = TrafficLightHoverView(frame: NSRect(x: 0, y: container.bounds.height - 40, width: 90, height: 40))
        hover.autoresizingMask = [.maxXMargin, .minYMargin]
        hover.onHover = { [weak self] inside in self?.setButtonsHighlighted(inside) }
        container.addSubview(hover)
        setButtonsHighlighted(false, animated: false)

        placeWindow()
        NotificationCenter.default.addObserver(self, selector: #selector(occlusionChanged), name: NSWindow.didChangeOcclusionStateNotification, object: window)
        NotificationCenter.default.addObserver(self, selector: #selector(screensChanged), name: NSApplication.didChangeScreenParametersNotification, object: nil)
    }

    @objc private func screensChanged() { onScreenChange?() }

    /// Controls of the page that sit under the title bar: the drag strip lets their clicks through.
    func setDragHoles(_ holes: [CGRect]) { dragStrip.holes = holes }

    // MARK: The tools' dock's native views

    /// The dock's native views (the browser, the simulator's screen), above the page and under the drag strip; where the page keeps
    /// room for each (page coordinates, top-left origin), and whether they wait for the window to settle (a live resize, a full screen
    /// transition). `onShown` tells a view's owner it shows or not.
    private var panes: [String: (view: NSView, rect: CGRect?, onShown: ((Bool) -> Void)?)] = [:]
    private var panesHeld = false

    func attachPane(_ kind: String, _ view: NSView, onShown: ((Bool) -> Void)? = nil) {
        guard let container = dragStrip.superview else { return }
        view.isHidden = true
        container.addSubview(view, positioned: .below, relativeTo: dragStrip)
        panes[kind] = (view, nil, onShown)
    }

    /// Where the page keeps room for a native view, or nil to hide it (the dock closed, another tool, something of the page over it).
    func placePane(_ kind: String, _ rect: CGRect?) {
        panes[kind]?.rect = rect
        layoutPanes()
    }

    /// Hides every native view (a new page loads).
    func hidePanes() {
        for kind in panes.keys { panes[kind]?.rect = nil }
        layoutPanes()
    }

    /// Is this view one of the dock's native views, or inside one? What happens there is not an input of the page.
    func inPane(_ view: NSView) -> Bool {
        panes.values.contains { view.isDescendant(of: $0.view) }
    }

    private func layoutPanes() {
        for (_, pane) in panes {
            let view = pane.view
            guard let container = view.superview else { continue }
            let was = !view.isHidden
            if let r = pane.rect, !panesHeld {
                view.frame = NSRect(x: r.minX, y: container.bounds.height - r.maxY, width: r.width, height: r.height)
                view.isHidden = false
            } else {
                // The keys go back to the page with it: a hidden view never keeps them.
                if let responder = window.firstResponder as? NSView, responder.isDescendant(of: view) { window.makeFirstResponder(webView) }
                view.isHidden = true
            }
            if was != !view.isHidden { pane.onShown?(!view.isHidden) }
        }
    }

    private func holdPanes(_ held: Bool) {
        panesHeld = held
        layoutPanes()
    }

    func windowWillStartLiveResize(_ notification: Notification) { holdPanes(true) }
    func windowDidEndLiveResize(_ notification: Notification) { holdPanes(false) }
    /// In full screen macOS lays the empty toolbar out as an opaque band over the page's top bar (issue #105): the toolbar goes for
    /// as long as the window is in full screen, and the page's top bar is the screen's top, under the menu bar macOS reveals there.
    func windowWillEnterFullScreen(_ notification: Notification) {
        holdPanes(true)
        window.toolbar?.isVisible = false
    }
    func windowWillExitFullScreen(_ notification: Notification) {
        holdPanes(true)
        window.toolbar?.isVisible = true
    }

    #if SHELLTOWN_TEST_BUILD
    /// How much of the drag strip really drags the window: the holes the page reported, and the share of the strip's width, at
    /// mid-height, where a click reaches the strip (0 means the window cannot be dragged by its top any more).
    var testDragStrip: [String: Any] {
        guard let container = dragStrip.superview, dragStrip.bounds.width > 0 else { return ["holes": 0, "draggableShare": 0] }
        let samples = 200
        var hits = 0
        for i in 0..<samples {
            let point = NSPoint(x: dragStrip.frame.minX + (CGFloat(i) + 0.5) * dragStrip.frame.width / CGFloat(samples), y: dragStrip.frame.midY)
            if container.hitTest(container.superview?.convert(point, from: container) ?? point) === dragStrip { hits += 1 }
        }
        return ["holes": dragStrip.holes.count, "draggableShare": Double(hits) / Double(samples)]
    }
    #endif

    // MARK: Placement

    private func placeWindow() {
        let screens = NSScreen.screens.map { ScreenDescriptor(uuid: Self.uuid(of: $0), visibleFrame: $0.visibleFrame) }
        guard let placement = WindowPlacement.frame(saved: store.load(), screens: screens) else { return }
        window.setFrame(placement.frame, display: false)
    }

    static func uuid(of screen: NSScreen) -> String {
        guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber,
              let uuid = CGDisplayCreateUUIDFromDisplayID(number.uint32Value)?.takeRetainedValue(),
              let text = CFUUIDCreateString(nil, uuid) as String? else { return "" }
        return text
    }

    private func scheduleSave() {
        saveWork?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.savePlacement() }
        saveWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: work)
    }

    func savePlacement(synchronously: Bool = false) {
        guard !window.styleMask.contains(.fullScreen), let screen = window.screen else { return }
        let uuid = Self.uuid(of: screen)
        guard !uuid.isEmpty else { return }
        let placement = SavedPlacement(screen: uuid, frame: WindowPlacement.fractions(of: window.frame, in: screen.visibleFrame))
        store.save(placement, synchronously: synchronously)
    }

    func windowDidMove(_ notification: Notification) { scheduleSave() }
    func windowDidResize(_ notification: Notification) { scheduleSave() }
    func windowDidChangeScreen(_ notification: Notification) { scheduleSave(); onScreenChange?() }

    // MARK: Discreet buttons

    private func setButtonsHighlighted(_ highlighted: Bool, animated: Bool = true) {
        let inFullScreen = window.styleMask.contains(.fullScreen)
        let alpha: CGFloat = highlighted || inFullScreen ? 1 : Self.idleButtonAlpha
        let buttons: [NSButton] = [.closeButton, .miniaturizeButton, .zoomButton].compactMap { window.standardWindowButton($0) }
        if animated && !MotionPreference.shouldReduce {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.16
                buttons.forEach { $0.animator().alphaValue = alpha }
            }
        } else {
            buttons.forEach { $0.alphaValue = alpha }
        }
    }

    func windowDidEnterFullScreen(_ notification: Notification) {
        setButtonsHighlighted(true, animated: false)
        dragStrip.isHidden = true
        holdPanes(false)
    }

    func windowDidExitFullScreen(_ notification: Notification) {
        setButtonsHighlighted(false, animated: false)
        dragStrip.isHidden = false
        // AppKit puts back the toolbar's visibility of the full screen at the end of the transition: shown again here too.
        window.toolbar?.isVisible = true
        holdPanes(false)
    }

    /// A transition that failed leaves the window as it was: the panes held at its start come back, the strip and the buttons
    /// follow the mode the window is really in.
    func windowDidFailToEnterFullScreen(_ window: NSWindow) { fullScreenTransitionFailed() }
    func windowDidFailToExitFullScreen(_ window: NSWindow) { fullScreenTransitionFailed() }

    private func fullScreenTransitionFailed() {
        let inFullScreen = window.styleMask.contains(.fullScreen)
        setButtonsHighlighted(inFullScreen, animated: false)
        dragStrip.isHidden = inFullScreen
        window.toolbar?.isVisible = !inFullScreen
        holdPanes(false)
    }

    // MARK: Appearance without a flash

    /// The web view stays transparent until its first frame. WebKit still considers it visible
    /// (measured: rAF runs), unlike isHidden, which would stop it.
    func prepareForPageLoad() {
        revealed = false
        #if SHELLTOWN_TEST_BUILD
        if testNoGuard {
            webView.alphaValue = 1
            revealed = true
            return
        }
        #endif
        webView.alphaValue = 0
        revealFallbackWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self, !self.revealed else { return }
            #if SHELLTOWN_TEST_BUILD
            self.revealedByFallback = true
            #endif
            self.reveal(animated: false)
        }
        revealFallbackWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.revealFallback, execute: work)
    }

    func pageReportedFirstFrame() {
        #if SHELLTOWN_TEST_BUILD
        if firstFrameAt == 0 { firstFrameAt = CFAbsoluteTimeGetCurrent() }
        #endif
        reveal(animated: true)
    }

    private func reveal(animated: Bool) {
        guard !revealed else { return }
        revealed = true
        revealFallbackWork?.cancel()
        if animated && !MotionPreference.shouldReduce {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = Self.revealDuration
                webView.animator().alphaValue = 1
            }
        } else {
            webView.alphaValue = 1
        }
    }

    // MARK: Display

    /// First opening or return from the Dock. The page is not reloaded: the web view was never destroyed.
    func show() {
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
        window.makeFirstResponder(webView)
        NSApp.activate()
        reportVisibility()
    }

    func windowWillClose(_ notification: Notification) {
        savePlacement()
        onVisibilityChange?(false)
    }

    @objc private func occlusionChanged() {
        reportVisibility()
    }

    private func reportVisibility() {
        #if SHELLTOWN_TEST_BUILD
        if testOcclusionIgnored {
            onVisibilityChange?(window.isVisible)
            return
        }
        #endif
        onVisibilityChange?(window.isVisible && window.occlusionState.contains(.visible))
    }

    #if SHELLTOWN_TEST_BUILD
    /// Off-screen trial (test command `offscreen`): a shown window counts as visible even when it is occluded.
    var testOcclusionIgnored = false { didSet { reportVisibility() } }
    #endif
}

/// Placement file: ~/Library/Application Support/<product>/window.json, restricted permissions, atomic write.
final class WindowPlacementStore {
    private let queue = DispatchQueue(label: "app.shelltown.host.placement", qos: .utility)
    private let directory: URL
    private let file: URL
    private var lastWritten: SavedPlacement?

    init() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support", isDirectory: true)
        directory = support.appendingPathComponent(Product.dataDirName, isDirectory: true)
        file = directory.appendingPathComponent("window.json")
    }

    /// Read on the main thread at launch: a huge file or a pipe placed at this location must block nothing.
    func load() -> SavedPlacement? {
        let fd = open(file.path, O_RDONLY | O_NONBLOCK | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG, info.st_size <= Int64(WindowPlacement.maxFileBytes) else { return nil }
        var buffer = [UInt8](repeating: 0, count: Int(info.st_size))
        let n = read(fd, &buffer, buffer.count)
        guard n == buffer.count else { return nil }
        return WindowPlacement.decode(Data(buffer))
    }

    func save(_ placement: SavedPlacement, synchronously: Bool) {
        let write = { [self] in
            guard placement != lastWritten, let data = try? JSONEncoder().encode(placement) else { return }
            do {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
                try data.write(to: file, options: [.atomic])
                try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
                lastWritten = placement
            } catch {
                hostLog.error("placement not saved")
            }
        }
        if synchronously { queue.sync(execute: write) } else { queue.async(execute: write) }
    }

    #if SHELLTOWN_TEST_BUILD
    var testPath: String { file.path }
    #endif
}
