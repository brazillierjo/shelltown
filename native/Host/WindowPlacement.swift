// Window placement: pure logic, tested by tests/host/unit.
// By default 90% of the screen where the window was last time, on first launch the main screen.
// The file may be modified by another process of the same user: it is read strictly and bounded.
import CoreGraphics
import Foundation

struct ScreenDescriptor: Equatable {
    let uuid: String
    let visibleFrame: CGRect
}

struct SavedPlacement: Codable, Equatable {
    struct Fractions: Codable, Equatable {
        var x: Double
        var y: Double
        var w: Double
        var h: Double
    }

    var version = 1
    var screen: String
    var frame: Fractions?
}

enum WindowPlacement {
    static let defaultFraction = 0.9
    static let minimumSize = CGSize(width: 640, height: 400)
    static let maxFileBytes = 4096

    static func defaultFrame(in visible: CGRect) -> CGRect {
        let size = CGSize(width: (visible.width * defaultFraction).rounded(), height: (visible.height * defaultFraction).rounded())
        return CGRect(x: (visible.midX - size.width / 2).rounded(), y: (visible.midY - size.height / 2).rounded(),
                      width: size.width, height: size.height)
    }

    /// The first screen of the list is the main screen, the one carrying the menu bar.
    static func frame(saved: SavedPlacement?, screens: [ScreenDescriptor]) -> (frame: CGRect, screen: ScreenDescriptor)? {
        guard let primary = screens.first else { return nil }
        guard let saved, let screen = screens.first(where: { $0.uuid == saved.screen }) else {
            return (defaultFrame(in: primary.visibleFrame), primary)
        }
        guard let fractions = saved.frame else { return (defaultFrame(in: screen.visibleFrame), screen) }
        return (restore(fractions, in: screen.visibleFrame), screen)
    }

    static func fractions(of frame: CGRect, in visible: CGRect) -> SavedPlacement.Fractions? {
        guard visible.width > 0, visible.height > 0 else { return nil }
        return .init(x: Double((frame.minX - visible.minX) / visible.width), y: Double((frame.minY - visible.minY) / visible.height),
                     w: Double(frame.width / visible.width), h: Double(frame.height / visible.height))
    }

    /// Always entirely on screen, and never smaller than the minimum.
    static func restore(_ f: SavedPlacement.Fractions, in visible: CGRect) -> CGRect {
        let width = min(max(CGFloat(f.w) * visible.width, minimumSize.width), visible.width).rounded()
        let height = min(max(CGFloat(f.h) * visible.height, minimumSize.height), visible.height).rounded()
        let x = min(max(visible.minX + CGFloat(f.x) * visible.width, visible.minX), visible.maxX - width).rounded()
        let y = min(max(visible.minY + CGFloat(f.y) * visible.height, visible.minY), visible.maxY - height).rounded()
        return CGRect(x: x, y: y, width: width, height: height)
    }

    /// File unreadable, too big or out of bounds: we start again from the default, without error.
    static func decode(_ data: Data) -> SavedPlacement? {
        guard data.count <= maxFileBytes, let saved = try? JSONDecoder().decode(SavedPlacement.self, from: data), saved.version == 1 else { return nil }
        guard saved.screen.utf8.count <= 64, saved.screen.utf8.allSatisfy(isUUIDByte) else { return nil }
        if let f = saved.frame {
            for value in [f.x, f.y, f.w, f.h] where !value.isFinite || value < -1 || value > 2 { return nil }
            guard f.w > 0, f.h > 0 else { return nil }
        }
        return saved
    }

    private static func isUUIDByte(_ b: UInt8) -> Bool {
        (b >= 0x30 && b <= 0x39) || (b >= 0x41 && b <= 0x46) || (b >= 0x61 && b <= 0x66) || b == 0x2D
    }
}
