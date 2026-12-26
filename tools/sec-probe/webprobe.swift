// What can a `sandbox` iframe do in WKWebView? Is the bridge visible from it?
// Off-screen window, no activation. The result goes to standard output as JSON lines.
// No network request succeeds: the navigation policy and the CSP are precisely what is being tested.
import AppKit
import WebKit

let scheme = "shelltown-probe"

let mainCSP = "default-src 'none'; script-src 'self'; style-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; trusted-types 'none'"
let frameCSP = "default-src 'none'; script-src shelltown-probe://app/frame.js; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; trusted-types 'none'"

let pages: [String: (String, String, String?)] = [
    "/index.html": ("text/html", """
    <!doctype html><meta charset=utf-8><title>probe</title>
    <script src="/main.js"></script>
    <iframe id=f sandbox="allow-scripts" src="/frame.html"></iframe>
    <iframe id=t sandbox="allow-scripts" src="/witness.html"></iframe>
    """, mainCSP),
    "/main.js": ("text/javascript", """
    const send = (o) => window.webkit.messageHandlers.bridge.postMessage(o);
    const t = (name, fn) => { try { const v = fn(); send({who:'main', name, result: String(v)}); } catch (e) { send({who:'main', name, error: String(e.name)}); } };
    send({who:'main', name:'bridge_page', result: typeof window.webkit?.messageHandlers?.bridge});
    send({who:'main', name:'isolated_world_bridge_seen_from_page', result: typeof window.webkit?.messageHandlers?.isole});
    t('eval', () => eval('1+1'));
    t('function', () => new Function('return 1')());
    t('innerHTML', () => { const d = document.createElement('div'); d.innerHTML = '<b>x</b>'; return d.childElementCount; });
    t('textContent', () => { const d = document.createElement('div'); d.textContent = '<b>x</b>'; return d.childElementCount; });
    t('DOMParser', () => new DOMParser().parseFromString('<b>x</b>', 'text/html').body.childElementCount);
    addEventListener('securitypolicyviolation', (e) => send({who:'main', name:'csp', result: e.effectiveDirective + ' ' + e.blockedURI}));
    addEventListener('message', (e) => send({who:'main', name:'postMessage_received', result: 'origin=' + e.origin + ' source_iframe=' + (e.source === document.getElementById('f')?.contentWindow) + ' data=' + JSON.stringify(e.data)}));
    """, nil),
    "/frame.html": ("text/html", "<!doctype html><meta charset=utf-8><body><div id=x>iframe</div><script src=\"shelltown-probe://app/frame.js\"></script>", frameCSP),
    "/witness.html": ("text/html", "<!doctype html><meta charset=utf-8><body><div id=x>witness</div><script src=\"shelltown-probe://app/frame.js\"></script>", nil),
    "/frame.js": ("text/javascript", """
    const frame = document.getElementById('x').textContent;
    const network = NET;
    const up = (name, result) => parent.postMessage({frame, name, result: String(result)}, '*');
    addEventListener('securitypolicyviolation', (e) => up('csp', e.effectiveDirective + ' ' + e.blockedURI));
    const t = async (name, fn) => { try { up(name, await fn()); } catch (e) { up(name, 'ERROR ' + e.name); } };
    up('origin', self.origin);
    up('bridge_seen_from_iframe', typeof window.webkit?.messageHandlers?.bridge);
    up('isolated_bridge_seen_from_iframe', typeof window.webkit?.messageHandlers?.isole);
    t('bridge_send', () => { window.webkit.messageHandlers.bridge.postMessage({who:'iframe', name:'direct_send_via_bridge', result:'reaches native'}); return 'sent'; });
    t('parent_document', () => parent.document.title);
    t('top_location_read', () => top.location.href);
    t('top_location_write', () => { top.location.href = network + '/top-' + frame; return 'attempted'; });
    t('window_open', () => { const w = window.open(network + '/popup-' + frame); return w === null ? 'null' : 'window'; });
    t('fetch_app_resource', async () => (await fetch('shelltown-probe://app/secret.txt')).status);
    t('fetch_network', async () => (await fetch(network + '/fetch-' + frame, {mode:'no-cors'})).type);
    t('xhr_network', () => new Promise((ok, ko) => { const x = new XMLHttpRequest(); x.open('GET', network + '/xhr-' + frame); x.onload = () => ok(x.status); x.onerror = () => ko(new TypeError('blocked')); x.send(); }));
    t('websocket', () => new Promise((ok, ko) => { const w = new WebSocket(network.replace('http','ws') + '/ws-' + frame); w.onopen = () => ok('open'); w.onerror = () => ko(new TypeError('blocked')); }));
    t('beacon', () => navigator.sendBeacon(network + '/beacon-' + frame, 'x'));
    t('remote_image', () => new Promise((ok) => { const i = new Image(); i.onload = () => ok('loaded'); i.onerror = () => ok('blocked'); i.src = network + '/image-' + frame + '.png'; }));
    t('file_image', () => new Promise((ok) => { const i = new Image(); i.onload = () => ok('loaded'); i.onerror = () => ok('blocked'); i.src = 'file:///System/Library/CoreServices/DefaultDesktop.heic'; }));
    t('eval', () => eval('1+1'));
    t('innerHTML', () => { document.getElementById('x').innerHTML = '<img src=x onerror=1>'; return 'written'; });
    t('cookie', () => { document.cookie = 'a=1'; return document.cookie; });
    t('localStorage', () => localStorage.length);
    t('clipboard_write', async () => { await navigator.clipboard.writeText('trap'); return 'written'; });
    t('clipboard_read', async () => await navigator.clipboard.readText());
    t('form_submit', () => { const f = document.createElement('form'); f.action = network + '/form-' + frame; document.body.append(f); f.submit(); return 'attempted'; });
    t('link_click', () => { const a = document.createElement('a'); a.href = network + '/link-' + frame; a.target = '_top'; document.body.append(a); a.click(); return 'attempted'; });
    t('link_javascript', () => { const a = document.createElement('a'); a.href = 'javascript:parent.postMessage({name:"js",result:"executed"},"*")'; document.body.append(a); a.click(); return 'attempted'; });
    t('external_scheme', () => { location.href = 'x-apple.systempreferences:com.apple.preference.security'; return 'attempted'; });
    t('webgpu', () => typeof navigator.gpu);
    """, nil),
    "/secret.txt": ("text/plain", "internal resource", nil),
]

func emit(_ o: [String: Any]) {
    if let d = try? JSONSerialization.data(withJSONObject: o, options: [.sortedKeys]), let s = String(data: d, encoding: .utf8) { print(s); fflush(stdout) }
}

final class Handler: NSObject, WKURLSchemeHandler, WKScriptMessageHandler, WKNavigationDelegate, WKUIDelegate {
    func webView(_ w: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!
        emit(["k": "scheme_request", "path": url.path, "origin": task.request.value(forHTTPHeaderField: "Origin") ?? "-"])
        let page = pages[url.path] ?? ("text/plain", "missing", nil)
        var headers = ["Content-Type": page.0]
        if let csp = page.2 { headers["Content-Security-Policy"] = csp }
        let r = HTTPURLResponse(url: url, statusCode: pages[url.path] == nil ? 404 : 200, httpVersion: "HTTP/1.1", headerFields: headers)!
        task.didReceive(r)
        task.didReceive(Data(page.1.replacingOccurrences(of: "NET", with: "'" + (ProcessInfo.processInfo.environment["SONDE_NET"] ?? "http://127.0.0.1:9") + "'").utf8))
        task.didFinish()
    }
    func webView(_ w: WKWebView, stop task: WKURLSchemeTask) {}

    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        var o: [String: Any] = ["k": "bridge", "channel": m.name, "main": m.frameInfo.isMainFrame,
                                "protocol": m.frameInfo.securityOrigin.protocol, "host": m.frameInfo.securityOrigin.host]
        if let b = m.body as? [String: Any] { for (k, v) in b { o[k] = "\(v)" } }
        emit(o)
    }
    func webView(_ w: WKWebView, decidePolicyFor a: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let u = a.request.url?.absoluteString ?? "?"
        let ok = u.hasPrefix("shelltown-probe://app/") || u == "about:blank"
        emit(["k": "navigation", "url": u, "main_frame": a.targetFrame?.isMainFrame as Any? ?? "new", "allowed": ok])
        decisionHandler(ok ? .allow : .cancel)
    }
    func webView(_ w: WKWebView, createWebViewWith c: WKWebViewConfiguration, for a: WKNavigationAction, windowFeatures f: WKWindowFeatures) -> WKWebView? {
        emit(["k": "window_requested", "url": a.request.url?.absoluteString ?? "?"])
        return nil
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let h = Handler()
let cfg = WKWebViewConfiguration()
cfg.setURLSchemeHandler(h, forURLScheme: scheme)
cfg.userContentController.add(h, name: "bridge")
// Variant: the bridge in an isolated world, with a script reserved for the main frame.
cfg.userContentController.add(h, contentWorld: .world(name: "shelltown"), name: "isole")
cfg.userContentController.addUserScript(WKUserScript(source: "window.webkit.messageHandlers.isole.postMessage({who:'isolated_world_main_frame', name:'isolated_bridge', result:'ok'});", injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: .world(name: "shelltown")))
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 300), configuration: cfg)
web.navigationDelegate = h
web.uiDelegate = h
let win = NSWindow(contentRect: NSRect(x: -3000, y: -3000, width: 400, height: 300), styleMask: [.borderless], backing: .buffered, defer: false)
win.contentView = web
win.orderBack(nil)
web.load(URLRequest(url: URL(string: "shelltown-probe://app/index.html")!))
DispatchQueue.main.asyncAfter(deadline: .now() + 5) { exit(0) }
app.run()
