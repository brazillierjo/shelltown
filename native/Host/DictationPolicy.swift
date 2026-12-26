// The microphone beside a conversation's terminal (Dictation.swift): what the page may ask of it and what it is told. Pure logic,
// Foundation only, tested by tests/host/unit.
//
// The page may ask to start, stop or cancel a dictation, or to open the privacy settings it needs. A start is only taken right after an
// input the host itself saw reach the page (a click on the button, a key): a page script alone never turns the microphone on. What goes
// back is the text heard so far, bounded and cleaned, and the level of the microphone, for the page to show; the page pastes the text
// into the CLI's input box itself, through the engine, as the person's own paste.
import Foundation

enum DictationPolicy {
    enum Pane: String { case microphone, speech }

    enum Op: Equatable {
        /// `locale` is a BCP-47 tag the person chose, or nil for the Mac's own language.
        case start(locale: String?)
        case stop, cancel, locales
        case settings(Pane)
    }

    enum State: String { case idle, preparing, listening, finishing, done, denied, unavailable, failed }

    /// A message longer than this is refused before it is parsed.
    static let maxSignalBytes = 256
    /// The longest a dictation listens: it stops by itself after this, and the page gets what was heard.
    static let maxSeconds: TimeInterval = 180
    /// A start is taken this long after the person's input, no later.
    static let gestureWindow: TimeInterval = 1.5
    /// What the last words may take to be transcribed after a stop; past it, the page gets what was heard so far.
    static let finishBudget: TimeInterval = 0.8
    /// The page is told of the text and the level at most this often while listening.
    static let updateInterval: TimeInterval = 0.1
    /// The longest text handed to the page.
    static let maxText = 4000

    /// `dictation:{"op":"start","locale":"fr-FR"}` (`locale` optional: absent, null or empty is the Mac's language; a value that is not a
    /// language tag refuses the whole signal), or `stop`, `cancel`, `locales` (the languages the transcriber offers), `settings` with
    /// `"pane":"microphone"|"speech"`. Nil for anything else.
    static func parseSignal(_ signal: String) -> Op? {
        guard let object = BrowserPolicy.signalObject(signal, prefix: "dictation", maxBytes: maxSignalBytes),
              let op = object["op"] as? String else { return nil }
        switch op {
        case "start":
            switch object["locale"] {
            case nil, is NSNull: return .start(locale: nil)
            case let tag as String:
                if tag.isEmpty { return .start(locale: nil) }
                return validLocale(tag) ? .start(locale: tag) : nil
            default: return nil
            }
        case "stop": return .stop
        case "cancel": return .cancel
        case "locales": return .locales
        case "settings":
            guard let name = object["pane"] as? String, let pane = Pane(rawValue: name) else { return nil }
            return .settings(pane)
        default: return nil
        }
    }

    /// A BCP-47 language tag as the transcriber's locales write them ("fr-FR", "zh-Hans-CN"): subtags of letters and digits, the first of
    /// two or three letters, at most 35 characters. Anything else never reaches the system.
    static func validLocale(_ tag: String) -> Bool {
        guard tag.utf8.count <= 35 else { return false }
        let parts = tag.split(separator: "-", omittingEmptySubsequences: false)
        guard let first = parts.first, (2...3).contains(first.count), first.allSatisfy({ $0.isASCII && $0.isLetter }) else { return false }
        return parts.dropFirst().allSatisfy { (1...8).contains($0.count) && $0.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber) } }
    }

    /// Whether a start at `now` follows an input of the person (seconds, monotonic).
    static func attested(now: TimeInterval, lastInput: TimeInterval?) -> Bool {
        guard let lastInput else { return false }
        return now >= lastInput && now - lastInput <= gestureWindow
    }

    /// The System Settings page that grants what is missing.
    static func settingsURL(_ pane: Pane) -> URL {
        URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane == .microphone ? "Privacy_Microphone" : "Privacy_SpeechRecognition")")!
    }

    /// The text for the page: control characters and bidirectional overrides removed, spaces at both ends trimmed, at most `maxText`
    /// characters. Line breaks the person dictated stay, and so do the joiners their language writes with.
    static func clean(_ text: String) -> String {
        let kept = BrowserPolicy.clean(text, max: Int.max, keepNewlines: true, keepJoiners: true)
        return String(kept.trimmingCharacters(in: .whitespacesAndNewlines).prefix(maxText))
    }

    /// The microphone's level for the page, 0…1, from the root mean square of a buffer's samples: −50 dBFS and below is 0, 0 dBFS is 1.
    static func level(rms: Float) -> Double {
        guard rms.isFinite, rms > 0 else { return 0 }
        let db = 20 * log10(Double(rms))
        return min(1, max(0, (db + 50) / 50))
    }

    /// What a dictation does when its microphone goes away under it (the input device changed, the Mac goes to sleep): one that
    /// listens ends and hands over what was heard so far; one still preparing ends without a word; any other is left alone (a
    /// stop already under way finishes by itself). Without this, the page would say "listening" until the three minutes are up.
    enum Reaction: Equatable { case finish, cancel, none }

    /// How long after the capture first starts a change of the input device is taken as the device settling (headphones switching
    /// to their microphone profile as the microphone opens) rather than the person changing it.
    static let settleSeconds: TimeInterval = 3

    /// What a dictation does when the input device changes under it (`AVAudioEngineConfigurationChange`): within `settleSeconds` of
    /// the capture's start, and the first time only, the capture starts again on the new device and the dictation goes on (it
    /// would otherwise end, empty, as soon as it began); a second change, or one later on, ends it as `reaction(to:)` says.
    enum DeviceChange: Equatable { case restart, end(Reaction) }

    static func deviceChanged(state: State, sinceCaptureStart: TimeInterval, restartedBefore: Bool) -> DeviceChange {
        let early = sinceCaptureStart >= 0 && sinceCaptureStart <= settleSeconds
        if (state == .preparing || state == .listening), early, !restartedBefore { return .restart }
        return .end(reaction(to: state))
    }

    static func reaction(to state: State) -> Reaction {
        switch state {
        case .listening: return .finish
        case .preparing: return .cancel
        case .idle, .finishing, .done, .denied, .unavailable, .failed: return .none
        }
    }

    /// The host event the page gets: `{type: "dictation", state, text?, level?, reason?, locale?, progress?}`. `locale` is the language
    /// in use (or the one that failed); `progress` 0…1 while its model downloads.
    static func event(_ state: State, text: String? = nil, level: Double? = nil, reason: String? = nil, locale: String? = nil, progress: Double? = nil) -> [String: Any] {
        var event: [String: Any] = ["type": "dictation", "state": state.rawValue]
        if let text { event["text"] = clean(text) }
        if let level { event["level"] = (min(1, max(0, level)) * 100).rounded() / 100 }
        if let reason { event["reason"] = reason }
        if let locale, validLocale(locale) { event["locale"] = locale }
        if let progress, progress.isFinite { event["progress"] = (min(1, max(0, progress)) * 100).rounded() / 100 }
        return event
    }

    /// The most languages listed for the page.
    static let maxLocales = 200

    /// The host event for `op:"locales"`: `{type: "dictation-locales", locales: [{id, installed}]}`, the languages the transcriber
    /// supports (empty before macOS 26), invalid tags dropped, sorted, without duplicates.
    static func localesEvent(_ list: [(id: String, installed: Bool)]) -> [String: Any] {
        var seen = Set<String>()
        let kept = list.filter { validLocale($0.id) && seen.insert($0.id).inserted }.sorted { $0.id < $1.id }.prefix(maxLocales)
        return ["type": "dictation-locales", "locales": kept.map { ["id": $0.id, "installed": $0.installed] as [String: Any] }]
    }
}
