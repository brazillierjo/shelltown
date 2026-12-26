// Language of the native texts (menus, confirmation before opening a link, Settings). With no choice, the system's; with a choice made in the
// page's Settings, that one, without relaunching the app. Foundation only: the logic is tested separately (tests/host/unit).
import Foundation

enum Language {
    /// The app's languages, in selector order. `zh`: Simplified Chinese (folder `zh-Hans.lproj`).
    static let supported = ["en", "fr", "it", "es", "de", "ja", "zh", "ko"]
    private static let defaultsKey = "ShelltownLanguage"

    static func isSupported(_ code: String) -> Bool { supported.contains(code) }

    /// Name of a language's `.lproj` folder.
    static func folder(_ code: String) -> String { code == "zh" ? "zh-Hans" : code }

    /// The language chosen in Settings, or `nil` for "System".
    static var chosen: String? {
        get {
            guard let value = UserDefaults.standard.string(forKey: defaultsKey), isSupported(value) else { return nil }
            return value
        }
        set {
            if let newValue, isSupported(newValue) { UserDefaults.standard.set(newValue, forKey: defaultsKey) }
            else { UserDefaults.standard.removeObject(forKey: defaultsKey) }
        }
    }

    /// What the page says: `lang:de`, `lang:system`. Any other text is rejected.
    static func parseSignal(_ signal: String) -> (valid: Bool, code: String?) {
        guard signal.hasPrefix("lang:") else { return (false, nil) }
        let value = String(signal.dropFirst(5))
        if value == "system" { return (true, nil) }
        return isSupported(value) ? (true, value) : (false, nil)
    }

    private static func bundle(_ code: String) -> Bundle? {
        Bundle.main.path(forResource: folder(code), ofType: "lproj").flatMap { Bundle(path: $0) }
    }

    /// Text for a key: the chosen language, otherwise the system's (per `CFBundleLocalizations`), otherwise English, otherwise the key.
    static func text(_ key: String) -> String {
        let missing = "\u{1}"
        if let code = chosen, let b = bundle(code) {
            let found = b.localizedString(forKey: key, value: missing, table: nil)
            if found != missing { return found }
        } else {
            let found = Bundle.main.localizedString(forKey: key, value: missing, table: nil)
            if found != missing { return found }
        }
        if let en = bundle("en") {
            let found = en.localizedString(forKey: key, value: missing, table: nil)
            if found != missing { return found }
        }
        return key
    }
}
