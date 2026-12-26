// What reached the main window's page through AppKit, told to the engine (issue #83). Pure logic, Foundation only, tested by tests/host/unit.
//
// Where the page's keys could answer a hosted CLI's dialog (the dialog itself, a running turn, a screen the engine does not recognise),
// the engine writes them only within a second of such an input. The host tells it over its own inherited connection, which the page
// cannot reach (`host.input`), and says nothing about the input. As in a terminal app, whatever AppKit delivers counts, whatever its
// source: a key (a keyboard, the Accessibility Keyboard, Voice Control, a posted event), a click, a drag with the button held, or a
// turn of the wheel (a full-screen CLI such as Claude Code's `tui: fullscreen` takes the mouse: a click picks a dialog's option, a drag
// selects text, the wheel scrolls its transcript), text the input system inserts (dictation, an input method, the Character Viewer),
// a menu, context-menu or Services action. A pointer that only moves does not count. Only what never went through AppKit, a page
// script on its own, does not. The engine is told the kind of the input and lets through what that kind produces: after the wheel
// only wheel reports, after a click or a drag only mouse reports, after a key anything. The notch stays stricter: a decision there
// takes a hardware click.
// Also here: when the Go menu's shortcuts are the page's at all (`MenuKeys`).
import Foundation

enum NativeInput {
    enum Kind: String {
        case key, pointer, wheel, insertedText, menuAction

        /// What the engine is told (`host.input`, `kind`): text the input system inserts and a menu action count as keys.
        var attests: Attests {
            switch self {
            case .pointer: return .pointer
            case .wheel: return .wheel
            case .key, .insertedText, .menuAction: return .key
            }
        }
    }

    enum Attests: String { case key, pointer, wheel }

    static let method = "host.input"
    static let idPrefix = "host-input-"
    /// One message of each kind at most this often: the engine keeps a second after each, so a request per key (twice for a
    /// typed character, its key then its text) would add traffic and nothing else.
    static let minInterval: TimeInterval = 0.2

    static func requestLine(sequence: Int, kind: Attests) -> Data {
        Data("{\"type\":\"request\",\"id\":\"\(idPrefix)\(sequence)\",\"method\":\"\(method)\",\"params\":{\"kind\":\"\(kind.rawValue)\"}}".utf8)
    }

    /// Whether an input at `now` (seconds, monotonic) is told to the engine, given when the last one of its kind was.
    static func due(now: TimeInterval, last: TimeInterval?) -> Bool {
        guard let last else { return true }
        return now - last >= minInterval || now < last
    }
}

/// The Go menu's shortcuts (⌘K, ⌘N, ⌘D, ⌘T, ⌘B, ⌘J, ⌘?: MainMenu.swift) are the page's own only while the page has the keys.
/// While another window of the app is key (Settings, a sheet) or the keys are in one of the dock's native views (the browser, the
/// simulator) or in a native text field, the main menu does not take those shortcuts (`MainMenuBar.performKeyEquivalent`): AppKit
/// then hands the key to whoever has it (a native field, the browsed page's ⌘K), and the main window is not pulled forward. The items
/// stay enabled: a click on one in the menu bar always runs it and brings the window forward. With no key window (the main window
/// closed), a shortcut brings the window back, as before. The Edit menu is not concerned: its items go through the responder chain.
enum MenuKeys {
    enum KeyWindow { case none, main, other }
    enum Focus { case page, pane, textField, other }

    static func pageCommandsEnabled(keyWindow: KeyWindow, focus: Focus) -> Bool {
        switch keyWindow {
        case .none: return true
        case .other: return false
        case .main: return focus == .page || focus == .other
        }
    }

    /// Whether a key press is the shortcut of a menu item whose key equivalent is `itemKey` with ⌘ alone: ⌘ held, neither ⌃ nor ⌥,
    /// and the characters without modifiers (Shift kept, as AppKit gives them) equal to the item's (`?` is ⌘⇧/, `k` is not ⌘⇧K).
    static func isShortcut(itemKey: String, eventKey: String?, command: Bool, controlOrOption: Bool) -> Bool {
        !itemKey.isEmpty && command && !controlOrOption && eventKey == itemKey
    }
}
