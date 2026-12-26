// Native decision surface: agent, project, tool, and everything that will actually be executed. No conversation content.
// The text comes from the engine's display model (already neutralized and rechecked by DisplayModel). Nothing is hidden, nothing is cut.
import AppKit

/// The text under a request's header: its notes, then every field. Notes and field names are sentences: the reading face,
/// broken between words, a wrapped bullet line aligned on its text. Values (commands, paths, what an agent wrote) keep the
/// fixed-width face and break anywhere, so that nothing is hidden, and a value that runs over a line stays indented under its name.
/// `folder`: the working directory, when the header has no room for it: after the warnings (read first), before the fields.
func fieldText(_ fields: [DField], notes: [String], notesAreWarnings: Bool, folder: String? = nil) -> NSAttributedString {
    let mono = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .regular)
    let reading = NSFont.systemFont(ofSize: 12.5)
    let readingBold = NSFont.systemFont(ofSize: 12.5, weight: .semibold)
    let name = NSFont.systemFont(ofSize: 11.5, weight: .semibold)
    let out = NSMutableAttributedString()
    func paragraph(indent: CGFloat = 0, hanging: CGFloat = 0, breaking: NSLineBreakMode = .byWordWrapping, before: CGFloat = 0) -> NSParagraphStyle {
        let p = NSMutableParagraphStyle()
        p.firstLineHeadIndent = indent
        p.headIndent = indent + hanging
        // A bullet's text starts at the hanging indent; elsewhere the default stops stay, so a tab in a value keeps its width.
        if hanging > 0 { p.tabStops = [NSTextTab(textAlignment: .left, location: indent + hanging)] }
        p.lineBreakMode = breaking
        p.lineSpacing = 1.5
        p.paragraphSpacingBefore = before
        return p
    }
    func add(_ s: String, _ font: NSFont, _ color: NSColor, _ style: NSParagraphStyle) {
        out.append(NSAttributedString(string: s, attributes: [.font: font, .foregroundColor: color, .paragraphStyle: style]))
    }
    if notesAreWarnings, !notes.isEmpty {
        add(N("notch.checkFirst") + "\n", readingBold, Palette.warn, paragraph())
        for n in notes { add("•\t\(n)\n", reading, Palette.warn, paragraph(hanging: 12, before: 3)) }
    } else {
        for n in notes { add(n + "\n", reading, Palette.dim, paragraph(before: 3)) }
    }
    if let folder {
        add(folder + "\n", NSFont.monospacedSystemFont(ofSize: 10.5, weight: .regular), Palette.dim, paragraph(breaking: .byCharWrapping, before: out.length == 0 ? 0 : 9))
    }
    let value = paragraph(indent: 12, breaking: .byCharWrapping)
    for f in fields {
        let label = paragraph(before: out.length == 0 ? 0 : 9)
        add(f.path, name, Palette.path, label)
        if f.type != "string" { add("  (\(f.type))", reading, Palette.dim, label) }
        add("\n", name, Palette.ink, label)
        let shown = f.value.isEmpty ? N("notch.empty") : f.value.replacingOccurrences(of: "\n", with: "↵\n")
        add(shown + "\n", mono, f.flag?.code == "flag.sandbox_off" ? Palette.warn : Palette.ink, value)
        if let flag = f.flag {
            add("⚑ \(flag.text == flag.code ? N("notch.readCarefully") : flag.text)\n", reading, Palette.warn, paragraph(indent: 12, before: 2))
        }
    }
    while out.string.hasSuffix("\n") { out.deleteCharacters(in: NSRange(location: out.length - 1, length: 1)) }
    return out
}

/// A small square tag (counter, kind of request): square like the page's chips (decision 0037).
final class PillLabel: NSView {
    private let label = NSTextField(labelWithString: "")
    var text: String { get { label.stringValue } set { label.stringValue = newValue; needsLayout = true } }
    init(color: NSColor) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = color.cgColor
        label.font = .systemFont(ofSize: 11, weight: .semibold)
        label.textColor = .white
        label.alignment = .center
        label.setAccessibilityElement(false)
        addSubview(label)
    }
    required init?(coder: NSCoder) { fatalError("non utilise") }
    // VoiceOver reads the tag as text: the kind of request (its risk) and the place in the queue.
    override func isAccessibilityElement() -> Bool { !isHidden }
    override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
    override func accessibilityLabel() -> String? { text }
    override func layout() { label.frame = NSRect(x: 8, y: (bounds.height - 15) / 2 - 1, width: bounds.width - 16, height: 16) }
    var fitting: NSSize { NSSize(width: max(24, label.intrinsicContentSize.width + 16), height: 18) }
}

/// The content of a permission request or a gesture.
final class DecisionContentView: NSView {
    let character: CharacterView
    private let titleLabel = NSTextField(labelWithString: "")
    private let subtitleLabel = NSTextField(labelWithString: "")
    private let toolLabel = NSTextField(labelWithString: "")
    private let cwdLabel = NSTextField(labelWithString: "")
    private let counter = PillLabel(color: Palette.neutral)
    private let kindBadge = PillLabel(color: Palette.accept)
    private let scroll: NSScrollView
    private let textView: NSTextView
    let status = NSTextField(labelWithString: "")
    let acceptButton: HardwareButton
    let denyButton: HardwareButton
    let openButton: HardwareButton
    let terminalButton: HardwareButton
    let detailsButton: HardwareButton
    /// "Allow…": asks for "Input Monitoring", the only route to an active Allow in the final build.
    let permissionButton: HardwareButton
    var onScrollChange: (() -> Void)?
    private(set) var expanded: Bool
    /// A gesture's subtitle is its message, read first: whole, wrapped under the title. A permission's is a line of context.
    private let messageSubtitle: Bool
    /// What the text under the header shows, kept to show it again with the working directory on top (`cwdInText`).
    private let fields: [DField]
    private let notes: [String]
    private let notesAreWarnings: Bool
    /// The working directory is part of what is approved: never cut. Too long for a few lines of the header (or for the room the
    /// header leaves), it opens the scrolling text instead, whole.
    private(set) var cwdInText = false
    /// The most height the content may take on its screen (`fit`): the working directory's place is decided for that room, so
    /// that fitting the panel to a shorter height never moves it.
    private var room: CGFloat = 0
    /// Built with the toggle between the simple and the detailed view.
    private let offersDetails: Bool
    /// Everything but the text: the header above it, the status line and the buttons below (set by `layout`).
    private var chrome: CGFloat = 0
    private static let minimumText: CGFloat = 30

    /// `isGesture`: the subtitle is the gesture's message and its notes inform; a permission's notes are warnings to check.
    init(seed: UInt64, title: String, subtitle: String, tool: String, cwd: String, badge: (String, NSColor), fields: [DField], notes: [String],
         isGesture: Bool, acceptTitle: String, denyTitle: String, showsConversationButtons: Bool, expanded: Bool, showsDetailsToggle: Bool) {
        character = CharacterView(seed: seed)
        self.expanded = expanded
        offersDetails = showsDetailsToggle
        messageSubtitle = isGesture
        self.fields = fields
        self.notes = notes
        notesAreWarnings = !isGesture
        let sv = NSTextView.scrollableTextView()
        scroll = sv
        textView = sv.documentView as! NSTextView
        acceptButton = HardwareButton(title: acceptTitle, policy: .hardwareOnly, color: Palette.accept)
        denyButton = HardwareButton(title: denyTitle, policy: .anyInput, color: Palette.deny)
        openButton = HardwareButton(title: N("notch.openConversation"), policy: .anyInput, color: Palette.neutral)
        terminalButton = HardwareButton(title: N("notch.terminal"), policy: .anyInput, color: Palette.neutral)
        detailsButton = HardwareButton(title: expanded ? N("notch.less") : N("notch.details"), policy: .anyInput, color: Palette.neutral)
        permissionButton = HardwareButton(title: N("notch.authorize"), policy: .anyInput, color: Palette.neutral)
        super.init(frame: .zero)
        for (label, font, color) in [(titleLabel, NSFont.systemFont(ofSize: 15, weight: .semibold), Palette.ink), (subtitleLabel, NSFont.systemFont(ofSize: 12), Palette.dim),
                                     (toolLabel, NSFont.systemFont(ofSize: 12.5, weight: .medium), Palette.ink), (cwdLabel, NSFont.monospacedSystemFont(ofSize: 10.5, weight: .regular), Palette.dim)] {
            label.font = font
            label.textColor = color
            label.lineBreakMode = .byTruncatingMiddle
            label.maximumNumberOfLines = 1
            addSubview(label)
        }
        // The tool and the working directory are what is approved: they wrap anywhere, nothing is cut.
        for label in [toolLabel, cwdLabel] {
            label.cell?.wraps = true
            label.cell?.isScrollable = false
            label.lineBreakMode = .byCharWrapping
            label.maximumNumberOfLines = 0
        }
        titleLabel.stringValue = title
        subtitleLabel.stringValue = subtitle
        if isGesture {
            subtitleLabel.font = .systemFont(ofSize: 13)
            subtitleLabel.textColor = Palette.ink
            subtitleLabel.cell?.wraps = true
            subtitleLabel.lineBreakMode = .byWordWrapping
            subtitleLabel.maximumNumberOfLines = 0
        }
        toolLabel.stringValue = tool
        cwdLabel.stringValue = cwd
        kindBadge.text = badge.0
        kindBadge.layer?.backgroundColor = badge.1.cgColor
        addSubview(character)
        addSubview(counter)
        addSubview(kindBadge)
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.scrollerStyle = .overlay
        scroll.autohidesScrollers = false
        scroll.borderType = .noBorder
        textView.isEditable = false
        textView.isSelectable = false
        textView.drawsBackground = false
        textView.textContainerInset = NSSize(width: 6, height: 6)
        showText()
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        scroll.wantsLayer = true
        scroll.layer?.backgroundColor = NSColor(white: 1, alpha: 0.07).cgColor
        addSubview(scroll)
        status.font = .systemFont(ofSize: 11.5)
        status.textColor = Palette.warn
        status.lineBreakMode = .byTruncatingTail
        addSubview(status)
        [acceptButton, denyButton].forEach(addSubview)
        if showsConversationButtons { addSubview(openButton); addSubview(terminalButton) }
        if showsDetailsToggle { addSubview(detailsButton) }
        permissionButton.isHidden = true
        addSubview(permissionButton)
        counter.isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("non utilise") }
    deinit { NotificationCenter.default.removeObserver(self) }

    @objc private func scrolled() { onScrollChange?() }

    /// The notes and the fields, with the working directory between them when the header has no room for it.
    private func showText() {
        textView.textStorage?.setAttributedString(fieldText(fields, notes: notes, notesAreWarnings: notesAreWarnings, folder: cwdInText ? cwdLabel.stringValue : nil))
    }

    /// The working directory takes more lines than the collapsed view can show beside its header: the request opens in the
    /// detailed view. Measured with the collapsed view's own geometry, before any panel is built.
    static func folderNeedsDetail(_ cwd: String, contentWidth: CGFloat) -> Bool {
        let label = NSTextField(labelWithString: cwd)
        label.font = NSFont.monospacedSystemFont(ofSize: 10.5, weight: .regular)
        label.cell?.wraps = true
        label.lineBreakMode = .byCharWrapping
        let width = contentWidth - CharacterView.size.width - 12
        let height = ceil(label.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: width, height: .greatestFiniteMagnitude)).height ?? 0)
        return height > ceil(NSLayoutManager().defaultLineHeight(for: label.font!) * 3) + 2
    }

    func setCounter(index: Int, total: Int) {
        counter.isHidden = total <= 1
        counter.text = N("notch.counter", index, total)
        needsLayout = true
    }

    /// The height of the whole text, laid out at the width of its scroll view.
    private var textHeight: CGFloat? {
        guard let container = textView.textContainer, let layout = textView.layoutManager else { return nil }
        layout.ensureLayout(for: container)
        return layout.usedRect(for: container).height + textView.textContainerInset.height * 2
    }

    /// No notes and no fields (a question asked in a terminal): no text box at all.
    private var hasText: Bool { (textView.textStorage?.length ?? 0) > 0 }

    /// Has all the text been seen? True if the content fits, or if scrolling has reached the bottom.
    var fullyDisplayed: Bool {
        guard hasText else { return true }
        guard let docHeight = textHeight else { return false }
        let visible = scroll.contentView.bounds
        return visible.maxY >= docHeight - 4 && scroll.frame.height > 20
    }

    /// Fitted to what it shows (`NotchContentLayout.requestFit`), in a panel on a screen `screenHeight` points tall: laid out first in
    /// the most room that screen gives it (where the working directory goes is decided there), measured, then given the height it
    /// needs within that room. Returns the height of the black shape around it. A Details toggle that would change nothing (the
    /// whole text fits the simple view) goes, and leaves its room to the other buttons.
    func fit(clearBand: CGFloat, screenHeight: CGFloat) -> CGFloat {
        func place(shape: CGFloat) {
            frame = NotchContentLayout.contentFrame(panelSize: NotchSurface.size, bodyWidth: NotchSurface.bodyWidth, shapeHeight: shape, clearBand: clearBand)
            needsLayout = true
            layoutSubtreeIfNeeded()
        }
        room = 0
        place(shape: NotchContentLayout.requestShapeLimit(expanded: expanded, clearBand: clearBand, screenHeight: screenHeight))
        room = bounds.height
        let natural = hasText ? chrome + max(DecisionContentView.minimumText, textHeight ?? 0) : chrome
        let fitted = NotchContentLayout.requestFit(contentHeight: natural, expanded: expanded, detailsOffered: offersDetails, clearBand: clearBand, screenHeight: screenHeight)
        if !fitted.details { detailsButton.removeFromSuperview() }
        place(shape: fitted.shapeHeight)
        // A scroller only where there is something to scroll to.
        scroll.hasVerticalScroller = bounds.height < natural
        return fitted.shapeHeight
    }

    func scrollToTop() { textView.scroll(.zero) }

    func setPermissionButton(visible: Bool) {
        guard permissionButton.isHidden == visible else { return }
        permissionButton.isHidden = !visible
        needsLayout = true
    }

    override func layout() {
        let w = bounds.width, h = bounds.height
        character.frame = NSRect(x: 0, y: h - CharacterView.size.height, width: CharacterView.size.width, height: CharacterView.size.height)
        let textX = CharacterView.size.width + 12
        let pill = counter.fitting
        counter.frame = NSRect(x: w - pill.width, y: h - 20, width: pill.width, height: 18)
        let badgeSize = kindBadge.fitting
        kindBadge.frame = NSRect(x: w - badgeSize.width - (counter.isHidden ? 0 : pill.width + 6), y: h - 20, width: badgeSize.width, height: 18)
        let textWidth = kindBadge.frame.minX - textX - 8
        titleLabel.frame = NSRect(x: textX, y: h - 22, width: max(40, textWidth), height: 20)
        // The header's lines stack under the title; an empty one takes no room.
        let lineWidth = w - textX
        var headerBottom = h - 22
        func wrapped(_ label: NSTextField, atLeast minimum: CGFloat) -> CGFloat {
            max(minimum, ceil(label.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: lineWidth, height: .greatestFiniteMagnitude)).height ?? minimum))
        }
        func stack(_ label: NSTextField, height: CGFloat, gap: CGFloat) {
            guard !label.stringValue.isEmpty, !label.isHidden else { return }
            headerBottom -= height + gap
            label.frame = NSRect(x: textX, y: headerBottom, width: lineWidth, height: height)
        }
        let buttonsY: CGFloat = 0, buttonH: CGFloat = 30
        let statusY = buttonsY + buttonH + 6
        stack(subtitleLabel, height: messageSubtitle ? wrapped(subtitleLabel, atLeast: 16) : 16, gap: 2)
        stack(toolLabel, height: wrapped(toolLabel, atLeast: 17), gap: 2)
        // The working directory stays in the header while it takes three lines at most and leaves the text some room.
        if !cwdLabel.stringValue.isEmpty {
            let cwdHeight = wrapped(cwdLabel, atLeast: 14)
            // Judged for the most room the content may have, not for the height the panel was then fitted to.
            let textRoom = max(h, room) - max(CharacterView.size.height + 6, h - headerBottom + cwdHeight + 3 + 2) - (statusY + 22) - 2
            let inText = DecisionContentView.folderNeedsDetail(cwdLabel.stringValue, contentWidth: w) || textRoom < 48
            if inText != cwdInText {
                cwdInText = inText
                cwdLabel.isHidden = inText
                showText()
            }
            stack(cwdLabel, height: cwdHeight, gap: 3)
        }
        if permissionButton.isHidden {
            status.frame = NSRect(x: 0, y: statusY, width: w, height: 16)
        } else {
            let permissionWidth = permissionButton.width(atLeast: 84)
            permissionButton.frame = NSRect(x: 0, y: statusY - 3, width: permissionWidth, height: 21)
            status.frame = NSRect(x: permissionWidth + 8, y: statusY, width: w - permissionWidth - 8, height: 16)
        }
        let top = min(h - CharacterView.size.height - 6, headerBottom - 2)
        chrome = h - top + statusY + 22 + 2
        scroll.isHidden = !hasText
        scroll.frame = NSRect(x: 0, y: statusY + 22, width: w, height: max(DecisionContentView.minimumText, top - (statusY + 22) - 2))
        var x = w
        func place(_ b: HardwareButton, _ minimum: CGFloat) {
            let width = b.width(atLeast: minimum)
            x -= width; b.frame = NSRect(x: x, y: buttonsY, width: width, height: buttonH); x -= 8
        }
        place(acceptButton, 96)
        place(denyButton, 80)
        // Allow and Deny keep their whole width; the buttons on the left share what remains and never run under them: narrower
        // (their titles cut, VoiceOver still reads them whole), and some go out of sight when even that is not enough.
        let room = x
        let gap: CGFloat = 8, narrowest: CGFloat = 44
        var secondary = [(openButton, CGFloat(150)), (terminalButton, 70), (detailsButton, 62)].filter { $0.0.superview != nil }
        // Details, when shown, is never the one to go: it is the only way to enlarge the panel. The terminal goes first, then the
        // conversation.
        for dropped in [terminalButton, openButton] where CGFloat(secondary.count) * (narrowest + gap) > room {
            secondary.removeAll { $0.0 === dropped }
            dropped.isHidden = true
        }
        var widths = secondary.map { $0.0.width(atLeast: $0.1) }
        let available = room - CGFloat(widths.count) * gap
        if widths.reduce(0, +) > available {
            // The widest give way first: every width is capped at the one value that makes them fit (never under `narrowest`).
            var rest = available, cap = available
            for (k, width) in widths.sorted().enumerated() {
                let share = rest / CGFloat(widths.count - k)
                if width <= share { rest -= width } else { cap = floor(share); break }
            }
            widths = widths.map { min($0, cap) }
        }
        x = 0
        for (i, (button, _)) in secondary.enumerated() {
            button.isHidden = false
            button.frame = NSRect(x: x, y: buttonsY, width: widths[i], height: buttonH)
            x += widths[i] + gap
        }
    }
}
