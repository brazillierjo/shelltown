// Permission probe: triggers each macOS prompt once, with the final bundle
// identifier and signature, then records the result. This is not the product.
import AppKit
import ApplicationServices
import CoreServices
import Security
import UserNotifications

final class Probe: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    let status = NSTextField(wrappingLabelWithString: "")
    var lines: [String] = []
    var clicks = 0
    let bundleID = Bundle.main.bundleIdentifier ?? "unknown"
    var isNotch: Bool { bundleID.hasSuffix(".notch") }
    var timer: Timer?

    var reportURL: URL {
        let dir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Shelltown", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("probe-\(bundleID).txt")
    }

    func log(_ s: String) {
        DispatchQueue.main.async {
            self.lines.append(s)
            self.status.stringValue = self.lines.suffix(14).joined(separator: "\n")
            try? self.lines.joined(separator: "\n").write(to: self.reportURL, atomically: true, encoding: .utf8)
        }
    }

    func applicationDidFinishLaunching(_ n: Notification) {
        lines = ["Probe \(bundleID) launched"]
        isNotch ? buildNotchPanel() : buildWindow()
        guard !isNotch else { log("Helper panel displayed"); return }
        DispatchQueue.global().async { self.runChecks() }
        timer = Timer.scheduledTimer(withTimeInterval: 3, repeats: true) { _ in self.refresh() }
    }

    var lastAX: Bool?, lastSR: Bool?
    func refresh() {
        let ax = AXIsProcessTrusted(), sr = CGPreflightScreenCaptureAccess()
        if ax != lastAX { lastAX = ax; log("Accessibility: \(ax ? "GRANTED" : "pending")") }
        if sr != lastSR { lastSR = sr; log("Screen recording: \(sr ? "GRANTED" : "pending (relaunch after granting)")") }
    }

    func runChecks() {
        // Accessibility
        if !AXIsProcessTrusted() {
            let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
            _ = AXIsProcessTrustedWithOptions(opts)
        }
        // Screen recording
        if !CGPreflightScreenCaptureAccess() { _ = CGRequestScreenCaptureAccess() }
        // Protected folders
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        for folder in ["Documents", "Desktop", "Downloads"] {
            do {
                let n = try FileManager.default.contentsOfDirectory(atPath: "\(home)/\(folder)").count
                log("\(folder): OK (\(n) items)")
            } catch { log("\(folder): DENIED") }
        }
        automation()
        keychain()
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { ok, err in
            self.log("Notifications: \(ok ? "GRANTED" : "denied") \(err.map { "\($0.localizedDescription)" } ?? "")")
        }
    }

    func automation() {
        let bid = "com.apple.Terminal"
        if let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bid) {
            let cfg = NSWorkspace.OpenConfiguration()
            cfg.activates = false
            let sem = DispatchSemaphore(value: 0)
            NSWorkspace.shared.openApplication(at: url, configuration: cfg) { _, _ in sem.signal() }
            _ = sem.wait(timeout: .now() + 5)
        }
        let target = NSAppleEventDescriptor(bundleIdentifier: bid)
        let st = AEDeterminePermissionToAutomateTarget(target.aeDesc, AEEventClass(typeWildCard), AEEventID(typeWildCard), true)
        log("Terminal automation: \(st == noErr ? "GRANTED" : "code \(st)")")
        guard st == noErr else { return }
        var err: NSDictionary?
        let r = NSAppleScript(source: "tell application \"Terminal\" to count windows")?.executeAndReturnError(&err)
        log("Terminal AppleScript: \(r.map { "OK, \($0.int32Value) window(s)" } ?? "failed")")
    }

    func keychain() {
        let base: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "\(bundleID).probe",
            kSecAttrAccount as String: "probe",
        ]
        var q = base
        q[kSecReturnData as String] = true
        var out: CFTypeRef?
        let read = SecItemCopyMatching(q as CFDictionary, &out)
        if read == errSecSuccess { log("Keychain: read OK, no prompt"); return }
        var add = base
        add[kSecValueData as String] = Data("valeur-de-test-non-secrete".utf8)
        log("Keychain: creation, code \(SecItemAdd(add as CFDictionary, nil))")
    }

    @objc func clicked(_ sender: Any?) {
        clicks += 1
        let cg = NSApp.currentEvent?.cgEvent
        let pid = cg?.getIntegerValueField(.eventSourceUnixProcessID) ?? -1
        let state = cg?.getIntegerValueField(.eventSourceStateID) ?? -999
        log("Click \(clicks) received: source pid=\(pid), source state=\(state)")
    }

    func clickButton() -> NSButton {
        let b = NSButton(title: "Click here (test)", target: self, action: #selector(clicked(_:)))
        b.bezelStyle = .rounded
        b.controlSize = .large
        return b
    }

    func buildWindow() {
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 520, height: 360),
                          styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
        window.title = "Shelltown: permission probe"
        status.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let stack = NSStackView(views: [status, clickButton()])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 14
        stack.edgeInsets = NSEdgeInsets(top: 16, left: 16, bottom: 16, right: 16)
        window.contentView = stack
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func buildNotchPanel() {
        let screen = NSScreen.screens.first { $0.safeAreaInsets.top > 0 } ?? NSScreen.main ?? NSScreen.screens[0]
        let size = NSSize(width: 380, height: 120)
        let frame = NSRect(x: screen.frame.midX - size.width / 2, y: screen.frame.maxY - size.height - 44,
                           width: size.width, height: size.height)
        let panel = NSPanel(contentRect: frame, styleMask: [.titled, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.title = "Shelltown: helper"
        panel.level = .screenSaver
        panel.collectionBehavior = [.canJoinAllSpaces, .canJoinAllApplications, .fullScreenAuxiliary, .stationary]
        panel.hidesOnDeactivate = false
        panel.isFloatingPanel = true
        panel.becomesKeyOnlyIfNeeded = true
        status.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        let stack = NSStackView(views: [status, clickButton()])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.edgeInsets = NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
        panel.contentView = stack
        panel.orderFrontRegardless()
        window = panel
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ s: NSApplication) -> Bool { true }
}

let app = NSApplication.shared
let delegate = Probe()
app.delegate = delegate
app.run()
