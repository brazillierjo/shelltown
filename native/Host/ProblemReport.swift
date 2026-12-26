// Help > Report a Problem and the page's "Send feedback…": the project's issues page, opened in the person's browser. Pure logic
// (Foundation): tested by tests/host/unit. The app sends nothing: the person writes the issue, and pastes the diagnostic if they like.
import Foundation

enum ProblemReport {
    /// The page asks for the issues at most this often: a script that kept asking would only open the same page again and again.
    static let minInterval: TimeInterval = 2

    /// Whether the page's request at `now` (seconds, monotonic) opens the issues, given when the last one did.
    static func due(now: TimeInterval, last: TimeInterval?) -> Bool {
        guard let last else { return true }
        return now - last >= minInterval || now < last
    }

    /// The issues page of `repository` (`repository` in shared/product.json, from the app's own Info.plist), or nil when it is not
    /// a plain https address: a link is only ever built from something that looks like one.
    static func issuesURL(repository: String) -> URL? {
        StrictValue.isRepository(repository) ? URL(string: repository + "/issues") : nil
    }
}
