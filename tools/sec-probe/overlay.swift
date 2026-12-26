// Can a foreign window sit above the approval panel without interfering with its clicks?
// And can the panel see it? 40-point windows, almost transparent, under a second.
// Only this process's windows are described: the others are counted, never named.
import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

func window(level: Int, sharing: NSWindow.SharingType, passThrough: Bool) -> NSPanel {
    let screen = NSScreen.screens[0].frame
    let p = NSPanel(contentRect: NSRect(x: screen.minX + 200, y: screen.minY + 200, width: 40, height: 40),
                    styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    p.level = NSWindow.Level(rawValue: level)
    p.isOpaque = false
    p.backgroundColor = NSColor.white.withAlphaComponent(0.02)
    p.ignoresMouseEvents = passThrough
    p.sharingType = sharing
    p.hidesOnDeactivate = false
    p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
    p.orderFrontRegardless()
    return p
}

let panel = window(level: 1000, sharing: .readOnly, passThrough: false)
let overlay = window(level: 2000, sharing: .readOnly, passThrough: true)
let hidden = window(level: 2001, sharing: .none, passThrough: true)

DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
    let me = Int(getpid())
    let above = CGWindowListCopyWindowInfo([.optionOnScreenAboveWindow], CGWindowID(panel.windowNumber)) as? [[String: Any]] ?? []
    let mine = above.filter { ($0[kCGWindowOwnerPID as String] as? Int) == me }
    let others = above.count - mine.count
    print("windows above the panel: \(above.count) of which \(mine.count) ours, \(others) from other processes")
    for w in mine {
        let n = w[kCGWindowNumber as String] as? Int ?? -1
        let who = n == overlay.windowNumber ? "overlay" : (n == hidden.windowNumber ? "overlay sharingType=none" : "other")
        print("  \(who): level=\(w[kCGWindowLayer as String] ?? "?") alpha=\(w[kCGWindowAlpha as String] ?? "?") sharing=\(w[kCGWindowSharingState as String] ?? "?")")
    }
    print("overlay visible in the list: \(mine.contains { ($0[kCGWindowNumber as String] as? Int) == overlay.windowNumber })")
    print("overlay sharingType=none visible in the list: \(mine.contains { ($0[kCGWindowNumber as String] as? Int) == hidden.windowNumber })")
    print("process screen recording permission: \(CGPreflightScreenCaptureAccess())")
    exit(0)
}
app.run()
