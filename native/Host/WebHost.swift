// The web view and its rules: signed local content only, closed navigation, permissions refused.
import AppKit
import WebKit

/// Web view that lets only local image files be dragged in (DropPolicy: the page attaches them to a hosted Claude Code), with a
/// context menu reduced to editing.
final class ShelltownWebView: WKWebView {
    #if SHELLTOWN_TEST_BUILD
    /// Test witness: with the lock lifted, does any dragged file actually reach the page?
    var acceptsFileDrops = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_ACCEPT_DROPS"] == "1"
    #else
    var acceptsFileDrops = false
    #endif

    /// Only file URLs are ever registered: text, links and anything else another app drags are never taken.
    override func registerForDraggedTypes(_ newTypes: [NSPasteboard.PasteboardType]) {
        super.registerForDraggedTypes(acceptsFileDrops ? newTypes : [.fileURL])
    }

    /// The drag is made of local image files and nothing else (every pasteboard item is one of them).
    private func allowed(_ sender: NSDraggingInfo) -> Bool {
        if acceptsFileDrops { return true }
        let board = sender.draggingPasteboard
        let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        return urls.count == (board.pasteboardItems?.count ?? 0) && DropPolicy.accepts(urls)
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        allowed(sender) ? super.draggingEntered(sender) : []
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        allowed(sender) ? super.draggingUpdated(sender) : []
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        allowed(sender) ? super.performDragOperation(sender) : false
    }

    #if SHELLTOWN_TEST_BUILD
    private(set) var testLastMenu: [String: [String]] = ["before": [], "after": []]
    #endif

    /// Text the input system inserts (dictation, an input method, the Character Viewer, accessibility typing): AppKit hands it to the
    /// web view as an `NSTextInputClient`, which WebKit does not declare publicly. Seen here (`NativeInput`), then passed on unchanged.
    var onInsertedText: (() -> Void)?

    private typealias Insert = @convention(c) (AnyObject, Selector, AnyObject, NSRange) -> Void
    private static let insertSelector = NSSelectorFromString("insertText:replacementRange:")
    /// WebKit's own implementation, looked up once; should a WebKit drop it, the text still goes in through `insertText:`.
    private static let inheritedInsert: Insert? = WKWebView.instancesRespond(to: insertSelector)
        ? unsafeBitCast(class_getMethodImplementation(WKWebView.self, insertSelector), to: Insert.self) : nil

    @objc(insertText:replacementRange:)
    func insertTextFromInputSystem(_ string: AnyObject, replacementRange: NSRange) {
        onInsertedText?()
        if let inherited = Self.inheritedInsert {
            inherited(self, Self.insertSelector, string, replacementRange)
        } else {
            super.insertText(string)
        }
    }

    #if SHELLTOWN_TEST_BUILD
    /// Test command `insert-text`: the call the input system makes, dispatched by its selector as AppKit does.
    func testInsertText(_ text: String) {
        unsafeBitCast(method(for: Self.insertSelector), to: Insert.self)(self, Self.insertSelector, text as NSString, NSRange(location: NSNotFound, length: 0))
    }
    #endif

    /// No Reload, Back, Open Link, Download or Inspect: only the editing commands remain.
    override func willOpenMenu(_ menu: NSMenu, with event: NSEvent) {
        #if SHELLTOWN_TEST_BUILD
        testLastMenu["before"] = menu.items.map { $0.identifier?.rawValue ?? ($0.isSeparatorItem ? "-" : $0.title) }
        #endif
        let kept = Set(["WKMenuItemIdentifierCopy", "WKMenuItemIdentifierCut", "WKMenuItemIdentifierPaste",
                        "WKMenuItemIdentifierSelectAll", "WKMenuItemIdentifierLookUp"])
        for item in menu.items where !item.isSeparatorItem {
            #if SHELLTOWN_TEST_BUILD
            if item.identifier?.rawValue == "WKMenuItemIdentifierInspectElement" { continue }
            #endif
            if let id = item.identifier?.rawValue, kept.contains(id) { continue }
            menu.removeItem(item)
        }
        while let first = menu.items.first, first.isSeparatorItem { menu.removeItem(first) }
        while let last = menu.items.last, last.isSeparatorItem { menu.removeItem(last) }
        #if SHELLTOWN_TEST_BUILD
        testLastMenu["after"] = menu.items.map { $0.identifier?.rawValue ?? ($0.isSeparatorItem ? "-" : $0.title) }
        #endif
        super.willOpenMenu(menu, with: event)
    }
}

final class WebHost: NSObject, WKNavigationDelegate, WKUIDelegate {
    let webView: ShelltownWebView
    let bridge = Bridge()
    let signals = HostSignals()
    let links = ExternalLinkPresenter()
    private let schemeHandler: SchemeHandler
    private var crashTimes = [CFTimeInterval]()
    private static let crashWindow: CFTimeInterval = 60
    private static let crashLimit = 3
    private static let crashCooldown: TimeInterval = 30

    /// A page is starting (first load or reload after a crash).
    var onPageWillLoad: (() -> Void)?
    /// The new document replaces the old one: only from then on can the new page receive anything.
    var onPageDidCommit: (() -> Void)?

    #if SHELLTOWN_TEST_BUILD
    private(set) var refusedNavigations = [String]()
    private(set) var mediaRequestsDenied = 0
    private(set) var jsDialogsSuppressed = 0
    private(set) var pageLoads = 0
    private(set) var webContentCrashes = 0
    private(set) var panelFrame: WKFrameInfo?
    private(set) var unlocked120Hz = false
    #endif

    /// Bridge world. The page has no access to it: it talks to it through a MessagePort that it hands over once at opening.
    static let bridgeWorld = WKContentWorld.world(name: BridgePolicy.worldName)

    /// Runs at the very start of the document, in the main frame only, before any script of the page.
    /// Another frame cannot pass itself off as the page: event.source would be its own window.
    private static let bridgeRelay = """
    (() => {
      const handlers = window.webkit.messageHandlers;
      let connected = false;
      window.addEventListener('message', (event) => {
        if (connected || event.source !== window || event.data !== 'shelltown-bridge' || event.ports.length !== 1) return;
        connected = true;
        event.ports[0].onmessage = (incoming) => {
          const data = incoming.data;
          if (typeof data === 'string') handlers.shelltown.postMessage(data);
          else if (data !== null && typeof data === 'object' && data.signal === 'first-frame') handlers.shelltownHost.postMessage('first-frame');
          else if (data !== null && typeof data === 'object' && data.signal === 'open-settings') handlers.shelltownHost.postMessage('open-settings');
          else if (data !== null && typeof data === 'object' && data.signal === 'settings-changed') handlers.shelltownHost.postMessage('settings-changed');
          else if (data !== null && typeof data === 'object' && data.signal === 'feedback') handlers.shelltownHost.postMessage('feedback');
          else if (data !== null && typeof data === 'object' && data.signal === 'lang' && typeof data.lang === 'string') handlers.shelltownHost.postMessage('lang:' + data.lang);
          else if (data !== null && typeof data === 'object' && data.signal === 'holes' && Array.isArray(data.rects)) handlers.shelltownHost.postMessage('holes:' + JSON.stringify(data.rects));
          else if (data !== null && typeof data === 'object' && data.signal === 'zoom' && Number.isInteger(data.percent)) handlers.shelltownHost.postMessage('zoom:' + String(data.percent));
          else if (data !== null && typeof data === 'object' && data.signal === 'awake' && typeof data.on === 'boolean') handlers.shelltownHost.postMessage(data.on ? 'awake:1' : 'awake:0');
          else if (data !== null && typeof data === 'object' && data.signal === 'browser' && typeof data.op === 'string') handlers.shelltownHost.postMessage('browser:' + JSON.stringify({ op: data.op, url: typeof data.url === 'string' ? data.url : null }));
          else if (data !== null && typeof data === 'object' && data.signal === 'pane' && typeof data.kind === 'string' && (data.rect === null || Array.isArray(data.rect))) handlers.shelltownHost.postMessage('pane:' + JSON.stringify({ kind: data.kind, rect: data.rect }));
          else if (data !== null && typeof data === 'object' && data.signal === 'simulator' && typeof data.op === 'string') handlers.shelltownHost.postMessage('simulator:' + JSON.stringify({ op: data.op, udid: typeof data.udid === 'string' ? data.udid : null }));
          else if (data !== null && typeof data === 'object' && data.signal === 'dictation' && typeof data.op === 'string') handlers.shelltownHost.postMessage('dictation:' + JSON.stringify({ op: data.op, pane: typeof data.pane === 'string' ? data.pane : null, locale: typeof data.locale === 'string' ? data.locale : null }));
          else if (data !== null && typeof data === 'object' && data.signal === 'weather') handlers.shelltownHost.postMessage('weather');
        };
      });
    })();
    """

    override init() {
        let root = Bundle.main.resourceURL!.appendingPathComponent("web", isDirectory: true).path
        schemeHandler = SchemeHandler(rootPath: root)

        let configuration = WKWebViewConfiguration()
        // No page data on disk: the state lives in the engine.
        configuration.websiteDataStore = .nonPersistent()
        configuration.setURLSchemeHandler(schemeHandler, forURLScheme: ResourcePolicy.scheme)
        configuration.userContentController.add(bridge, contentWorld: Self.bridgeWorld, name: "shelltown")
        configuration.userContentController.add(signals, contentWorld: Self.bridgeWorld, name: "shelltownHost")
        configuration.userContentController.addUserScript(
            WKUserScript(source: Self.bridgeRelay, injectionTime: .atDocumentStart, forMainFrameOnly: true, in: Self.bridgeWorld))
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.allowsAirPlayForMediaPlayback = false
        // No request to a reputation service: nothing leaves the machine.
        configuration.preferences.isFraudulentWebsiteWarningEnabled = false
        if !Self.turnOffCapture(configuration.preferences) {
            // Fail closed: a WebKit without these switches still loses the APIs, through a script that runs before the page's own.
            hostLog.fault("a capture switch is missing: the capture APIs are removed by script")
            configuration.userContentController.addUserScript(
                WKUserScript(source: Self.captureRemoval, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        }
        // Decision 0006: WKWebView's 120 Hz does not reach the display. The preference stays off unless explicitly requested.
        let unlocked = UserDefaults.standard.bool(forKey: Private120Hz.defaultsKey) && Private120Hz.apply(to: configuration.preferences)
        #if SHELLTOWN_TEST_BUILD
        configuration.userContentController.addUserScript(TestProbe.script)
        #endif

        webView = ShelltownWebView(frame: .zero, configuration: configuration)
        webView.allowsBackForwardNavigationGestures = false
        webView.allowsMagnification = false
        webView.allowsLinkPreview = false
        webView.underPageBackgroundColor = SceneColor.background
        #if SHELLTOWN_TEST_BUILD
        webView.isInspectable = true
        #else
        webView.isInspectable = false
        #endif
        super.init()
        #if SHELLTOWN_TEST_BUILD
        unlocked120Hz = unlocked
        #else
        _ = unlocked
        #endif
        webView.navigationDelegate = self
        webView.uiDelegate = self
        bridge.webView = webView
        signals.webView = webView
    }

    /// The page captures nothing, in any frame: no `navigator.mediaDevices` (getUserMedia, getDisplayMedia) and no speech recognition.
    /// The host carries the microphone entitlement for the CLIs the engine starts (their own dictation), and WebKit asks macOS for the
    /// microphone before it asks `requestMediaCapturePermissionFor` below: an API left in a frame would raise that prompt in this app's
    /// name. The switches are private (WKPreferencesPrivate.h), resolved at run time, and apply to every frame of the page; the end-to-end
    /// test fails if the APIs come back. Returns false if one is missing (the caller then removes the APIs by script).
    static func turnOffCapture(_ preferences: WKPreferences) -> Bool {
        ["_setMediaDevicesEnabled:", "_setSpeechRecognitionEnabled:"].map { setPrivate($0, false, on: preferences) }.allSatisfy { $0 }
    }

    static let captureRemoval = """
    for (const [owner, name] of [[Navigator.prototype, 'mediaDevices'], [window, 'webkitSpeechRecognition'], [window, 'SpeechRecognition']]) {
      try { delete owner[name]; } catch {}
    }
    """

    /// Calls a private Boolean setter (`-_setSomething:(BOOL)`) when the object has it. Returns false when it does not.
    private static func setPrivate(_ name: String, _ value: Bool, on object: NSObject) -> Bool {
        let selector = NSSelectorFromString(name)
        guard object.responds(to: selector) else { return false }
        typealias Setter = @convention(c) (AnyObject, Selector, Bool) -> Void
        unsafeBitCast(object.method(for: selector), to: Setter.self)(object, selector, value)
        return true
    }

    var refusedResourceCount: Int { schemeHandler.refusedCount }

    #if SHELLTOWN_TEST_BUILD
    var testRequests: [[String: String]] { schemeHandler.testRequests }
    var testRefusals: [String] { schemeHandler.testRefusals }

    /// Off-screen trial (test command `offscreen`): WebKit stops painting a page whose window is occluded. Its own switch for that is
    /// not public; the test build flips it when the web view has it, and says whether it did.
    func testSetOcclusionDetection(_ enabled: Bool) -> Bool {
        guard Self.setPrivate("_setWindowOcclusionDetectionEnabled:", enabled, on: webView) else { return false }
        // The switch is only read when the view's state is computed again: hiding and showing the view does that.
        webView.isHidden = true
        webView.isHidden = false
        return true
    }
    #endif

    func load() {
        var url = Product.startURL
        #if SHELLTOWN_TEST_BUILD
        if let motion = MotionPreference.testOverride, motion == "full" || motion == "reduced" {
            url = URL(string: url.absoluteString + "?motion=\(motion)") ?? url
        }
        #endif
        webView.load(URLRequest(url: url))
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        onPageWillLoad?()
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        onPageDidCommit?()
    }

    // MARK: Navigation

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        if action.shouldPerformDownload {
            decisionHandler(.cancel)
            return
        }
        let userActivated = action.navigationType == .linkActivated
        let isMainFrame = action.targetFrame?.isMainFrame
        switch NavigationPolicy.decide(url: action.request.url, isMainFrame: isMainFrame, userActivated: userActivated) {
        case .allow:
            #if SHELLTOWN_TEST_BUILD
            if isMainFrame == false { panelFrame = action.targetFrame }
            #endif
            decisionHandler(.allow)
        case .askExternal:
            decisionHandler(.cancel)
            if let url = action.request.url { links.request(url) }
        case .refuse:
            hostLog.notice("navigation refused")
            #if SHELLTOWN_TEST_BUILD
            refusedNavigations.append(action.request.url?.scheme ?? "(no scheme)")
            #endif
            decisionHandler(.cancel)
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        decisionHandler(response.canShowMIMEType ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge,
                 completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        completionHandler(.cancelAuthenticationChallenge, nil)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        #if SHELLTOWN_TEST_BUILD
        pageLoads += 1
        #endif
    }

    /// The page process crashed: we reload, unless it crash-loops.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        #if SHELLTOWN_TEST_BUILD
        webContentCrashes += 1
        #endif
        hostLog.error("page process terminated")
        let now = CACurrentMediaTime()
        crashTimes = crashTimes.filter { now - $0 < Self.crashWindow } + [now]
        if crashTimes.count > Self.crashLimit {
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.crashCooldown) { [weak self] in self?.load() }
        } else {
            load()
        }
    }

    // MARK: Windows, dialogs, permissions

    /// No new web window: window.open and target=_blank go through the explicit confirmation.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction,
                 windowFeatures: WKWindowFeatures) -> WKWebView? {
        if NavigationPolicy.decide(url: action.request.url, isMainFrame: nil, userActivated: false) == .askExternal,
           let url = action.request.url {
            links.request(url)
        } else {
            #if SHELLTOWN_TEST_BUILD
            refusedNavigations.append(action.request.url?.scheme ?? "(no scheme)")
            #endif
        }
        return nil
    }

    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo,
                 type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
        #if SHELLTOWN_TEST_BUILD
        mediaRequestsDenied += 1
        #endif
        decisionHandler(.deny)
    }

    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping ([URL]?) -> Void) {
        completionHandler(nil)
    }

    // A page opens no native dialog: it has its own interface.
    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping () -> Void) {
        #if SHELLTOWN_TEST_BUILD
        jsDialogsSuppressed += 1
        #endif
        completionHandler()
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping (Bool) -> Void) {
        #if SHELLTOWN_TEST_BUILD
        jsDialogsSuppressed += 1
        #endif
        completionHandler(false)
    }

    func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping (String?) -> Void) {
        #if SHELLTOWN_TEST_BUILD
        jsDialogsSuppressed += 1
        #endif
        completionHandler(nil)
    }
}
