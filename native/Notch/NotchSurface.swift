// One notch on one screen: a panel stuck to the top of the screen, its black shape and what it shows. A request shows on every screen
// the setting covers, each surface with its own content and its own buttons; the hover summary shows on one of them.
import AppKit
import QuartzCore

final class NotchSurface {
    /// The window, fixed: room for the tallest shape (`NotchContentLayout.requestShapeLimit`) and its spring's overshoot. Outside the
    /// black shape it is transparent, and the pointer goes through to the windows below.
    static let size = NSSize(width: 640, height: 470)
    static let bodyWidth: CGFloat = 560

    /// The screen's `CGDirectDisplayID`: the surface is kept for as long as that screen is connected.
    let display: UInt32
    private(set) var screen: NSScreen
    let panel: NotchPanel
    let shape = CAShapeLayer()
    /// The request it shows, and which one: a panel still showing a request that was just decided never answers for the next.
    var content: DecisionContentView?
    var itemId: String?
    /// Height of the black body when open, from the top of the panel: set with what it shows (fitted to a request's content).
    var height: CGFloat = 0

    init(screen: NSScreen) {
        self.screen = screen
        display = NotchGeometry.displayID(of: screen)
        panel = NotchPanel.make(frame: NSRect(origin: .zero, size: NotchSurface.size))
        let root = TrackingRoot(frame: NSRect(origin: .zero, size: NotchSurface.size))
        root.wantsLayer = true
        root.layer?.addSublayer(shape)
        shape.fillColor = NSColor.black.cgColor
        shape.frame = root.bounds
        panel.contentView = root
    }

    var root: NSView? { panel.contentView }
    /// The band the content keeps clear at the top: the camera housing, on a screen that has one.
    var topInset: CGFloat { NotchContentLayout.clearBand(safeAreaTop: screen.safeAreaInsets.top) }
    private var housing: NSRect? { NotchGeometry.housingRect(of: screen) }

    /// Stuck to the top of its screen, which may have moved or changed resolution. True when what the content is laid out for
    /// changed: its hardware notch came or went (the content keeps out of the housing), or the screen's height did (the shape's
    /// limit follows it). The content must then be laid out again.
    @discardableResult
    func follow(_ screen: NSScreen) -> Bool {
        let before = (housing != nil, self.screen.frame.height)
        self.screen = screen
        let frame = NotchGeometry.panelFrame(on: screen, size: NotchSurface.size)
        if panel.frame != frame { panel.setFrame(frame, display: false) }
        return before != (housing != nil, screen.frame.height)
    }

    /// In front, closed (tucked into the hardware notch, or above the top edge of a screen without one): it springs open from there.
    func reveal(height: CGFloat) {
        shape.frame = root?.bounds ?? .zero
        shape.path = path(height: height, closed: true)
        panel.orderFrontRegardless()
    }

    func path(height: CGFloat, closed: Bool) -> CGPath {
        let spec: NotchShapeSpec
        if closed, let housing {
            spec = NotchShapeSpec(bodyWidth: housing.width, bodyHeight: housing.height, ear: 6, bottom: 9)
        } else {
            spec = NotchShapeSpec(bodyWidth: NotchSurface.bodyWidth, bodyHeight: height, ear: 14, bottom: 22)
        }
        let offset: CGFloat = (closed && housing == nil) ? height + 30 : 0
        return notchPath(spec, in: shape.bounds, offsetY: offset)
    }

    /// Without the request it showed.
    func clear() {
        content?.removeFromSuperview()
        content = nil
        itemId = nil
    }

    /// Out of sight, with the request it showed.
    func hide() {
        clear()
        panel.orderOut(nil)
    }
}
