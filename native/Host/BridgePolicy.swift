// Bridge checks: pure logic, tested by tests/host/unit.
import Foundation

enum BridgePolicy {
    /// Line to the engine. Heavy attachments do not go through here.
    static let maxOutgoingLineBytes = 8 * 1024 * 1024
    /// Line to the page. Beyond this, the engine must split or serve a media.
    static let maxIncomingLineBytes = 32 * 1024 * 1024

    /// The bridge lives in this JavaScript world: the page world, and therefore the isolated frame, cannot see it.
    static let worldName = "shelltown-bridge"

    enum FrameVerdict: String, Equatable {
        case accepted, notMainFrame, wrongOrigin, wrongWebView, wrongWorld
    }

    static func checkFrame(isMainFrame: Bool, scheme: String, host: String, port: Int, isOurWebView: Bool, worldName: String?) -> FrameVerdict {
        guard isOurWebView else { return .wrongWebView }
        guard worldName == Self.worldName else { return .wrongWorld }
        guard isMainFrame else { return .notMainFrame }
        guard scheme == ResourcePolicy.scheme, host == ResourcePolicy.host, port == 0 else { return .wrongOrigin }
        return .accepted
    }

    enum LineVerdict: String, Equatable {
        case accepted, empty, tooLong, containsLineBreak, containsNul
    }

    /// One line per message: a line break would allow injecting a second line into the engine stream.
    static func checkLine(_ utf8: Data) -> LineVerdict {
        if utf8.isEmpty { return .empty }
        if utf8.count > maxOutgoingLineBytes { return .tooLong }
        for byte in utf8 {
            if byte == 0x0A || byte == 0x0D { return .containsLineBreak }
            if byte == 0 { return .containsNul }
        }
        return .accepted
    }
}

/// Progressive backoff for restarts: pure logic, tested by tests/host/unit.
enum Backoff {
    static let delays: [TimeInterval] = [0.25, 0.5, 1, 2, 4, 8, 16, 30]
    /// A child that has run for this long is no longer considered to be crash-looping.
    static let stableAfter: TimeInterval = 30

    static func delay(failures: Int) -> TimeInterval {
        delays[min(max(failures - 1, 0), delays.count - 1)]
    }
}

/// Whether the engine keeps stopping (Supervisor): `threshold` stops within `window` seconds, each after a short run. The page then
/// says so, with a way to report the problem, while the restarts go on with their growing delay. A run of `Backoff.stableAfter` or
/// more is healthy: it ends the streak, whether the engine stops after it or keeps running.
struct CrashLoop {
    static let threshold = 3
    static let window: TimeInterval = 120
    /// When the engine stopped (seconds, monotonic), oldest first, within `window` of the last one.
    private var stops = [TimeInterval]()

    var looping: Bool { stops.count >= Self.threshold }

    /// What the page is told: the engine keeps stopping, only while it is retried (down, starting again, up between two stops).
    /// An engine refused at its signature check, missing from the bundle or stopped for the quit is not retried: the page shows
    /// what it is instead.
    func saysCrashing(retried: Bool) -> Bool { looping && retried }

    /// The engine stopped (or could not start) at `now`, after running `ran` seconds. Returns `looping`.
    @discardableResult
    mutating func stopped(at now: TimeInterval, ran: TimeInterval) -> Bool {
        if ran >= Backoff.stableAfter { stops.removeAll() }
        stops = stops.filter { now >= $0 && now - $0 <= Self.window } + [now]
        return looping
    }

    /// The engine has run `Backoff.stableAfter` without stopping. Returns whether it was said to keep stopping until now.
    mutating func healthy() -> Bool {
        let was = looping
        stops.removeAll()
        return was
    }
}

/// Reduced environment for children: allowlist, never a copy of the host environment.
enum SpawnEnvironment {
    static let systemPath = "/usr/bin:/bin:/usr/sbin:/sbin"

    static func entries(home: String, localeIdentifier: String) -> [String] {
        ["HOME=\(home)", "PATH=\(systemPath)", "LANG=\(lang(fromLocale: localeIdentifier))"]
    }

    /// `fr_FR`, `fr_FR@rg=...`, `en`: only a language_COUNTRY form passes, otherwise en_US.UTF-8.
    static func lang(fromLocale identifier: String) -> String {
        let base = identifier.split(separator: "@").first.map(String.init) ?? ""
        let parts = base.split(separator: "_")
        if parts.count == 2,
           (2...3).contains(parts[0].count), parts[0].utf8.allSatisfy({ $0 >= 0x61 && $0 <= 0x7A }),
           parts[1].count == 2, parts[1].utf8.allSatisfy({ $0 >= 0x41 && $0 <= 0x5A }) {
            return "\(parts[0])_\(parts[1]).UTF-8"
        }
        return "en_US.UTF-8"
    }
}

/// The interface's text size (the page's "Aa" control, `zoom:<percent>`): the host zooms the whole page, so every word and every
/// panel grows together; the office stays crisp, since it picks its scale in whole device pixels. The page's rectangles (drag holes,
/// the dock's native panes) are in its own CSS pixels and are scaled here into the window's points.
enum TextZoom {
    /// The sizes offered, in percent.
    static let percents = [80, 90, 100, 110, 120, 130, 140, 150]

    /// `zoom:120` → 1.2; nil for anything else (another signal, a size not offered).
    static func parseSignal(_ signal: String) -> CGFloat? {
        guard signal.hasPrefix("zoom:"), let percent = Int(signal.dropFirst(5)), percents.contains(percent) else { return nil }
        return CGFloat(percent) / 100
    }

    /// A rectangle in the page's CSS pixels, in the window's points at this zoom.
    static func toPoints(_ rect: CGRect, zoom: CGFloat) -> CGRect {
        CGRect(x: rect.minX * zoom, y: rect.minY * zoom, width: rect.width * zoom, height: rect.height * zoom)
    }

    /// The window's size in the page's CSS pixels at this zoom (what its rectangles are checked against).
    static func toPage(_ size: CGSize, zoom: CGFloat) -> CGSize {
        CGSize(width: size.width / zoom, height: size.height / zoom)
    }
}

/// The screen kept awake (the page's cup in the top bar, `awake:1` or `awake:0`): while on, the host holds a display-sleep assertion,
/// as `caffeinate -d` does, without launching anything; macOS drops it with the app.
enum KeepAwake {
    /// `awake:1` → true, `awake:0` → false; nil for anything else.
    static func parseSignal(_ signal: String) -> Bool? {
        switch signal {
        case "awake:1": return true
        case "awake:0": return false
        default: return nil
        }
    }
}
