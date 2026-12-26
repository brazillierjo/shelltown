// Which screen holds the main window, told to the engine (decision 0031). Pure logic, Foundation only, tested by tests/host/unit.
//
// The notch opens "on Shelltown's screen". Reading the window list from the helper only sees the windows that are on screen right now, which
// misses a window on another Space, in full screen or minimized. The host knows where its window is (`NSWindow.screen`), whatever the Space:
// it tells the engine over the channel it already has (`host.windowScreen`, a display number and nothing else), and the engine hands it to the
// helper (`decision.settings.shelltownDisplay`). The engine's answers are for the host alone: they are taken out of the stream.
import Foundation

enum HostScreenReport {
    static let method = "host.windowScreen"
    static let idPrefix = "host-screen-"

    /// Repeat after a display event or an engine restart: screen discovery can lag the notification.
    /// Reports use the dedicated host connection and do not depend on the page handshake.
    static let retryDelays: [TimeInterval] = [0, 1.5, 4, 10]

    static func requestLine(display: UInt32?, sequence: Int) -> Data {
        let value = display.map(String.init) ?? "null"
        return Data("{\"type\":\"request\",\"id\":\"\(idPrefix)\(sequence)\",\"method\":\"\(method)\",\"params\":{\"display\":\(value)}}".utf8)
    }
}
