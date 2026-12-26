// The weather of the Manhattan view: the host's side (issue #135). The rules, the shapes and the checks are in WeatherPolicy (tested
// by tests/host/unit); this file owns the switch, the typed city, what was found and read, and the requests.
//
// Off until the person turns it on and types a city, and nothing is sent before. Then: the city's name to Apple's geocoder, once
// per typed city; the place's position rounded to about 11 km to MET Norway, only while the page shows the Manhattan view and
// only when WeatherPolicy says it is due. Only this file sends anything about the weather. The page only says when the view shows
// (`weather`, no parameter) and receives the events; the switch and the city are Settings rows of the host's own.
import CoreLocation
import Foundation

final class Weather {
    static let shared = Weather()

    private enum Keys {
        static let on = "weather.on"
        static let city = "weather.city"
        /// The typed city the place below was found for.
        static let geocodedCity = "weather.geocodedCity"
        static let place = "weather.place"
        static let latitude = "weather.latitude"
        static let longitude = "weather.longitude"
        static let notFound = "weather.notFound"
        static let entries = "weather.entries"
        /// When MET Norway last answered with a forecast or confirmed the one kept (304).
        static let confirmedAt = "weather.confirmedAt"
        static let lastModified = "weather.lastModified"
        static let expires = "weather.expires"
        static let lastAttempt = "weather.lastAttempt"
        /// The rounded position the last attempt asked for: the 30 minutes are counted per place.
        static let attemptedPlace = "weather.attemptedPlace"
    }

    /// Sends a host event to the page (`PageDelivery.append(hostEvent:)`).
    var onEvent: (([String: Any]) -> Void)?
    /// What an open Settings window shows changed (the place found).
    var onSettingsChanged: (() -> Void)?

    private var defaults: UserDefaults { .standard }
    private var geocoder: CLGeocoder?
    private var geocoding: String?
    private var geocodeGeneration = 0
    /// When the last geocode started (monotonic): one the page's signal asks for waits as long as a forecast request.
    private var lastGeocode: TimeInterval?
    private var fetch: WeatherFetch?
    private var fetchGeneration = 0
    private var lastSent: NSDictionary?
    /// Requests since launch: to Apple's geocoder, to MET Norway.
    private(set) var geocodes = 0
    private(set) var fetches = 0

    var isOn: Bool { defaults.bool(forKey: Keys.on) }
    var city: String? { defaults.string(forKey: Keys.city).flatMap(WeatherPolicy.cleanCity) }
    private var place: String? { defaults.string(forKey: Keys.place).flatMap { WeatherPolicy.cleanPlace(locality: $0, name: nil) } }
    private var notFound: Bool { defaults.bool(forKey: Keys.notFound) }

    /// The rounded position, only while it belongs to the city typed now.
    private var coordinate: WeatherPolicy.Coordinate? {
        guard let city, defaults.string(forKey: Keys.geocodedCity) == city, let lat = defaults.object(forKey: Keys.latitude) as? Double,
              let lon = defaults.object(forKey: Keys.longitude) as? Double else { return nil }
        return WeatherPolicy.coarse(latitude: lat, longitude: lon)
    }

    private var entries: [WeatherPolicy.Entry] {
        defaults.data(forKey: Keys.entries).flatMap { try? JSONDecoder().decode([WeatherPolicy.Entry].self, from: $0) } ?? []
    }

    private func time(_ key: String) -> TimeInterval? { defaults.object(forKey: key) as? Double }
    private static var now: TimeInterval { Date().timeIntervalSince1970 }

    // MARK: - Page

    /// What the page shows now: at launch, for a new page, and on every change.
    var hostEvent: [String: Any] {
        WeatherPolicy.hostEvent(WeatherPolicy.shown(on: isOn, place: place, entries: entries, confirmedAt: time(Keys.confirmedAt), now: Self.now))
    }

    /// At launch: the page learns the state. No request: one waits for the page to show the Manhattan view.
    func start() { publish() }

    /// The page shows the Manhattan view (it says so once a minute while it does): the place is looked up if it is not known
    /// yet, the forecast asked if it is due, and the page told if what it shows changed (the next hour, a reading gone stale).
    func wanted() {
        guard isOn else { return }
        lookUp(byThePerson: false)
        publish()
    }

    /// Sends the event if it changed since the last one sent.
    private func publish() {
        let event = hostEvent
        let dictionary = event as NSDictionary
        guard dictionary != lastSent else { return }
        lastSent = dictionary
        onEvent?(event)
    }

    // MARK: - Settings

    func setOn(_ on: Bool) {
        guard on != isOn else { return }
        defaults.set(on, forKey: Keys.on)
        if on {
            lookUp(byThePerson: true)
        } else {
            // Nothing more in flight. The city, the place and the last reading stay for the next time: on again within three
            // hours, that reading shows at once rather than nothing until the 30 minutes are over.
            cancel()
        }
        publish()
        onSettingsChanged?()
    }

    /// The city typed in Settings. A new one forgets the place and the reading, and is looked up at once while the switch is on.
    func setCity(_ text: String) {
        let typed = WeatherPolicy.cleanCity(text)
        guard typed != city else { return }
        cancel()
        if let typed { defaults.set(typed, forKey: Keys.city) } else { defaults.removeObject(forKey: Keys.city) }
        for key in [Keys.geocodedCity, Keys.place, Keys.latitude, Keys.longitude, Keys.notFound, Keys.expires] { defaults.removeObject(forKey: key) }
        forgetReading()
        if isOn { lookUp(byThePerson: true) }
        publish()
        onSettingsChanged?()
    }

    func settingsRows() -> [SettingsRow] {
        var rows: [SettingsRow] = [
            .section(key: "weather.section", label: L("settings.weather.section")),
            .toggle(key: Keys.on, label: L("settings.weather.on"), help: L("settings.weather.on.help"), value: isOn),
        ]
        guard isOn else { return rows }
        rows.append(.field(key: Keys.city, label: L("settings.weather.city"), help: nil, value: city ?? "",
                           placeholder: L("settings.weather.city.placeholder"), secure: false))
        // The place found for this city, or that none was; nothing while it has not been looked up.
        if let state = coordinate != nil ? place : notFound ? L("settings.weather.notFound") : nil {
            rows.append(.info(key: "weather.state", label: L("settings.weather.place"), help: nil, value: state))
        }
        return rows
    }

    // MARK: - Requests

    /// The place, then the forecast. `byThePerson`: a switch turned on or a city typed, looked up at once; the page's signal looks
    /// up a place not found yet (an earlier attempt failed or was interrupted) at most every 30 minutes, and never a city not found.
    private func lookUp(byThePerson: Bool) {
        guard isOn, let city else { return }
        if coordinate != nil { fetchIfDue(); return }
        if !byThePerson {
            if notFound { return }
            if let lastGeocode, ProcessInfo.processInfo.systemUptime - lastGeocode < WeatherPolicy.minInterval { return }
        }
        geocode(city)
    }

    private func geocode(_ city: String) {
        guard geocoding != city else { return }
        geocoder?.cancelGeocode()
        geocodeGeneration += 1
        let generation = geocodeGeneration
        let geocoder = CLGeocoder()
        self.geocoder = geocoder
        geocoding = city
        lastGeocode = ProcessInfo.processInfo.systemUptime
        geocodes += 1
        hostLog.info("weather: geocode")
        geocoder.geocodeAddressString(city) { [weak self] placemarks, error in
            DispatchQueue.main.async { self?.geocoded(generation, city: city, placemarks: placemarks, error: error) }
        }
    }

    private func geocoded(_ generation: Int, city: String, placemarks: [CLPlacemark]?, error: Error?) {
        guard generation == geocodeGeneration else { return }
        geocoder = nil
        geocoding = nil
        guard isOn, self.city == city else { return }
        let mark = placemarks?.first
        let position = mark?.location.flatMap { WeatherPolicy.coarse(latitude: $0.coordinate.latitude, longitude: $0.coordinate.longitude) }
        if let position {
            hostLog.info("weather: geocode, found")
            defaults.set(city, forKey: Keys.geocodedCity)
            defaults.set(WeatherPolicy.cleanPlace(locality: mark?.locality, name: mark?.name) ?? city, forKey: Keys.place)
            defaults.set(position.latitude, forKey: Keys.latitude)
            defaults.set(position.longitude, forKey: Keys.longitude)
            defaults.removeObject(forKey: Keys.notFound)
            fetchIfDue()
        } else if error == nil || (error as? CLError)?.code == .geocodeFoundNoResult || (error as? CLError)?.code == .geocodeFoundPartialResult {
            hostLog.info("weather: geocode, not found")
            defaults.set(true, forKey: Keys.notFound)
        } else {
            // Offline, or Apple's own limit: nothing is kept, the page's signal tries again later.
            hostLog.info("weather: geocode, failed")
        }
        publish()
        onSettingsChanged?()
    }

    private func fetchIfDue() {
        guard isOn, fetch == nil, let coordinate, let url = WeatherPolicy.forecastURL(coordinate) else { return }
        let now = Self.now
        let here = "\(coordinate.latitude),\(coordinate.longitude)"
        guard WeatherPolicy.isDue(now: now, lastAttempt: time(Keys.lastAttempt), expires: time(Keys.expires),
                                  samePlace: defaults.string(forKey: Keys.attemptedPlace) == here) else { return }
        defaults.set(now, forKey: Keys.lastAttempt)
        defaults.set(here, forKey: Keys.attemptedPlace)
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalAndRemoteCacheData, timeoutInterval: WeatherPolicy.timeout)
        request.httpShouldHandleCookies = false
        for (name, value) in WeatherPolicy.requestHeaders(version: Product.version, repository: Product.repository,
                                                          lastModified: defaults.string(forKey: Keys.lastModified)) {
            request.setValue(value, forHTTPHeaderField: name)
        }
        fetches += 1
        fetchGeneration += 1
        let generation = fetchGeneration
        hostLog.info("weather: fetch")
        fetch = WeatherFetch(request: request) { [weak self] result in self?.fetched(generation, result) }
    }

    private func fetched(_ generation: Int, _ result: WeatherFetch.Result) {
        guard generation == fetchGeneration else { return }
        fetch = nil
        guard isOn else { return }
        hostLog.info("weather: fetch, status \(result.status ?? 0, privacy: .public)")
        if let expires = WeatherPolicy.httpDate(result.expires) { defaults.set(expires.timeIntervalSince1970, forKey: Keys.expires) }
        switch WeatherPolicy.answer(status: result.status) {
        case .fresh:
            if result.status == 203 { hostLog.notice("weather: MET Norway says this product is deprecated") }
            guard let entries = result.entries, let data = try? JSONEncoder().encode(entries) else {
                hostLog.notice("weather: the forecast was refused")
                break
            }
            defaults.set(data, forKey: Keys.entries)
            defaults.set(Self.now, forKey: Keys.confirmedAt)
            if let kept = result.lastModified.flatMap(WeatherPolicy.keptHTTPDate) {
                defaults.set(kept, forKey: Keys.lastModified)
            } else {
                defaults.removeObject(forKey: Keys.lastModified)
            }
        case .notModified:
            if entries.isEmpty {
                // Nothing kept to confirm: the next request asks for the whole forecast.
                defaults.removeObject(forKey: Keys.lastModified)
            } else {
                defaults.set(Self.now, forKey: Keys.confirmedAt)
            }
        case .failed:
            // Waits 30 minutes like any request (WeatherPolicy.isDue): no retry storm.
            break
        }
        publish()
    }

    private func cancel() {
        geocoder?.cancelGeocode()
        geocoder = nil
        geocoding = nil
        geocodeGeneration += 1
        fetch?.cancel()
        fetch = nil
        fetchGeneration += 1
    }

    /// The reading goes; the last attempt and `Expires` stay (the rule of 30 minutes holds across a switch turned off and on).
    private func forgetReading() {
        for key in [Keys.entries, Keys.confirmedAt, Keys.lastModified] { defaults.removeObject(forKey: key) }
    }

    // MARK: - Test bench

    #if SHELLTOWN_TEST_BUILD
    /// Whether it is on, the requests made since launch, and what the page is told.
    func testStatus() -> [String: Any] {
        let event = hostEvent
        return ["on": isOn, "requests": geocodes + fetches, "geocodes": geocodes, "fetches": fetches,
                "state": event["state"] ?? NSNull(), "event": event, "inFlight": geocoder != nil || fetch != nil]
    }
    #endif
}

/// One forecast request, in an ephemeral session of its own (no cookie, no cache, no credential), its answer bounded and read off
/// the main thread; the result comes back on the main thread.
private final class WeatherFetch: NSObject, URLSessionDataDelegate {
    struct Result {
        let status: Int?
        let expires: String?
        let lastModified: String?
        /// The forecast read from a 200 or 203 answer; nil if it was refused (or any other answer).
        let entries: [WeatherPolicy.Entry]?
    }

    private let request: URLRequest
    private let done: (Result) -> Void
    private var session: URLSession?
    private let queue: OperationQueue = {
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        queue.qualityOfService = .utility
        return queue
    }()
    // Touched on `queue` only.
    private var body = Data()
    private var tooBig = false
    private var redirects = 0

    init(request: URLRequest, done: @escaping (Result) -> Void) {
        self.request = request
        self.done = done
        super.init()
        let configuration = URLSessionConfiguration.privateEphemeral(timeout: WeatherPolicy.timeout, resource: WeatherPolicy.timeout + 5)
        configuration.waitsForConnectivity = false
        let session = URLSession(configuration: configuration, delegate: self, delegateQueue: queue)
        self.session = session
        session.dataTask(with: request).resume()
    }

    func cancel() { session?.invalidateAndCancel() }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        if response.expectedContentLength > Int64(WeatherPolicy.maxBody) {
            tooBig = true
            completionHandler(.cancel)
        } else {
            completionHandler(.allow)
        }
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard !tooBig else { return }
        guard body.count + data.count <= WeatherPolicy.maxBody else {
            tooBig = true
            body = Data()
            dataTask.cancel()
            return
        }
        body.append(data)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        let response = task.response as? HTTPURLResponse
        let status = error == nil && !tooBig ? response?.statusCode : nil
        let entries = WeatherPolicy.answer(status: status) == .fresh ? WeatherPolicy.parseForecast(body) : nil
        let result = Result(status: status, expires: response?.value(forHTTPHeaderField: "Expires"),
                            lastModified: response?.value(forHTTPHeaderField: "Last-Modified"), entries: entries)
        body = Data()
        session.finishTasksAndInvalidate()
        DispatchQueue.main.async { [done] in done(result) }
    }

    /// A redirect is followed only to MET Norway's API over HTTPS, three at most, with the same headers.
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        redirects += 1
        guard redirects <= WeatherPolicy.maxRedirects, WeatherPolicy.mayFollow(newRequest.url) else { return completionHandler(nil) }
        var next = newRequest
        next.httpShouldHandleCookies = false
        for (name, value) in request.allHTTPHeaderFields ?? [:] { next.setValue(value, forHTTPHeaderField: name) }
        completionHandler(next)
    }

    /// The server's certificate is checked as usual; any other challenge is refused.
    func urlSession(_ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        completionHandler(.serverTrustOnly(challenge), nil)
    }
}
