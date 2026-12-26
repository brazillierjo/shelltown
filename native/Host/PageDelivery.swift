// Engine to page: groups the lines and hands them to window.__shelltownRecv, at most once every 8 ms.
//
// The lines go in as arguments of callAsyncJavaScript, never in a script's text: no string coming
// from the engine is ever interpreted as code. The function body is a constant.
// Only one delivery at a time: if the page does not keep up, the lines pile up here, then reading the socket stops.
import AppKit
import WebKit

final class PageDelivery {
    private static let recvBody = """
    if (typeof window.__shelltownRecv !== 'function') return false;
    window.__shelltownRecv(lignes);
    return true;
    """
    private static let hostBody = """
    if (typeof window.__shelltownHost !== 'function') return false;
    window.__shelltownHost(evenement);
    return true;
    """

    static let visibleInterval: CFTimeInterval = 0.008
    /// Window closed or covered: nothing is drawn, no point waking the page at every frame.
    static let hiddenInterval: CFTimeInterval = 0.25
    private static let retryInterval: CFTimeInterval = 0.05
    /// About 10 s of attempts for a page that has not accepted anything yet.
    private static let maxStartupFailures = 200
    private static let batchMaxBytes = 1024 * 1024
    private static let batchMaxLines = 4096
    private static let highWater = 64 * 1024 * 1024
    private static let lowWater = 16 * 1024 * 1024

    private enum Item {
        case line(String)
        case host([String: Any])
    }

    private enum Batch {
        case lines([String])
        case host([String: Any])
    }

    weak var webView: WKWebView?
    /// Called on the main thread or the read queue: true asks to stop reading the socket.
    var onBackpressure: ((Bool) -> Void)?

    private let lock = NSLock()
    private var pending = [Item]()
    private var pendingHead = 0
    private var pendingBytes = 0
    private var paused = false
    private var pumpScheduled = false

    // Fil principal seulement.
    private var inFlight = false
    private var pageEpoch = 0
    /// The page has already accepted a batch. Before that, an error means "not ready yet", not "batch refused".
    private var pageConfirmed = false
    private var startupFailures = 0
    private var lastDelivery: CFTimeInterval = 0
    private var interval = PageDelivery.visibleInterval

    private(set) var deliveries = 0
    private(set) var deliveredLines = 0
    private(set) var failedDeliveries = 0
    private(set) var notReadyRetries = 0
    private(set) var minGap: CFTimeInterval = .infinity

    func resetStatistics() {
        deliveries = 0
        deliveredLines = 0
        failedDeliveries = 0
        notReadyRetries = 0
        minGap = .infinity
        lastGapReference = 0
    }

    private var lastGapReference: CFTimeInterval = 0

    // MARK: Producers (any thread)

    func append(lines: [String]) {
        var bytes = 0
        for line in lines { bytes += line.utf8.count }
        lock.lock()
        for line in lines { pending.append(.line(line)) }
        pendingBytes += bytes
        let shouldPause = !paused && pendingBytes > Self.highWater
        if shouldPause { paused = true }
        let schedule = !pumpScheduled
        pumpScheduled = true
        lock.unlock()
        if shouldPause { onBackpressure?(true) }
        if schedule { DispatchQueue.main.async { [weak self] in self?.pump() } }
    }

    func append(hostEvent: [String: Any]) {
        lock.lock()
        pending.append(.host(hostEvent))
        let schedule = !pumpScheduled
        pumpScheduled = true
        lock.unlock()
        if schedule { DispatchQueue.main.async { [weak self] in self?.pump() } }
    }

    // MARK: Consumer (main thread)

    func setPageVisible(_ visible: Bool) {
        interval = visible ? Self.visibleInterval : Self.hiddenInterval
        if visible { pump() }
    }

    /// A new page is starting: what was meant for the old one no longer makes sense, it will ask for an initial state again.
    func resetForNewPage(initialEvents: [[String: Any]]) {
        lock.lock()
        pending = initialEvents.map { .host($0) }
        pendingHead = 0
        pendingBytes = 0
        let wasPaused = paused
        paused = false
        lock.unlock()
        if wasPaused { onBackpressure?(false) }
        pageEpoch += 1
        pageConfirmed = false
        startupFailures = 0
        inFlight = false
        pump()
    }

    private func pump() {
        lock.lock()
        pumpScheduled = false
        lock.unlock()
        guard !inFlight, let webView else { return }
        let now = CACurrentMediaTime()
        let wait = lastDelivery + interval - now
        if wait > 0 {
            scheduleLater(wait)
            return
        }
        guard let batch = takeBatch() else { return }
        inFlight = true
        lastDelivery = now
        if lastGapReference > 0 { minGap = min(minGap, now - lastGapReference) }
        lastGapReference = now
        send(batch, to: webView)
    }

    private func scheduleLater(_ delay: CFTimeInterval) {
        lock.lock()
        let schedule = !pumpScheduled && pendingHead < pending.count
        if schedule { pumpScheduled = true }
        lock.unlock()
        if schedule {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.pump() }
        }
    }

    private func takeBatch() -> Batch? {
        lock.lock()
        defer { lock.unlock() }
        guard pendingHead < pending.count else {
            pending.removeAll(keepingCapacity: true)
            pendingHead = 0
            return nil
        }
        if case .host(let event) = pending[pendingHead] {
            pendingHead += 1
            compactIfNeeded()
            return .host(event)
        }
        var lines = [String]()
        var bytes = 0
        while pendingHead < pending.count, lines.count < Self.batchMaxLines {
            guard case .line(let line) = pending[pendingHead] else { break }
            let size = line.utf8.count
            if !lines.isEmpty, bytes + size > Self.batchMaxBytes { break }
            lines.append(line)
            bytes += size
            pendingHead += 1
        }
        pendingBytes -= bytes
        compactIfNeeded()
        if paused, pendingBytes < Self.lowWater {
            paused = false
            let notify = onBackpressure
            DispatchQueue.main.async { notify?(false) }
        }
        return .lines(lines)
    }

    private func compactIfNeeded() {
        if pendingHead > 8192, pendingHead * 2 > pending.count {
            pending.removeFirst(pendingHead)
            pendingHead = 0
        }
    }

    private func putBackAtHead(_ batch: Batch) {
        lock.lock()
        defer { lock.unlock() }
        switch batch {
        case .host(let event):
            pending.insert(.host(event), at: pendingHead)
        case .lines(let lines):
            pending.insert(contentsOf: lines.map { Item.line($0) }, at: pendingHead)
            for line in lines { pendingBytes += line.utf8.count }
        }
    }

    private func send(_ batch: Batch, to webView: WKWebView) {
        let body: String
        let arguments: [String: Any]
        let lineCount: Int
        switch batch {
        case .lines(let lines):
            body = Self.recvBody
            arguments = ["lignes": lines]
            lineCount = lines.count
        case .host(let event):
            body = Self.hostBody
            arguments = ["evenement": event]
            lineCount = 0
        }
        let epoch = pageEpoch
        webView.callAsyncJavaScript(body, arguments: arguments, in: nil, in: .page) { [weak self] result in
            // Result of a batch meant for the old page: it no longer has a recipient.
            guard let self, epoch == self.pageEpoch else { return }
            self.inFlight = false
            // The delay runs from the end of the previous batch: the page always has 8 ms to draw between two batches.
            self.lastDelivery = CACurrentMediaTime()
            switch result {
            case .success(let value):
                if (value as? Bool) == true {
                    self.pageConfirmed = true
                    self.deliveries += 1
                    self.deliveredLines += lineCount
                    self.pump()
                } else {
                    // The page has not installed its receiver yet: nothing is lost, we retry.
                    self.notReadyRetries += 1
                    self.putBackAtHead(batch)
                    self.scheduleLater(Self.retryInterval)
                }
            case .failure:
                self.failedDeliveries += 1
                // During loading, the document may change under the call: the batch was handed to no one. Losing it
                // would leave the page without the engine's state. After that, it is an exception from the page: we do not loop on it.
                if !self.pageConfirmed, self.startupFailures < Self.maxStartupFailures {
                    self.startupFailures += 1
                    self.putBackAtHead(batch)
                    self.scheduleLater(Self.retryInterval)
                } else {
                    self.pump()
                }
            }
        }
    }
}
