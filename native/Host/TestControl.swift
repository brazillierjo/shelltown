// Test build only (SHELLTOWN_TEST_BUILD): measurement and control command for the end-to-end tests.
// Absent from the final build: scripts/build-app.sh checks it in the binary.
//
// Local Unix socket whose path is given by SHELLTOWN_TEST_CONTROL, permissions 0600, one JSON command per connection:
//   {"cmd":"state"}                         state of the window, the page, the bridge and the children
//   {"cmd":"eval","js":"...","frame":"panel","world":"bridge"} runs JavaScript, by default in the main frame and
//                                           the page world, and returns the result
//   {"cmd":"measure","seconds":10}          rAF rate, CPU, memory, GPU, maximum main-thread stall
//   {"cmd":"set-frame","x":0,"y":0,"w":800,"h":600} or {"cmd":"set-frame","screen":"builtin"} or {"cmd":"front"}
//   {"cmd":"order-front"}                  shows the window without activating the app (no focus taken from another screen)
//   {"cmd":"offscreen","on":true}          the page keeps painting and counts as visible while the window is occluded
//   {"cmd":"settings-set","key":"lang","value":"ja"}   opens Settings and changes a setting as the window would ("pane": shows a
//                                          pane; "scroll": "top" or "bottom"); `state` describes the window under "settings"
//   {"cmd":"settings-shot","pane":"claude","path":"/tmp/…png"}  a Settings pane drawn into a PNG, the window never shown nor the
//                                           app activated (the person's screen and focus stay theirs)
//   {"cmd":"power","event":"sleep"|"wake"} sends the engine what the host sends on NSWorkspace will-sleep / did-wake
//   {"cmd":"links"}                         last link dialog shown, links opened and refused
//   {"cmd":"project-pages"}                the project's pages opened (Help › Report a Problem, the page's "Send feedback…", the
//                                           source), the clipboard's change count
//   {"cmd":"browser"}                      the dock's browser: shown, address, notice line, dialog sheets, challenges silenced,
//                                           Go menu's shortcuts
//   {"cmd":"browser-eval","js":"..."}      runs a script in the dock's browser page
//   {"cmd":"browser-focus","to":"page"}    gives the keys to the dock's browser page (or back to Shelltown's page)
//   {"cmd":"browser-notice-open"}          presses the notice line's button ("Open in Your Browser", "Show Them Again")
//   {"cmd":"browser-dialog-stop"}          ticks "Stop this page's dialogs" on the dialog sheet up
//   {"cmd":"go-menu"}                      whether the Go menu's shortcuts are the page's (`MenuKeys`), the Go items enabled
//   {"cmd":"go-key","key":"k"}             ⌘K (or ⌘J…) through the menu bar's real key-equivalent path: whether it was taken
//   {"cmd":"key","key":"return","shift":true}  a key pressed in the page as AppKit delivers it to the window (the page sees a
//                                           real event), without activating the app
//   {"cmd":"assume-active","on":true}      the app counts as active and its frontmost window as key (`KeyState`)
//   {"cmd":"snapshot","path":"/tmp/…png"}  the page as WebKit composites it, to a PNG under /tmp (no Screen Recording needed, unlike
//                                           `screencapture`: a trial driven from a terminal app that lacks it still gets its pictures)
//   {"cmd":"weather-status"}               the weather: on, the requests made since launch (geocodes and forecasts), the state
//                                           the page is told and its event; never a request of its own
#if SHELLTOWN_TEST_BUILD
import AppKit
import Darwin
import WebKit

/// Counts the frames actually requested by the page. Adds no loop: it wraps requestAnimationFrame.
enum TestProbe {
    static let script = WKUserScript(source: """
    (() => {
      const raf = window.requestAnimationFrame.bind(window);
      let last = -1, count = 0, times = [];
      window.requestAnimationFrame = (cb) => raf((ts) => {
        if (ts !== last) { last = ts; count++; if (times.length < 20000) times.push(ts); }
        cb(ts);
      });
      window.__shelltownProbe = {
        count: () => count,
        drain: () => { const t = times; times = []; return t; },
      };
    })();
    """, injectionTime: .atDocumentStart, forMainFrameOnly: true)
}

final class TestControl {
    private let webHost: WebHost
    private let windowController: MainWindowController
    private let supervisor: Supervisor
    private let delivery: PageDelivery
    private let store: WindowPlacementStore
    private let sampler = ProcessSampler()
    private let listenFD: Int32

    private var heartbeat: DispatchSourceTimer?
    private var heartbeatLast: CFTimeInterval = 0
    private var heartbeatMaxGap: CFTimeInterval = 0

    static func startIfRequested(webHost: WebHost, windowController: MainWindowController, supervisor: Supervisor,
                                 delivery: PageDelivery, store: WindowPlacementStore) -> TestControl? {
        guard let path = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_CONTROL"], !path.isEmpty else { return nil }
        unlink(path)
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return nil }
        Descriptors.setCloseOnExec(fd)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        guard bytes.count < MemoryLayout.size(ofValue: address.sun_path) else { return nil }
        withUnsafeMutableBytes(of: &address.sun_path) { raw in
            raw.copyBytes(from: bytes)
            raw[bytes.count] = 0
        }
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        guard bound == 0 else { return nil }
        chmod(path, 0o600)
        guard listen(fd, 8) == 0 else { return nil }
        let control = TestControl(webHost: webHost, windowController: windowController, supervisor: supervisor,
                                  delivery: delivery, store: store, listenFD: fd)
        control.serve()
        return control
    }

    private init(webHost: WebHost, windowController: MainWindowController, supervisor: Supervisor, delivery: PageDelivery,
                 store: WindowPlacementStore, listenFD: Int32) {
        self.webHost = webHost
        self.windowController = windowController
        self.supervisor = supervisor
        self.delivery = delivery
        self.store = store
        self.listenFD = listenFD
    }

    // MARK: Socket

    private func serve() {
        let thread = Thread { [self] in
            while true {
                let client = accept(listenFD, nil, nil)
                if client < 0 {
                    if errno == EINTR { continue }
                    return
                }
                Descriptors.setCloseOnExec(client)
                var on: Int32 = 1
                setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
                Thread.detachNewThread { [self] in handle(client) }
            }
        }
        thread.name = "commande-de-test"
        thread.start()
    }

    private func handle(_ client: Int32) {
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: 64 * 1024)
        while !data.contains(0x0A) {
            let n = read(client, &buffer, buffer.count)
            if n <= 0 { break }
            data.append(contentsOf: buffer[0..<n])
        }
        let line = data.split(separator: 0x0A, maxSplits: 1, omittingEmptySubsequences: true).first ?? Data()
        guard let command = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any] else {
            reply(client, ["ok": false, "error": "JSON invalide"])
            return
        }
        DispatchQueue.main.async { [self] in
            run(command) { response in
                DispatchQueue.global().async { self.reply(client, response) }
            }
        }
    }

    private func reply(_ client: Int32, _ response: [String: Any]) {
        var object = response
        if !JSONSerialization.isValidJSONObject(object) { object = ["ok": false, "error": "unserializable response: \(response)"] }
        var data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
        data.append(0x0A)
        data.withUnsafeBytes { raw in
            var offset = 0
            while offset < raw.count {
                let n = write(client, raw.baseAddress! + offset, raw.count - offset)
                if n <= 0 { break }
                offset += n
            }
        }
        close(client)
    }

    // MARK: Commands (main thread)

    private func run(_ command: [String: Any], done: @escaping ([String: Any]) -> Void) {
        switch command["cmd"] as? String ?? "" {
        case "state":
            state(done)
        case "eval":
            evaluate(command, done)
        case "measure":
            measure(seconds: command["seconds"] as? Double ?? 5, done)
        case "set-frame":
            // "screen":"builtin" fills the visible frame of the built-in display: a trial runs there, away from the display in use.
            var frame = NSRect(x: command["x"] as? Double ?? 0, y: command["y"] as? Double ?? 0,
                               width: command["w"] as? Double ?? 1280, height: command["h"] as? Double ?? 800)
            if command["screen"] as? String == "builtin" {
                let builtin = NSScreen.screens.first { screen in
                    let id = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0
                    return CGDisplayIsBuiltin(id) != 0
                }
                guard let builtin else { done(["ok": false, "error": "no built-in display"]); return }
                frame = builtin.visibleFrame
            }
            windowController.window.setFrame(frame, display: true)
            done(["ok": true, "frame": describe(windowController.window.frame)])
        case "order-front":
            windowController.window.orderFrontRegardless()
            done(["ok": true, "frame": describe(windowController.window.frame)])
        case "offscreen":
            // A trial on a display whose current Space belongs to another app in full screen: the window cannot join that Space, so
            // it is never on screen, WebKit stops painting it and the page is told it is hidden. "on":true keeps both going, so the
            // window can still be captured (`screencapture -l`); "on":false goes back to the real behaviour.
            let on = command["on"] as? Bool ?? true
            let painting = webHost.testSetOcclusionDetection(!on)
            windowController.testOcclusionIgnored = on
            done(["ok": true, "paintsWhileOccluded": on && painting])
        case "front":
            windowController.show()
            done(["ok": true])
        case "settings-set":
            (NSApp.delegate as? AppDelegate)?.testSettingsSet(command["key"] as? String ?? "", command["value"] as Any)
            done(["ok": true])
        case "input-attest":
            // An input that reached the page, as the host tells the engine (`host.input`), without one: lets the page's keys through
            // at a hosted CLI's dialog for a second. "inputs" counts the inputs AppKit really delivered, by kind.
            (NSApp.delegate as? AppDelegate)?.attestNativeInput()
            done(["ok": true])
        case "inputs":
            done(["ok": true, "inputs": (NSApp.delegate as? AppDelegate)?.testInputs ?? [:]])
        case "insert-text":
            // What the input system does with dictated or composed text: `insertText:replacementRange:` on the web view.
            webHost.webView.testInsertText(command["text"] as? String ?? "")
            done(["ok": true])
        case "menu-paste":
            // Edit › Paste chosen in the main menu, with this text on the clipboard; the person's clipboard is put back after.
            menuPaste(command["text"] as? String ?? "", done)
        case "power":
            let event = command["event"] as? String ?? ""
            guard event == "sleep" || event == "wake" else { done(["ok": false, "error": "event: sleep or wake"]); return }
            supervisor.reportPower(event)
            done(["ok": true])
        case "links":
            let links = webHost.links
            done(["ok": true, "lastShown": links.testLastShown, "opened": links.testOpened, "refused": links.testRefused])
        case "project-pages":
            done(["ok": true, "pages": (NSApp.delegate as? AppDelegate)?.testProjectPages ?? [], "pasteboardChanges": NSPasteboard.general.changeCount])
        case "browser":
            guard let browser = (NSApp.delegate as? AppDelegate)?.testBrowser else { return done(["ok": false, "error": "no app"]) }
            done(["ok": true, "shown": !browser.pane.isHidden, "url": browser.view.url?.absoluteString ?? "", "title": browser.view.title ?? "",
                  "notice": browser.testNotice, "dialogs": browser.testDialogs, "dialogsUnshown": browser.testDialogsUnshown,
                  "challengesSilenced": browser.testChallengesSilenced,
                  "refused": browser.refused, "goMenu": goMenuEnabled()])
        case "browser-eval":
            // Runs a script in the dock's browser page (test build only), as the page's own code would.
            guard let browser = (NSApp.delegate as? AppDelegate)?.testBrowser, let js = command["js"] as? String else {
                return done(["ok": false, "error": "js missing"])
            }
            browser.view.evaluateJavaScript(js) { result, error in
                done(error == nil ? ["ok": true, "result": result.map { String(describing: $0) } ?? ""] : ["ok": false, "error": String(describing: error!)])
            }
        case "browser-focus":
            // The keys go to the browser page ("to":"page": back to Shelltown's page), as a click into it would give them, without
            // activating the app.
            guard let browser = (NSApp.delegate as? AppDelegate)?.testBrowser else { return done(["ok": false, "error": "no app"]) }
            let target: NSView = command["to"] as? String == "page" ? webHost.webView : browser.view
            done(["ok": windowController.window.makeFirstResponder(target), "goMenu": goMenuEnabled()])
        case "browser-notice-open":
            (NSApp.delegate as? AppDelegate)?.testBrowser.testOpenNotice()
            done(["ok": true])
        case "browser-dialog-stop":
            // Ticks the dialog sheet's "Stop this page's dialogs", as the person would (the driver presses buttons only).
            done(["ok": (NSApp.delegate as? AppDelegate)?.testBrowser.testStopDialogs() ?? false])
        case "go-menu":
            done(["ok": true, "goMenu": goMenuEnabled()])
        case "key":
            done(["ok": pressKey(command["key"] as? String ?? "", shift: command["shift"] as? Bool ?? false)])
        case "go-key":
            // "key":"k" for ⌘K (the default), "j" for ⌘J.
            let key = command["key"] as? String ?? "k"
            done(["ok": true, "handled": goKey(key), "goMenu": goMenuEnabled()])
        case "assume-active":
            // The app counts as active and its frontmost window as key for the host's decisions (a browsed page's dialog, the Go
            // menu's shortcuts), as when the person uses it: a trial app in the background never is.
            KeyState.assumeActive = command["on"] as? Bool ?? true
            done(["ok": true, "goMenu": goMenuEnabled()])
        case "snapshot":
            snapshot(path: command["path"] as? String ?? "", done)
        case "settings-shot":
            guard let url = Self.tmpPNG(command["path"] as? String ?? "") else { return done(["ok": false, "error": "a .png path under /tmp"]) }
            guard let app = NSApp.delegate as? AppDelegate else { return done(["ok": false, "error": "no app"]) }
            app.testSettingsShot(command["pane"] as? String ?? "") { rep in
                guard let rep else { return done(["ok": false, "error": "no such pane, or the description was refused"]) }
                Self.writePNG(rep, to: url, done)
            }
        case "weather-status":
            // Read only: the switch and the city go through "settings-set" ("weather.on", "weather.city"), as the window sets them.
            var status = Weather.shared.testStatus()
            status["ok"] = true
            done(status)
        case "requests":
            done(["ok": true, "requests": webHost.testRequests, "refusals": webHost.testRefusals])
        case "reset-delivery":
            delivery.resetStatistics()
            done(["ok": true])
        case "heartbeat-start":
            startHeartbeat()
            done(["ok": true])
        case "heartbeat-stop":
            done(["ok": true, "mainThreadMaxGapMs": stopHeartbeat()])
        default:
            done(["ok": false, "error": "commande inconnue"])
        }
    }

    /// The Go menu's shortcuts (`MenuKeys`): whether the page has the keys as the menu bar reads it (`KeyState`, so with
    /// `assume-active` the frontmost window counts as key), which window that is, and whether the Go items are enabled (they always
    /// are: a click runs them).
    private func goMenuEnabled() -> [String: Any] {
        guard let app = NSApp.delegate as? AppDelegate else { return [:] }
        let key = KeyState.keyWindow
        let items = NSApp.mainMenu?.items.compactMap(\.submenu).flatMap(\.items).filter { $0.action == #selector(AppDelegate.pageCommand(_:)) } ?? []
        return ["pageHasKeys": app.pageHasKeys(), "key": key === windowController.window ? "main" : key?.title ?? "", "assumeActive": KeyState.assumeActive,
                "itemsEnabled": !items.isEmpty && items.allSatisfy(\.isEnabled)]
    }

    /// A ⌘ shortcut pressed, through the real key-equivalent path: the event AppKit would build, handed to the menu bar
    /// (`MainMenuBar.performKeyEquivalent`). Whether the menu took it; a Go item it takes runs its command.
    private func goKey(_ key: String) -> Bool {
        guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command], timestamp: ProcessInfo.processInfo.systemUptime,
                                           windowNumber: windowController.window.windowNumber, context: nil, characters: key,
                                           charactersIgnoringModifiers: key, isARepeat: false, keyCode: 0) else { return false }
        return NSApp.mainMenu?.performKeyEquivalent(with: event) ?? false
    }

    /// A key down and up, handed to the window as AppKit hands it the person's: the web view, its first responder, gets it.
    private func pressKey(_ name: String, shift: Bool) -> Bool {
        guard name == "return" else { return false }
        let window = windowController.window
        window.makeFirstResponder(webHost.webView)
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            guard let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: shift ? [.shift] : [], timestamp: ProcessInfo.processInfo.systemUptime,
                                               windowNumber: window.windowNumber, context: nil, characters: "\r", charactersIgnoringModifiers: "\r",
                                               isARepeat: false, keyCode: 36) else { return false }
            window.sendEvent(event)
        }
        return true
    }

    private func describe(_ rect: NSRect) -> [String: Double] {
        ["x": Double(rect.minX), "y": Double(rect.minY), "w": Double(rect.width), "h": Double(rect.height)]
    }

    private func state(_ done: @escaping ([String: Any]) -> Void) {
        let window = windowController.window
        let web = webHost.webView
        let bridge = webHost.bridge
        var screenInfo: [String: Any] = [:]
        if let screen = window.screen {
            screenInfo = ["name": screen.localizedName, "uuid": MainWindowController.uuid(of: screen), "frame": describe(screen.frame),
                          "visibleFrame": describe(screen.visibleFrame), "maxFps": screen.maximumFramesPerSecond,
                          "isPrimary": screen == NSScreen.screens.first]
        }
        let buttons = [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton].compactMap { window.standardWindowButton($0) }
        var out: [String: Any] = [
            "ok": true,
            "pid": Int(getpid()),
            "bundleId": Product.bundleIdentifier,
            "dataDirName": Product.dataDirName,
            "windowNumber": window.windowNumber,
            "window": [
                "frame": describe(window.frame),
                "visible": window.isVisible,
                "key": window.isKeyWindow,
                "occlusionVisible": window.occlusionState.contains(.visible),
                "miniaturized": window.isMiniaturized,
                "fullScreen": window.styleMask.contains(.fullScreen),
                "toolbarVisible": window.toolbar?.isVisible ?? false,
                "fullSizeContent": window.styleMask.contains(.fullSizeContentView),
                "titlebarTransparent": window.titlebarAppearsTransparent,
                "titleHidden": window.titleVisibility == .hidden,
                "backgroundRGB": window.backgroundColor.usingColorSpace(.sRGB).map { [$0.redComponent, $0.greenComponent, $0.blueComponent] } ?? [],
                "buttonAlpha": buttons.map { Double($0.alphaValue) },
                "contentBounds": describe(window.contentView?.bounds ?? .zero),
                "webViewFrame": describe(web.frame),
                "webViewAlpha": Double(web.alphaValue),
                "revealedByFallback": windowController.revealedByFallback,
                "silencedKeys": window.testSilencedKeys,
                "dragStrip": windowController.testDragStrip,
                "firstFrameAt": windowController.firstFrameAt,
            ] as [String: Any],
            "screen": screenInfo,
            "web": [
                "url": web.url?.absoluteString ?? "",
                "inspectable": web.isInspectable,
                "draggedTypes": web.registeredDraggedTypes.map(\.rawValue),
                "unlocked120Hz": webHost.unlocked120Hz,
                "pageLoads": webHost.pageLoads,
                "webContentCrashes": webHost.webContentCrashes,
                "refusedNavigations": webHost.refusedNavigations,
                "refusedResources": webHost.refusedResourceCount,
                "mediaRequestsDenied": webHost.mediaRequestsDenied,
                "jsDialogsSuppressed": webHost.jsDialogsSuppressed,
                "lastContextMenu": web.testLastMenu,
            ] as [String: Any],
            "bridge": [
                "accepted": bridge.accepted,
                "refusedNotMainFrame": bridge.refusedNotMainFrame,
                "refusedOrigin": bridge.refusedOrigin,
                "refusedType": bridge.refusedType,
                "refusedTooLong": bridge.refusedTooLong,
                "refusedBadLine": bridge.refusedBadLine,
            ],
            "delivery": [
                "deliveries": delivery.deliveries,
                "lines": delivery.deliveredLines,
                "failed": delivery.failedDeliveries,
                "notReadyRetries": delivery.notReadyRetries,
                "minGapMs": delivery.minGap.isFinite ? delivery.minGap * 1000 : -1,
            ],
            "settings": (NSApp.delegate as? AppDelegate)?.testSettingsState ?? [:],
            "placementFile": store.testPath,
            "environmentHome": NSHomeDirectory(),
        ]
        supervisor.testSnapshot { snapshot in
            out["supervisor"] = snapshot
            done(out)
        }
    }

    private func menuPaste(_ text: String, _ done: @escaping ([String: Any]) -> Void) {
        let edit = NSApp.mainMenu?.items.compactMap(\.submenu).first { menu in menu.items.contains { $0.action == #selector(NSText.paste(_:)) } }
        guard let edit, let index = edit.items.firstIndex(where: { $0.action == #selector(NSText.paste(_:)) }) else {
            done(["ok": false, "error": "no Paste item"])
            return
        }
        let board = NSPasteboard.general
        let saved = (board.pasteboardItems ?? []).map { item in
            item.types.reduce(into: [NSPasteboard.PasteboardType: Data]()) { all, type in all[type] = item.data(forType: type) }
        }
        board.clearContents()
        board.setString(text, forType: .string)
        // The page receives the paste only in an active app (a trial app never is): "target" says who would have.
        let target = NSApp.target(forAction: #selector(NSText.paste(_:))).map { String(describing: type(of: $0)) } ?? "none"
        edit.performActionForItem(at: index)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            board.clearContents()
            board.writeObjects(saved.map { types in
                let item = NSPasteboardItem()
                for (type, data) in types { item.setData(data, forType: type) }
                return item
            })
            done(["ok": true, "target": target])
        }
    }

    private func evaluate(_ command: [String: Any], _ done: @escaping ([String: Any]) -> Void) {
        guard let js = command["js"] as? String else {
            done(["ok": false, "error": "js manquant"])
            return
        }
        var frame: WKFrameInfo?
        if command["frame"] as? String == "panel" {
            guard let panel = webHost.panelFrame else {
                done(["ok": false, "error": "unknown panel frame"])
                return
            }
            frame = panel
        }
        let world: WKContentWorld = command["world"] as? String == "bridge" ? WebHost.bridgeWorld : .page
        webHost.webView.callAsyncJavaScript(js, arguments: [:], in: frame, in: world) { result in
            switch result {
            case .success(let value):
                if JSONSerialization.isValidJSONObject(["result": value]) {
                    done(["ok": true, "result": value])
                } else {
                    done(["ok": true, "result": String(describing: value)])
                }
            case .failure(let error):
                done(["ok": false, "error": String(describing: error)])
            }
        }
    }

    /// The page as WebKit composites it (its canvases included), written as a PNG. Only under /tmp or /private/tmp.
    private func snapshot(path: String, _ done: @escaping ([String: Any]) -> Void) {
        guard let url = Self.tmpPNG(path) else { return done(["ok": false, "error": "a .png path under /tmp"]) }
        let config = WKSnapshotConfiguration()
        config.afterScreenUpdates = true
        webHost.webView.takeSnapshot(with: config) { image, error in
            guard let image, let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) else {
                return done(["ok": false, "error": error?.localizedDescription ?? "no image"])
            }
            Self.writePNG(rep, to: url, done)
        }
    }

    /// Where a trial's picture may go: a .png path under /tmp or /private/tmp, nowhere else.
    private static func tmpPNG(_ path: String) -> URL? {
        let url = URL(fileURLWithPath: path).standardizedFileURL
        return url.pathExtension == "png" && (url.path.hasPrefix("/tmp/") || url.path.hasPrefix("/private/tmp/")) ? url : nil
    }

    /// A picture written as a PNG, and what the trial is told.
    private static func writePNG(_ rep: NSBitmapImageRep, to url: URL, _ done: @escaping ([String: Any]) -> Void) {
        guard let png = rep.representation(using: .png, properties: [:]) else { return done(["ok": false, "error": "no image"]) }
        do {
            try png.write(to: url)
            done(["ok": true, "path": url.path, "w": rep.pixelsWide, "h": rep.pixelsHigh])
        } catch {
            done(["ok": false, "error": error.localizedDescription])
        }
    }

    private func startHeartbeat() {
        heartbeat?.cancel()
        heartbeatMaxGap = 0
        heartbeatLast = CACurrentMediaTime()
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now(), repeating: 0.004, leeway: .nanoseconds(0))
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            let now = CACurrentMediaTime()
            self.heartbeatMaxGap = max(self.heartbeatMaxGap, now - self.heartbeatLast)
            self.heartbeatLast = now
        }
        timer.resume()
        heartbeat = timer
    }

    private func stopHeartbeat() -> Double {
        heartbeat?.cancel()
        heartbeat = nil
        return heartbeatMaxGap * 1000
    }

    private func measure(seconds: Double, _ done: @escaping ([String: Any]) -> Void) {
        let web = webHost.webView
        let window = windowController.window
        let drain = "return (window.__shelltownProbe ? window.__shelltownProbe.drain() : []);"
        supervisor.testSnapshot { [self] before in
            let extra: [String: Int32] = ["engine": Int32(before["enginePid"] as? Int ?? 0), "notch": Int32(before["notchPid"] as? Int ?? 0)]
            web.callAsyncJavaScript(drain, arguments: [:], in: nil, in: .page) { [self] _ in
                sampler.start(interval: 1, extra: extra)
                startHeartbeat()
                let occlusionAtStart = window.occlusionState.contains(.visible)
                DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [self] in
                    let gap = stopHeartbeat()
                    web.callAsyncJavaScript("return {t: (window.__shelltownProbe ? window.__shelltownProbe.drain() : []), v: document.visibilityState};",
                                           arguments: [:], in: nil, in: .page) { [self] result in
                        var body = (try? result.get()) as? [String: Any] ?? [:]
                        let times = body["t"] as? [Double] ?? []
                        body["t"] = nil
                        DispatchQueue.global().async { [self] in
                            let processes = sampler.stop(extra: extra)
                            DispatchQueue.main.async {
                                done([
                                    "ok": true,
                                    "seconds": seconds,
                                    "raf": Self.frameStatistics(times, seconds: seconds),
                                    "visibilityState": body["v"] ?? "",
                                    "occlusionVisibleAtStart": occlusionAtStart,
                                    "occlusionVisibleAtEnd": window.occlusionState.contains(.visible),
                                    "processes": processes,
                                    "mainThreadMaxGapMs": gap,
                                ])
                            }
                        }
                    }
                }
            }
        }
    }

    private static func frameStatistics(_ times: [Double], seconds: Double) -> [String: Any] {
        guard times.count > 1, let first = times.first, let last = times.last else {
            return ["count": times.count, "fps": 0.0, "perSecond": Double(times.count) / max(seconds, 0.001)]
        }
        var gaps = [Double]()
        gaps.reserveCapacity(times.count - 1)
        for i in 1..<times.count { gaps.append(times[i] - times[i - 1]) }
        let sorted = gaps.sorted()
        let median = sorted[sorted.count / 2]
        let p99 = sorted[min(sorted.count - 1, Int(Double(sorted.count) * 0.99))]
        return [
            "count": times.count,
            "fps": Double(times.count - 1) / max((last - first) / 1000, 0.001),
            "perSecond": Double(times.count) / max(seconds, 0.001),
            "medianMs": median,
            "p99Ms": p99,
            "maxMs": sorted.last ?? 0,
            "longFrames": gaps.filter { $0 > median * 1.5 }.count,
        ]
    }
}
#endif
