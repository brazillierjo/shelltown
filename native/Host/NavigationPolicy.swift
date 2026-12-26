// Rules for navigation and external links: pure logic, tested by tests/host/unit.
import Foundation

enum NavigationDecision: Equatable {
    case allow
    /// Cancel, then ask the user, showing the real host.
    case askExternal
    case refuse
}

enum NavigationPolicy {
    /// - Parameters:
    ///   - isMainFrame: `nil` when the target is a new window (`window.open`, `target=_blank`).
    ///   - userActivated: the navigation comes from a click on a link.
    static func decide(url: URL?, isMainFrame: Bool?, userActivated: Bool) -> NavigationDecision {
        guard let url, let scheme = url.scheme?.lowercased() else { return .refuse }
        switch scheme {
        case ResourcePolicy.scheme:
            guard let isMainFrame else { return .refuse }
            return decideInternal(url: url, isMainFrame: isMainFrame)
        case "http", "https":
            // A page cannot open a prompt through a simple assignment to location: no burst of dialogs.
            if isMainFrame == nil || userActivated { return .askExternal }
            return .refuse
        default:
            return .refuse
        }
    }

    private static func decideInternal(url: URL, isMainFrame: Bool) -> NavigationDecision {
        guard case .success(let relative) = ResourcePolicy.relativePath(for: url, method: nil) else { return .refuse }
        if isMainFrame { return relative == ResourcePolicy.indexDocument ? .allow : .refuse }
        return relative == ResourcePolicy.panelDocument ? .allow : .refuse
    }
}

struct ExternalLink: Equatable {
    let url: URL
    /// Real host in ASCII (punycode visible), with the port if it is not the default one.
    let host: String
    /// Full address, truncated for display. The host is never truncated.
    let displayURL: String
    /// Internationalized domain name: the user sees the xn-- form and a warning.
    let isInternationalized: Bool
}

enum ExternalLinkPolicy {
    enum Refusal: String, Error, Equatable {
        case scheme, noHost, credentials, tooLong, badCharacters, badHost
    }

    static let maxURLBytes = 4096
    static let maxDisplayCharacters = 300

    static func evaluate(_ url: URL) -> Result<ExternalLink, Refusal> {
        let text = url.absoluteString
        guard text.utf8.count <= maxURLBytes else { return .failure(.tooLong) }
        for scalar in text.unicodeScalars where isHidden(scalar) { return .failure(.badCharacters) }
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let scheme = parts.scheme?.lowercased(), scheme == "http" || scheme == "https" else { return .failure(.scheme) }
        guard parts.user == nil, parts.password == nil else { return .failure(.credentials) }
        // Above all not `host`: for xn--pple-43d.com, it returns "аpple.com" with a Cyrillic а, identical to the eye.
        guard let raw = parts.encodedHost, !raw.isEmpty else { return .failure(.noHost) }
        // Any form other than an ASCII name (a %-encoded host) is suspect: refuse rather than a misleading display.
        guard isPlainHost(raw) else { return .failure(.badHost) }
        var host = raw.lowercased()
        if let port = parts.port, !(scheme == "http" && port == 80), !(scheme == "https" && port == 443) {
            host += ":\(port)"
        }
        let display = text.count > maxDisplayCharacters ? String(text.prefix(maxDisplayCharacters)) + "…" : text
        return .success(ExternalLink(url: url, host: host, displayURL: display, isInternationalized: raw.lowercased().contains("xn--")))
    }

    private static func isPlainHost(_ host: String) -> Bool {
        if host.hasPrefix("[") { // IPv6 literal.
            guard host.hasSuffix("]") else { return false }
            return host.dropFirst().dropLast().utf8.allSatisfy { isHexDigit($0) || $0 == UInt8(ascii: ":") || $0 == UInt8(ascii: ".") }
        }
        return host.utf8.allSatisfy { b in
            switch b {
            case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "A")...UInt8(ascii: "Z"), UInt8(ascii: "0")...UInt8(ascii: "9"),
                 UInt8(ascii: "."), UInt8(ascii: "-"):
                return true
            default:
                return false
            }
        }
    }

    private static func isHexDigit(_ b: UInt8) -> Bool {
        switch b {
        case UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "a")...UInt8(ascii: "f"), UInt8(ascii: "A")...UInt8(ascii: "F"): return true
        default: return false
        }
    }

    /// Control and formatting characters: they must never reach the dialog (nor any untrusted text the host shows, `BrowserPolicy.clean`).
    static func isHidden(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .control, .format, .lineSeparator, .paragraphSeparator, .privateUse, .unassigned, .surrogate:
            return true
        default:
            return false
        }
    }
}
