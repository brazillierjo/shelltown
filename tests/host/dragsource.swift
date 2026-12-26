// Small test window that starts dragging a real file on the first press, then reports how it ended.
// Usage: dragsource <file> <x> <y> (bottom-left corner, Cocoa coordinates). Writes {"operation": n} and exits.
import AppKit

final class SourceView: NSView, NSDraggingSource {
    let url: URL

    init(url: URL) {
        self.url = url
        super.init(frame: NSRect(x: 0, y: 0, width: 120, height: 120))
    }

    required init?(coder: NSCoder) { fatalError() }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func draw(_ dirtyRect: NSRect) {
        NSColor.systemTeal.setFill()
        bounds.fill()
    }

    override func mouseDragged(with event: NSEvent) {
        guard !started else { return }
        started = true
        let item = NSDraggingItem(pasteboardWriter: url as NSURL)
        item.setDraggingFrame(bounds, contents: NSImage(size: bounds.size))
        beginDraggingSession(with: [item], event: event, source: self)
    }

    private var started = false

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        print("{\"operation\": \(operation.rawValue)}")
        exit(0)
    }
}

let arguments = CommandLine.arguments
guard arguments.count >= 4, let x = Double(arguments[2]), let y = Double(arguments[3]) else { exit(2) }
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let window = NSWindow(contentRect: NSRect(x: x, y: y, width: 120, height: 120), styleMask: [.borderless], backing: .buffered, defer: false)
window.level = .floating
window.contentView = SourceView(url: URL(fileURLWithPath: arguments[1]))
window.setFrame(NSRect(x: x, y: y, width: 120, height: 120), display: true)
window.orderFrontRegardless()
DispatchQueue.main.asyncAfter(deadline: .now() + 10) { exit(3) }
app.run()
