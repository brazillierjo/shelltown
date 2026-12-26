// Settings window, like any Mac app: Shelltown › Settings… menu (⌘,), icon tab bar, AppKit controls.
// The page describes the panes (window.__shelltownSettingsGet) and applies each change (window.__shelltownSettingsSet,
// window.__shelltownSettingsAction): the host calls these functions through callAsyncJavaScript with arguments, executes
// no string coming from elsewhere, and reads the description received strictly (types, sizes, number of elements bounded).
import AppKit
import WebKit

final class SettingsWindowController: NSWindowController, NSToolbarDelegate, NSWindowDelegate, NSTextFieldDelegate {
    private weak var webView: WKWebView?
    private var panes: [SettingsPane] = []
    private var current = "general"
    /// The pane on screen, as it was drawn (cleared to draw it again).
    private var drawn: SettingsPane?
    /// The pane on screen, kept when it is drawn again: the same pane keeps its scroll position.
    private var shownId: String?
    private var popupOptions: [String: [SettingsOption]] = [:]
    private var sliderSteps: [String: Double] = [:]
    private var valueLabels: [String: NSTextField] = [:]
    private static let width: CGFloat = 600
    /// The panes' height (its content), the same for each: lower on a screen that has less room.
    private static let height: CGFloat = 560
    private static let margin: CGFloat = 26

    init(webView: WKWebView) {
        self.webView = webView
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: Self.width, height: 240), styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.toolbarStyle = .preference
        window.title = L("settings.title")
        super.init(window: window)
        window.delegate = self
        window.setFrameAutosaveName("ShelltownSettings")
    }

    required init?(coder: NSCoder) { fatalError("unused") }

    func show() {
        guard let window else { return }
        if !window.isVisible && UserDefaults.standard.string(forKey: "NSWindow Frame ShelltownSettings") == nil { window.center() }
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        reload()
    }

    func windowDidBecomeKey(_ notification: Notification) { reload() }
    /// Moved to another screen: the pane takes that screen's room (its height is bounded by it).
    func windowDidChangeScreen(_ notification: Notification) { if let id = drawn?.id { showPane(id) } }

    /// The page has (re)loaded and can describe the settings: an open window reads them again (it stayed blank when opened before
    /// the page was ready, and in the old language after a change).
    func pageReady() {
        guard window?.isVisible == true else { return }
        drawn = nil
        reload()
    }

    /// Something the window shows changed by itself (Shelltown's MCP server): an open window reads the panes again, and redraws the
    /// pane only if its rows changed, so a scrolled pane keeps its place.
    func contentChanged() {
        guard window?.isVisible == true else { return }
        reload()
    }

    /// The language changed: the window keeps its pane's title until the page, reloaded, describes the panes again (`pageReady`);
    /// with no pane drawn yet, the window's own title follows.
    func languageChanged() {
        if drawn == nil { window?.title = L("settings.title") }
    }

    /// The delays of the reads tried again while the page cannot describe the settings yet (loading, reloading).
    private static let retryDelays: [TimeInterval] = [0.25, 0.5, 1, 2, 4]
    private var retryWork: DispatchWorkItem?

    // MARK: page

    /// Reads the description again and draws the current pane if it changed; `then` runs once that is done (or refused). While
    /// the window shows and no description comes, the read is tried again a few times, further apart each time.
    private func reload(attempt: Int = 0, _ then: (() -> Void)? = nil) {
        if attempt == 0 { retryWork?.cancel(); retryWork = nil }
        webView?.callAsyncJavaScript("return window.__shelltownSettingsGet ? await window.__shelltownSettingsGet() : null", arguments: [:], in: nil, in: .page) { [weak self] result in
            guard let self else { then?(); return }
            guard case .success(let value) = result, let described = SettingsSchema.parse(value) else {
                if self.window?.isVisible == true, Self.retryDelays.indices.contains(attempt) {
                    let work = DispatchWorkItem { [weak self] in self?.reload(attempt: attempt + 1) }
                    self.retryWork = work
                    DispatchQueue.main.asyncAfter(deadline: .now() + Self.retryDelays[attempt], execute: work)
                }
                then?()
                return
            }
            let panes = Self.withHostRows(described)
            let firstTime = self.panes.isEmpty
            // The tab labels change with the language, not the identifiers: without this, the bar kept the old language.
            let toolbarChanged = panes.map(\.id) != self.panes.map(\.id) || panes.map(\.title) != self.panes.map(\.title)
            self.panes = panes
            // "All settings…" from a conversation asks for a pane (only once); an unknown identifier is ignored.
            if let wanted = SettingsSchema.focus(value), panes.contains(where: { $0.id == wanted }) { self.current = wanted }
            if !panes.contains(where: { $0.id == self.current }) { self.current = panes[0].id }
            if firstTime || toolbarChanged { self.installToolbar() }
            // The same pane with the same rows (a refocus, a value the page keeps) is not drawn again: a scrolled pane keeps its place.
            if panes.first(where: { $0.id == self.current }) != self.drawn { self.showPane(self.current) }
            then?()
        }
    }

    /// The weather is the host's own: its settings are added here (at the end of the office pane) and never go through the page
    /// (a weather row the page would describe is dropped).
    private static func withHostRows(_ described: [SettingsPane]) -> [SettingsPane] {
        WeatherPolicy.withRows(Weather.shared.settingsRows(), in: described.withoutRows(prefixes: ["weather."]))
    }

    /// The settings that are the window's own business and never go through the page: true when `key` was one of them.
    private func setNatively(_ key: String, _ value: Any) -> Bool {
        switch key {
        case "weather.on":
            // The city's field comes and goes with the switch (`Weather.onSettingsChanged` reads the panes again).
            Weather.shared.setOn((value as? Bool) ?? false)
        case "weather.city":
            Weather.shared.setCity(value as? String ?? "")
        default: return false
        }
        return true
    }

    private func set(_ key: String, _ value: Any) {
        if setNatively(key, value) { return }
        webView?.callAsyncJavaScript("return window.__shelltownSettingsSet ? await window.__shelltownSettingsSet(cle, valeur) : null", arguments: ["cle": key, "valeur": value], in: nil, in: .page) { [weak self] result in
            // A value the page only keeps in its memory (the cue to preview, the demo's scenario) changes nothing else to read.
            if case .success(let answer) = result, (answer as? [String: Any])?["refresh"] as? Bool == false { return }
            // Drawn again whatever comes back: a change the page refused (or one waiting for the notch) puts the control back.
            self?.drawn = nil
            // The language reloads the page: we read again after it restarts.
            DispatchQueue.main.asyncAfter(deadline: .now() + (key == "lang" ? 1.5 : 0.15)) { self?.reload() }
        }
    }

    #if SHELLTOWN_TEST_BUILD
    /// Same path as a change made in the window (test bench).
    func testSet(_ key: String, _ value: Any) {
        // "pane" shows a pane (bench screenshots); the rest follows the path of a change made in the window.
        if key == "pane", let id = value as? String, panes.contains(where: { $0.id == id }) { current = id; showPane(id); return }
        // "scroll" puts the pane's first ("top") or last ("bottom") rows in view.
        if key == "scroll", let scroll = window?.contentView as? NSScrollView {
            scrollRows(scroll, toY: value as? String == "bottom" ? .greatestFiniteMagnitude : 0)
            return
        }
        set(key, value)
    }

    /// The window as the bench measures it: its number (screenshots), frame, the rows' height and how far they are scrolled.
    var testState: [String: Any] {
        guard let window else { return [:] }
        let scroll = window.contentView as? NSScrollView
        let f = window.frame
        return ["windowNumber": window.windowNumber, "visible": window.isVisible, "pane": drawn?.id ?? "",
                "frame": ["x": f.minX, "y": f.minY, "w": f.width, "h": f.height], "contentHeight": window.contentView?.frame.height ?? 0,
                "rowsHeight": scroll?.documentView?.frame.height ?? 0, "scrolled": scroll?.contentView.bounds.origin.y ?? 0]
    }

    /// A pane drawn into a bitmap, the window never shown and the app never activated: the person's screen and focus stay theirs
    /// while a trial looks at the settings. Nil when the description is refused or has no such pane.
    func testShot(pane: String, _ done: @escaping (NSBitmapImageRep?) -> Void) {
        let before = current
        current = pane
        reload { [weak self] in
            if let self, !self.panes.contains(where: { $0.id == self.current }) { self.current = before }
            guard let self, self.current == pane, self.drawn?.id == pane,
                  // The whole pane, scrolled part included.
                  let view = (self.window?.contentView as? NSScrollView)?.documentView ?? self.window?.contentView else { return done(nil) }
            view.layoutSubtreeIfNeeded()
            guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return done(nil) }
            view.cacheDisplay(in: view.bounds, to: rep)
            done(rep)
        }
    }
    #endif

    private func action(_ key: String) {
        webView?.callAsyncJavaScript("return window.__shelltownSettingsAction ? await window.__shelltownSettingsAction(nom) : null", arguments: ["nom": key], in: nil, in: .page) { [weak self] _ in
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self?.reload() }
        }
        // "Replay the intro" and "What's new" show in the main window: we bring it to the front.
        if key == "intro.replay" || key == "whatsnew.open" { (NSApp.delegate as? AppDelegate)?.showMainWindow(nil) }
    }

    // MARK: Tab bar

    private func installToolbar() {
        let toolbar = NSToolbar(identifier: "ShelltownSettingsToolbar")
        toolbar.delegate = self
        toolbar.displayMode = .iconAndLabel
        toolbar.allowsUserCustomization = false
        window?.toolbar = toolbar
        toolbar.selectedItemIdentifier = NSToolbarItem.Identifier(current)
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { panes.map { NSToolbarItem.Identifier($0.id) } }
    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { toolbarAllowedItemIdentifiers(toolbar) }
    func toolbarSelectableItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { toolbarAllowedItemIdentifiers(toolbar) }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier itemIdentifier: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        guard let pane = panes.first(where: { $0.id == itemIdentifier.rawValue }) else { return nil }
        let item = NSToolbarItem(itemIdentifier: itemIdentifier)
        item.label = pane.title
        item.paletteLabel = pane.title
        item.image = NSImage(systemSymbolName: pane.symbol, accessibilityDescription: pane.title) ?? NSImage(systemSymbolName: "gearshape", accessibilityDescription: pane.title)
        item.target = self
        item.action = #selector(selectPane(_:))
        return item
    }

    @objc private func selectPane(_ sender: NSToolbarItem) {
        current = sender.itemIdentifier.rawValue
        showPane(current)
    }

    // MARK: Content

    private func showPane(_ id: String) {
        guard let window, let pane = panes.first(where: { $0.id == id }) else { return }
        drawn = pane
        window.toolbar?.selectedItemIdentifier = NSToolbarItem.Identifier(id)
        window.title = pane.title
        popupOptions.removeAll(); sliderSteps.removeAll(); valueLabels.removeAll()

        let grid = NSGridView()
        grid.rowSpacing = 10
        grid.columnSpacing = 14
        grid.yPlacement = .center
        for row in pane.rows {
            if case .section(_, let title) = row {
                // A heading across both columns, a little apart from the group above it.
                let header = NSTextField(labelWithString: title)
                header.font = .boldSystemFont(ofSize: NSFont.systemFontSize)
                header.textColor = .labelColor
                let line = grid.addRow(with: [header, NSGridCell.emptyContentView])
                grid.mergeCells(inHorizontalRange: NSRange(location: 0, length: 2), verticalRange: NSRange(location: grid.numberOfRows - 1, length: 1))
                grid.cell(for: header)?.xPlacement = .leading
                line.topPadding = grid.numberOfRows > 1 ? 12 : 0
                line.bottomPadding = 2
                continue
            }
            let label = NSTextField(wrappingLabelWithString: row.label)
            label.alignment = .right
            label.preferredMaxLayoutWidth = 200
            label.textColor = .labelColor
            let control = makeControl(row)
            grid.addRow(with: [label, control])
            if let help = row.help {
                let text = NSTextField(wrappingLabelWithString: help)
                text.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
                text.textColor = .secondaryLabelColor
                text.preferredMaxLayoutWidth = 330
                let helpRow = grid.addRow(with: [NSGridCell.emptyContentView, text])
                helpRow.bottomPadding = 6
            }
        }
        if grid.numberOfColumns >= 2 {
            grid.column(at: 0).xPlacement = .trailing
            grid.column(at: 0).width = 200
            grid.column(at: 1).xPlacement = .leading
        }
        grid.translatesAutoresizingMaskIntoConstraints = false
        // Every pane in the same window: one height, the screen's at most, and the rows scroll under the title and the tab bar.
        let old = window.frame
        let contentRect = window.contentRect(forFrameRect: old)
        let screen = (window.screen ?? NSScreen.main)?.visibleFrame
        let room = (screen?.height ?? 900) - (old.height - contentRect.height) - 24
        let height = min(Self.height, max(240, room))
        let rowsHeight = grid.fittingSize.height + 2 * Self.margin
        let container = FlippedView(frame: NSRect(x: 0, y: 0, width: Self.width, height: max(rowsHeight, height)))
        // The scroller, where it takes room (a mouse attached), narrows the rows' column instead of hiding its edge.
        container.autoresizingMask = [.width]
        container.addSubview(grid)
        NSLayoutConstraint.activate([
            grid.topAnchor.constraint(equalTo: container.topAnchor, constant: Self.margin),
            grid.centerXAnchor.constraint(equalTo: container.centerXAnchor),
        ])
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: Self.width, height: height))
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        scroll.documentView = container
        // The same pane drawn again (a change made, a value refused) keeps its place; another pane starts at its first rows.
        let kept = shownId == id ? (window.contentView as? NSScrollView)?.contentView.bounds.origin.y ?? 0 : 0
        shownId = id
        scrollRows(scroll, toY: kept)
        let newContent = NSRect(x: contentRect.minX, y: contentRect.maxY - height, width: Self.width, height: height)
        var frame = window.frameRect(forContentRect: newContent)
        // The top edge stays where it was, the window inside the screen.
        frame.origin.y = old.maxY - frame.height
        if let screen { frame.origin.y = min(max(frame.origin.y, screen.minY), screen.maxY - frame.height) }
        window.contentView = scroll
        if frame != old { window.setFrame(frame, display: true, animate: window.isVisible) }
    }

    /// Scrolls the rows to `y`, kept within how far they can scroll.
    private func scrollRows(_ scroll: NSScrollView, toY y: CGFloat) {
        let room = max(0, (scroll.documentView?.frame.height ?? 0) - scroll.contentSize.height)
        scroll.contentView.scroll(to: NSPoint(x: 0, y: min(max(0, y), room)))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    private func makeControl(_ row: SettingsRow) -> NSView {
        let id = NSUserInterfaceItemIdentifier(row.key)
        switch row {
        case .toggle(_, let label, _, let value):
            let s = NSSwitch()
            s.state = value ? .on : .off
            s.identifier = id
            s.target = self; s.action = #selector(toggled(_:))
            s.setAccessibilityLabel(label)
            return s
        case .popup(let key, let label, _, let value, let options):
            let p = NSPopUpButton(frame: .zero, pullsDown: false)
            p.addItems(withTitles: options.map(\.label))
            if let i = options.firstIndex(where: { $0.value == value }) { p.selectItem(at: i) }
            p.identifier = id
            p.target = self; p.action = #selector(picked(_:))
            p.setAccessibilityLabel(label)
            popupOptions[key] = options
            return p
        case .slider(let key, let label, _, let value, let lo, let hi, let step):
            let s = NSSlider(value: value, minValue: lo, maxValue: hi, target: self, action: #selector(slid(_:)))
            s.isContinuous = false
            s.identifier = id
            s.setAccessibilityLabel(label)
            s.widthAnchor.constraint(equalToConstant: 220).isActive = true
            sliderSteps[key] = step
            let v = NSTextField(labelWithString: "\(Int((value * 100).rounded())) %")
            v.textColor = .secondaryLabelColor
            v.font = .monospacedDigitSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular)
            valueLabels[key] = v
            let stack = NSStackView(views: [s, v])
            stack.spacing = 8
            return stack
        case .info(_, let label, _, let value):
            let t = NSTextField(labelWithString: value)
            t.textColor = .secondaryLabelColor
            t.setAccessibilityLabel("\(label) : \(value)")
            return t
        case .button(_, _, _, let title):
            let b = NSButton(title: title, target: self, action: #selector(pressed(_:)))
            b.bezelStyle = .push
            b.identifier = id
            return b
        case .field(_, let label, _, let value, let placeholder, let secure):
            let f: NSTextField = secure ? NSSecureTextField() : NSTextField()
            f.stringValue = value
            f.placeholderString = placeholder
            f.identifier = id
            f.delegate = self
            f.isEditable = true
            f.lineBreakMode = .byTruncatingMiddle
            f.usesSingleLineMode = true
            f.setAccessibilityLabel(label)
            f.widthAnchor.constraint(equalToConstant: 290).isActive = true
            return f
        case .section:
            // Drawn by `showPane` as a heading; no control.
            return NSView()
        }
    }

    @objc private func toggled(_ sender: NSSwitch) {
        guard let key = sender.identifier?.rawValue else { return }
        set(key, sender.state == .on)
    }

    @objc private func picked(_ sender: NSPopUpButton) {
        guard let key = sender.identifier?.rawValue, let options = popupOptions[key], options.indices.contains(sender.indexOfSelectedItem) else { return }
        set(key, options[sender.indexOfSelectedItem].value)
    }

    @objc private func slid(_ sender: NSSlider) {
        guard let key = sender.identifier?.rawValue else { return }
        let step = sliderSteps[key] ?? 0.05
        let v = (sender.doubleValue / step).rounded() * step
        valueLabels[key]?.stringValue = "\(Int((v * 100).rounded())) %"
        set(key, v)
    }

    @objc private func pressed(_ sender: NSButton) {
        guard let key = sender.identifier?.rawValue else { return }
        // A field being typed in finishes first: its value goes out before the button action.
        window?.makeFirstResponder(nil)
        // These two gestures are the window's own: a real click on a native button, not a request from the page.
        if key == "diag.reveal" { revealDataFolder(); return }
        if key == "diag.copy" { copyDiagnostic(); return }
        action(key)
    }

    /// End of input in a field (Return or loss of focus). No re-reading of the window: it would erase what the person
    /// types in the next field. A typed path is emptied once sent: the notch gesture shows it in full.
    func controlTextDidEndEditing(_ obj: Notification) {
        guard let field = obj.object as? NSTextField, let key = field.identifier?.rawValue else { return }
        let text = field.stringValue
        // The city stays in its field: it is the person's to read and correct.
        if setNatively(key, text) { return }
        webView?.callAsyncJavaScript("return window.__shelltownSettingsSet ? await window.__shelltownSettingsSet(cle, valeur) : null", arguments: ["cle": key, "valeur": text], in: nil, in: .page) { _ in }
        if key.hasSuffix(".path") || key == "setup.dir.add" { field.stringValue = "" }
    }

    /// The engine's data folder in the Finder. The path never goes through the page: the host already knows it.
    private func revealDataFolder() {
        let dir = Product.dataDirectory
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: dir.path, isDirectory: &isDirectory), isDirectory.boolValue else { NSSound.beep(); return }
        NSWorkspace.shared.activateFileViewerSelecting([dir])
    }

    /// Copies the diagnostic summary. The page only gives data with known keys: the text is built here, each value
    /// filtered (letters, digits, space and `._()+-`) and bounded. A compromised page cannot put a command in the
    /// clipboard: no line break, no control character, no unknown key.
    /// `done` says whether a diagnostic reached the clipboard (the page may be down: then nothing is copied).
    func copyDiagnostic(done: ((Bool) -> Void)? = nil) {
        guard let webView else { NSSound.beep(); done?(false); return }
        webView.callAsyncJavaScript("return window.__shelltownSettingsDiagnostic ? await window.__shelltownSettingsDiagnostic() : null", arguments: [:], in: nil, in: .page) { result in
            guard case .success(let value) = result, let text = Self.diagnosticText(value) else {
                if done == nil { NSSound.beep() }
                done?(false)
                return
            }
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            done?(true)
        }
    }

    private static let diagAllowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 ._()+-")

    private static func diagClean(_ v: Any?, _ max: Int = 60) -> String? {
        guard let s = v as? String else { return nil }
        return String(String.UnicodeScalarView(s.unicodeScalars.filter { diagAllowed.contains($0) }.prefix(max)))
    }

    private static func diagCount(_ v: Any?) -> Int? {
        guard let n = v as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID(), (0...99).contains(n.intValue) else { return nil }
        return n.intValue
    }

    /// The diagnostic text from the page's data, or nil if an unexpected shape shows up.
    static func diagnosticText(_ any: Any?) -> String? {
        guard let o = any as? [String: Any] else { return nil }
        func tool(_ name: String, _ v: Any?) -> String? {
            guard let t = v as? [String: Any], let found = (t["found"] as? NSNumber)?.boolValue, let version = diagClean(t["version"]), let source = diagClean(t["source"], 20), let place = diagClean(t["place"], 20) else { return nil }
            return found ? "\(name): \([version, place, source].filter { !$0.isEmpty }.joined(separator: " "))" : "\(name): not found"
        }
        guard let claude = tool("claude", o["claude"]), let codex = tool("codex", o["codex"]), let fixed = diagCount(o["pathFixed"]), let added = diagCount(o["pathAdded"]),
              let vars = diagCount(o["vars"]), let terminal = diagClean(o["terminal"], 20), let editor = diagClean(o["editor"], 20) else { return nil }
        let system = ProcessInfo.processInfo.operatingSystemVersion
        let app = "\(Product.name) \(Product.version) (\(Product.build)), macOS \(system.majorVersion).\(system.minorVersion).\(system.patchVersion)"
        return [app, claude, codex, "PATH: \(fixed) fixed, \(added) added", "Variables: \(vars)", "Terminal: \(terminal)", "Editor: \(editor.isEmpty ? "none" : editor)"].joined(separator: "\n")
    }
}

/// Top-down coordinates, so that a pane in a scroll view starts at its first row.
private final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}
