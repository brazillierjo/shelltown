// Page to engine: WebKit message handlers. Every message is checked before going any further.
//
// In the page world, WebKit would expose window.webkit.messageHandlers to every frame, including the isolated panel frame
// (observed). The bridge therefore lives in a named JavaScript world, and only a script of the main frame runs in it.
// That script relays what the page sends it through a MessagePort (see WebHost.bridgeRelay).
// The native check stays, on frameInfo and on the world, for every message. A rejection is counted, never signalled.
import Foundation
import WebKit

/// `shelltown`: one NDJSON line per message, relayed as is to the engine. The host does not read the content.
final class Bridge: NSObject, WKScriptMessageHandler {
    weak var webView: WKWebView?
    /// Hands a line to the engine, from a thread other than the main one.
    var sink: ((Data) -> Void)?

    private let validation = DispatchQueue(label: "app.shelltown.host.bridge", qos: .userInitiated)

    private(set) var accepted = 0
    private(set) var refusedNotMainFrame = 0
    private(set) var refusedOrigin = 0
    private(set) var refusedType = 0
    private(set) var refusedTooLong = 0
    private(set) var refusedBadLine = 0

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        let origin = message.frameInfo.securityOrigin
        let frame = BridgePolicy.checkFrame(isMainFrame: message.frameInfo.isMainFrame, scheme: origin.protocol, host: origin.host,
                                            port: origin.port, isOurWebView: message.webView === webView, worldName: message.world.name)
        guard frame == .accepted else {
            if frame == .notMainFrame { refusedNotMainFrame += 1 } else { refusedOrigin += 1 }
            hostLog.notice("bridge: message rejected (\(frame.rawValue, privacy: .public))")
            return
        }
        guard let text = message.body as? NSString else {
            refusedType += 1
            return
        }
        // Immediate rejection, without a copy: a UTF-16 length beyond the bound necessarily exceeds it in UTF-8.
        guard text.length <= BridgePolicy.maxOutgoingLineBytes else {
            refusedTooLong += 1
            return
        }
        // Converting and checking a big line must not occupy the main thread.
        validation.async { [weak self] in
            guard let self else { return }
            let utf8 = Data((text as String).utf8)
            let verdict = BridgePolicy.checkLine(utf8)
            guard verdict == .accepted else {
                DispatchQueue.main.async {
                    if verdict == .tooLong { self.refusedTooLong += 1 } else { self.refusedBadLine += 1 }
                }
                return
            }
            DispatchQueue.main.async { self.accepted += 1 }
            self.sink?(utf8)
        }
    }
}

/// `shelltownHost`: signals from the page to the host. Closed list, nothing privileged (the only parameters: a language code, rectangles, a switch,
/// for the tools' dock's browser an http(s) address: `BrowserPolicy`).
/// The weather's signal carries nothing: the page cannot name a city, a position or a time to ask (`WeatherPolicy`).
final class HostSignals: NSObject, WKScriptMessageHandler {
    weak var webView: WKWebView?
    var onFirstFrame: (() -> Void)?
    /// Page ⚙ button: opens the native Settings window. No parameter.
    var onOpenSettings: (() -> Void)?
    /// Something an open Settings window shows changed by itself (Shelltown's MCP server): it describes its panes again. A closed
    /// window stays closed. No parameter.
    var onSettingsChanged: (() -> Void)?
    /// Page "Send feedback…" (help panel, corner menu) and "Report a Problem…" (where it says the engine keeps stopping): what
    /// Help › Report a Problem does. No parameter: the host knows the address, and opens it at most every 2 s (`ProblemReport.due`).
    var onFeedback: (() -> Void)?
    /// Settings language (`lang:de`, `lang:system`): the host changes its menus and windows. An unknown value is ignored.
    var onLanguage: ((String?) -> Void)?
    /// Page controls under the title bar (`holes:[[x,y,w,h],...]`, validated by `DragHoles`): the window cannot be dragged from them.
    var onDragHoles: (([CGRect]) -> Void)?
    /// The tools' dock's browser: what to load or do (`browser:…`, validated by `BrowserPolicy`).
    var onBrowser: ((BrowserPolicy.Command) -> Void)?
    /// Where a native view of the dock lies (`pane:…`, `browser` or `simulator`), or nil to hide it.
    var onPane: ((String, CGRect?) -> Void)?
    /// The tools' dock's simulator: list, boot, shut down, show one, open the app that drives them (`simulator:…`, `SimulatorPolicy`).
    var onSimulator: ((SimulatorPolicy.Command) -> Void)?
    /// The microphone beside a conversation's terminal (`dictation:…`, validated by `DictationPolicy`; a start needs the person's input).
    var onDictation: ((DictationPolicy.Op) -> Void)?
    /// The interface's text size (`zoom:<percent>`, validated by `TextZoom`): the page's zoom.
    var onZoom: ((CGFloat) -> Void)?
    /// The screen kept awake (`awake:1`) or let sleep again (`awake:0`), validated by `KeepAwake`: the top bar's cup.
    var onAwake: ((Bool) -> Void)?
    /// The Manhattan view shows (`weather`, once a minute while it does). No parameter: the host asks for the weather only if the
    /// person turned it on and typed a city, and only when `WeatherPolicy` says it is due.
    var onWeather: (() -> Void)?

    /// The page's zoom (its text size), and the window's size in the page's CSS pixels.
    private var zoom: CGFloat { webView?.pageZoom ?? 1 }
    private var pageSize: CGSize? { webView.map { TextZoom.toPage($0.bounds.size, zoom: zoom) } }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        let origin = message.frameInfo.securityOrigin
        let frame = BridgePolicy.checkFrame(isMainFrame: message.frameInfo.isMainFrame, scheme: origin.protocol, host: origin.host,
                                            port: origin.port, isOurWebView: message.webView === webView, worldName: message.world.name)
        guard frame == .accepted, let signal = message.body as? String else { return }
        if signal == "first-frame" { onFirstFrame?() }
        else if signal == "open-settings" { onOpenSettings?() }
        else if signal == "settings-changed" { onSettingsChanged?() }
        else if signal == "feedback" { onFeedback?() }
        else if signal == "weather" { onWeather?() }
        else if case let parsed = Language.parseSignal(signal), parsed.valid { onLanguage?(parsed.code) }
        else if let zoom = TextZoom.parseSignal(signal) { onZoom?(zoom) }
        else if let on = KeepAwake.parseSignal(signal) { onAwake?(on) }
        // The page's rectangles are in its CSS pixels: checked against the window's size at the page's zoom, then put in points.
        else if let size = pageSize, let holes = DragHoles.parseSignal(signal, windowSize: size) { onDragHoles?(holes.map { TextZoom.toPoints($0, zoom: zoom) }) }
        else if let command = BrowserPolicy.parseSignal(signal) { onBrowser?(command) }
        else if let size = pageSize, let pane = BrowserPolicy.parsePane(signal, kind: "browser", windowSize: size) { onPane?("browser", pane.map { TextZoom.toPoints($0, zoom: zoom) }) }
        else if let size = pageSize, let pane = BrowserPolicy.parsePane(signal, kind: "simulator", windowSize: size) { onPane?("simulator", pane.map { TextZoom.toPoints($0, zoom: zoom) }) }
        else if let command = SimulatorPolicy.parseSignal(signal) { onSimulator?(command) }
        else if let op = DictationPolicy.parseSignal(signal) { onDictation?(op) }
    }
}
