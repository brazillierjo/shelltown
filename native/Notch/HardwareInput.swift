// Hardware input filter and session state.
// Rule: we judge the event received by mouseDown and mouseUp, never NSApp.currentEvent,
// which may stay on an old event when the action comes from accessibility.
import AppKit
import QuartzCore

/// Closed by default: if the session dictionary is missing, the session is considered locked.
/// CGSSessionScreenIsLocked is not documented: it is absent as long as the screen is unlocked.
struct SessionState {
    let locked: Bool
    let onConsole: Bool
    let known: Bool

    var allowsApproval: Bool { known && !locked && onConsole }

    static func current() -> SessionState {
        guard let session = CGSessionCopyCurrentDictionary() as? [String: Any] else {
            return SessionState(locked: true, onConsole: false, known: false)
        }
        let locked = (session["CGSSessionScreenIsLocked"] as? NSNumber)?.boolValue ?? false
        let onConsole = (session[kCGSessionOnConsoleKey as String] as? NSNumber)?.boolValue ?? false
        return SessionState(locked: locked, onConsole: onConsole, known: true)
    }
}

/// What the CGEvent under the AppKit event says.
struct EventProof {
    let type: UInt
    let sourcePID: Int64
    let sourceState: Int64
    let userData: Int64
    let subtype: Int64
    let pressure: Double
    let clickState: Int64
    let targetPID: Int64
    let ageMs: Double
    let cursorGap: Double

    init?(_ event: NSEvent) {
        guard let cg = event.cgEvent else { return nil }
        type = event.type.rawValue
        sourcePID = cg.getIntegerValueField(.eventSourceUnixProcessID)
        sourceState = cg.getIntegerValueField(.eventSourceStateID)
        userData = cg.getIntegerValueField(.eventSourceUserData)
        subtype = cg.getIntegerValueField(.mouseEventSubtype)
        pressure = cg.getDoubleValueField(.mouseEventPressure)
        clickState = cg.getIntegerValueField(.mouseEventClickState)
        targetPID = cg.getIntegerValueField(.eventTargetUnixProcessID)
        ageMs = (ProcessInfo.processInfo.systemUptime - event.timestamp) * 1000
        // The event says where it took place, NSEvent.mouseLocation where the cursor really is.
        // postToPid does not move the cursor: the gap gives it away.
        if let window = event.window {
            let inWindow = event.locationInWindow
            let onScreen = window.convertPoint(toScreen: inWindow)
            let cursor = NSEvent.mouseLocation
            cursorGap = hypot(onScreen.x - cursor.x, onScreen.y - cursor.y)
        } else {
            cursorGap = -1
        }
    }

    var fields: [String: Any] {
        [
            "type": type, "pidSource": sourcePID, "etatSource": sourceState, "userData": userData,
            "sousType": subtype, "pression": pressure, "clicks": clickState, "pidCible": targetPID,
            "ageMs": ageMs, "ecartCurseur": cursorGap,
        ]
    }
}

enum HardwareFilter {
    static let maxAgeMs = 1000.0
    static let maxCursorGap = 4.0
    /// Shared monitoring, started when the panel opens.
    static let watcher = TapWatcher()
    /// "Interceptions" layer: switched off only to measure what it brings.
    static var checksTaps = true
    /// "Witness" layer: requires IOHID to have seen the button, so it needs the "Input Monitoring" permission. Required in every build
    /// but the test variants; where it is, no hardware-only click counts while the witness does not run.
    static var witnessRequired: Bool {
        #if SHELLTOWN_TEST_INPUT || SHELLTOWN_TEST_NOWITNESS
        return false
        #else
        return true
        #endif
    }

    /// When an unseen click last replaced the witness's manager (`CACurrentMediaTime`). Main thread only.
    private static var witnessRestartedAt: TimeInterval?

    /// Layer 3, for a click the other layers let through: nil if the pointing device reported it. A click the witness did not see is
    /// refused and the access is checked again (`WitnessVerdict`): taken away, the witness stops, and the panel asks for it again (the
    /// status line and Allow…) until it is back; still granted, the witness starts again when that can help (`WitnessRestart`).
    /// Never accepted without the witness.
    /// `downAt`, `upAt`: when AppKit delivered the press and the release; `downEvent`, `upEvent`: when they took place (their own
    /// timestamps, on the HID's clock; layer 1 already refused any event a process posted, and any older than a second).
    static func witnessRefusal(downAt: TimeInterval, upAt: TimeInterval, downEvent: TimeInterval, upEvent: TimeInterval) -> ClickRefusal? {
        let witness = HIDWitness.shared
        let down = [downAt, downEvent], up = [upAt, upEvent]
        // A mouse's button, or a Force Touch trackpad's press, which IOHID never reports (issue #158).
        let saw = witness.running && (witness.confirmClick(downAt: down, upAt: up) || TrackpadWitness.shared.confirmClick(downAt: down, upAt: up))
        switch WitnessVerdict.of(running: witness.running, sawClick: saw, granted: { HIDWitness.isGranted }) {
        case .confirmed:
            return nil
        case .unseen:
            let now = CACurrentMediaTime()
            // A press the trackpad heard counts too: a new IOHID manager would not help it.
            let lastPress = [witness.lastPressAt, TrackpadWitness.shared.lastPressAt].compactMap { $0 }.max()
            if WitnessRestart.due(running: witness.running, lastPress: lastPress, clickDown: downAt, lastRestart: witnessRestartedAt, now: now) {
                witnessRestartedAt = now
                witness.restart()
            }
            // The pointing device reported no button for this click.
            return ClickRefusal(reason: "aucun bouton vu par IOHID", notice: N("notch.refused.device"))
        case .accessLost:
            witness.stop()
            // No notice: the status line now says that Allow requires Input Monitoring, and Allow… asks for it.
            return .quiet("input monitoring withdrawn")
        }
    }

    /// nil if the event is accepted, otherwise the reason for the refusal.
    /// Test build (SHELLTOWN_TEST_INPUT): filter switched off at compile time, absent from the final build.
    static func refusal(_ proof: EventProof?) -> ClickRefusal? {
        guard let proof else { return .notHardware("no CGEvent") }
        #if SHELLTOWN_TEST_INPUT
        return nil
        #else
        // Layer 1: the window server writes the real pid on sending. Blocks CGEvent, cliclick, osascript.
        if proof.sourcePID != 0 { return .notHardware("source pid \(proof.sourcePID)") }
        if proof.sourceState != Int64(CGEventSourceStateID.hidSystemState.rawValue) { return .notHardware("source state \(proof.sourceState)") }
        if proof.ageMs > maxAgeMs { return .notHardware("stale event") }
        if proof.cursorGap < 0 || proof.cursorGap > maxCursorGap { return .notHardware("cursor elsewhere (\(proof.cursorGap))") }
        // Layer 2: an active interception may have rewritten the pid. We refuse while one exists or was seen since the panel opened,
        // unless an exempt agent of Apple holds it (`TapOwner`); the person is told which programs and what to do.
        return checksTaps ? InterceptionVerdict.refusal(current: TapGuard.rewriters(), traces: watcher.tracesSinceStart().traces) : nil
        #endif
    }
}

/// What layer 2 makes of the interceptions found now and of those seen since the panel opened: nil when only exempt agents hold
/// one. Every program is named once, its file name cleaned to one short line of visible characters (untrusted: anyone can name a
/// binary); a part of macOS is told apart, as quitting it does nothing. Pure: checked by the helper's self-test.
enum InterceptionVerdict {
    static func refusal(current: [TapInfo], traces: [TapInfo]) -> ClickRefusal? {
        func names(_ owner: TapOwner) -> [String] {
            var named = Set<String>()
            return (current + traces).filter { $0.owner == owner }.map { NowPlaying.clean($0.name, max: 32) }.filter { named.insert($0).inserted }
        }
        let others = names(.other), system = names(.macOS)
        guard !others.isEmpty || !system.isEmpty else { return nil }
        let notice = if others.isEmpty {
            N("notch.refused.system", system.joined(separator: ", "))
        } else if !system.isEmpty {
            N("notch.refused.mixed", others.joined(separator: ", "), system.joined(separator: ", "))
        } else {
            N(others.count == 1 ? "notch.refused.interception" : "notch.refused.interceptions", others.joined(separator: ", "))
        }
        let kind = current.contains { $0.owner != .exempt } ? "active interception" : "interception trace"
        return ClickRefusal(reason: "\(kind): \((others + system).joined(separator: ", "))", notice: notice)
    }
}

/// What layer 3 makes of a click, and of the witness. Pure: checked by the helper's self-test.
enum WitnessVerdict: Equatable {
    /// The pointing device reported the press and the release: the click counts.
    case confirmed
    /// It did not, and Input Monitoring is granted: refused, and the witness starts again if it may have stopped hearing
    /// (`WitnessRestart`).
    case unseen
    /// It did not, and Input Monitoring is no longer granted: refused, and the witness stops until the access is back.
    case accessLost

    /// `granted` is asked only for a click the witness did not see. A witness that does not run sees nothing.
    static func of(running: Bool, sawClick: Bool, granted: () -> Bool) -> WitnessVerdict {
        if running, sawClick { return .confirmed }
        return granted() ? .unseen : .accessLost
    }
}

/// Whether a click the witness did not see, with Input Monitoring granted, replaces its manager. Only when that can help: a manager
/// that heard a press around the click does hear (the click was missed for another reason, a delay or a click with no press of a
/// button), while one that heard nothing may have gone deaf (the access taken away and given back while no request was open), and
/// a witness that does not run is started. Never twice within `gap`: a real click missed while the manager reopens must not reopen
/// it again. Pure: checked by the helper's self-test.
enum WitnessRestart {
    static let gap: TimeInterval = 10
    /// How long before the click's press a press heard still counts as heard around the click.
    static let around: TimeInterval = 1

    /// Times on the clock of the clicks (`CACurrentMediaTime`). `lastPress`: the last press the manager heard, nil if none.
    static func due(running: Bool, lastPress: TimeInterval?, clickDown: TimeInterval, lastRestart: TimeInterval?, now: TimeInterval) -> Bool {
        if running, let lastPress, lastPress >= clickDown - around { return false }
        if let lastRestart, now - lastRestart < gap { return false }
        return true
    }
}

/// What the once-a-second check of an open panel does to the witness: Input Monitoring granted starts it, taken away stops it, so
/// that the panel says what to do before a click is refused. Pure: checked by the helper's self-test.
enum WitnessUpkeep: Equatable {
    case none, start, stop

    static func of(running: Bool, granted: Bool) -> WitnessUpkeep {
        if running { return granted ? .none : .stop }
        return granted ? .start : .none
    }
}

/// A click a hardware-only button refused. `reason` goes to the helper's log as is; `notice` is what the panel says to the
/// person, so that a refused click never looks like a click that did nothing. No notice when the status line already says why
/// (not armed yet, session locked) or when the press or the release happened outside the button.
struct ClickRefusal {
    let reason: String
    let notice: String?

    /// Layer 1: the event did not come from a mouse or a trackpad.
    static func notHardware(_ reason: String) -> ClickRefusal { ClickRefusal(reason: reason, notice: N("notch.refused.notHardware")) }
    static func quiet(_ reason: String) -> ClickRefusal { ClickRefusal(reason: reason, notice: nil) }
}

/// Decision button. NSView and not NSButton: no cell, no performClick, and only
/// mouseDown and mouseUp can trigger it. Visible to VoiceOver, but AXPress is refused.
final class HardwareButton: NSView {
    enum Policy { case hardwareOnly, anyInput }

    let title: String
    let policy: Policy
    var action: (() -> Void)?
    var armedAt: TimeInterval = 0
    var armDelay: TimeInterval = 0
    var requireHardwareHover = false
    /// A refused click, in words for the person (`ClickRefusal.notice`).
    var onRefused: ((String) -> Void)?

    private let label: NSTextField
    private var glyph: CALayer?
    private var downRefusal: ClickRefusal?
    private var downSeen = false
    private var downReceipt: TimeInterval = 0
    /// When the press took place (`NSEvent.timestamp`): the witness matches it too.
    private var downEventAt: TimeInterval = 0
    private var hoverSince: TimeInterval?
    private var hardwareMoves = 0
    private var syntheticMoves = 0
    private var trackingAreaRef: NSTrackingArea?

    /// `glyph`: a pixel drawing shown instead of the title (two points per pixel); the title stays what VoiceOver reads.
    init(title: String, policy: Policy, color: NSColor, glyph: CGImage? = nil) {
        self.title = title
        self.policy = policy
        label = NSTextField(labelWithString: title)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = color.cgColor
        if let glyph {
            label.isHidden = true
            let drawing = CALayer()
            drawing.contents = glyph
            drawing.magnificationFilter = .nearest
            drawing.bounds = CGRect(x: 0, y: 0, width: glyph.width * 2, height: glyph.height * 2)
            layer?.addSublayer(drawing)
            self.glyph = drawing
        }
        label.textColor = .white
        label.font = .systemFont(ofSize: 12, weight: .semibold)
        label.alignment = .center
        label.translatesAutoresizingMaskIntoConstraints = false
        label.setAccessibilityElement(false)
        // A button given less than its title's width (a secondary button on a crowded row) cuts the title, never runs past its edges.
        label.lineBreakMode = .byTruncatingTail
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        addSubview(label)
        // Not required: a button still without a size (frame zero) breaks nothing.
        let fits = label.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -8)
        fits.priority = .init(999)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: centerXAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            fits,
        ])
    }

    required init?(coder: NSCoder) { fatalError("non utilise") }

    /// The width that shows the whole title with a margin on each side, never under `minimum`: a long translation widens the
    /// button instead of running past its edges, where a click would miss it.
    func width(atLeast minimum: CGFloat) -> CGFloat {
        glyph == nil ? max(minimum, ceil(label.intrinsicContentSize.width) + 20) : minimum
    }

    override func layout() {
        super.layout()
        guard let glyph else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        // Whole points: a pixel drawing between two points would blur.
        glyph.frame.origin = CGPoint(x: ((bounds.width - glyph.bounds.width) / 2).rounded(), y: ((bounds.height - glyph.bounds.height) / 2).rounded())
        CATransaction.commit()
    }

    // The first click must count: the panel is never key nor active.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override var mouseDownCanMoveWindow: Bool { false }
    override var needsPanelToBecomeKey: Bool { false }

    override func hitTest(_ point: NSPoint) -> NSView? {
        // A hidden button takes no click (two may share a place, like the player's play and pause).
        guard !isHidden, let parent = superview else { return nil }
        return bounds.contains(convert(point, from: parent)) ? self : nil
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingAreaRef { removeTrackingArea(trackingAreaRef) }
        // activeAlways: the app is never active, hover must work anyway.
        let area = NSTrackingArea(rect: .zero,
                                  options: [.activeAlways, .mouseEnteredAndExited, .mouseMoved, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        trackingAreaRef = area
    }

    override func mouseEntered(with event: NSEvent) {
        let proof = EventProof(event)
        hoverSince = nil
        hardwareMoves = 0
        syntheticMoves = 0
        Log.event("survol-entree", ["bouton": title, "pidSource": proof?.sourcePID ?? -1])
    }

    override func mouseExited(with event: NSEvent) {
        hoverSince = nil
        Log.event("survol-sortie", ["bouton": title])
    }

    override func mouseMoved(with event: NSEvent) {
        let pid = event.cgEvent?.getIntegerValueField(.eventSourceUnixProcessID) ?? -1
        if pid == 0 {
            hardwareMoves += 1
            if hoverSince == nil { hoverSince = event.timestamp }
        } else {
            syntheticMoves += 1
            hoverSince = nil
        }
    }

    /// Inactive button: greyed out, reacts to nothing.
    var isEnabled = true {
        didSet {
            layer?.opacity = isEnabled ? 1 : 0.35
            label.textColor = isEnabled ? .white : NSColor(white: 1, alpha: 0.6)
        }
    }

    private func highlight(_ on: Bool) { layer?.opacity = on ? 0.7 : (isEnabled ? 1 : 0.35) }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return Log.event("clic-inactif", ["bouton": title, "phase": "down"]) }
        highlight(true)
        downSeen = true
        downReceipt = CACurrentMediaTime()
        downEventAt = event.timestamp
        let proof = EventProof(event)
        downRefusal = policy == .hardwareOnly ? HardwareFilter.refusal(proof) : nil
        report(phase: "down", proof: proof, refusal: downRefusal)
    }

    override func mouseUp(with event: NSEvent) {
        guard isEnabled else { return Log.event("clic-inactif", ["bouton": title, "phase": "up"]) }
        highlight(false)
        let proof = EventProof(event)
        var refusal: ClickRefusal?
        if policy == .hardwareOnly {
            refusal = downSeen ? downRefusal : .quiet("release without press")
            refusal = refusal ?? HardwareFilter.refusal(proof)
            let session = SessionState.current()
            if refusal == nil, !session.allowsApproval { refusal = .quiet("session locked") }
            if refusal == nil, ProcessInfo.processInfo.systemUptime - armedAt < armDelay { refusal = .quiet("not armed yet") }
            if refusal == nil, requireHardwareHover, hoverDwellMs(at: event.timestamp) < 80 { refusal = .notHardware("no hardware hover") }
        }
        if refusal == nil, !bounds.contains(convert(event.locationInWindow, from: nil)) { refusal = .quiet("release outside the button") }
        downSeen = false
        report(phase: "up", proof: proof, refusal: refusal)
        if let refusal { return refused(refusal) }
        guard policy == .hardwareOnly, HardwareFilter.witnessRequired else {
            action?()
            return
        }
        // Layer 3: the witness runs on its own thread, we give it a moment.
        let downAt = downReceipt, upAt = CACurrentMediaTime(), downEvent = downEventAt, upEvent = event.timestamp
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.04) { [weak self] in
            guard let self else { return }
            let refusal = HardwareFilter.witnessRefusal(downAt: downAt, upAt: upAt, downEvent: downEvent, upEvent: upEvent)
            self.report(phase: "temoin", proof: proof, refusal: refusal)
            if let refusal { self.refused(refusal) } else { self.action?() }
        }
    }

    private func refused(_ refusal: ClickRefusal) {
        if let notice = refusal.notice { onRefused?(notice) }
    }

    private func hoverDwellMs(at timestamp: TimeInterval) -> Double {
        guard let hoverSince else { return 0 }
        return (timestamp - hoverSince) * 1000
    }

    private func report(phase: String, proof: EventProof?, refusal: ClickRefusal?) {
        var fields: [String: Any] = proof?.fields ?? [:]
        fields["bouton"] = title
        fields["phase"] = phase
        fields["verdict"] = refusal.map { "refused: \($0.reason)" } ?? "accepted"
        fields["survolMateriel"] = hardwareMoves
        fields["survolSynthetique"] = syntheticMoves
        fields["front"] = NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "nil"
        fields["appActive"] = NSApp.isActive
        fields["panneauCle"] = window?.isKeyWindow ?? false
        fields["interceptions"] = TapGuard.rewriters().map { "\($0.name) (\($0.owner))" }
        fields["dormantes"] = TapGuard.dormant().map(\.name)
        let traces = HardwareFilter.watcher.tracesSinceStart()
        fields["traces"] = traces.traces.map { "\($0.name) (\($0.owner))" }
        fields["releves"] = traces.scans
        Log.event("clic", fields)
    }

    // Accessibility: VoiceOver reads the button, but AXPress never actuates it.
    // A hidden button (Allow… without its reason, a play button under pause) is not offered to VoiceOver with a stale frame.
    override func isAccessibilityElement() -> Bool { !isHidden }
    override func accessibilityRole() -> NSAccessibility.Role? { .button }
    override func accessibilityLabel() -> String? { title }
    override func accessibilityPerformPress() -> Bool {
        // Refuse, open the conversation: no stakes, VoiceOver may actuate them. Allow never can.
        if policy == .anyInput {
            action?()
            return true
        }
        let event = NSApp.currentEvent
        Log.event("axpress-refuse", [
            "bouton": title,
            "evenementCourant": event.map { "\($0.type.rawValue)" } ?? "aucun",
            "pidCourant": event?.cgEvent?.getIntegerValueField(.eventSourceUnixProcessID) ?? -1,
        ])
        return false
    }
}

