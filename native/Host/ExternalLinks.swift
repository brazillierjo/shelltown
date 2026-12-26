// Explicit confirmation before opening a link: a native dialog shows the real host, and Cancel remains the default choice.
import AppKit

final class ExternalLinkPresenter {
    weak var window: NSWindow?
    private var presenting = false
    private var lastDismissed: CFTimeInterval = 0
    private static let cooldown: CFTimeInterval = 1

    #if SHELLTOWN_TEST_BUILD
    /// Test build: what was shown, and what would have been opened, without launching a browser.
    var testLastShown: [String: Any] = [:]
    var testOpened: [String] = []
    var testRefused: [String] = []
    let testNoBrowser = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_NO_BROWSER"] == "1"
    #endif

    func request(_ url: URL) {
        let link: ExternalLink
        switch ExternalLinkPolicy.evaluate(url) {
        case .failure(let refusal):
            hostLog.notice("link refused: \(refusal.rawValue, privacy: .public)")
            #if SHELLTOWN_TEST_BUILD
            testRefused.append(refusal.rawValue)
            #endif
            return
        case .success(let value):
            link = value
        }
        // A link never opens without someone in front of the window, and never two dialogs at once.
        guard let window, window.isVisible, !presenting,
              CACurrentMediaTime() - lastDismissed > Self.cooldown else { return }
        presenting = true

        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = L("link.title")
        var details = String(format: L("link.details"), link.host, link.displayURL)
        if link.isInternationalized { details += "\n\n" + L("link.idn") }
        alert.informativeText = details
        alert.addButton(withTitle: L("link.cancel"))
        alert.addButton(withTitle: L("link.open"))
        #if SHELLTOWN_TEST_BUILD
        testLastShown = ["host": link.host, "url": link.displayURL, "idn": link.isInternationalized, "text": details]
        #endif
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self else { return }
            self.presenting = false
            self.lastDismissed = CACurrentMediaTime()
            guard response == .alertSecondButtonReturn else { return }
            #if SHELLTOWN_TEST_BUILD
            if self.testNoBrowser {
                self.testOpened.append(link.url.absoluteString)
                return
            }
            #endif
            NSWorkspace.shared.open(link.url)
        }
    }
}
