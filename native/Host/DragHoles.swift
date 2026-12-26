// Holes in the window's drag strip: the page's own controls that sit under the title bar. Pure logic, tested by tests/host/unit.
// The page is not trusted: the worst a false list can do is make a part of the strip draggable or not. Nothing else depends on it.
import CoreGraphics
import Foundation

enum DragHoles {
    /// At most this many rectangles are kept; a longer list is refused as a whole.
    static let maxRects = 32
    /// A message longer than this is refused before it is parsed.
    static let maxSignalBytes = 4096
    private static let prefix = "holes:"

    /// `holes:[[x,y,w,h],...]` in page CSS pixels (top-left origin). Returns nil when anything is malformed (the old list stays).
    /// Every rectangle is clamped to the window; one that ends up empty is dropped.
    static func parseSignal(_ signal: String, windowSize: CGSize) -> [CGRect]? {
        guard signal.hasPrefix(prefix), signal.utf8.count <= maxSignalBytes,
              windowSize.width.isFinite, windowSize.height.isFinite, windowSize.width > 0, windowSize.height > 0,
              let list = (try? JSONSerialization.jsonObject(with: Data(signal.dropFirst(prefix.count).utf8))) as? [Any],
              list.count <= maxRects else { return nil }
        let bounds = CGRect(origin: .zero, size: windowSize)
        var rects = [CGRect]()
        for item in list {
            guard let numbers = item as? [Any], numbers.count == 4 else { return nil }
            var values = [Double]()
            for number in numbers {
                guard let n = StrictValue.number(number) else { return nil }
                values.append(n)
            }
            guard values[2] >= 0, values[3] >= 0 else { return nil }
            let clamped = CGRect(x: values[0], y: values[1], width: values[2], height: values[3]).intersection(bounds)
            if !clamped.isNull, clamped.width > 0, clamped.height > 0 { rects.append(clamped) }
        }
        return rects
    }

    /// Is a point of the web view inside one of the rectangles (page coordinates: top-left origin)?
    /// `point` is in the web view's own coordinate space; `flipped` is its `isFlipped`, `height` its bounds height.
    static func contains(_ rects: [CGRect], point: CGPoint, flipped: Bool, height: CGFloat) -> Bool {
        let top = CGPoint(x: point.x, y: flipped ? point.y : height - point.y)
        return rects.contains { $0.contains(top) }
    }
}
