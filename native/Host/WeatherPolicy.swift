// The Manhattan view's clock and weather: the host's pure logic, Foundation only, tested by tests/host/unit. Weather.swift owns the
// switch, the requests and the events; this file decides what is sent, when, and what is believed of an answer.
//
// Off until the person turns it on and types a city: nothing at all is sent before. Then the typed name goes to Apple's geocoder
// (CLGeocoder: a typed address needs no location permission) and the place's position, rounded to 0.1° (about 11 km), goes to MET
// Norway's Locationforecast (free, no key, data under NLOD 2.0 and CC BY 4.0), at most every 30 minutes and never before the
// `Expires` of the last answer, with the identifying User-Agent their terms ask for. No identifier, no cookie, nothing else. The
// engine stays offline, and the page (its CSP refuses remote connections) only says when the Manhattan view shows.
import Foundation

/// The Mac's own clock and temperature choices, which WebKit's `Intl` does not see (System Settings' 24-hour switch).
enum ClockPreference {
    /// Whether a time format (`DateFormatter.dateFormat(fromTemplate: "j", …)`) counts 24 hours: an `H` (0–23) or a `k` (1–24)
    /// outside quoted text (`HH 'h' mm` is 24-hour, `h 'H'` is not).
    static func uses24Hours(format: String) -> Bool {
        var quoted = false
        for character in format {
            if character == "'" { quoted.toggle(); continue }
            if !quoted, character == "H" || character == "k" { return true }
        }
        return false
    }

    /// Celsius unless the person chose Fahrenheit in System Settings (`AppleTemperatureUnit`) or, without that choice, unless the
    /// region measures in US units.
    static func celsius(temperatureUnit: String?, usesUSMeasurement: Bool) -> Bool {
        switch temperatureUnit {
        case "Celsius": return true
        case "Fahrenheit": return false
        default: return !usesUSMeasurement
        }
    }

    static func hostEvent(h24: Bool, celsius: Bool) -> [String: Any] { ["type": "clock", "h24": h24, "celsius": celsius] }

    /// The choices as they are now (read again on `NSLocale.currentLocaleDidChangeNotification`).
    static var current: [String: Any] {
        let locale = Locale.autoupdatingCurrent
        let format = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: locale) ?? ""
        return hostEvent(h24: uses24Hours(format: format),
                         celsius: celsius(temperatureUnit: UserDefaults.standard.string(forKey: "AppleTemperatureUnit"),
                                          usesUSMeasurement: locale.measurementSystem == .us))
    }
}

enum WeatherPolicy {
    /// Never two forecast requests closer than this, whatever the answer was: a failure waits as long (no retry storm).
    static let minInterval: TimeInterval = 30 * 60
    /// An `Expires` further than this after the request is not waited for longer.
    static let maxExpiresWait: TimeInterval = 6 * 3600
    /// A reading older than this, or not confirmed by MET Norway for this long, is not shown.
    static let maxReadingAge: TimeInterval = 3 * 3600
    static let maxBody = 1 << 20
    static let maxCity = 80
    static let maxPlace = 60
    /// The hours kept from an answer: the next hours' readings are shown in turn without asking again.
    static let maxEntries = 12
    /// The entries of an answer looked at, at most (the compact forecast has about 90).
    static let maxScanned = 48
    static let timeout: TimeInterval = 15
    static let maxRedirects = 3
    static let host = "api.met.no"
    static let path = "/weatherapi/locationforecast/2.0/compact"

    // MARK: - The typed city and the place found

    /// The city as typed, cleaned: each run of whitespace (a line break, a tab) one space, what a reader cannot see dropped and
    /// combining marks capped (`visible`), trimmed, 80 Unicode scalars at most. Nil when nothing is left: no city.
    static func cleanCity(_ text: String) -> String? { visible(text, max: maxCity) }

    /// The place's name the page shows, from the geocoder's placemark (its `locality`, else its `name`), cleaned the same way.
    static func cleanPlace(locality: String?, name: String?) -> String? {
        locality.flatMap { visible($0, max: maxPlace) } ?? name.flatMap { visible($0, max: maxPlace) }
    }

    /// The words (the runs between whitespace) through the host's one filter of untrusted text (`BrowserPolicy.clean`), the empty
    /// ones dropped (a word of hidden characters leaves no double space), joined by one space, `max` Unicode scalars at most.
    private static func visible(_ text: String, max: Int) -> String? {
        let words = text.unicodeScalars.split(whereSeparator: \.properties.isWhitespace)
            .map { BrowserPolicy.clean(String($0), max: max) }.filter { !$0.isEmpty }
        let cleaned = String(String.UnicodeScalarView(words.joined(separator: " ").unicodeScalars.prefix(max)))
            .trimmingCharacters(in: .whitespaces)
        return cleaned.isEmpty ? nil : cleaned
    }

    // MARK: - The position sent

    struct Coordinate: Equatable {
        let latitude: Double
        let longitude: Double
    }

    /// The position rounded to 0.1° (about 11 km), or nil when it is not a position on Earth.
    static func coarse(latitude: Double, longitude: Double) -> Coordinate? {
        guard latitude.isFinite, longitude.isFinite, (-90...90).contains(latitude), (-180...180).contains(longitude) else { return nil }
        // `+ 0` turns -0.0 into 0.0.
        return Coordinate(latitude: (latitude * 10).rounded() / 10 + 0, longitude: (longitude * 10).rounded() / 10 + 0)
    }

    /// `https://api.met.no/weatherapi/locationforecast/2.0/compact?lat=…&lon=…`, one decimal each (their terms allow four).
    static func forecastURL(_ coordinate: Coordinate) -> URL? {
        guard let c = coarse(latitude: coordinate.latitude, longitude: coordinate.longitude) else { return nil }
        var parts = URLComponents()
        parts.scheme = "https"
        parts.host = host
        parts.path = path
        parts.queryItems = [URLQueryItem(name: "lat", value: String(format: "%.1f", c.latitude)),
                            URLQueryItem(name: "lon", value: String(format: "%.1f", c.longitude))]
        return parts.url
    }

    /// MET Norway's terms: an identifying User-Agent, with the app's name and version and where to reach the project.
    static func userAgent(version: String, repository: String) -> String {
        let version = StrictValue.matches(version, "[0-9A-Za-z.+-]{1,32}") ? version : "0"
        let repository = StrictValue.isRepository(repository) ? repository : "https://github.com/brazillierjo/shelltown"
        return "Shelltown/\(version) \(repository)"
    }

    /// Every header the host sets: the User-Agent, English rather than the Mac's languages, and the last answer's date when there
    /// is one (`If-Modified-Since`, as their terms ask). URLSession adds only its own (`Accept`, `Accept-Encoding`).
    static func requestHeaders(version: String, repository: String, lastModified: String?) -> [String: String] {
        var headers = ["User-Agent": userAgent(version: version, repository: repository), "Accept-Language": "en"]
        if let lastModified = lastModified.flatMap(keptHTTPDate) { headers["If-Modified-Since"] = lastModified }
        return headers
    }

    /// A redirect is followed only to MET Norway's API, over HTTPS.
    static func mayFollow(_ url: URL?) -> Bool { url?.scheme == "https" && url?.host == host && url?.port == nil }

    // MARK: - When to ask

    /// A forecast request is due at `max(lastAttempt + 30 min, expires)`, `expires` waited for 6 hours at most. A clock that went
    /// back (now before the last attempt) makes it due once, then the rule holds again. The rule is per place: the first request
    /// for another place than the last attempt's (the person typed a new city) is due at once.
    static func isDue(now: TimeInterval, lastAttempt: TimeInterval?, expires: TimeInterval?, samePlace: Bool = true) -> Bool {
        guard samePlace, let lastAttempt, now >= lastAttempt else { return true }
        var next = lastAttempt + minInterval
        if let expires { next = max(next, min(expires, lastAttempt + maxExpiresWait)) }
        return now >= next
    }

    private static let httpDateFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "GMT")
        formatter.dateFormat = "EEE, dd MMM yyyy HH:mm:ss 'GMT'"
        return formatter
    }()

    /// An HTTP date header (`Expires`, `Last-Modified`): `Sat, 21 Nov 2026 12:34:56 GMT`, bounded.
    static func httpDate(_ text: String?) -> Date? {
        guard let text, text.utf8.count <= 64, StrictValue.matches(text, "[A-Z][a-z]{2}, \\d{2} [A-Z][a-z]{2} \\d{4} \\d{2}:\\d{2}:\\d{2} GMT") else { return nil }
        return httpDateFormatter.date(from: text)
    }

    /// The `Last-Modified` kept for the next `If-Modified-Since`: written again from the date read, never the header's own text.
    static func keptHTTPDate(_ text: String) -> String? { httpDate(text).map { httpDateFormatter.string(from: $0) } }

    // MARK: - The answer

    enum Answer: Equatable { case fresh, notModified, failed }

    /// 200 (and 203, a deprecated product, logged) carries a forecast; 304 confirms the one kept; anything else is a failure.
    static func answer(status: Int?) -> Answer {
        switch status {
        case 200, 203: return .fresh
        case 304: return .notModified
        default: return .failed
        }
    }

    enum Condition: String, Codable, CaseIterable { case clear, partly, cloudy, fog, rain, sleet, snow, thunder }

    /// One hour of the forecast as kept: its time (seconds since 1970), the temperature in °C, the sky.
    struct Entry: Codable, Equatable {
        let time: TimeInterval
        let tempC: Int
        let condition: Condition
        let night: Bool
    }

    /// A MET Norway symbol code (`partlycloudy_day`, `lightrainshowersandthunder_night`, `heavysnow`, `lightssleetshowersandthunder`)
    /// in the closed list: thunder wins, then snow, sleet, rain, fog; `fair` and `partlycloudy` are partly (before `cloudy`). Night
    /// is the `_night` variant (`_polartwilight` is not). Nil for anything else.
    static func condition(symbol: String) -> (condition: Condition, night: Bool)? {
        guard StrictValue.matches(symbol, "[a-z]{1,40}(?:_(?:day|night|polartwilight))?") else { return nil }
        let parts = symbol.split(separator: "_", maxSplits: 1)
        let base = String(parts[0])
        let night = parts.count == 2 && parts[1] == "night"
        let condition: Condition
        if base.contains("thunder") { condition = .thunder }
        else if base.contains("snow") { condition = .snow }
        else if base.contains("sleet") { condition = .sleet }
        else if base.contains("rain") { condition = .rain }
        else if base == "fog" { condition = .fog }
        else if base == "fair" || base == "partlycloudy" { condition = .partly }
        else if base == "cloudy" { condition = .cloudy }
        else if base == "clearsky" { condition = .clear }
        else { return nil }
        return (condition, night)
    }

    /// The forecast's next hours from a Locationforecast answer, read strictly: 1 MB at most, `properties.timeseries[]` entries
    /// with a UTC time, a finite temperature on Earth's scale and a known symbol (the next hour's, else the next 6 hours'). An
    /// entry that is not so is skipped; nil when none is left.
    static func parseForecast(_ data: Data) -> [Entry]? {
        guard data.count <= maxBody, let root = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let properties = root["properties"] as? [String: Any], let series = properties["timeseries"] as? [Any] else { return nil }
        var entries: [Entry] = []
        for item in series.prefix(maxScanned) {
            guard let entry = parseEntry(item), !entries.contains(where: { $0.time == entry.time }) else { continue }
            entries.append(entry)
        }
        let kept = Array(entries.sorted { $0.time < $1.time }.prefix(maxEntries))
        return kept.isEmpty ? nil : kept
    }

    private static func parseEntry(_ item: Any) -> Entry? {
        guard let o = item as? [String: Any], let time = utcTime(o["time"]), let data = o["data"] as? [String: Any],
              let details = (data["instant"] as? [String: Any])?["details"] as? [String: Any],
              let temperature = StrictValue.number(details["air_temperature"]), (-90...60).contains(temperature) else { return nil }
        for period in ["next_1_hours", "next_6_hours"] {
            if let code = ((data[period] as? [String: Any])?["summary"] as? [String: Any])?["symbol_code"] as? String,
               let sky = condition(symbol: code) {
                return Entry(time: time, tempC: Int(temperature.rounded()), condition: sky.condition, night: sky.night)
            }
        }
        return nil
    }

    private static let isoFormatter: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        return formatter
    }()

    /// `2026-11-21T12:00:00Z`, between 2000 and 2100.
    private static func utcTime(_ value: Any?) -> TimeInterval? {
        guard let text = value as? String, StrictValue.matches(text, "20\\d{2}-\\d{2}-\\d{2}T\\d{2}:\\d{2}:\\d{2}Z"),
              let date = isoFormatter.date(from: text) else { return nil }
        return date.timeIntervalSince1970
    }

    /// The hour shown now: the latest one that has begun, else the first if it begins within the hour; nil when it is older
    /// than 3 hours (the kept hours ran out).
    static func current(_ entries: [Entry], now: TimeInterval) -> Entry? {
        let begun = entries.last { $0.time <= now }
        guard let entry = begun ?? entries.first.flatMap({ $0.time - now <= 3600 ? $0 : nil }), now - entry.time <= maxReadingAge else { return nil }
        return entry
    }

    // MARK: - What the page is told

    enum Shown: Equatable {
        case off
        /// On, with nothing to show: no city yet, not found, waiting for the first reading, a failure, or a stale reading.
        case error
        case on(place: String, entry: Entry)
    }

    /// What the page shows: a reading only while the switch is on, a place is known, MET Norway answered (or confirmed the forecast)
    /// within 3 hours, and an hour of it is current.
    static func shown(on: Bool, place: String?, entries: [Entry], confirmedAt: TimeInterval?, now: TimeInterval) -> Shown {
        guard on else { return .off }
        guard let place, let confirmedAt, now - confirmedAt <= maxReadingAge, let entry = current(entries, now: now) else { return .error }
        return .on(place: place, entry: entry)
    }

    /// `{"type":"weather","state":"off"|"error"}`, or `{"type":"weather","state":"on","city","condition","night","tempC","at"}`
    /// (`at`: the reading's time, in milliseconds since 1970).
    static func hostEvent(_ shown: Shown) -> [String: Any] {
        switch shown {
        case .off: return ["type": "weather", "state": "off"]
        case .error: return ["type": "weather", "state": "error"]
        case .on(let place, let entry):
            return ["type": "weather", "state": "on", "city": place, "condition": entry.condition.rawValue, "night": entry.night,
                    "tempC": entry.tempC, "at": entry.time * 1000]
        }
    }

    /// The weather's rows, added at the end of the office pane (where the ambience and the animations are).
    static let pane = "office"

    static func withRows(_ rows: [SettingsRow], in panes: [SettingsPane]) -> [SettingsPane] {
        panes.map { $0.id == pane ? SettingsPane(id: $0.id, title: $0.title, symbol: $0.symbol, rows: $0.rows + rows) : $0 }
    }
}
