// The checks the host's strict readers share, for values that come from outside (what JSONSerialization hands back from a page,
// a server or a file; a header; a name). Foundation only, tested by tests/host/unit.
import Foundation

enum StrictValue {
    /// A finite JSON number. A JSON boolean is an NSNumber too: refused, like anything that is not a number.
    static func number(_ value: Any?) -> Double? {
        guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID(), n.doubleValue.isFinite else { return nil }
        return n.doubleValue
    }

    /// Whether the whole text matches the regular expression `pattern`: anchored at both ends, never a part or one line of it.
    static func matches(_ text: String, _ pattern: String) -> Bool {
        text.range(of: "\\A(?:" + pattern + ")\\z", options: .regularExpression) != nil
    }

    /// A project's page: an https address, a host and one to three plain path parts, nothing else.
    static func isRepository(_ text: String) -> Bool {
        matches(text, "https://[a-z0-9.-]{1,64}(?:/[A-Za-z0-9._-]{1,64}){1,3}")
    }
}
