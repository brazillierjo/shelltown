// Which screens the notch opens on. Pure logic (Foundation and CoreGraphics only), run by tests/host/run-unit.sh.
//
// "all" (default): every connected screen at once, the same request on each.
// "shelltown": the screen that holds Shelltown's main window, as the host reported it (`decision.settings.shelltownDisplay`, decision 0031:
// right wherever the window is, another Space and full screen included); without a report, the screen that shows a window of Shelltown; with
// neither, the main display.
// "main": the main display (the one with the menu bar, `NSScreen.screens.first`). "builtin": the Mac's own display, or the main one if there is none.
// The hover summary opens on the screens the setting covers, at the notch the pointer rests on.
// Frames of screens and of windows are in the same coordinate space (CoreGraphics: origin at the top left of the main display), except in
// `hoverZone`, which works in AppKit's (origin at the bottom left).
import CoreGraphics
import Foundation

enum NotchScreenPreference: String {
    case all
    case shelltown
    case main
    case builtin
}

struct NotchScreenInfo: Equatable {
    let frame: CGRect
    let isBuiltIn: Bool
    /// `CGDirectDisplayID`: the same number in every process, which is how the host says where its window is.
    var displayID: UInt32? = nil
}

enum NotchScreenChoice {
    /// A Shelltown window that counts as "Shelltown's screen": an ordinary visible window, not a tooltip or a sliver.
    static let minimumWindow = CGSize(width: 200, height: 120)
    /// The width of a MacBook's camera housing, for the zone of a screen without one when no connected screen has one to measure.
    static let notchWidth: CGFloat = 185
    /// Height of the zone of a screen without a notch: a strip along its top edge, where a pointer pushed up stops. Thin, because
    /// nothing marks it there and a window may reach that edge (a full-screen app, a game). It takes none of their clicks: it is no
    /// window, the pointer's moves say when it is there (`strip(at:in:)`).
    static let edgeStrip: CGFloat = 4

    /// The windows of the process `pid` taken from `CGWindowListCopyWindowInfo` entries, biggest first.
    /// Only what is on screen counts (the list is asked with `optionOnScreenOnly`): a minimized, hidden or other-Space window is not in it,
    /// which is why the host's report comes first.
    static func windows(from entries: [[String: Any]], pid: Int32) -> [CGRect] {
        var out: [CGRect] = []
        for e in entries {
            guard (e[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
                  (e[kCGWindowLayer as String] as? NSNumber)?.intValue == 0,
                  (e[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 1 > 0,
                  let dict = e[kCGWindowBounds as String] as? NSDictionary,
                  let frame = CGRect(dictionaryRepresentation: dict as CFDictionary),
                  frame.width >= minimumWindow.width, frame.height >= minimumWindow.height else { continue }
            out.append(frame)
        }
        return out.sorted { $0.width * $0.height > $1.width * $1.height }
    }

    /// Indices in `screens` of the screens the notch shows on, in their order: every one for `all`, otherwise the one `index` picks.
    /// Empty when there is no screen at all.
    static func indices(preference: NotchScreenPreference, screens: [NotchScreenInfo], windows: [CGRect], hostDisplay: UInt32? = nil) -> [Int] {
        if preference == .all { return Array(screens.indices) }
        return index(preference: preference, screens: screens, windows: windows, hostDisplay: hostDisplay).map { [$0] } ?? []
    }

    /// Index in `screens` (the first one is the main display), or nil when there is no screen at all. `hostDisplay`: the display the host
    /// says holds Shelltown's main window; a number that is not one of the screens is ignored (a stale report, a screen unplugged).
    /// `all` covers every screen (`indices`); asked for one, it is the main display, the first of them.
    static func index(preference: NotchScreenPreference, screens: [NotchScreenInfo], windows: [CGRect], hostDisplay: UInt32? = nil) -> Int? {
        guard !screens.isEmpty else { return nil }
        switch preference {
        case .all, .main:
            return 0
        case .builtin:
            return screens.firstIndex { $0.isBuiltIn } ?? 0
        case .shelltown:
            if let hostDisplay, let i = screens.firstIndex(where: { $0.displayID == hostDisplay }) { return i }
            // The biggest window decides; on two screens at once, the one that holds most of it.
            for w in windows {
                var best: (index: Int, area: CGFloat)?
                for (i, s) in screens.enumerated() {
                    let r = s.frame.intersection(w)
                    let area = r.isNull ? 0 : r.width * r.height
                    if area > 0, area > (best?.area ?? 0) { best = (i, area) }
                }
                if let best { return best.index }
            }
            return 0
        }
    }

    /// Where a pointer resting on a screen's notch opens the hover summary, in AppKit coordinates (origin at the bottom left): its camera
    /// housing when it has one; otherwise a strip as wide as a notch (`notchWidth`) along the top edge, at the centre.
    static func hoverZone(screenFrame: CGRect, housing: CGRect?, notchWidth: CGFloat) -> CGRect {
        housing ?? CGRect(x: screenFrame.midX - notchWidth / 2, y: screenFrame.maxY - edgeStrip, width: notchWidth, height: edgeStrip)
    }

    /// Index in `strips` of the one the pointer `point` is in (AppKit coordinates, as `NSEvent.mouseLocation` gives them), or nil.
    /// The pointer's own rule, `NSMouseInRect` unflipped: the top edge is in, the bottom edge out. A pointer pushed against the top
    /// of a screen is at its `maxY`, which `CGRect.contains` would leave out.
    static func strip(at point: CGPoint, in strips: [CGRect]) -> Int? {
        strips.firstIndex { pointer(point, isIn: $0) }
    }

    /// The same rule for one rectangle (false for `CGRect.null`).
    static func pointer(_ point: CGPoint, isIn rect: CGRect) -> Bool {
        point.x >= rect.minX && point.x < rect.maxX && point.y > rect.minY && point.y <= rect.maxY
    }
}
