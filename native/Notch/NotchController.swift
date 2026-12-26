// The notch panel: request queue, animation, arming, sending the decision.
// Rules (brief, section 11): Allow stays inactive while the arming delay has not elapsed (re-armed at every change or
// queue advance), the session is locked, the input is not proven hardware or the recomputed fingerprint differs. What is
// below the fold is said, never required. Never "always allow", never a global shortcut.
import AppKit
import UniformTypeIdentifiers
import IOKit.hid
import QuartzCore
import UserNotifications

/// What the open panel does about a decision sent to the engine, whose answer comes in milliseconds: wait for it, or stop waiting
/// once `limit` has passed. A cancel or a deny then closes the card (nothing was approved; a request the engine still holds comes
/// back with the helper's next hello); an accept goes back to waiting and says so, to be tried again. Pure: checked by the
/// helper's self-test.
enum UnansweredWait: Equatable {
    case wait, close, retry
    static let limit: TimeInterval = 10

    /// `sentAt`: when the decision went out, nil while nothing waits for the engine (the system picker is open).
    static func of(sentAt: TimeInterval?, now: TimeInterval, accepting: Bool) -> UnansweredWait {
        guard let sentAt, now - sentAt >= limit else { return .wait }
        return accepting ? .retry : .close
    }
}

final class Item {
    enum Payload { case permission(DRequest), gesture(GRequest) }
    enum Phase { case waiting, submitting }
    let payload: Payload
    let id: String
    let fingerprint: String
    let engineFingerprint: String
    var action: AnalysisAction
    var notes: [String]
    var phase: Phase = .waiting
    /// When the decision went to the engine (not while the system picker is open): an answer that never comes ends the wait.
    var sentAt: TimeInterval?
    var message: String?
    /// Why the last click on the accept button was refused, shown for a few seconds without disabling the button.
    var refusal: (notice: String, until: TimeInterval)?
    /// A refusal that passes (the engine's rate limit): Allow stays inactive until then, and the text goes with it.
    var hold: (text: String, until: TimeInterval)?
    var expanded: Bool
    /// A question the CLI asks in its own terminal (a Codex approval or question, `channel: terminal`): shown here, answered
    /// there only, so neither button settles it (issue 151).
    var inTerminal: Bool {
        if case .permission(let r) = payload { return r.channel == "terminal" }
        return false
    }

    init(payload: Payload) {
        self.payload = payload
        switch payload {
        case .permission(let r):
            id = r.id
            fingerprint = DisplayModel.fingerprint(of: r)
            engineFingerprint = r.engineFingerprint
            let (a, n) = SafetyNet.effectiveAction(r)
            action = a
            notes = n
            // A working directory too long for the collapsed view's header opens the request in the detailed view at once.
            expanded = a != .oneClick
                || DecisionContentView.folderNeedsDetail(N("notch.folder", r.cwd), contentWidth: NotchSurface.bodyWidth - 2 * NotchContentLayout.sideInset)
        case .gesture(let g):
            id = g.id
            fingerprint = DisplayModel.fingerprint(of: g)
            engineFingerprint = g.engineFingerprint
            action = .detailView
            notes = []
            expanded = true
        }
    }

    var fingerprintMatches: Bool { fingerprint == engineFingerprint }
    var armDelayMs: Int {
        switch payload { case .permission(let r): return r.armDelayMs; case .gesture(let g): return g.armDelayMs }
    }
    var sessionId: String? { if case .permission(let r) = payload { return r.sessionId }; return nil }
}

final class NotchController: NSObject {
    private let link: EngineLink
    private var items: [Item] = [] { didSet { watchStrips() } }
    /// One notch per connected screen, made the first time it is needed (by `CGDirectDisplayID`).
    private var surfaces: [UInt32: NotchSurface] = [:]
    /// The notches that show the request at the head of the queue: one per screen the setting covers.
    private var requestSurfaces: [NotchSurface] = []
    /// The hover summary (the player, the latest decisions), when it is what a notch shows, and that notch.
    private var summary: NSView?
    private var summarySurface: NotchSurface?
    private var player: MediaPlayerView?
    private let media = MediaBridge()
    private var summaryTimer: Timer?
    #if SHELLTOWN_TEST_BUILD
    /// Test build only: a summary opened by a trial stays open without the pointer over it (unless the trial asks otherwise).
    private var summaryPinned = false
    #endif
    private var isOpen = false
    private var armedAt: TimeInterval = 0
    private var timer: Timer?
    private var submitTimes: [TimeInterval] = []
    /// A rate limit kept Allow inactive at the last update of the buttons.
    private var heldShown = false
    private var history: [String] = []
    /// Where the pointer opens the summary: the notch of every screen the setting covers (`installHoverZones`), a zone over a camera
    /// housing, a strip that is no window on a screen without one.
    private var hoverFrames: [NSRect] = []
    private var hoverZones: [NotchPanel] = []
    private let strips = PointerStrips()
    private var hoverTimer: Timer?
    private var locked = false { didSet { watchStrips() } }
    /// Last request announced to VoiceOver: the same request is not repeated at every rebuild of the panels.
    private var announcedId: String?
    private var soundedIds: Set<String> = []
    private var witnessCheckedAt: TimeInterval = 0
    private let maxQueue = 8
    private let rateLimit = 6
    /// The window of the rate limit, on the helper's side as on the engine's (`decision.welcome`, `rateLimit.windowMs`).
    private static let rateWindow: TimeInterval = 10
    /// How long the status line says why a click was refused (seconds).
    private static let refusalShownFor: TimeInterval = 6
    #if SHELLTOWN_TEST_INPUT
    /// Test build only: the hardware input filter is switched off at compile time, the final engine refuses this proof.
    static let acceptEvidence = "test_build"
    #else
    static let acceptEvidence = "hardware"
    #endif
    private let testBuild: Bool = {
        #if SHELLTOWN_TEST_INPUT
        return true
        #else
        return false
        #endif
    }()

    init(link: EngineLink) {
        self.link = link
        super.init()
        link.onFrame = { [weak self] type, body in self?.handle(type, body) }
        link.onClose = { NSApp.terminate(nil) }   // The engine stops: nobody left to answer.
        media.onRead = { [weak self] track in self?.mediaRead(track) }
        strips.onEnter = { [weak self] display in self?.hoverStarted(on: display) }
        strips.onExit = { [weak self] in self?.hoverEnded() }
        watchStrips()
        let center = DistributedNotificationCenter.default()
        center.addObserver(self, selector: #selector(screenLocked), name: NSNotification.Name("com.apple.screenIsLocked"), object: nil)
        center.addObserver(self, selector: #selector(screenUnlocked), name: NSNotification.Name("com.apple.screenIsUnlocked"), object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(screensChanged), name: NSApplication.didChangeScreenParametersNotification, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(screensSlept), name: NSWorkspace.screensDidSleepNotification, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(sessionBecameActive), name: NSWorkspace.sessionDidBecomeActiveNotification, object: nil)
    }

    func start() {
        if HIDWitness.isGranted { _ = HIDWitness.shared.start() }
        let access = IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)
        let witness = access == kIOHIDAccessTypeGranted ? "granted" : (access == kIOHIDAccessTypeDenied ? "denied" : "unknown")
        link.start()
        link.send("decision.hello", ["protocol": ["major": 1, "minor": 0], "helper": ["version": (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String) ?? "0", "build": testBuild ? "test" : "final", "hardwareWitness": witness], "locale": "fr"])
        installHoverZones()
    }

    // MARK: engine frames

    private func handle(_ type: String, _ body: JSONValue) {
        switch type {
        case "decision.welcome":
            Log.event("welcome")
        case "decision.settings":
            // Strict reading: a `sound` object with a boolean `enabled` and a `volume` between 0 and 1, otherwise the frame is ignored.
            guard let sound = body.object?["sound"]?.object, let on = sound["enabled"]?.bool, case .number(let text)? = sound["volume"], let v = Double(text), v >= 0, v <= 1 else {
                return Log.event("forme-inconnue", ["trame": type])
            }
            Sound.engineEnabled = on
            Sound.volume = v
            Sound.needsYou = sound["needsYou"]?.bool ?? true
            Sound.interface = sound["interface"]?.bool ?? true
            Sound.finished = sound["finished"]?.bool ?? true
            // The language is optional: a frame from an older version does not carry one.
            if let tag = body.object?["locale"]?.string, let code = NotchLanguage.normalized(tag) { NotchLanguage.current = code }
            // The screen is optional too (an older engine does not send it); an unknown value keeps the current one.
            let screen = body.object?["screen"]?.string.flatMap(NotchScreenPreference.init(rawValue:))
            if let screen { NotchGeometry.preference = screen }
            // Where Shelltown's window is, said by the host: a display number, or null. Anything else is as if it was not said.
            let display = body.object?["shelltownDisplay"]
            if let display {
                if case .number(let text) = display, let n = UInt32(text) { NotchGeometry.shelltownDisplay = n } else { NotchGeometry.shelltownDisplay = nil }
            }
            if screen != nil || display != nil { followScreens() }
            Log.event("reglages", ["son": on ? "oui" : "non", "ecran": NotchGeometry.preference.rawValue])
        case "decision.sound":
            // Any cue of the bank, by its name: never a path or arbitrary audio.
            guard let o = body.object, let name = o["name"]?.string, Sound.bank?.sounds[name] != nil,
                  let looking = o["looking"]?.bool, let preview = o["preview"]?.bool else { return }
            Sound.play(name: name, looking: looking, preview: preview)
        case "decision.request":
            guard let request = body.object?["request"] else { return Log.event("forme-inconnue", ["trame": type]) }
            onRequest(request)
        case "decision.withdrawn":
            guard let o = body.object, let id = o["permissionId"]?.string else { return }
            onWithdrawn(id: id, reason: o["reason"]?.string ?? "?")
        case "decision.result":
            guard let o = body.object, let id = o["permissionId"]?.string else { return }
            onResult(id: id, accepted: o["accepted"]?.bool ?? false, refusal: o["refusal"]?.string)
        case "gesture.request":
            guard let g = body.object?["gesture"] else { return }
            onGesture(g)
        case "gesture.result":
            guard let o = body.object, let id = o["gestureId"]?.string else { return }
            onResult(id: id, accepted: o["accepted"]?.bool ?? false, refusal: o["refusal"]?.string)
        case "gesture.withdrawn":
            guard let id = body.object?["gestureId"]?.string else { return }
            onWithdrawn(id: id, reason: "gesture")
        case "surface.show":
            if let id = body.object?["permissionId"]?.string, let i = items.firstIndex(where: { $0.id == id }), i > 0 {
                items.insert(items.remove(at: i), at: 0)
                present()
            }
        #if SHELLTOWN_TEST_BUILD
        // Test build only: the hover summary and its buttons without the pointer, so that a trial never takes the person's mouse.
        // `screen`: an index in `NSScreen.screens` (the first is the main display); without it, the first screen the setting covers.
        case "test.summary":
            summaryPinned = body.object?["pinned"]?.bool ?? true
            var display: UInt32?
            if case .number(let text)? = body.object?["screen"], let i = Int(text), NSScreen.screens.indices.contains(i) { display = NotchGeometry.displayID(of: NSScreen.screens[i]) }
            hoverStarted(on: display)
        case "test.media":
            switch body.object?["button"]?.string {
            case "previous": player?.previousButton.action?()
            case "next": player?.nextButton.action?()
            default: player?.playButton.action?()
            }
        #endif
        default:
            Log.event("trame-ignoree", ["trame": type])
        }
    }

    private func onRequest(_ raw: JSONValue) {
        // Locked screen: no acknowledgement, so the normal request stays alone. Fallback notification if possible.
        guard SessionState.current().allowsApproval, !locked else {
            Log.event("pas-d-accuse", ["raison": "session locked"])
            notifyFallback()
            return
        }
        let request: DRequest
        do { request = try DisplayModel.request(raw) } catch {
            Log.event("forme-inconnue", ["detail": "\(error)"])
            return
        }
        let isNew = !soundedIds.contains(request.id)
        if soundedIds.count >= 512 { soundedIds.removeAll() }
        soundedIds.insert(request.id)
        // Resent after a new hello: the request takes its new place at the end of the queue.
        let resentHead = items.first?.id == request.id
        if let existing = items.firstIndex(where: { $0.id == request.id }) {
            items.remove(at: existing)
        } else if count(gestures: false) >= maxQueue {
            // Permission requests only: gestures, which never count against this limit, never turn a request away either.
            Log.event("pas-d-accuse", ["raison": "queue full"])
            return
        }
        let item = Item(payload: .permission(request))
        let queued = !items.isEmpty
        items.append(item)
        link.send("decision.ack", ["permissionId": item.id, "fingerprint": ["algo": "sha256-jcs-v1", "value": item.fingerprint], "queued": queued])
        Log.event("demande", ["id": item.id, "empreinteOk": item.fingerprintMatches, "action": item.action.rawValue, "file": items.count])
        // The notch may be closed with requests waiting (no screen to show it on, a lock that hid it): it opens again. A resent head
        // went to the end: the panels show another request now, built again and armed again (`present` rearms).
        if queued && showingRequest && !resentHead { rearm(); refresh() } else { present(first: isNew) }
    }

    /// How many gestures (or permission requests) wait.
    private func count(gestures: Bool) -> Int {
        items.filter { if case .gesture = $0.payload { return gestures }; return !gestures }.count
    }

    private func onGesture(_ raw: JSONValue) {
        guard SessionState.current().allowsApproval, !locked else { return }
        guard let gesture = try? DisplayModel.gesture(raw) else { return Log.event("forme-inconnue", ["trame": "gesture.request"]) }
        // The protocol has no frame for a gesture the helper cannot show, so a gesture is never turned away for a full queue of
        // permission requests (the engine would wait out its whole delay). Gestures alone stay bounded.
        let resentHead = items.first?.id == gesture.id
        if !items.contains(where: { $0.id == gesture.id }), count(gestures: true) >= maxQueue {
            return Log.event("geste-ignore", ["raison": "too many gestures"])
        }
        items.removeAll { $0.id == gesture.id }
        let item = Item(payload: .gesture(gesture))
        let wasEmpty = items.isEmpty
        items.append(item)
        // As for a request: a resent head went to the end, the panels are built again for the new head.
        if !wasEmpty && showingRequest && !resentHead { rearm(); refresh() } else { present() }
    }

    /// The notch is open on the request at the head of the queue (not closed, not showing the hover summary).
    private var showingRequest: Bool { isOpen && summary == nil }

    /// Requests wait and the notch is closed: it opens on them, if the screen may show them.
    private func presentIfWaiting() {
        guard !items.isEmpty, !isOpen, !locked, SessionState.current().allowsApproval else { return }
        present()
    }

    private func onWithdrawn(id: String, reason: String) {
        guard let i = items.firstIndex(where: { $0.id == id }) else { return }
        Log.event("retiree", ["id": id, "raison": reason])
        remember(N("notch.removed", label(of: items[i])))
        let wasCurrent = i == 0
        items.remove(at: i)
        if wasCurrent { advance(after: .none) } else { rearm(); refresh() }
    }

    private func onResult(id: String, accepted: Bool, refusal: String?) {
        guard let i = items.firstIndex(where: { $0.id == id }) else { return }
        let item = items[i]
        if accepted {
            let reaction: Reaction = item.message == "allow" ? .approve : .deny
            Sound.play(name: "interface", ownAction: true)
            remember(N(reaction == .approve ? "notch.allowed" : "notch.denied", label(of: item)))
            items.remove(at: i)
            if i == 0 { advance(after: reaction) } else { rearm(); refresh() }
        } else {
            Log.event("refus-du-moteur", ["id": id, "raison": refusal ?? "?"])
            if refusal == "already_resolved" || refusal == "unknown_request" || refusal == "expired" {
                items.remove(at: i)
                if i == 0 { advance(after: .none) } else { rearm(); refresh() }
            } else if refusal == "rate_limited" {
                // Too many decisions in the engine's window: Allow comes back by itself once the window has room.
                item.phase = .waiting
                item.message = nil
                item.hold = (N("notch.tooMany"), ProcessInfo.processInfo.systemUptime + NotchController.rateWindow)
                rearm()
                refresh()
            } else {
                item.phase = .waiting
                item.message = N("notch.engineRefused", refusal ?? "?")
                rearm()
                refresh()
            }
        }
    }

    private func label(of item: Item) -> String {
        switch item.payload {
        case .permission(let r): return "\(r.title ?? N("notch.agentName")) · \(r.project ?? "?") · \(r.toolName)"
        case .gesture(let g): return g.title
        }
    }

    private func remember(_ line: String) {
        history.append(line)
        if history.count > 5 { history.removeFirst() }
    }

    // MARK: display

    /// The notch of a screen, made the first time it is needed and kept while that screen is connected.
    private func surface(for screen: NSScreen) -> NotchSurface {
        let display = NotchGeometry.displayID(of: screen)
        if let surface = surfaces[display] { return surface }
        let surface = NotchSurface(screen: screen)
        surfaces[display] = surface
        return surface
    }

    /// What the notches show of the request at the head of the queue, one per screen.
    private var contents: [DecisionContentView] { requestSurfaces.compactMap(\.content) }

    /// Every notch but `kept` goes out of sight, with whatever request it still showed.
    private func hideSurfaces(except kept: [NotchSurface]) {
        for surface in surfaces.values where !kept.contains(where: { $0 === surface }) { surface.hide() }
    }

    /// The screens to show on may have changed (the setting, Shelltown's window, a screen that came or went): an open request follows,
    /// and so do the places where the pointer opens the summary.
    private func followScreens() {
        followScreen()
        installHoverZones()
        // A request that came while no screen could show it opens once one can.
        presentIfWaiting()
    }

    /// The notch is open on a request and the screens it should be on have changed: a screen that joins shows the request too (and
    /// Accept is armed again), a screen that leaves is cleared, a screen that moved takes its notch along.
    private func followScreen() {
        guard isOpen, summary == nil, let item = items.first else { return }
        let screens = NotchGeometry.targetScreens
        guard !screens.isEmpty else { return }
        let wanted = screens.map(surface(for:))
        for surface in requestSurfaces where !wanted.contains(where: { $0 === surface }) { surface.hide() }
        var joined: [NotchSurface] = []
        var reshaped: [NotchSurface] = []
        for (surface, screen) in zip(wanted, screens) {
            let changed = surface.follow(screen)
            if !requestSurfaces.contains(where: { $0 === surface }) { joined.append(surface) }
            // The content keeps out of a hardware notch and its shape fits within a share of the screen: a screen that gained or
            // lost a notch, or changed height, lays it out again, in a shape fitted anew (the buttons are never drawn below the
            // black body), and Accept is armed again: its button may have moved.
            else if changed { reshaped.append(surface) }
        }
        requestSurfaces = wanted
        if !reshaped.isEmpty {
            rearm()
            for surface in reshaped {
                buildContent(on: surface, item)
                open(surface)
            }
        }
        if !joined.isEmpty {
            rearm()
            for surface in joined {
                buildContent(on: surface, item)
                surface.reveal(height: surface.height)
                open(surface)
            }
            appear(joined.compactMap(\.content))
        }
        updateButtons()
    }

    /// Springs a notch open to the height of what it shows (`surface.height`).
    private func open(_ surface: NotchSurface) {
        springPath(on: surface.shape, to: surface.path(height: surface.height, closed: false), cadence: .ips120)
    }

    /// Contents that just appeared wait for their shape to open, then fade in, and their characters emerge.
    private func appear(_ views: [DecisionContentView]) {
        views.forEach { $0.alphaValue = 0 }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self] in
            guard let self, self.isOpen else { return }
            for view in views where view.window != nil {
                NSAnimationContext.runAnimationGroup { $0.duration = 0.18; view.animator().alphaValue = 1 }
                view.character.emerge()
            }
        }
    }

    /// Opens the notch on the request at the head of the queue: on every screen the setting covers, the same request on each.
    private func present(first: Bool = false) {
        guard let item = items.first, !locked else { return }
        // The hover summary arms nothing: from it, we open like closed notches (timer, filter, appearance).
        let wasOpen = isOpen && summary == nil
        if !wasOpen {
            let screens = NotchGeometry.targetScreens
            guard !screens.isEmpty else { return }
            requestSurfaces = screens.map(surface(for:))
            hideSurfaces(except: requestSurfaces)
            for (surface, screen) in zip(requestSurfaces, screens) { surface.follow(screen) }
            HardwareFilter.watcher.reset()
            HardwareFilter.watcher.start()
            TrackpadWitness.shared.listen()
            startTimer()
            isOpen = true
        }
        // Every build fits the shape to the request anew, and may move the buttons: Accept is armed again first.
        rearm()
        buildContent()
        // Closed until now: in front, tucked in at the height it opens to.
        if !wasOpen { requestSurfaces.forEach { $0.reveal(height: $0.height) } }
        // The panels never take focus: without an announcement, a request stays silent for anyone not reading the screen. Said only
        // once, by one panel, however many screens show it.
        if announcedId != item.id, let panel = requestSurfaces.first?.panel {
            announcedId = item.id
            NSAccessibility.post(element: panel, notification: .announcementRequested, userInfo: [
                .announcement: N("notch.announce", label(of: item)),
                .priority: NSAccessibilityPriorityLevel.high.rawValue,
            ])
        }
        requestSurfaces.forEach { open($0) }
        if !wasOpen {
            // One chime however many screens show it, silent when the pointer is already on one of them.
            if first { Sound.play(name: "request", looking: requestSurfaces.contains { $0.panel.frame.contains(NSEvent.mouseLocation) }) }
            appear(contents)
        } else {
            contents.forEach { $0.character.emerge() }
        }
    }

    /// The request at the head of the queue, on every notch that shows it.
    private func buildContent() {
        dropSummary()
        guard let item = items.first else { return }
        for surface in requestSurfaces { buildContent(on: surface, item) }
        updateButtons()
    }

    private func buildContent(on surface: NotchSurface, _ item: Item) {
        surface.clear()
        guard let root = surface.root else { return }
        let view = makeContent(item)
        surface.height = view.fit(clearBand: surface.topInset, screenHeight: surface.screen.frame.height)
        view.onScrollChange = { [weak self] in self?.updateButtons() }
        // A panel's buttons decide for the request that panel shows, with what that panel has shown.
        view.acceptButton.action = { [weak self, weak view] in self?.submit(accept: true, from: view) }
        view.acceptButton.onRefused = { [weak self] notice in
            guard item.phase == .waiting else { return }
            item.refusal = (notice, ProcessInfo.processInfo.systemUptime + NotchController.refusalShownFor)
            self?.updateButtons()
        }
        view.denyButton.action = { [weak self, weak view] in self?.submit(accept: false, from: view) }
        // The conversation of the request this panel shows, like the terminal button: never the next one's during the reaction.
        view.openButton.action = { [weak self] in self?.openConversation(of: item) }
        view.terminalButton.action = { [weak self] in
            if let s = item.sessionId { self?.link.send("surface.openTerminal", ["sessionId": s]) }
        }
        view.permissionButton.action = { [weak self] in self?.requestWitness() }
        view.detailsButton.action = { [weak self] in
            item.expanded.toggle()
            self?.rearm()
            self?.present()
        }
        root.addSubview(view)
        view.setCounter(index: 1, total: items.count)
        surface.content = view
        surface.itemId = item.id
        view.layoutSubtreeIfNeeded()
        view.scrollToTop()
        #if SHELLTOWN_TEST_BUILD
        // Button positions in screen coordinates (top-left), so that the trials click in the right place.
        func cg(_ b: NSView) -> [Double] { rectFields(NotchGeometry.toCG(surface.panel.convertToScreen(b.convert(b.bounds, to: nil)))) }
        Log.event("boutons", ["accepter": cg(view.acceptButton), "refuser": cg(view.denyButton), "ouvrir": cg(view.openButton), "details": cg(view.detailsButton), "defilement": cg(view), "detaillee": item.expanded, "ecran": Int(surface.display)])
        #endif
    }

    /// What a request or a gesture shows, the same on every screen.
    private func makeContent(_ item: Item) -> DecisionContentView {
        switch item.payload {
        case .permission(let r):
            let tool = r.mcpServer.map { N("notch.toolMcp", $0, r.mcpTool ?? "?") } ?? N("notch.tool", r.toolName)
            // Request from an assistant (sub-agent): we say so, with the name of the agent whose assistant it is (issue #25).
            let byAssistant: String? = (r.subagentId != nil || r.subagentType != nil)
                ? N("notch.byAssistant", r.title ?? N("notch.anAgentLower")) + (r.subagentType.map { " (\($0))" } ?? "") : nil
            let sub = [byAssistant, r.project, r.branch].compactMap { $0 }.joined(separator: " · ")
            let (badge, color): (String, NSColor) = {
                switch item.action {
                case .oneClick: return (N("notch.badge.simple"), Palette.accept)
                case .detailView: return (N("notch.badge.review"), Palette.caution)
                case .normalPrompt: return (N("notch.badge.terminal"), Palette.deny)
                }
            }()
            let reasons = (item.action == .oneClick ? [] : r.reasons.map(\.text) + item.notes.filter { n in !r.reasons.contains { $0.text == n } })
            return DecisionContentView(seed: r.seed, title: r.title ?? N("notch.anAgent"), subtitle: sub.isEmpty ? N("notch.projectUnknown") : sub, tool: tool, cwd: N("notch.folder", r.cwd),
                                       badge: (badge, color), fields: r.fields, notes: reasons, isGesture: false, acceptTitle: N("notch.accept"), denyTitle: N("notch.deny"), showsConversationButtons: true,
                                       expanded: item.expanded, showsDetailsToggle: item.action == .oneClick)
        case .gesture(let g):
            let (kindName, badgeColor) = NotchController.gestureBadge(g.kind)
            // The exact content is always displayed in full: the engine's text, its fields, nothing else. The badge names the kind.
            let folderNote = g.folderPick ? [N(g.kind == "file_pick" ? "notch.fileNote" : "notch.folderNote")] : []
            return DecisionContentView(seed: 7, title: g.title, subtitle: g.body ?? "", tool: "", cwd: "", badge: (kindName, badgeColor),
                                       fields: g.fields, notes: folderNote, isGesture: true, acceptTitle: g.confirmLabel, denyTitle: g.cancelLabel,
                                       showsConversationButtons: false, expanded: true, showsDetailsToggle: false)
        }
    }

    /// The queue has changed: counter, delay re-armed.
    private func refresh() {
        contents.forEach { $0.setCounter(index: 1, total: items.count) }
        updateButtons()
    }

    private func rearm() {
        armedAt = ProcessInfo.processInfo.systemUptime
    }

    private func updateButtons() {
        guard let item = items.first else { return }
        let now = ProcessInfo.processInfo.systemUptime
        // The rate limits pass: the timer calls this ten times a second while the notch is open, so Allow comes back by itself,
        // armed again like after any change.
        let held = item.hold.flatMap { now < $0.until ? $0.text : nil } ?? (rateLimited(now) ? N("notch.tooMany") : nil)
        if heldShown, held == nil { rearm() }
        heldShown = held != nil
        let remaining = Double(item.armDelayMs) - (now - armedAt) * 1000
        let session = SessionState.current()
        // A refused click says why for a moment; it blocks nothing, the next click is judged on its own.
        let refused = item.refusal.flatMap { now < $0.until ? $0.notice : nil }
        for surface in requestSurfaces {
            guard let view = surface.content else { continue }
            // Still the request that was just decided (its reaction plays): its buttons answer for no other.
            guard surface.itemId == item.id else {
                view.acceptButton.isEnabled = false
                view.denyButton.isEnabled = false
                continue
            }
            // What is below the fold is said, never required: the buttons stay in view and the person decides without scrolling.
            let displayed = view.fullyDisplayed
            var blocker: String?
            if item.phase == .submitting { blocker = N("notch.sending") }
            else if let m = item.message, m != "allow", m != "deny" { blocker = m }
            else if let held { blocker = held }
            else if !session.allowsApproval { blocker = N("notch.sessionLocked") }
            else if !item.fingerprintMatches { blocker = N("notch.fingerprint") }
            else if item.action == .normalPrompt { blocker = N("notch.terminalOnly") }
            else if needsWitness { blocker = N("notch.needsWitness", view.acceptButton.title) }
            else if remaining > 0 { blocker = N("notch.armIn", view.acceptButton.title, String(format: "%.1f", remaining / 1000)) }
            view.setPermissionButton(visible: needsWitness && item.phase == .waiting)
            let warning = blocker ?? refused
            view.status.stringValue = warning ?? (!displayed ? N("notch.moreBelow") : item.action == .oneClick ? N("notch.simpleShown") : N("notch.allShown"))
            view.status.textColor = warning == nil ? Palette.dim : Palette.warn
            let canAccept = blocker == nil
            view.acceptButton.isEnabled = canAccept
            view.acceptButton.armedAt = armedAt
            view.acceptButton.armDelay = Double(item.armDelayMs) / 1000
            view.denyButton.isEnabled = item.phase == .waiting && !item.inTerminal
        }
    }

    private func startTimer() {
        timer?.invalidate()
        var ticks = 0
        timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
            guard let self else { return }
            ticks += 1
            if ticks % 10 == 0 { self.followScreen() } // the window list is read once a second, not at every tick
            if !SessionState.current().allowsApproval { self.hideForLock() }
            self.pollWitness()
            self.endUnansweredWait()
            self.updateButtons()
        }
    }

    // MARK: hardware witness

    /// Without an IOHID witness, Allow stays inactive in the final build: the "Input Monitoring" permission is needed. (The trial
    /// variant without the witness keeps the rest of the filter: it proves that the filter itself refuses a synthetic click.)
    private var needsWitness: Bool { HardwareFilter.witnessRequired && !HIDWitness.shared.running }

    /// Requested only on clicking "Allow…": system prompt the first time, System Settings afterwards.
    private func requestWitness() {
        let access = IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)
        Log.event("temoin-demande", ["acces": Int(access.rawValue)])
        if access == kIOHIDAccessTypeGranted {
            _ = HIDWitness.shared.start()
        } else if access == kIOHIDAccessTypeUnknown {
            if IOHIDRequestAccess(kIOHIDRequestTypeListenEvent) { _ = HIDWitness.shared.start() }
        } else if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent") {
            NSWorkspace.shared.open(url)
        }
        updateButtons()
    }

    /// Once a second while the panel is open, the access is checked again. Granted: the witness starts, and the arming delay restarts.
    /// Taken away: the witness stops, and the panel asks for the access again instead of refusing every click.
    private func pollWitness() {
        guard HardwareFilter.witnessRequired else { return }
        let now = ProcessInfo.processInfo.systemUptime
        guard now - witnessCheckedAt >= 1 else { return }
        witnessCheckedAt = now
        let witness = HIDWitness.shared
        switch WitnessUpkeep.of(running: witness.running, granted: HIDWitness.isGranted) {
        case .start:
            if witness.start() {
                Log.event("temoin-accorde")
                rearm()
            }
        case .stop:
            witness.stop()
        case .none:
            break
        }
    }

    // MARK: decision

    /// A decision the engine never answers must not hold the panel on "Sending…" (`UnansweredWait`).
    private func endUnansweredWait() {
        guard let item = items.first, item.phase == .submitting else { return }
        let now = ProcessInfo.processInfo.systemUptime
        let outcome = UnansweredWait.of(sentAt: item.sentAt, now: now, accepting: item.message == "allow")
        guard outcome != .wait else { return }
        Log.event("sans-reponse", ["id": item.id, "behavior": item.message ?? "?"])
        if outcome == .close {
            remember(N("notch.removed", label(of: item)))
            items.removeFirst()
            return advance(after: .none)
        }
        // `message` stays "allow" (it blocks nothing): an answer that comes late still plays the approval.
        item.phase = .waiting
        item.refusal = (N("notch.noAnswer"), now + NotchController.refusalShownFor)
        rearm()
        refresh()
    }

    /// The helper's own window is full: `rateLimit` decisions sent in the last `rateWindow` seconds.
    private func rateLimited(_ now: TimeInterval) -> Bool {
        submitTimes.removeAll { now - $0 >= NotchController.rateWindow }
        return submitTimes.count >= rateLimit
    }

    /// `view`: the panel whose button was pressed. It decides for the request it shows, with what it has shown, and never for a
    /// request it has not shown.
    private func submit(accept: Bool, from view: DecisionContentView?) {
        guard let item = items.first, item.phase == .waiting, let view,
              requestSurfaces.contains(where: { $0.content === view && $0.itemId == item.id }) else { return }
        // Rate limit on the helper side too: at most 6 decisions per 10 s window. It blocks nothing for good: the click is
        // refused while the window is full, and Allow comes back once it has room.
        let now = ProcessInfo.processInfo.systemUptime
        guard !rateLimited(now) else {
            item.refusal = (N("notch.tooMany"), now + NotchController.refusalShownFor)
            return updateButtons()
        }
        submitTimes.append(now)
        let armedMs = Int((now - armedAt) * 1000)
        let displayed = view.fullyDisplayed
        let input = accept ? NotchController.acceptEvidence : "unverified"
        let evidence: [String: Any] = ["input": input, "armedMs": armedMs, "fullyDisplayed": displayed]
        if accept, case .gesture(let g) = item.payload, g.folderPick {
            // The hardware click has been verified: the system picker takes over, then the confirmation goes out with the path.
            return chooseFolder(for: item, g, evidence: evidence)
        }
        item.phase = .submitting
        item.sentAt = now
        item.message = accept ? "allow" : "deny"
        switch item.payload {
        case .permission:
            link.send("decision.submit", ["permissionId": item.id, "fingerprint": ["algo": "sha256-jcs-v1", "value": item.fingerprint], "behavior": accept ? "allow" : "deny", "evidence": evidence])
        case .gesture:
            link.send("gesture.submit", ["gestureId": item.id, "fingerprint": ["algo": "sha256-jcs-v1", "value": item.fingerprint], "action": accept ? "confirm" : "cancel", "evidence": evidence, "folderPath": NSNull()])
        }
        Log.event("decision-envoyee", ["id": item.id, "behavior": accept ? "allow" : "deny", "entree": input, "armeMs": armedMs])
        contents.forEach { $0.character.react(accept ? .approve : .deny) }
        updateButtons()
    }

    static func gestureBadge(_ kind: String) -> (String, NSColor) {
        switch kind {
        case "folder_pick": return (N("notch.kind.folder"), Palette.info)
        case "repo_trust": return (N("notch.kind.repo"), Palette.caution)
        case "hook_install", "hook_uninstall": return (N("notch.kind.protection"), Palette.deny)
        case "permission_mode", "default_mode": return (N("notch.kind.mode"), Palette.caution)
        case "pr_read": return (N("notch.kind.pr"), Palette.info)
        case "open_path": return (N("notch.kind.openpath"), Palette.caution)
        default: return (N("notch.kind.setting"), Palette.info)
        }
    }

    /// "Choose a folder" gesture: system picker, folders only. Cancelling the picker sends nothing back to the engine.
    private func chooseFolder(for item: Item, _ g: GRequest, evidence: [String: Any]) {
        item.phase = .submitting
        item.sentAt = nil   // The person picks: nothing waits for the engine yet.
        item.message = N(g.kind == "file_pick" ? "notch.pickingFile" : "notch.pickingFolder")
        updateButtons()
        let finish: (URL?) -> Void = { [weak self] url in
            guard let self else { return }
            guard let url, url.isFileURL, url.path.hasPrefix("/") else {
                item.phase = .waiting
                item.message = nil
                self.rearm()
                self.updateButtons()
                return
            }
            item.message = "allow"
            item.sentAt = ProcessInfo.processInfo.systemUptime
            self.link.send("gesture.submit", ["gestureId": item.id, "fingerprint": ["algo": "sha256-jcs-v1", "value": item.fingerprint], "action": "confirm", "evidence": evidence, "folderPath": url.path])
            Log.event("dossier-envoye", ["id": item.id, "entree": evidence["input"] ?? "?"])
            self.contents.forEach { $0.character.react(.approve) }
            self.updateButtons()
        }
        #if SHELLTOWN_TEST_BUILD
        // Test build only: imposed folder, for trials that cannot drive the system picker.
        if let forced = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_FOLDER"], !forced.isEmpty { return finish(URL(fileURLWithPath: forced)) }
        #endif
        let panel = NSOpenPanel()
        panel.canChooseFiles = g.kind == "file_pick"
        panel.canChooseDirectories = g.kind != "file_pick"
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = false
        panel.resolvesAliases = g.kind != "file_pick"
        if g.kind == "file_pick" {
            panel.allowedContentTypes = ["txt", "md", "markdown", "rst", "csv", "tsv", "json", "yaml", "yml", "toml"].compactMap { UTType(filenameExtension: $0, conformingTo: .plainText) }
        }
        panel.prompt = g.confirmLabel
        panel.message = g.title
        panel.level = .screenSaver
        // The picker needs the keyboard, so the helper comes to the front for it; once it ends, chosen or cancelled, the app that was in
        // front gets the focus back, or the person's keys would go nowhere until they click.
        let previous = NSWorkspace.shared.frontmostApplication
        NSApp.activate(ignoringOtherApps: true)
        panel.begin { response in
            NotchController.handFocusBack(to: previous)
            finish(response == .OK ? panel.url : nil)
        }
        panel.makeKeyAndOrderFront(nil)
    }

    private static func handFocusBack(to previous: NSRunningApplication?) {
        let own = NSRunningApplication.current
        let outcome = FocusHandBack.after(previous: previous?.processIdentifier, previousRunning: previous.map { !$0.isTerminated } ?? false,
                                          own: own.processIdentifier, helperActive: NSApp.isActive)
        switch outcome {
        case .activate:
            guard let previous else { break }
            NSApp.yieldActivation(to: previous)
            previous.activate(from: own, options: [])
        case .stepAside:
            NSApp.deactivate()
        case .nothing:
            break
        }
        Log.event("focus-rendu", ["issue": "\(outcome)"])
    }

    /// Moves on to the next request, or goes back into the notch.
    private func advance(after reaction: Reaction) {
        let next: () -> Void = { [weak self] in
            guard let self else { return }
            if self.items.isEmpty { self.close() } else { self.rearm(); self.present() }
        }
        let views = contents
        guard !views.isEmpty, reaction != .none || items.isEmpty else { return next() }
        DispatchQueue.main.asyncAfter(deadline: .now() + (reaction == .none ? 0 : 0.7)) {
            guard self.items.isEmpty else { return next() }
            // The characters go back into their notches together; the first one still on screen says when.
            let lead = views.first { $0.window != nil }
            views.forEach { $0.character.retreat(completion: $0 === lead ? next : nil) }
            if lead == nil { next() }
        }
    }

    private func close() {
        guard isOpen else { return }
        timer?.invalidate()
        HardwareFilter.watcher.stop()
        TrackpadWitness.shared.stopListening()
        isOpen = false
        for surface in requestSurfaces {
            NSAnimationContext.runAnimationGroup { $0.duration = 0.12; surface.content?.animator().alphaValue = 0 }
            springPath(on: surface.shape, to: surface.path(height: surface.height, closed: true), cadence: .ips120, stiffness: 420, damping: 34) { [weak self] in
                guard let self, !self.isOpen else { return }
                surface.hide()
            }
        }
        requestSurfaces = []
    }

    private func hideForLock() {
        guard isOpen else { return }
        Log.event("masque", ["raison": "verrouillage"])
        timer?.invalidate()
        HardwareFilter.watcher.stop()
        TrackpadWitness.shared.stopListening()
        isOpen = false
        dropSummary()
        surfaces.values.forEach { $0.hide() }
        requestSurfaces = []
    }

    @objc private func screenLocked() { locked = true; hideForLock() }
    @objc private func screenUnlocked() {
        locked = false
        if !items.isEmpty { DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.present() } }
    }
    /// Back to this session after a switch of user (the timer hid the notch, no unlock follows): waiting requests show again.
    @objc private func sessionBecameActive() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.presentIfWaiting() }
    }
    /// Nobody is looking: a pointer left on the notch must not keep the summary, and its reads, going.
    @objc private func screensSlept() { closeSummary() }
    @objc private func screensChanged() {
        // A screen that went takes its notch along, and the summary it showed.
        let connected = Set(NSScreen.screens.map(NotchGeometry.displayID(of:)))
        for (display, surface) in surfaces where !connected.contains(display) {
            if surface === summarySurface { isOpen = false; dropSummary() }
            surface.hide()
            surfaces[display] = nil
        }
        requestSurfaces.removeAll { !connected.contains($0.display) }
        followScreens()
    }

    // MARK: conversation, summary and player, fallback

    private func openConversation(of item: Item) {
        guard let s = item.sessionId else { return }
        link.send("surface.openSession", ["sessionId": s])
        // It is the helper that activates Shelltown, never Shelltown that activates itself.
        if let id = Bundle.main.bundleIdentifier {
            let host = id.replacingOccurrences(of: ".notch", with: "")
            NSRunningApplication.runningApplications(withBundleIdentifier: host).first?.activate(options: [])
        }
    }

    /// Where the pointer opens the summary: the notch of every screen the setting covers, its camera housing (a zone the helper draws
    /// black) or, on a screen without one, a strip of the same width along the top edge (`PointerStrips`). Made again only when one of
    /// them moved.
    private func installHoverZones() {
        let screens = NotchGeometry.targetScreens
        let frames = screens.map(NotchGeometry.hoverZone(of:))
        guard frames != hoverFrames else { return }
        hoverFrames = frames
        hoverZones.forEach { $0.orderOut(nil) }
        hoverZones = []
        var edges: [PointerStrips.Strip] = []
        for (screen, frame) in zip(screens, frames) {
            let display = NotchGeometry.displayID(of: screen)
            if NotchGeometry.housingRect(of: screen) != nil { hoverZones.append(hoverZone(frame: frame, display: display)) } else { edges.append(.init(frame: frame, display: display)) }
        }
        strips.set(edges)
        #if SHELLTOWN_TEST_BUILD
        Log.event("zones", ["boitiers": hoverZones.map { rectFields(NotchGeometry.toCG($0.frame)) }, "bandes": edges.map { rectFields(NotchGeometry.toCG($0.frame)) }])
        #endif
    }

    private func hoverZone(frame: NSRect, display: UInt32) -> NotchPanel {
        let zone = NotchPanel.make(frame: frame)
        let view = TrackingRoot(frame: NSRect(origin: .zero, size: frame.size))
        // Black, like the camera housing it lies on.
        view.wantsLayer = true
        view.layer?.backgroundColor = NSColor.black.cgColor
        view.layer?.cornerRadius = 8
        view.layer?.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner]
        view.onEnter = { [weak self] in self?.hoverStarted(on: display) }
        view.onExit = { [weak self] in self?.hoverEnded() }
        zone.contentView = view
        zone.orderFrontRegardless()
        return zone
    }

    /// The strips of screens without a notch matter only while the summary may open (`showSummary`): nothing waits on the notch and
    /// the screen is not locked. Otherwise no pointer monitor runs.
    private func watchStrips() {
        strips.setActive(items.isEmpty && !locked)
    }

    /// A pointer that only crosses a notch opens nothing and reads nothing. (Once the summary is open its panel covers the notch, and
    /// the pointer that goes down into it leaves the notch: the summary's own timer decides from there.)
    private func hoverEnded() {
        hoverTimer?.invalidate()
        if summary == nil { media.watched = false }
    }

    /// The pointer must rest on a notch: after 0.1 s what plays is asked, so that the answer is there when the summary opens,
    /// 0.15 s later, on that notch's screen (`display`; nil: the first screen the setting covers).
    private func hoverStarted(on display: UInt32?) {
        hoverTimer?.invalidate()
        hoverTimer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: false) { [weak self] _ in
            guard let self else { return }
            if self.items.isEmpty, !self.isOpen, !self.locked {
                self.media.watched = true
                self.media.refresh()
            }
            self.hoverTimer = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: false) { [weak self] _ in self?.showSummary(on: display) }
        }
    }

    private func showSummary(on display: UInt32?) {
        // Nothing waits, and the notch is closed or already shows the summary (which then moves to this screen).
        guard items.isEmpty, !locked, !isOpen || summary != nil else { return }
        // Only on a screen the setting still covers.
        let screens = NotchGeometry.targetScreens
        guard let screen = display == nil ? screens.first : screens.first(where: { NotchGeometry.displayID(of: $0) == display }) else { return }
        let surface = surface(for: screen)
        if summary != nil {
            guard surface !== summarySurface else { return }
            dropSummary()
            media.watched = true   // the pointer rests on this notch now
        }
        surface.follow(screen)
        // Content left hanging (decision finished during a closing) must never reappear under the summary, nor stay on another screen.
        hideSurfaces(except: [surface])
        surface.clear()
        summarySurface = surface
        surface.reveal(height: 100)
        isOpen = true
        Log.event("resume", ["etat": "ouvert", "ecran": Int(surface.display)])
        buildSummary(track: media.fresh)
        summary?.alphaValue = 0
        NSAnimationContext.runAnimationGroup { $0.duration = 0.2; self.summary?.animator().alphaValue = 1 }
        startSummaryTimer()
    }

    /// The player if something plays, then the latest decisions. Rebuilt when a track appears or goes while the summary is open.
    private func buildSummary(track: NowPlaying?) {
        guard let surface = summarySurface, let root = surface.root else { return }
        summary?.removeFromSuperview()
        player = nil
        // With a player and no decision yet, there is nothing more to say.
        let lines = history.isEmpty ? (track == nil ? [N("notch.noPending")] : []) : [N("notch.lastDecisions")] + history.reversed()
        let view = NSView(frame: root.bounds)
        let layout = NotchContentLayout.summary(panelSize: NotchSurface.size, bodyWidth: NotchSurface.bodyWidth, clearBand: surface.topInset, playerHeight: track == nil ? nil : MediaPlayerView.height, lineCount: lines.count)
        if let track, let frame = layout.player {
            let p = MediaPlayerView(state: track)
            p.frame = frame
            p.previousButton.action = { [weak self] in self?.media.send(.previous) }
            p.nextButton.action = { [weak self] in self?.media.send(.next) }
            p.playButton.action = { [weak self] in self?.media.send(.toggle) }
            p.pauseButton.action = p.playButton.action
            view.addSubview(p)
            player = p
        }
        if let frame = layout.lines {
            let label = NSTextField(wrappingLabelWithString: lines.joined(separator: "\n"))
            label.font = .systemFont(ofSize: 12)
            label.textColor = Palette.ink
            label.frame = frame
            view.addSubview(label)
        }
        root.addSubview(view)
        summary = view
        surface.height = layout.shapeHeight
        open(surface)
    }

    private func dropSummary() {
        summaryTimer?.invalidate()
        summaryTimer = nil
        summary?.removeFromSuperview()
        summary = nil
        summarySurface = nil
        player = nil
        media.watched = false
    }

    /// The only thing that closes the summary: a pointer gone from it for half a second. What plays is read once a second meanwhile.
    private func startSummaryTimer() {
        summaryTimer?.invalidate()
        var ticks = 0, away = 0
        summaryTimer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            guard let self else { return }
            ticks += 1
            away = self.pointerOnSummary ? 0 : away + 1
            if away >= 2 { return self.closeSummary() }
            if ticks % 4 == 0 { self.media.refresh() }
        }
    }

    private var pointerOnSummary: Bool {
        #if SHELLTOWN_TEST_BUILD
        if summaryPinned { return true }
        #endif
        guard let surface = summarySurface else { return false }
        return NotchContentLayout.summaryReach(panelFrame: surface.panel.frame, bodyWidth: NotchSurface.bodyWidth, shapeHeight: surface.height).contains(NSEvent.mouseLocation)
    }

    private func mediaRead(_ track: NowPlaying?) {
        // The summary only: a track's text is never shown next to a request.
        guard summary != nil else { return }
        if (track == nil) != (player == nil) { buildSummary(track: track) } else if let track { player?.update(track) }
    }

    private func closeSummary() {
        guard summary != nil, let surface = summarySurface else { return }
        Log.event("resume", ["etat": "ferme"])
        isOpen = false
        dropSummary()
        springPath(on: surface.shape, to: surface.path(height: surface.height, closed: true), cadence: .ips120, stiffness: 420, damping: 34) { [weak self] in
            if let self, !self.isOpen { surface.panel.orderOut(nil) }
        }
    }

    /// Fallback macOS notification, only if the permission already exists: we never ask for one silently.
    private func notifyFallback() {
        guard Bundle.main.bundleIdentifier != nil else { return }
        let center = UNUserNotificationCenter.current()
        center.getNotificationSettings { settings in
            guard settings.authorizationStatus == .authorized else { return }
            let content = UNMutableNotificationContent()
            content.title = "Shelltown"
            content.body = N("notch.fallbackBody")
            center.add(UNNotificationRequest(identifier: "shelltown.fallback", content: content, trigger: nil))
        }
    }
}

/// Who gets the keyboard back when a system picker the helper came to the front for ends. Pure: checked by the helper's self-test.
enum FocusHandBack: Equatable {
    /// The app that was in front before the picker.
    case activate(pid_t)
    /// No one to hand it to (that app quit, or it was the helper itself): the helper steps aside and macOS picks the next app.
    case stepAside
    /// The person went to another app while the picker was open: it keeps the focus.
    case nothing

    static func after(previous: pid_t?, previousRunning: Bool, own: pid_t, helperActive: Bool) -> FocusHandBack {
        guard helperActive else { return .nothing }
        guard let previous, previous != own, previousRunning else { return .stepAside }
        return .activate(previous)
    }
}

/// Where the pointer opens the summary on a screen without a notch: a strip along its top edge. Nothing marks it there and a window may
/// reach that edge, so it takes no click: it is no window, and a window that lets clicks through would not see the pointer either. A
/// monitor of the pointer's moves says when it enters or leaves one. It is installed only while such a strip exists and the summary may
/// open (nothing waits on the notch, the screen is not locked); a pointer that does not move costs nothing, a move outside the strips
/// one test.
final class PointerStrips {
    struct Strip {
        let frame: CGRect
        let display: UInt32
    }

    /// The display of the strip the pointer entered.
    var onEnter: ((UInt32) -> Void)?
    var onExit: (() -> Void)?
    /// The strips, made once per change of screens, never on a move: their frames, their displays, and the box around them all.
    private var frames: [CGRect] = []
    private var displays: [UInt32] = []
    private var bounds = CGRect.null
    /// The summary may open (nothing waits on the notch, the screen is not locked): only then are the moves watched.
    private var active = false
    private var inside: UInt32?
    private var monitors: [Any] = []

    /// The monitors are installed: there is a strip and the summary may open.
    var watching: Bool { !monitors.isEmpty }

    func set(_ strips: [Strip], pointer: CGPoint = NSEvent.mouseLocation) {
        frames = strips.map(\.frame)
        displays = strips.map(\.display)
        bounds = frames.reduce(CGRect.null) { $0.union($1) }
        update(pointer: pointer)
    }

    func setActive(_ on: Bool, pointer: CGPoint = NSEvent.mouseLocation) {
        guard on != active else { return }
        active = on
        update(pointer: pointer)
    }

    private func update(pointer: CGPoint) {
        let watch = active && !frames.isEmpty
        if watch, monitors.isEmpty {
            // The moves sent to other apps (the helper is never in front), and those sent to the helper's own windows (its summary over
            // the strip, its folder picker).
            if let global = NSEvent.addGlobalMonitorForEvents(matching: .mouseMoved, handler: { [weak self] _ in self?.moved(to: NSEvent.mouseLocation) }) { monitors.append(global) }
            if let local = NSEvent.addLocalMonitorForEvents(matching: .mouseMoved, handler: { [weak self] event in self?.moved(to: NSEvent.mouseLocation); return event }) { monitors.append(local) }
        } else if !watch, !monitors.isEmpty {
            monitors.forEach(NSEvent.removeMonitor)
            monitors = []
        }
        // Where the pointer already is opens nothing: a strip is entered by a move into it, as with a tracking area. Leaving counts.
        let now = watch ? NotchScreenChoice.strip(at: pointer, in: frames).map { displays[$0] } : nil
        if now != inside {
            if inside != nil { onExit?() }
            inside = now
        }
    }

    /// The pointer is at `point` (AppKit coordinates): entered a strip, left one, or neither. Called on every move while watching, so it
    /// allocates nothing, and a move outside the box around the strips, nearly every one, ends at its first test.
    func moved(to point: CGPoint) {
        if inside == nil, !NotchScreenChoice.pointer(point, isIn: bounds) { return }
        let now = NotchScreenChoice.strip(at: point, in: frames).map { displays[$0] }
        guard now != inside else { return }
        if inside != nil { onExit?() }
        inside = now
        if let now { onEnter?(now) }
    }
}

/// Root view of the panel: hover without the app being active.
final class TrackingRoot: NSView {
    var onEnter: (() -> Void)?
    var onExit: (() -> Void)?
    private var area: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let a = NSTrackingArea(rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(a)
        area = a
    }
    override func mouseEntered(with event: NSEvent) { onEnter?() }
    override func mouseExited(with event: NSEvent) { onExit?() }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
