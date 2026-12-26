// Notch geometry, tested on a secondary screen with a notch (non-zero origin).
// To be taken over as is in native/Notch.
import AppKit

enum NotchGeometry {
    /// Camera housing in global Cocoa coordinates (origin at the bottom left of the main screen).
    /// auxiliaryTopLeftArea and auxiliaryTopRightArea are already in global coordinates: verified
    /// on a screen whose origin is (2560, 75). The housing is the space between the two.
    static func housingRect(of screen: NSScreen) -> NSRect? {
        let top = screen.safeAreaInsets.top
        guard top > 0, let left = screen.auxiliaryTopLeftArea, let right = screen.auxiliaryTopRightArea else { return nil }
        let rect = NSRect(x: left.maxX, y: screen.frame.maxY - top, width: right.minX - left.maxX, height: top)
        guard rect.width > 0, rect.height > 0 else { return nil }
        return rect
    }

    static var notchedScreen: NSScreen? { NSScreen.screens.first { housingRect(of: $0) != nil } }

    /// Settings › Alerts › Show the notch on (`decision.settings.screen`).
    static var preference = NotchScreenPreference.all
    /// The display that holds Shelltown's main window, reported by the host through the engine (`decision.settings.shelltownDisplay`).
    static var shelltownDisplay: UInt32?

    /// `CGDirectDisplayID` of a screen: the same number in every process (0 if AppKit gives none).
    static func displayID(of screen: NSScreen) -> UInt32 {
        (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0
    }

    /// Shelltown's own process (the helper is `<host>.notch`).
    private static var hostPid: Int32? {
        guard let id = Bundle.main.bundleIdentifier else { return nil }
        return NSRunningApplication.runningApplications(withBundleIdentifier: id.replacingOccurrences(of: ".notch", with: "")).first?.processIdentifier
    }

    /// The screens the notch opens on, see `NotchScreenChoice`: every one for `all`, otherwise one (the main display when nothing else is
    /// found). Without the host's report, the windows of Shelltown's process come from the window list: owner, layer and bounds only, which
    /// need no screen recording permission.
    static var targetScreens: [NSScreen] {
        let preference = preference
        let screens = NSScreen.screens
        let infos = screens.map { s -> NotchScreenInfo in
            let id = displayID(of: s)
            return NotchScreenInfo(frame: toCG(s.frame), isBuiltIn: CGDisplayIsBuiltin(id) != 0, displayID: id)
        }
        var windows: [CGRect] = []
        // Only needed when the host has not said where its window is, or said a display that is gone (an older engine, a screen unplugged).
        if preference == .shelltown, !infos.contains(where: { $0.displayID == shelltownDisplay }), let pid = hostPid,
           let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] {
            windows = NotchScreenChoice.windows(from: list, pid: pid)
        }
        return NotchScreenChoice.indices(preference: preference, screens: infos, windows: windows, hostDisplay: shelltownDisplay).map { screens[$0] }
    }

    /// Where a pointer resting on this screen's notch opens the summary (`NotchScreenChoice.hoverZone`): its camera housing, or a strip
    /// as wide as a connected screen's housing.
    static func hoverZone(of screen: NSScreen) -> NSRect {
        let width = notchedScreen.flatMap(housingRect(of:))?.width ?? NotchScreenChoice.notchWidth
        let zone = NotchScreenChoice.hoverZone(screenFrame: screen.frame, housing: housingRect(of: screen), notchWidth: width)
        return screen.backingAlignedRect(zone, options: .alignAllEdgesNearest)
    }

    /// Panel frame: stuck to the top of the screen, centred on the notch if there is one.
    static func panelFrame(on screen: NSScreen, size: NSSize) -> NSRect {
        let midX = housingRect(of: screen)?.midX ?? screen.frame.midX
        let raw = NSRect(x: midX - size.width / 2, y: screen.frame.maxY - size.height, width: size.width, height: size.height)
        return screen.backingAlignedRect(raw, options: .alignAllEdgesNearest)
    }

    /// CGWindowList, CGEvent and screencapture count from the top of the main screen.
    static func toCG(_ r: NSRect) -> CGRect {
        let height = NSScreen.screens.first { $0.frame.origin == .zero }?.frame.height ?? NSScreen.screens[0].frame.height
        return CGRect(x: r.minX, y: height - r.maxY, width: r.width, height: r.height)
    }

    static func describe(_ s: NSScreen) -> [String: Any] {
        var info: [String: Any] = [
            "nom": s.localizedName,
            "cadre": rectFields(s.frame),
            "cadreCG": rectFields(toCG(s.frame)),
            "visible": rectFields(s.visibleFrame),
            "safeTop": Double(s.safeAreaInsets.top),
            "echelle": Double(s.backingScaleFactor),
            "maxIPS": s.maximumFramesPerSecond,
        ]
        if let left = s.auxiliaryTopLeftArea { info["auxG"] = rectFields(left) }
        if let right = s.auxiliaryTopRightArea { info["auxD"] = rectFields(right) }
        if let housing = housingRect(of: s) {
            info["boitier"] = rectFields(housing)
            info["boitierCG"] = rectFields(toCG(housing))
            info["boitierPixels"] = [Double(housing.width * s.backingScaleFactor), Double(housing.height * s.backingScaleFactor)]
        }
        return info
    }
}
