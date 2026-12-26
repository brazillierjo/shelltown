// What the Mac is playing, as the notch shows it. Pure logic (Foundation only), run by tests/host/run-unit.sh.
//
// The text comes from whichever app is playing (a web page names its own track): it is untrusted. It is cleaned here (visible
// characters only, one line, bounded) and the notch shows it in the hover summary only, never next to a request.
import Foundation

struct NowPlaying: Equatable {
    var title: String
    /// The artist, or the playing app's name when there is none; may be empty.
    var artist: String
    var playing: Bool
    /// Seconds; nil when unknown (a live stream).
    var duration: Double?
    /// Position in seconds at `at`, and the speed it moves at since while it plays.
    var elapsed: Double
    var at: Double
    var rate: Double

    /// The bridge prints one short line; anything longer is not read.
    static let maxOutput = 16 * 1024
    static let maxTitle = 80
    static let maxArtist = 60
    private static let longest = 100.0 * 3600

    /// Reads the bridge's line (`MediaBridge.script`). Nil when nothing plays, or when anything is not as expected.
    static func parse(_ data: Data, now: Double = Date().timeIntervalSince1970) -> NowPlaying? {
        guard data.count <= maxOutput, let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any], (object["v"] as? Int) == 1 else { return nil }
        let title = clean(object["title"] as? String ?? "", max: maxTitle)
        guard !title.isEmpty else { return nil }
        func number(_ key: String) -> Double? { (object[key] as? Double).flatMap { $0.isFinite ? $0 : nil } }
        var artist = clean(object["artist"] as? String ?? "", max: maxArtist)
        if artist.isEmpty { artist = clean(object["app"] as? String ?? "", max: maxArtist) }
        let playing = object["playing"] as? Bool ?? false
        let duration = number("duration").flatMap { $0 > 0 && $0 <= longest ? $0 : nil }
        return NowPlaying(title: title, artist: artist, playing: playing, duration: duration, elapsed: min(longest, max(0, number("elapsed") ?? 0)),
                          at: number("at") ?? now, rate: min(4, max(0, number("rate") ?? 1)))
    }

    /// Where the track is now: players say a position once, with its time, and let the clock do the rest.
    func position(now: Double) -> Double {
        let moved = playing ? max(0, now - at) * rate : 0
        return min(duration ?? NowPlaying.longest, elapsed + moved)
    }

    /// What a press on play/pause shows at once: the same track, stopped where it is or started again from there.
    func toggled(now: Double) -> NowPlaying {
        var track = self
        track.elapsed = position(now: now)
        track.at = now
        track.playing.toggle()
        // A paused player says a speed of zero.
        if track.playing, track.rate == 0 { track.rate = 1 }
        return track
    }

    /// 0 to 1, or nil without a duration.
    func progress(now: Double) -> Double? {
        duration.map { min(1, max(0, position(now: now) / $0)) }
    }

    /// "1:12", "1:02:03".
    static func clock(_ seconds: Double) -> String {
        let s = Int(max(0, min(longest, seconds.isFinite ? seconds : 0)))
        return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }

    /// Letters, marks, digits, punctuation, symbols and plain spaces: everything else (controls, formatting and bidirectional
    /// characters, line breaks, private use) becomes a space. Stacked marks are capped, spaces collapsed, the length bounded.
    static func clean(_ text: String, max: Int) -> String {
        var out = String.UnicodeScalarView()
        var marks = 0
        var space = true
        for u in text.unicodeScalars.prefix(4096) {
            switch u.properties.generalCategory {
            case .nonspacingMark, .spacingMark, .enclosingMark:
                marks += 1
                if marks <= 2, !space { out.append(u) }
            case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .modifierLetter, .otherLetter, .decimalNumber, .letterNumber, .otherNumber,
                 .connectorPunctuation, .dashPunctuation, .openPunctuation, .closePunctuation, .initialPunctuation, .finalPunctuation, .otherPunctuation,
                 .mathSymbol, .currencySymbol, .modifierSymbol, .otherSymbol:
                marks = 0
                space = false
                out.append(u)
            default:
                marks = 0
                if !space { out.append(" ") }
                space = true
            }
        }
        var cleaned = String(out)
        if cleaned.hasSuffix(" ") { cleaned.removeLast() }
        guard cleaned.count > max else { return cleaned }
        var cut = String(cleaned.prefix(max - 1))
        if cut.hasSuffix(" ") { cut.removeLast() }
        return cut + "…"
    }
}
