// The microphone beside a conversation's terminal: dictation for Claude Code and Codex alike, transcribed on this Mac by the model of
// the system's own dictation (Speech's `DictationTranscriber`, macOS 26 and later). No audio and no text leaves the Mac.
//
// It listens only after an input the host saw reach the page (`DictationPolicy.attested`), until the next click, a cancel, three
// minutes, another input device or the Mac going to sleep, and hands the page the text heard (`DictationPolicy.event`): the page pastes
// it into the CLI's input box through the engine, without pressing Enter, as the person's own paste. macOS asks once for the
// microphone and for speech recognition; a refusal is said on the page, with the way to the System Settings page that grants it.
import AppKit
import AVFoundation
import Speech

/// Main thread only, like the rest of the app delegate's objects.
final class Dictation {
    /// What the page is told (`DictationPolicy.event`).
    var onEvent: (([String: Any]) -> Void)?
    /// When the person last gave the page an input (seconds since boot), kept by the app's input monitor.
    var lastInput: (() -> TimeInterval?)?

    private var session: AnyObject?
    private var generation = 0
    private var state: DictationPolicy.State = .idle
    private var sleepObserver: NSObjectProtocol?

    init() {
        // Sleep takes the microphone away: the dictation ends there, as when the input device changes later on (`deviceChanged`).
        sleepObserver = NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.willSleepNotification, object: nil,
                                                                          queue: .main) { [weak self] _ in self?.interrupted() }
    }

    /// The microphone went away under the dictation (`DictationPolicy.reaction`): the page leaves "listening" now, with what was
    /// heard, instead of at the end of the three minutes.
    private func interrupted() { end(DictationPolicy.reaction(to: state)) }

    private func end(_ reaction: DictationPolicy.Reaction) {
        switch reaction {
        case .finish: stop()
        case .cancel: cancel()
        case .none: break
        }
    }

    /// The input device changed under the session (`DictationPolicy.deviceChanged`): right after the capture started (headphones
    /// switching to their microphone profile), it starts again once on the new device; otherwise the dictation ends with what
    /// was heard.
    @available(macOS 26, *)
    private func deviceChanged(_ s: DictationSession) {
        let decision = MainActor.assumeIsolated {
            DictationPolicy.deviceChanged(state: state, sinceCaptureStart: s.sinceCaptureStart, restartedBefore: s.restarted)
        }
        switch decision {
        case .restart:
            if !MainActor.assumeIsolated({ s.restartCapture() }) { interrupted() }
        case .end(let reaction):
            end(reaction)
        }
    }

    func run(_ op: DictationPolicy.Op) {
        switch op {
        case .start(let locale):
            guard state == .idle || state == .done || state == .denied || state == .unavailable || state == .failed,
                  DictationPolicy.attested(now: ProcessInfo.processInfo.systemUptime, lastInput: lastInput?()) else { return }
            start(locale: locale)
        case .locales: listLocales()
        case .stop: stop()
        case .cancel: cancel()
        case .settings(let pane): NSWorkspace.shared.open(DictationPolicy.settingsURL(pane))
        }
    }

    /// The page goes away (a reload, the app quitting): the microphone stops, nothing is handed over.
    func cancel() {
        generation += 1
        if #available(macOS 26, *), let s = session as? DictationSession { MainActor.assumeIsolated { s.cancel() } }
        session = nil
        if state != .idle { tell(.idle) }
    }

    private func tell(_ state: DictationPolicy.State, text: String? = nil, level: Double? = nil, reason: String? = nil, locale: String? = nil, progress: Double? = nil) {
        self.state = state
        onEvent?(DictationPolicy.event(state, text: text, level: level, reason: reason, locale: locale ?? self.language, progress: progress))
    }

    /// The language in use for the dictation under way (nil before it is known), repeated on every event of that dictation.
    private var language: String?

    /// The languages the transcriber supports, and which have their model on this Mac, for the page's pickers. Nothing before macOS 26.
    /// No microphone and no model download is involved.
    private func listLocales() {
        guard #available(macOS 26, *) else { onEvent?(DictationPolicy.localesEvent([])); return }
        Task { @MainActor in
            let supported = await DictationTranscriber.supportedLocales
            let installed = Set(await DictationTranscriber.installedLocales.map { $0.identifier(.bcp47) })
            self.onEvent?(DictationPolicy.localesEvent(supported.map { (id: $0.identifier(.bcp47), installed: installed.contains($0.identifier(.bcp47))) }))
        }
    }

    private func start(locale wanted: String?) {
        guard #available(macOS 26, *) else { tell(.unavailable, reason: "system"); return }
        generation += 1
        let mine = generation
        language = wanted
        tell(.preparing)
        Task { @MainActor in
            if let refused = await Self.authorize() { if mine == self.generation { self.tell(.denied, reason: refused.rawValue) }; return }
            guard mine == self.generation else { return }
            let s = DictationSession()
            // The session is dropped when it ends: this closure keeps the controller only that long.
            s.onPhase = { id, progress in
                guard mine == self.generation, self.state == .preparing else { return }
                self.language = id
                self.tell(.preparing, reason: progress == nil ? nil : "download", progress: progress)
            }
            s.onUpdate = { text, level in
                guard mine == self.generation, self.state == .listening else { return }
                // While it listens the page shows the last words only: the whole text goes with `done`.
                self.tell(.listening, text: String(text.suffix(240)), level: level)
            }
            s.onDeviceChange = { [weak s] in if mine == self.generation, let s { self.deviceChanged(s) } }
            self.session = s
            do {
                try await s.start(locale: wanted)
            } catch let failure as DictationSession.Failure {
                if mine == self.generation { self.session = nil; self.tell(failure == .language || failure == .device ? .unavailable : .failed, reason: failure.rawValue) }
                return
            } catch {
                if mine == self.generation { self.session = nil; self.tell(.failed) }
                return
            }
            guard mine == self.generation else { s.cancel(); return }
            self.tell(.listening, text: "", level: 0)
            // Three minutes at most: then it stops by itself and the page gets what was heard.
            try? await Task.sleep(nanoseconds: UInt64(DictationPolicy.maxSeconds * 1_000_000_000))
            if mine == self.generation, self.state == .listening { self.stop() }
        }
    }

    private func stop() {
        guard #available(macOS 26, *), state == .listening, let s = session as? DictationSession else {
            if state == .preparing { cancel() }
            return
        }
        generation += 1
        let mine = generation
        tell(.finishing)
        Task { @MainActor in
            let text = await s.finish(budget: DictationPolicy.finishBudget)
            guard mine == self.generation else { return }
            self.session = nil
            self.tell(.done, text: text)
        }
    }

    /// Asks macOS for the microphone, then for speech recognition, the first time. The one refused, or nil.
    private static func authorize() async -> DictationPolicy.Pane? {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: break
        case .notDetermined: if await AVCaptureDevice.requestAccess(for: .audio) == false { return .microphone }
        default: return .microphone
        }
        switch SFSpeechRecognizer.authorizationStatus() {
        case .authorized: return nil
        case .notDetermined:
            let status = await withCheckedContinuation { (done: CheckedContinuation<SFSpeechRecognizerAuthorizationStatus, Never>) in
                SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0) }
            }
            return status == .authorized ? nil : .speech
        default: return .speech
        }
    }
}

/// One dictation: the microphone through `AVAudioEngine`, converted to the format the transcriber wants, the text it returns.
@available(macOS 26, *)
@MainActor
private final class DictationSession {
    enum Failure: String, Error { case language, device, model }

    /// The language settled on, and the progress 0…1 of its model's download (nil when there is none to wait for).
    var onPhase: ((String, Double?) -> Void)?
    /// The text heard so far (final words, then the words still being heard) and the microphone's level, 0…1.
    var onUpdate: ((String, Double) -> Void)?
    /// The input device changed under the engine (another microphone, headphones plugged in or out or switching profile):
    /// AVAudioEngine stopped by itself and hears nothing more, unless the capture starts again (`restartCapture`).
    var onDeviceChange: (() -> Void)?
    /// Seconds since the capture first started (0 before it has), and whether it was started again after a change of device.
    var sinceCaptureStart: TimeInterval { captureStartedAt.map { ProcessInfo.processInfo.systemUptime - $0 } ?? 0 }
    private(set) var restarted = false

    private let engine = AVAudioEngine()
    private var configurationObserver: NSObjectProtocol?
    private var captureStartedAt: TimeInterval?
    /// The format the analyzer was prepared for: the microphone's, whatever it becomes, is converted to it.
    private var analyzerFormat: AVAudioFormat?
    private var analyzer: SpeechAnalyzer?
    private var input: AsyncStream<AnalyzerInput>.Continuation?
    private var results: Task<Void, Never>?
    private var finalText = AttributedString()
    private var volatileText = AttributedString()
    private var level = 0.0
    private var lastUpdate = 0.0
    private var pending = false
    private var tapped = false

    private var text: String { String((finalText + volatileText).characters) }

    /// `chosen` is the person's language (a BCP-47 tag), or nil for the Mac's first language. A chosen language the transcriber does not
    /// support is a failure that names it: never English instead. Only "the Mac's language" falls back to English, as before, and the
    /// page is told which language is in use either way.
    func start(locale chosen: String?) async throws {
        let locale: Locale
        if let chosen {
            guard let found = await DictationTranscriber.supportedLocale(equivalentTo: Locale(identifier: chosen)) else { throw Failure.language }
            locale = found
        } else {
            let wanted = Locale(identifier: Locale.preferredLanguages.first ?? "en-US")
            var found = await DictationTranscriber.supportedLocale(equivalentTo: wanted)
            if found == nil { found = await DictationTranscriber.supportedLocale(equivalentTo: Locale(identifier: "en-US")) }
            guard let system = found else { throw Failure.language }
            locale = system
        }
        let transcriber = DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
        onPhase?(locale.identifier(.bcp47), nil)
        // The model of that language, downloaded by the system the first time, with its progress for the page.
        do {
            if let request = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
                let id = locale.identifier(.bcp47)
                onPhase?(id, 0)
                let progress = request.progress
                let watcher = Task { @MainActor [weak self] in
                    var shown = 0
                    while !Task.isCancelled {
                        try? await Task.sleep(nanoseconds: 250_000_000)
                        let percent = Int((progress.fractionCompleted * 100).rounded())
                        if percent != shown { shown = percent; self?.onPhase?(id, progress.fractionCompleted) }
                    }
                }
                defer { watcher.cancel() }
                try await request.downloadAndInstall()
            }
        } catch { throw Failure.model }
        let microphone = engine.inputNode.outputFormat(forBus: 0)
        guard microphone.channelCount > 0, microphone.sampleRate > 0 else { throw Failure.device }
        let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber], considering: microphone) ?? microphone
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        try await analyzer.prepareToAnalyze(in: format)
        self.analyzer = analyzer
        let (stream, continuation) = AsyncStream<AnalyzerInput>.makeStream(bufferingPolicy: .bufferingNewest(256))
        input = continuation
        results = Task { [weak self] in
            do {
                for try await result in transcriber.results {
                    guard let self else { return }
                    if result.isFinal { self.finalText += result.text; self.volatileText = AttributedString() } else { self.volatileText = result.text }
                    self.changed()
                }
            } catch { /* the analysis ended: what was heard stays */ }
        }
        analyzerFormat = format
        configurationObserver = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine,
                                                                       queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.onDeviceChange?() }
        }
        do { try startCapture() } catch { stopAudio(); throw Failure.device }
        try await analyzer.start(inputSequence: stream)
    }

    /// The microphone into the analyzer, in whatever format the device now in place gives, converted to the analyzer's; the engine
    /// started. The audio thread converts and hands over; the level goes to the main thread.
    private func startCapture() throws {
        guard let format = analyzerFormat, let continuation = input else { throw Failure.device }
        let microphone = engine.inputNode.outputFormat(forBus: 0)
        guard microphone.channelCount > 0, microphone.sampleRate > 0 else { throw Failure.device }
        let converter = format == microphone ? nil : AVAudioConverter(from: microphone, to: format)
        engine.inputNode.installTap(onBus: 0, bufferSize: 4096, format: microphone) { [weak self] buffer, _ in
            let level = DictationPolicy.level(rms: Self.rms(buffer))
            if let converted = Self.convert(buffer, with: converter, to: format) { continuation.yield(AnalyzerInput(buffer: converted)) }
            DispatchQueue.main.async { self?.heard(level) }
        }
        tapped = true
        engine.prepare()
        try engine.start()
        if captureStartedAt == nil { captureStartedAt = ProcessInfo.processInfo.systemUptime }
    }

    /// The capture once more, on the device now in place (`DictationPolicy.deviceChanged`); the analyzer and what it heard stay.
    /// True when it listens again.
    func restartCapture() -> Bool {
        restarted = true
        if tapped { engine.inputNode.removeTap(onBus: 0); tapped = false }
        engine.stop()
        do { try startCapture(); return true } catch { stopAudio(); return false }
    }

    /// Stops listening, lets the last words be transcribed for at most `budget` seconds, returns the text.
    func finish(budget: TimeInterval) async -> String {
        stopAudio()
        input?.finish()
        if let analyzer {
            await Self.firstOf(budget: budget) { try? await analyzer.finalizeAndFinishThroughEndOfInput() }
            await analyzer.cancelAndFinishNow()
        }
        // The results' loop takes what the analyzer delivered last.
        for _ in 0..<5 { await Task.yield() }
        results?.cancel()
        return text
    }

    func cancel() {
        stopAudio()
        input?.finish()
        results?.cancel()
        if let analyzer { Task { await analyzer.cancelAndFinishNow() } }
    }

    private func stopAudio() {
        if let configurationObserver { NotificationCenter.default.removeObserver(configurationObserver); self.configurationObserver = nil }
        if tapped { engine.inputNode.removeTap(onBus: 0); tapped = false }
        engine.stop()
    }

    private func heard(_ level: Double) {
        self.level = level
        changed()
    }

    /// The page is told at most every `updateInterval`, the last state always.
    private func changed() {
        let now = ProcessInfo.processInfo.systemUptime
        if now - lastUpdate >= DictationPolicy.updateInterval {
            lastUpdate = now
            onUpdate?(text, level)
        } else if !pending {
            pending = true
            DispatchQueue.main.asyncAfter(deadline: .now() + DictationPolicy.updateInterval) { [weak self] in
                guard let self else { return }
                self.pending = false
                self.lastUpdate = ProcessInfo.processInfo.systemUptime
                self.onUpdate?(self.text, self.level)
            }
        }
    }

    /// Runs `work` and returns when it ends or after `budget` seconds, whichever comes first.
    private static func firstOf(budget: TimeInterval, _ work: @escaping @Sendable () async -> Void) async {
        let gate = Gate()
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            Task { await work(); await gate.open(done) }
            Task { try? await Task.sleep(nanoseconds: UInt64(budget * 1_000_000_000)); await gate.open(done) }
        }
    }

    private actor Gate {
        private var opened = false
        func open(_ done: CheckedContinuation<Void, Never>) {
            guard !opened else { return }
            opened = true
            done.resume()
        }
    }

    private nonisolated static func rms(_ buffer: AVAudioPCMBuffer) -> Float {
        guard let samples = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return 0 }
        var sum: Float = 0
        for i in 0..<Int(buffer.frameLength) { sum += samples[i] * samples[i] }
        return (sum / Float(buffer.frameLength)).squareRoot()
    }

    private nonisolated static func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter?, to format: AVAudioFormat) -> AVAudioPCMBuffer? {
        guard let converter else { return buffer }
        let capacity = AVAudioFrameCount((Double(buffer.frameLength) * format.sampleRate / buffer.format.sampleRate).rounded(.up)) + 1
        guard let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: capacity) else { return nil }
        var given = false
        var error: NSError?
        converter.convert(to: out, error: &error) { _, status in
            if given { status.pointee = .noDataNow; return nil }
            given = true
            status.pointee = .haveData
            return buffer
        }
        return error == nil && out.frameLength > 0 ? out : nil
    }
}
