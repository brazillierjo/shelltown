// The tools' dock's browser (BrowserPane.swift): what the page may ask of it, what it may load, and what it says back. Pure logic,
// Foundation only, tested by tests/host/unit.
//
// The page is not trusted more than for the drag strip: it may ask to load an address, go back or forward, reload or stop, and say
// where the view lies. Only http and https load at the top. What the web view says back (its address, its title) comes from any web page:
// bounded and cleaned before it reaches the page, which shows it as text only. What a browsed page asks of the person (a dialog, a
// password, a download) is decided here too: a dialog names the page's origin, a password and a download are left to their own browser.
// `clean` uses `ExternalLinkPolicy.isHidden` (NavigationPolicy.swift).
import CoreGraphics
import Foundation

enum BrowserPolicy {
    enum Command: Equatable {
        case open(URL)
        case back, forward, reload, stop
    }

    /// A message longer than this is refused before it is parsed.
    static let maxSignalBytes = 4096
    static let maxURLBytes = 2048
    static let maxTitleCharacters = 300
    /// The data store the browser keeps its sign-ins in, apart from the app's page (which keeps nothing on disk).
    static let storeIdentifier = UUID(uuidString: "5E1C7A0D-B0A5-4E2B-9A61-7D1F0C3B2E48")!

    /// `browser:{"op":"open","url":…}` (or `back`, `forward`, `reload`, `stop`). Nil for anything malformed.
    static func parseSignal(_ signal: String) -> Command? {
        guard signal.utf8.count <= maxSignalBytes else { return nil }
        if signal.hasPrefix("browser:"), let object = json(signal.dropFirst("browser:".count)), let op = object["op"] as? String {
            switch op {
            case "back": return .back
            case "forward": return .forward
            case "reload": return .reload
            case "stop": return .stop
            case "open":
                guard let text = object["url"] as? String, let url = loadable(text) else { return nil }
                return .open(url)
            default: return nil
            }
        }
        return nil
    }

    /// `pane:{"kind":"browser","rect":[x,y,w,h]|null}`: where the view lies (page CSS px, top-left origin), clamped to the window, or
    /// `.some(nil)` to hide it. Nil for anything malformed, another kind or a rectangle outside the window.
    static func parsePane(_ signal: String, kind: String, windowSize: CGSize) -> CGRect?? {
        guard signal.hasPrefix("pane:"), let object = json(signal.dropFirst("pane:".count)), object["kind"] as? String == kind,
              windowSize.width.isFinite, windowSize.height.isFinite, windowSize.width > 0, windowSize.height > 0 else { return nil }
        if object["rect"] is NSNull { return .some(nil) }
        guard let numbers = object["rect"] as? [Any], numbers.count == 4 else { return nil }
        var values = [Double]()
        for number in numbers {
            guard let n = StrictValue.number(number) else { return nil }
            values.append(n)
        }
        guard values[2] > 0, values[3] > 0 else { return nil }
        let rect = CGRect(x: values[0], y: values[1], width: values[2], height: values[3]).intersection(CGRect(origin: .zero, size: windowSize))
        guard !rect.isNull, rect.width >= 40, rect.height >= 40 else { return nil }
        return .some(rect)
    }

    /// An address the browser may load at the top: http or https with a host, at most `maxURLBytes`.
    static func loadable(_ text: String) -> URL? {
        guard text.utf8.count <= maxURLBytes, let url = URL(string: text), isLoadable(url) else { return nil }
        return url
    }

    static func isLoadable(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https", let host = url.host, !host.isEmpty else { return false }
        return url.absoluteString.utf8.count <= maxURLBytes
    }

    /// Why a page could not be shown, as the page names it (one translated line each): nothing answers at the address, its host is
    /// unknown, its certificate is not trusted, plain http was refused, its content process stopped, or another reason.
    enum Failure: String, CaseIterable {
        case connect, host, certificate, insecure, crashed, other
    }

    /// The failure a navigation error (`NSError`'s domain and code) stands for; nil for what is no failure to show: a load the
    /// person or a newer load cancelled, a load this browser refused itself (a download, another scheme: WebKit's "frame load
    /// interrupted").
    static func failure(domain: String, code: Int) -> Failure? {
        if domain == NSURLErrorDomain {
            switch code {
            case NSURLErrorCancelled: return nil
            case NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed: return .host
            case NSURLErrorCannotConnectToHost, NSURLErrorNetworkConnectionLost, NSURLErrorTimedOut, NSURLErrorNotConnectedToInternet,
                 NSURLErrorInternationalRoamingOff, NSURLErrorDataNotAllowed, NSURLErrorCannotLoadFromNetwork: return .connect
            case NSURLErrorAppTransportSecurityRequiresSecureConnection: return .insecure
            case NSURLErrorSecureConnectionFailed, NSURLErrorServerCertificateHasBadDate, NSURLErrorServerCertificateUntrusted,
                 NSURLErrorServerCertificateHasUnknownRoot, NSURLErrorServerCertificateNotYetValid, NSURLErrorClientCertificateRejected,
                 NSURLErrorClientCertificateRequired: return .certificate
            default: return .other
            }
        }
        // WebKitErrorDomain: 102 is a load stopped by a policy decision (ours: a download, a refused address), 204 a plug-in
        // that took the load over.
        if domain == "WebKitErrorDomain", code == 102 || code == 204 { return nil }
        return .other
    }

    /// What the page learns of the browser (`__shelltownHost`): its address and title as bounded text without control or direction
    /// characters, back, forward and loading, and why the last load failed (`failure`, null when it did not).
    static func stateEvent(url: URL?, title: String?, canGoBack: Bool, canGoForward: Bool, loading: Bool, failure: Failure? = nil) -> [String: Any] {
        let address = url.map { isLoadable($0) ? $0.absoluteString : "" } ?? ""
        return ["type": "browser", "url": clean(address, max: maxURLBytes), "title": clean(title ?? "", max: maxTitleCharacters),
                "canGoBack": canGoBack, "canGoForward": canGoForward, "loading": loading,
                "failure": failure.map { $0.rawValue as Any } ?? NSNull()]
    }

    /// Combining marks kept on one base character: a stack taller than this (text that spills over the lines around it) is cut.
    static let maxMarksPerBase = 2

    /// Text without what a reader cannot see or that changes how the rest reads: controls, format characters (bidirectional marks,
    /// zero-width characters, tags), line and paragraph separators, private-use and unassigned code points
    /// (`ExternalLinkPolicy.isHidden`), and no more than `maxMarksPerBase` combining marks on a character. Line feeds are kept when
    /// `keepNewlines`. At most `max` Unicode scalars. The one filter of untrusted text the host shows or hands the page (the
    /// browser's address and title, a browsed page's dialog, a simulator's name, dictated words).
    static func clean(_ text: String, max: Int, keepNewlines: Bool = false, keepJoiners: Bool = false) -> String {
        var kept = String.UnicodeScalarView()
        var count = 0
        var marks = 0
        for scalar in text.unicodeScalars {
            guard count < max else { break }
            if keepNewlines, scalar == "\n" { kept.append(scalar); count += 1; marks = 0; continue }
            // The two joiners spell words in Persian and in Indic scripts and hold an emoji sequence together: words the person
            // dictated keep them; a page's text does not.
            if keepJoiners, scalar.value == 0x200C || scalar.value == 0x200D { kept.append(scalar); count += 1; continue }
            if ExternalLinkPolicy.isHidden(scalar) { continue }
            switch scalar.properties.generalCategory {
            case .nonspacingMark, .enclosingMark:
                marks += 1
                if marks > maxMarksPerBase { continue }
            default:
                marks = 0
            }
            kept.append(scalar)
            count += 1
        }
        return String(kept)
    }

    // MARK: What a browsed page may ask of the person

    /// A line the pane shows under the page: a download it refused, a page that asks for a password (neither is done here), a
    /// page's dialogs answered without a sheet (stopped, past their budget, or asked while the person was not using the page).
    enum Notice: String { case download, password, dialogs }

    /// Whether an HTTP authentication challenge would ask the person to type a password: Basic, Digest, and the default credential
    /// prompt. Those are cancelled (a password is never typed in the pane); any other (Kerberos or NTLM single sign-on, a client
    /// certificate, a server's certificate) keeps WebKit's own handling.
    static func asksForPassword(method: String) -> Bool {
        [NSURLAuthenticationMethodDefault, NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest].contains(method)
    }

    /// The longest message a page's dialog (`alert`, `confirm`, `prompt`) shows, and the longest text its prompt proposes or returns.
    static let maxDialogCharacters = 1000
    /// The most lines a dialog's message shows: a sheet never grows taller than the screen.
    static let maxDialogLines = 12
    /// From this many dialogs since the person last navigated the pane, each sheet offers to stop the pane's dialogs.
    static let dialogsBeforeStop = 3
    /// Past this many dialogs since the person last navigated the pane, no more sheets, as if they had been stopped.
    static let maxDialogsPerNavigation = 20

    /// Whether a browsed page's dialog may take a sheet: only while the person is using that page, the app active, the main window
    /// key with its keys in the browser pane, the pane on screen. Otherwise the dialog is answered at once without a sheet (an
    /// alert returns, a confirm is false, a prompt null): a page cannot take the keyboard from where the person types (a
    /// terminal, Shelltown's page, another app) and have Return hand it what they typed.
    static func dialogMayShow(appActive: Bool, mainWindowKey: Bool, keysInPane: Bool, paneOnScreen: Bool) -> Bool {
        appActive && mainWindowKey && keysInPane && paneOnScreen
    }

    /// Who asks, as the sheet and the notice line name it: `scheme://host[:port]` of the frame's origin, for http and https with a
    /// plain ASCII host only (`_` included: a container's name, `http://web_1:3000`). Nil for anything else (an opaque origin, another
    /// scheme, a host that could pass for something it is not): no sheet. Opening a link elsewhere stays stricter (`ExternalLinkPolicy`).
    static func dialogOrigin(scheme: String, host: String, port: Int) -> String? {
        let scheme = scheme.lowercased()
        guard scheme == "http" || scheme == "https", !host.isEmpty, host.utf8.count <= 253,
              host.unicodeScalars.allSatisfy({ $0.isASCII && (CharacterSet.alphanumerics.contains($0) || ".-_:[]".unicodeScalars.contains($0)) })
        else { return nil }
        return "\(scheme)://\(urlHost(host))" + (port > 0 ? ":\(port)" : "")
    }

    /// A host as an address writes it: an IPv6 one in brackets.
    private static func urlHost(_ host: String) -> String {
        host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
    }

    /// A dialog's text as the sheet shows it: plain text (nothing is ever read as markup) cleaned as `clean` does, line breaks kept,
    /// at most `maxDialogLines` lines and `maxDialogCharacters` Unicode scalars (the unit `clean` caps, so a text of accented or
    /// combined characters that was cut says so too), with an ellipsis when cut.
    static func dialogText(_ text: String) -> String {
        let kept = clean(text, max: maxDialogCharacters + 1, keepNewlines: true)
        var cut = kept.unicodeScalars.count > maxDialogCharacters
        var lines = kept.split(separator: "\n", omittingEmptySubsequences: false)
        if lines.count > maxDialogLines { lines = Array(lines.prefix(maxDialogLines)); cut = true }
        let shown = String(String.UnicodeScalarView(lines.joined(separator: "\n").unicodeScalars.prefix(maxDialogCharacters)))
        return cut ? shown + "…" : shown
    }

    /// The dialogs of the pane since the person last navigated it themselves (the address field, back, forward, reload: never the
    /// page's own navigations, nor a click in it) or pressed "Show Them Again" on the pane's line. From the third, each sheet offers
    /// to stop them; stopped, or past `maxDialogsPerNavigation`, no more sheets for any frame or origin of the pane until then. A
    /// page that loops on `alert`, slowly or with frames of other origins taking turns, can always be stopped, and never holds the
    /// window.
    struct DialogCount {
        private(set) var shown = 0
        private(set) var stopped = false

        /// A dialog asks for a sheet: nil when it gets none (stopped, or past the budget), else whether its sheet offers Stop.
        mutating func opening() -> Bool? {
            guard !stopped, shown < BrowserPolicy.maxDialogsPerNavigation else { return nil }
            shown += 1
            return shown >= BrowserPolicy.dialogsBeforeStop
        }

        mutating func stop() { stopped = true }
        /// The person navigated the pane, or asked to see its dialogs again: the count starts over.
        mutating func reset() { self = DialogCount() }
    }

    /// What the person's own browser opens for a page that asks for a password (HTTP authentication, never typed in this pane):
    /// the page itself, when the challenge comes from the page's own server (its host and port). Nil for any other challenge (a
    /// sub-resource or a frame from elsewhere: cancelled without a word, so a script cannot point the line at a host it chose) and
    /// for anything the pane itself could not load.
    static func passwordPage(page: URL?, scheme: String?, host: String, port: Int) -> URL? {
        guard let page, let scheme = scheme?.lowercased(), scheme == "http" || scheme == "https", !host.isEmpty,
              page.scheme?.lowercased() == scheme, page.host?.lowercased() == host.lowercased(),
              (page.port ?? (scheme == "https" ? 443 : 80)) == port, isLoadable(page) else { return nil }
        return page
    }

    /// The JSON object of a page signal `<prefix>:{…}` at most `maxBytes` long; nil for anything else. Shared by the dock's policies.
    static func signalObject(_ signal: String, prefix: String, maxBytes: Int) -> [String: Any]? {
        guard signal.utf8.count <= maxBytes, signal.hasPrefix(prefix + ":") else { return nil }
        return json(signal.dropFirst(prefix.count + 1))
    }

    private static func json(_ body: Substring) -> [String: Any]? {
        (try? JSONSerialization.jsonObject(with: Data(body.utf8))) as? [String: Any]
    }

}
