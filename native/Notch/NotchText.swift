// Texts of the notch helper: one `.lproj` folder per language in the helper's bundle. The language comes from the engine
// (`decision.settings.locale`), that is, from the app's Settings; before the first frame, the system's.
import Foundation

enum NotchLanguage {
    static let supported = ["en", "fr", "it", "es", "de", "ja", "zh", "ko"]
    /// The Settings language, or `nil` until the engine has said it.
    static var current: String?

    static func folder(_ code: String) -> String { code == "zh" ? "zh-Hans" : code }

    /// Accepts `fr`, `fr-FR`, `zh`; refuses the rest.
    static func normalized(_ tag: String) -> String? {
        let base = tag.lowercased().split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? ""
        return supported.contains(base) ? base : nil
    }

    private static func bundle(_ code: String) -> Bundle? {
        Bundle.main.path(forResource: folder(code), ofType: "lproj").flatMap { Bundle(path: $0) }
    }

    static func text(_ key: String) -> String {
        let missing = "\u{1}"
        if let code = current, let b = bundle(code) {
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

/// Translated text, `%@` and `%d` filled in order (or by `%1$@`).
func N(_ key: String, _ args: CVarArg...) -> String {
    let text = NotchLanguage.text(key)
    return args.isEmpty ? text : String(format: text, arguments: args)
}
