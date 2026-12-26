// Native test driver: lists windows and sends real system events.
// Used for end-to-end tests of the real app. Never shipped in the product.
import AppKit
import ApplicationServices
import CoreGraphics
import ImageIO

func die(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func point(_ a: [String], _ i: Int) -> CGPoint {
    guard a.count > i + 1, let x = Double(a[i]), let y = Double(a[i + 1]) else { die("expected coordinates: x y") }
    return CGPoint(x: x, y: y)
}

func post(_ type: CGEventType, _ p: CGPoint, button: CGMouseButton = .left, clicks: Int64 = 1) {
    guard let e = CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: type,
                          mouseCursorPosition: p, mouseButton: button) else { die("cannot create event") }
    e.setIntegerValueField(.mouseEventClickState, value: clicks)
    e.post(tap: .cghidEventTap)
}

func keyCode(_ name: String) -> CGKeyCode? {
    let map: [String: CGKeyCode] = [
        "return": 36, "tab": 48, "space": 49, "delete": 51, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126, "f19": 80,
        "a": 0, "s": 1, "d": 2, "e": 14, "k": 40, "w": 13, "t": 17, "l": 37,
    ]
    return map[name]
}

// MARK: Accessibility: gestures targeted at a pid, without blind clicks

func axValue(_ element: AXUIElement, _ attribute: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success ? value : nil
}

func axChildren(_ element: AXUIElement) -> [AXUIElement] {
    (axValue(element, kAXChildrenAttribute) as? [AnyObject] ?? []).map { $0 as! AXUIElement }
}

func axTitle(_ element: AXUIElement) -> String { axValue(element, kAXTitleAttribute) as? String ?? "" }
func axRole(_ element: AXUIElement) -> String { axValue(element, kAXRoleAttribute) as? String ?? "" }

func pidArgument(_ a: [String], _ i: Int) -> pid_t {
    guard a.count > i, let pid = pid_t(a[i]) else { die("expected pid") }
    return pid
}

func firstWindow(_ pid: pid_t) -> AXUIElement {
    let app = AXUIElementCreateApplication(pid)
    guard let window = (axValue(app, kAXWindowsAttribute) as? [AnyObject])?.first else { die("no window for pid \(pid)") }
    return window as! AXUIElement
}

func press(_ element: AXUIElement) {
    let status = AXUIElementPerformAction(element, kAXPressAction as CFString)
    if status != .success { die("AXPress failed: \(status.rawValue)") }
}

func dumpJSON(_ object: Any) {
    let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .prettyPrinted])) ?? Data()
    print(String(decoding: data, as: UTF8.self))
}

func describeMenu(_ menu: AXUIElement) -> [[String: Any]] {
    axChildren(menu).map { item in
        var out: [String: Any] = ["title": axTitle(item), "enabled": axValue(item, kAXEnabledAttribute) as? Bool ?? false]
        if let key = axValue(item, kAXMenuItemCmdCharAttribute) as? String { out["key"] = key }
        if let modifiers = axValue(item, kAXMenuItemCmdModifiersAttribute) as? Int { out["modifiers"] = modifiers }
        return out
    }
}

/// Statistics of a screenshot, to tell whether an image is black, white or actually drawn.
func imageStatistics(path: String, background: [UInt8]?) {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { die("unreadable image") }
    let width = image.width, height = image.height
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    let space = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let context = CGContext(data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { die("cannot create context") }
    context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    var sum = [0.0, 0.0, 0.0]
    var black = 0, white = 0, onBackground = 0
    var colors = Set<UInt32>()
    let total = width * height
    for i in 0..<total {
        let r = pixels[i * 4], g = pixels[i * 4 + 1], b = pixels[i * 4 + 2]
        sum[0] += Double(r); sum[1] += Double(g); sum[2] += Double(b)
        if r < 8 && g < 8 && b < 8 { black += 1 }
        if r > 235 && g > 235 && b > 235 { white += 1 }
        if let background, abs(Int(r) - Int(background[0])) <= 2, abs(Int(g) - Int(background[1])) <= 2, abs(Int(b) - Int(background[2])) <= 2 { onBackground += 1 }
        if colors.count < 100_000 { colors.insert(UInt32(r) << 16 | UInt32(g) << 8 | UInt32(b)) }
    }
    dumpJSON([
        "width": width, "height": height,
        "meanRGB": sum.map { $0 / Double(total) },
        "blackFraction": Double(black) / Double(total),
        "whiteFraction": Double(white) / Double(total),
        "backgroundFraction": Double(onBackground) / Double(total),
        "distinctColors": colors.count,
    ])
}

let args = Array(CommandLine.arguments.dropFirst())
guard let command = args.first else {
    die("""
    usage: drive windows [filter] | activate <bundle> | hide <pid> | unhide <pid> | move x y | click x y | dclick x y | scroll dy | drag x1 y1 x2 y2 | key <name> [cmd] | type <text> | screens
            windows-pid <pid> | frontmost | motion | imagestat <png> [r g b]
            ax-window-button <pid> close|minimize|zoom | ax-menu <pid> | ax-menu-press <pid> <menu> <item>
            ax-sheet <pid> | ax-sheet-press <pid> <button> | ax-dock-press <title> | ax-context-menu <pid> | ax-buttons <pid> | rclick x y
    """)
}

switch command {
case "windows":
    let filter = args.count > 1 ? args[1].lowercased() : nil
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    for w in list {
        let owner = w[kCGWindowOwnerName as String] as? String ?? ""
        if let filter, !owner.lowercased().contains(filter) { continue }
        let id = w[kCGWindowNumber as String] as? Int ?? 0
        let layer = w[kCGWindowLayer as String] as? Int ?? 0
        let b = w[kCGWindowBounds as String] as? [String: Double] ?? [:]
        print("\(id)\t\(owner)\tlayer=\(layer)\t\(Int(b["X"] ?? 0)) \(Int(b["Y"] ?? 0)) \(Int(b["Width"] ?? 0)) \(Int(b["Height"] ?? 0))")
    }
case "windows-pid":
    let pid = Int(pidArgument(args, 1))
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    for w in list where (w[kCGWindowOwnerPID as String] as? Int) == pid {
        let b = w[kCGWindowBounds as String] as? [String: Double] ?? [:]
        print("\(w[kCGWindowNumber as String] as? Int ?? 0)\tlayer=\(w[kCGWindowLayer as String] as? Int ?? 0)\t\(Int(b["X"] ?? 0)) \(Int(b["Y"] ?? 0)) \(Int(b["Width"] ?? 0)) \(Int(b["Height"] ?? 0))")
    }
case "motion":
    print(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? "true" : "false")
case "frontmost":
    print(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0)
case "imagestat":
    guard args.count > 1 else { die("imagestat <png> [r g b]") }
    var background: [UInt8]?
    if args.count >= 5 { background = args[2...4].compactMap { UInt8($0) } }
    imageStatistics(path: args[1], background: background)
case "ax-window-button":
    let window = firstWindow(pidArgument(args, 1))
    guard args.count > 2 else { die("ax-window-button <pid> close|minimize|zoom") }
    let attribute: String
    switch args[2] {
    case "close": attribute = kAXCloseButtonAttribute
    case "minimize": attribute = kAXMinimizeButtonAttribute
    case "zoom": attribute = kAXZoomButtonAttribute
    default: die("unknown button")
    }
    guard let button = axValue(window, attribute) else { die("button missing") }
    press(button as! AXUIElement)
case "ax-menu":
    let app = AXUIElementCreateApplication(pidArgument(args, 1))
    guard let bar = axValue(app, kAXMenuBarAttribute) else { die("no menu bar") }
    dumpJSON(axChildren(bar as! AXUIElement).map { top -> [String: Any] in
        ["title": axTitle(top), "items": axChildren(top).first.map(describeMenu) ?? []]
    })
case "ax-menu-press":
    let app = AXUIElementCreateApplication(pidArgument(args, 1))
    guard args.count > 3, let bar = axValue(app, kAXMenuBarAttribute) else { die("ax-menu-press <pid> <menu> <item>") }
    guard let top = axChildren(bar as! AXUIElement).first(where: { axTitle($0) == args[2] }),
          let menu = axChildren(top).first,
          let item = axChildren(menu).first(where: { axTitle($0) == args[3] }) else { die("item not found") }
    press(item)
case "ax-sheet":
    let window = firstWindow(pidArgument(args, 1))
    guard let sheet = axChildren(window).first(where: { axRole($0) == "AXSheet" }) else { die("no sheet") }
    dumpJSON(axChildren(sheet).map { element -> [String: Any] in
        ["role": axRole(element), "title": axTitle(element), "value": axValue(element, kAXValueAttribute) as? String ?? ""]
    })
case "ax-sheet-press":
    let window = firstWindow(pidArgument(args, 1))
    guard args.count > 2, let sheet = axChildren(window).first(where: { axRole($0) == "AXSheet" }),
          let button = axChildren(sheet).first(where: { axRole($0) == "AXButton" && axTitle($0) == args[2] }) else { die("button not found") }
    press(button)
case "ax-dock-press":
    // The user's real gesture: the Dock tile, which sends the reopen event.
    guard args.count > 1, let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first else { die("Dock not found") }
    let app = AXUIElementCreateApplication(dock.processIdentifier)
    guard let list = axChildren(app).first(where: { axRole($0) == "AXList" }),
          let tile = axChildren(list).first(where: { axTitle($0) == args[1] }) else { die("tile not found") }
    press(tile)
case "ax-context-menu":
    // The context menu opened by rclick, without touching it.
    let app = AXUIElementCreateApplication(pidArgument(args, 1))
    func findMenu(_ element: AXUIElement, depth: Int) -> AXUIElement? {
        if axRole(element) == "AXMenu" { return element }
        guard depth > 0 else { return nil }
        for child in axChildren(element) where axRole(child) != "AXMenuBar" {
            if let found = findMenu(child, depth: depth - 1) { return found }
        }
        return nil
    }
    guard let menu = findMenu(app, depth: 7) else { die("no context menu") }
    dumpJSON(describeMenu(menu))
case "ax-buttons":
    // Every button of a pid's windows, with its frame in screen coordinates (top left), to click where it really is.
    let app = AXUIElementCreateApplication(pidArgument(args, 1))
    var found: [[String: Any]] = []
    func collect(_ element: AXUIElement, depth: Int) {
        if axRole(element) == "AXButton" {
            var position = CGPoint.zero, size = CGSize.zero
            if let p = axValue(element, kAXPositionAttribute) { AXValueGetValue(p as! AXValue, .cgPoint, &position) }
            if let s = axValue(element, kAXSizeAttribute) { AXValueGetValue(s as! AXValue, .cgSize, &size) }
            found.append(["label": axValue(element, kAXDescriptionAttribute) as? String ?? axTitle(element),
                          "frame": [position.x, position.y, size.width, size.height]])
        }
        guard depth > 0 else { return }
        axChildren(element).forEach { collect($0, depth: depth - 1) }
    }
    (axValue(app, kAXWindowsAttribute) as? [AnyObject] ?? []).forEach { collect($0 as! AXUIElement, depth: 8) }
    dumpJSON(found)
case "rclick":
    let p = point(args, 1)
    post(.mouseMoved, p); usleep(60_000)
    post(.rightMouseDown, p, button: .right); usleep(40_000)
    post(.rightMouseUp, p, button: .right)
case "screens":
    for s in NSScreen.screens {
        print("\(s.localizedName)\tframe=\(s.frame)\tnotch=\(s.safeAreaInsets.top)\tmax=\(s.maximumFramesPerSecond)fps")
    }
case "activate":
    guard args.count > 1, let app = NSRunningApplication.runningApplications(withBundleIdentifier: args[1]).first else { die("app not found") }
    app.activate()
case "hide", "unhide":
    // Hides the app as Cmd-H would (its windows leave the screen, the page becomes hidden), without the accessibility permission.
    guard args.count > 1, let pid = Int32(args[1]), let app = NSRunningApplication(processIdentifier: pid) else { die("app not found") }
    // The Bool only says whether the request was sent (it can read false while the app does hide): the caller checks the result.
    _ = args[0] == "hide" ? app.hide() : app.unhide()
case "move":
    post(.mouseMoved, point(args, 1))
case "click":
    let p = point(args, 1)
    post(.mouseMoved, p); usleep(60_000)
    post(.leftMouseDown, p); usleep(40_000)
    post(.leftMouseUp, p)
case "dclick":
    let p = point(args, 1)
    post(.mouseMoved, p); usleep(60_000)
    post(.leftMouseDown, p); post(.leftMouseUp, p); usleep(40_000)
    post(.leftMouseDown, p, clicks: 2); post(.leftMouseUp, p, clicks: 2)
case "drag":
    let a = point(args, 1), b = point(args, 3)
    post(.mouseMoved, a); usleep(60_000)
    post(.leftMouseDown, a)
    for i in 1...20 {
        let t = Double(i) / 20
        post(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t)); usleep(12_000)
    }
    post(.leftMouseUp, b)
case "scroll":
    guard args.count > 1, let dy = Int32(args[1]) else { die("scroll dy") }
    CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: dy, wheel2: 0, wheel3: 0)?.post(tap: .cghidEventTap)
case "key":
    guard args.count > 1, let code = keyCode(args[1]) else { die("unknown key") }
    let src = CGEventSource(stateID: .hidSystemState)
    let down = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true)
    let up = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: false)
    // The flags are always set: without this, a cmd from a previous keystroke sticks to the following ones.
    if args.contains("cmd") { down?.flags = .maskCommand; up?.flags = .maskCommand } else { down?.flags = []; up?.flags = [] }
    down?.post(tap: .cghidEventTap); usleep(30_000); up?.post(tap: .cghidEventTap)
case "type":
    guard args.count > 1 else { die("type <text>") }
    let src = CGEventSource(stateID: .hidSystemState)
    for scalar in args[1].utf16 {
        var unit = scalar
        let down = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true)
        down?.keyboardSetUnicodeString(stringLength: 1, unicodeString: &unit)
        let up = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false)
        up?.keyboardSetUnicodeString(stringLength: 1, unicodeString: &unit)
        down?.flags = []; up?.flags = []
        down?.post(tap: .cghidEventTap); usleep(8_000); up?.post(tap: .cghidEventTap); usleep(8_000)
    }
default:
    die("unknown command: \(command)")
}
