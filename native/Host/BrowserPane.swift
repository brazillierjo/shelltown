// The tools' dock's browser: a web view of its own, laid over the rectangle the page keeps for it (web/src/ui/tools/browser.ts), for a
// project's local server, a documentation page or a Claude artifact. Isolated from Shelltown's page: its own configuration and data
// store (the person's sign-ins, claude.ai's included, stay here, apart from the app's page, which keeps nothing on disk), no message
// handler, no script of ours, no custom scheme. Only http and https load at the top; downloads, other schemes and the capture APIs are
// refused; a new window opens in place. What it says back to the page (its address, its title) is untrusted, cleaned by BrowserPolicy.
// A page's `alert`, `confirm` and `prompt` are sheets that name its origin; a refused download and a page that asks for a password
// (never typed here) are a line under the page, with the way to the person's own browser, and so are dialogs answered without a
// sheet, with the way to see them again.
import AppKit
import WebKit

final class BrowserPane: NSObject, WKNavigationDelegate, WKUIDelegate {
    let view: WKWebView
    /// What the window lays over the dock's room: the web view, and the notice line under it when there is one.
    let pane: BrowserPaneView
    /// The state the page shows (`BrowserPolicy.stateEvent`), each time it changes.
    var onState: (([String: Any]) -> Void)?
    /// Opens an address in the person's own browser, through the link prompt that names its host.
    var onOpenElsewhere: ((URL) -> Void)?
    /// The last address asked for at the top: a page that asks for a password opens there in the person's browser.
    private var requestedURL: URL?
    /// The notice under the page, what its button does, and the text it shows.
    private var notice: (kind: BrowserPolicy.Notice, action: NoticeAction?, text: String)?
    /// The dialog sheet up, if any, and the pane's dialogs since the person last navigated it (`BrowserPolicy.DialogCount`).
    private var dialog: NSAlert?
    private var dialogs = BrowserPolicy.DialogCount()
    private var observations = [NSKeyValueObservation]()
    /// Why the last load failed, until a load succeeds; and the address that failed, which Reload tries again (the web view still
    /// holds the page before it).
    private var failure: BrowserPolicy.Failure?
    private var failedURL: URL?
    /// The web content stopped and was reloaded once by itself since the person last navigated or a load (other than that reload)
    /// last finished: a second stop waits for Reload. A page that commits then stops again does not reload for ever.
    private var reloadedAfterCrash = false
    /// That reload itself: its own finish does not count as a load that finished, or a page that stops after each load would
    /// reload for ever.
    private var crashReload: WKNavigation?
    #if SHELLTOWN_TEST_BUILD
    private(set) var refused = [String]()
    /// The dialog sheets shown (origin, text, whether they offered to stop), and the dialogs answered without one.
    private(set) var testDialogs = [[String: Any]]()
    private(set) var testDialogsUnshown = 0
    /// The authentication challenges cancelled without a word (not the page's own server's).
    private(set) var testChallengesSilenced = 0
    #endif

    override init() {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = WKWebsiteDataStore(forIdentifier: BrowserPolicy.storeIdentifier)
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.allowsAirPlayForMediaPlayback = false
        if !WebHost.turnOffCapture(configuration.preferences) {
            configuration.userContentController.addUserScript(WKUserScript(source: WebHost.captureRemoval, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        }
        view = WKWebView(frame: .zero, configuration: configuration)
        view.allowsBackForwardNavigationGestures = true
        view.allowsMagnification = true
        #if SHELLTOWN_TEST_BUILD
        view.isInspectable = true
        #endif
        pane = BrowserPaneView(web: view)
        pane.isHidden = true
        super.init()
        view.navigationDelegate = self
        view.uiDelegate = self
        pane.onOpen = { [weak self] in self?.noticeButtonPressed() }
        pane.onClose = { [weak self] in self?.say(nil) }
        // Each change sends the whole state, built on the main thread.
        observations = [
            view.observe(\.url) { [weak self] _, _ in self?.report() },
            view.observe(\.title) { [weak self] _, _ in self?.report() },
            view.observe(\.canGoBack) { [weak self] _, _ in self?.report() },
            view.observe(\.canGoForward) { [weak self] _, _ in self?.report() },
            view.observe(\.isLoading) { [weak self] _, _ in self?.report() },
        ]
    }

    /// One report per turn of the main loop, whatever changed in it (a navigation changes several things at once), and none that says
    /// what the last one said.
    private func report() {
        guard !reportDue else { return }
        reportDue = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.reportDue = false
            let state = self.state
            let key = "\(state["url"] ?? "")|\(state["title"] ?? "")|\(state["canGoBack"] ?? "")|\(state["canGoForward"] ?? "")|\(state["loading"] ?? "")|\(state["failure"] ?? "")"
            guard key != self.lastReport else { return }
            self.lastReport = key
            self.onState?(state)
        }
    }
    private var reportDue = false
    private var lastReport = ""

    /// The current state, for a page that just loaded.
    var state: [String: Any] {
        BrowserPolicy.stateEvent(url: failure == nil ? view.url : failedURL ?? view.url, title: failure == nil ? view.title : nil, canGoBack: view.canGoBack,
                                 canGoForward: view.canGoForward, loading: view.isLoading, failure: failure)
    }

    func run(_ command: BrowserPolicy.Command) {
        switch command {
        case .open(let url): personNavigates(clearingFailure: true); requestedURL = url; view.load(URLRequest(url: url))
        case .back: personNavigates(clearingFailure: true); view.goBack()
        case .forward: personNavigates(clearingFailure: true); view.goForward()
        // After a failure, the address that failed (the view still holds the page before it); the failure stays said until it loads.
        case .reload:
            personNavigates(clearingFailure: false)
            if failure != nil, let failedURL { view.load(URLRequest(url: failedURL)) } else { view.reload() }
        case .stop: view.stopLoading()
        }
    }

    /// The person asked for a page: a crash after it may be reloaded once again by itself, and a failure of another address no
    /// longer shows (nor stays, if this load is refused by policy and never commits). The notice of the page before goes, and the
    /// dialogs the person stopped may come again.
    private func personNavigates(clearingFailure: Bool) {
        reloadedAfterCrash = false
        crashReload = nil
        say(nil)
        dialogs.reset()
        guard clearingFailure, failure != nil else { return }
        failure = nil
        failedURL = nil
        report()
    }

    // MARK: WKNavigationDelegate

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        if action.shouldPerformDownload { refuseDownload(action.request.url); decisionHandler(.cancel); return }
        // The top only: what loads in a frame of the page (an iframe, a blank frame) is the page's business, under WebKit's own rules.
        if action.targetFrame?.isMainFrame != false, let url = action.request.url, !BrowserPolicy.isLoadable(url), url.absoluteString != "about:blank" {
            refuse(url); decisionHandler(.cancel); return
        }
        if action.targetFrame?.isMainFrame == true, let url = action.request.url, BrowserPolicy.isLoadable(url) { requestedURL = url }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        // What WebKit cannot show would become a download: never. Said for the page itself, not for a frame of it.
        if !response.canShowMIMEType {
            if response.isForMainFrame { refuseDownload(response.response.url) } else { refuse(response.response.url) }
            decisionHandler(.cancel)
            return
        }
        decisionHandler(.allow)
    }

    /// A new page is on its way: what the pane said of the page before goes. Not at commit: a page that asks for a password commits
    /// the server's answer after its challenge was cancelled, and its line must stay.
    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        say(nil)
    }

    /// A page committed: whatever failed before is over.
    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        failure = nil
        failedURL = nil
        report()
    }

    /// HTTP authentication that would ask for a password (`BrowserPolicy.asksForPassword`): the pane is a preview browser, a password
    /// is never typed into it (Shelltown holds none). The challenge is cancelled; when it comes from the page's own server, a line
    /// names the page and says it asks for one, with the way to the person's own browser (any other challenge, a sub-resource's or a
    /// frame's from elsewhere, says nothing). Single sign-on (Kerberos, NTLM), certificates and proxies keep WebKit's own handling.
    func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge,
                 completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let space = challenge.protectionSpace
        guard BrowserPolicy.asksForPassword(method: space.authenticationMethod), !space.isProxy() else {
            completionHandler(.performDefaultHandling, nil)
            return
        }
        completionHandler(.cancelAuthenticationChallenge, nil)
        guard let page = BrowserPolicy.passwordPage(page: requestedURL ?? view.url, scheme: space.protocol, host: space.host, port: space.port),
              let origin = BrowserPolicy.dialogOrigin(scheme: page.scheme ?? "", host: page.host ?? "", port: page.port ?? 0) else {
            #if SHELLTOWN_TEST_BUILD
            testChallengesSilenced += 1
            #endif
            return
        }
        say(.password, action: elsewhere(page), about: origin)
    }

    /// A load finished: a later crash is a new one, reloaded once by itself again.
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if navigation !== crashReload { reloadedAfterCrash = false }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }

    /// The page's web content process stopped (a crash, memory): the view is blank. Reloaded once by itself; a second stop before a
    /// load succeeds is said, and waits for Reload.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if !reloadedAfterCrash, webView.url != nil {
            reloadedAfterCrash = true
            crashReload = webView.reload()
            return
        }
        failure = .crashed
        failedURL = webView.url
        report()
    }

    /// A load that failed for a reason the page shows (`BrowserPolicy.failure`); a cancelled or refused one changes nothing.
    private func failed(_ error: Error) {
        let error = error as NSError
        guard let reason = BrowserPolicy.failure(domain: error.domain, code: error.code) else { return }
        failure = reason
        let failing = (error.userInfo[NSURLErrorFailingURLErrorKey] as? URL)
            ?? (error.userInfo[NSURLErrorFailingURLStringErrorKey] as? String).flatMap(URL.init(string:))
        failedURL = failing.flatMap { BrowserPolicy.isLoadable($0) ? $0 : nil } ?? view.url
        report()
    }

    private func refuse(_ url: URL?) {
        #if SHELLTOWN_TEST_BUILD
        refused.append(String((url?.scheme ?? "?").prefix(16)))
        #endif
    }

    /// A download refused: said under the page, with the way to the person's own browser (the file's address when it is an http
    /// one, else the page's).
    private func refuseDownload(_ url: URL?) {
        refuse(url)
        say(.download, action: elsewhere([url, view.url].compactMap { $0 }.first(where: BrowserPolicy.isLoadable)))
    }

    /// What the notice line's button does: open an address in the person's own browser, or let the pane's dialogs show again.
    private enum NoticeAction { case openElsewhere(URL), showDialogs }

    /// The button that opens `url` in the person's own browser, when the link prompt would open it at all (`ExternalLinkPolicy`,
    /// stricter than the pane: a host such as `web_1` gets the line without a button).
    private func elsewhere(_ url: URL?) -> NoticeAction? {
        guard let url, case .success = ExternalLinkPolicy.evaluate(url) else { return nil }
        return .openElsewhere(url)
    }

    /// The notice under the page (nil: none), what its button does (nil: no button), and the origin the line names first when it
    /// says something of a given server.
    private func say(_ kind: BrowserPolicy.Notice?, action: NoticeAction? = nil, about origin: String? = nil) {
        notice = kind.map { ($0, action, (origin.map { "\($0) · " } ?? "") + L("browser.notice.\($0.rawValue)")) }
        let title: String?
        switch action {
        case .openElsewhere?: title = L("browser.notice.open")
        case .showDialogs?: title = L("browser.notice.showDialogs")
        case nil: title = nil
        }
        pane.show(notice: notice?.text, action: title)
    }

    /// The person pressed the line's button (a native click in the pane, which a page cannot make): the address in their own
    /// browser, through the link prompt; or the pane's dialogs again, with the keys in the page they mean to use.
    private func noticeButtonPressed() {
        switch notice?.action {
        case .openElsewhere(let url)?: onOpenElsewhere?(url)
        case .showDialogs?:
            dialogs.reset()
            say(nil)
            view.window?.makeFirstResponder(view)
        case nil: break
        }
    }

    #if SHELLTOWN_TEST_BUILD
    /// What the pane says under the page, for a trial; and its button, pressed as the person would.
    var testNotice: [String: Any] {
        guard let notice else { return [:] }
        var url = "", action = ""
        switch notice.action {
        case .openElsewhere(let address)?: url = address.absoluteString; action = "open"
        case .showDialogs?: action = "showDialogs"
        case nil: break
        }
        return ["kind": notice.kind.rawValue, "url": url, "action": action, "text": notice.text]
    }

    func testOpenNotice() { pane.onOpen?() }

    /// Ticks "Stop this page's dialogs" on the sheet up; false when it offers none.
    func testStopDialogs() -> Bool {
        guard let box = dialog?.suppressionButton, dialog?.showsSuppressionButton == true else { return false }
        box.state = .on
        return true
    }
    #endif

    // MARK: WKUIDelegate

    /// `target="_blank"` and `window.open`: in place, never a window of its own.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = action.request.url, BrowserPolicy.isLoadable(url) { webView.load(action.request) } else { refuse(action.request.url) }
        return nil
    }

    /// No camera, no microphone, no screen: the app never asks macOS for them on a web page's behalf.
    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
        decisionHandler(.deny)
    }

    // MARK: A page's dialogs

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping () -> Void) {
        ask(.alert, message: message, frame: frame) { _, _ in completionHandler() }
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping (Bool) -> Void) {
        ask(.confirm, message: message, frame: frame) { ok, _ in completionHandler(ok) }
    }

    func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping (String?) -> Void) {
        ask(.prompt(defaultText), message: prompt, frame: frame) { ok, text in completionHandler(ok ? text ?? "" : nil) }
    }

    private enum DialogKind { case alert, confirm, prompt(String?) }

    /// A sheet on the app's window that names the page's origin and shows its text as plain, bounded text. No sheet (an alert just
    /// returns, a confirm is false, a prompt null) unless the person is using the page (`BrowserPolicy.dialogMayShow`: the app
    /// active, the main window key, its keys in this web view), for an origin that cannot be named, once the pane's dialogs are
    /// stopped or past their budget, or while another dialog of the pane is up; a dialog answered so is said in the line under the
    /// page, with "Show Them Again". From the third since the person last navigated the pane, the sheet offers to stop them all
    /// (`BrowserPolicy.DialogCount`).
    private func ask(_ kind: DialogKind, message: String, frame: WKFrameInfo, answer: @escaping (Bool, String?) -> Void) {
        let origin = frame.securityOrigin
        guard dialog == nil, let window = pane.window,
              BrowserPolicy.dialogMayShow(appActive: KeyState.appActive, mainWindowKey: KeyState.keyWindow === window,
                                          keysInPane: (window.firstResponder as? NSView)?.isDescendant(of: view) == true,
                                          paneOnScreen: !pane.isHidden && window.isVisible && !window.isMiniaturized),
              let from = BrowserPolicy.dialogOrigin(scheme: origin.protocol, host: origin.host, port: origin.port),
              let offersStop = dialogs.opening() else {
            #if SHELLTOWN_TEST_BUILD
            testDialogsUnshown += 1
            #endif
            // Never silent: a dev app's `confirm` that returns false says why, and the person can see the dialogs again.
            say(.dialogs, action: .showDialogs)
            answer(false, nil)
            return
        }
        let alert = NSAlert()
        alert.messageText = String(format: L("browser.dialog.title"), from)
        alert.informativeText = BrowserPolicy.dialogText(message)
        // A web page's sheet, never one of the app's: a globe, not the app's icon.
        alert.icon = NSImage(systemSymbolName: "globe", accessibilityDescription: nil)
        alert.addButton(withTitle: L("browser.dialog.ok"))
        var field: NSTextField?
        switch kind {
        case .alert: break
        case .confirm: alert.addButton(withTitle: L("browser.dialog.cancel"))
        case .prompt(let proposed):
            alert.addButton(withTitle: L("browser.dialog.cancel"))
            let input = NSTextField(string: BrowserPolicy.clean(proposed ?? "", max: BrowserPolicy.maxDialogCharacters))
            input.frame = NSRect(x: 0, y: 0, width: 320, height: 22)
            alert.accessoryView = input
            field = input
        }
        alert.showsSuppressionButton = offersStop
        alert.suppressionButton?.title = L("browser.dialog.stop")
        dialog = alert
        #if SHELLTOWN_TEST_BUILD
        testDialogs.append(["origin": from, "text": alert.informativeText, "offersStop": offersStop])
        #endif
        alert.beginSheetModal(for: window) { [weak self] response in
            self?.dialog = nil
            if offersStop, alert.suppressionButton?.state == .on { self?.dialogs.stop() }
            let ok = response == .alertFirstButtonReturn
            answer(ok, ok ? field.map { BrowserPolicy.clean($0.stringValue, max: BrowserPolicy.maxDialogCharacters) } : nil)
        }
        if let field { alert.window.makeFirstResponder(field) }
    }

    /// A file picked for an upload: the person's own choice, in the system's panel.
    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.canChooseFiles = true
        guard let window = webView.window else { completionHandler(nil); return }
        panel.beginSheetModal(for: window) { answer in completionHandler(answer == .OK ? panel.urls : nil) }
    }
}

/// The browser's place in the window: the web view, and under it, when the pane has something to say (a download refused, a page that
/// asks for a password), one line with the way to the person's own browser and a button that closes it. Drawn by the host: nothing of
/// it is the page's, and a click on it is no input of Shelltown's page (it lies in a pane, `MainWindowController.inPane`).
final class BrowserPaneView: NSView {
    static let lineHeight: CGFloat = 30
    var onOpen: (() -> Void)?
    var onClose: (() -> Void)?

    private let web: NSView
    private let line = NSView()
    private let label = NSTextField(labelWithString: "")
    private let open = NSButton(title: "", target: nil, action: nil)
    private let close = NSButton(title: "", target: nil, action: nil)

    init(web: NSView) {
        self.web = web
        super.init(frame: .zero)
        addSubview(web)
        line.wantsLayer = true
        line.layer?.backgroundColor = NSColor(white: 0.13, alpha: 1).cgColor
        line.isHidden = true
        label.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
        label.textColor = .secondaryLabelColor
        label.lineBreakMode = .byTruncatingTail
        label.maximumNumberOfLines = 1
        open.bezelStyle = .rounded
        open.controlSize = .small
        open.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
        open.target = self
        open.action = #selector(openPressed)
        close.isBordered = false
        close.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: L("browser.notice.close"))
        close.imagePosition = .imageOnly
        close.contentTintColor = .secondaryLabelColor
        close.target = self
        close.action = #selector(closePressed)
        for view in [label, open, close] { line.addSubview(view) }
        addSubview(line)
    }

    required init?(coder: NSCoder) { nil }

    /// One line under the page (nil: none), with a button when there is somewhere else to open it.
    func show(notice: String?, action: String?) {
        line.isHidden = notice == nil
        label.stringValue = notice ?? ""
        label.toolTip = notice
        open.title = action ?? ""
        open.isHidden = action == nil
        open.sizeToFit()
        place()
    }

    override func resizeSubviews(withOldSize oldSize: NSSize) { place() }

    private func place() {
        let shown = !line.isHidden
        let height = shown ? min(Self.lineHeight, bounds.height) : 0
        web.frame = NSRect(x: 0, y: height, width: bounds.width, height: bounds.height - height)
        guard shown else { return }
        line.frame = NSRect(x: 0, y: 0, width: bounds.width, height: height)
        let side: CGFloat = 20
        close.frame = NSRect(x: bounds.width - side - 6, y: (height - side) / 2, width: side, height: side)
        var right = close.frame.minX - 6
        if !open.isHidden {
            let size = open.frame.size
            open.frame = NSRect(x: right - size.width, y: (height - size.height) / 2, width: size.width, height: size.height)
            right = open.frame.minX - 8
        }
        let labelHeight = label.intrinsicContentSize.height
        label.frame = NSRect(x: 10, y: (height - labelHeight) / 2, width: max(0, right - 10), height: labelHeight)
    }

    @objc private func openPressed() { onOpen?() }
    @objc private func closePressed() { onClose?() }
}
