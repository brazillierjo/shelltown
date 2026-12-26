// Quitting while work is running (issue #39): when to ask, what to ask about, and how the host reads the engine's answer.
// Pure logic, Foundation only, tested by tests/host/unit.
//
// Design. The page decides nothing here. Before quitting, the host asks the engine (`host.quitImpact`, read-only counts) over the
// dedicated host connection, chooses the request identifier itself (random, unpredictable by the page) and reads the answer on the
// engine's side of the channel, taking it out of the stream so that the page never sees it. No answer means "unknown", and
// unknown asks. The confirmation is a native alert; nothing the page says can skip or answer it.
import Foundation

/// What a quit would stop right now, as the engine counts it. Sessions and meetings do not overlap.
struct QuitImpact: Equatable {
    var sessions: Int
    var meetings: Int
    var queuedMessages: Int = 0

    var isBusy: Bool { sessions + meetings + queuedMessages > 0 }

    /// The lines of the confirmation: catalog key and count, only for what is not zero.
    var lines: [(key: String, count: Int)] {
        [("quit.sessions", sessions), ("quit.meetings", meetings), ("quit.queuedMessages", queuedMessages)].filter { $0.1 > 0 }
    }
}

enum QuitPolicy {
    enum Decision: Equatable {
        case quitNow
        case confirm(QuitImpact)
        /// The engine did not answer: it is not known whether work is running.
        case confirmUnknown
    }

    /// How long the engine has to answer before the host asks without counts.
    static let probeTimeout: TimeInterval = 1.5

    /// A system shutdown, restart or logout never waits for a dialog, a signal means "end now", and an engine that is not running
    /// carries no work.
    static func needsProbe(systemQuit: Bool, forced: Bool, engineUp: Bool) -> Bool {
        !systemQuit && !forced && engineUp
    }

    static func decision(for answer: QuitImpact?) -> Decision {
        guard let answer else { return .confirmUnknown }
        return answer.isBusy ? .confirm(answer) : .quitNow
    }

    // MARK: Channel

    static let method = "host.quitImpact"
    private static let idPrefix = "host-quit-"

    /// Identifier of a question: the page cannot guess it, so it cannot forge the answer.
    static func newRequestID() -> String {
        var generator = SystemRandomNumberGenerator()
        let hex = (0..<16).map { _ in String(format: "%02x", UInt8.random(in: 0...255, using: &generator)) }.joined()
        return idPrefix + hex
    }

    static func requestLine(id: String) -> Data {
        Data("{\"type\":\"request\",\"id\":\"\(id)\",\"method\":\"\(method)\",\"params\":{}}".utf8)
    }

    /// Cheap test on every line while a question is pending: only a line that carries our identifier is parsed.
    static func mentions(_ line: String, id: String) -> Bool {
        line.contains("\"\(id)\"")
    }

    /// The engine's answer to our question, or nil for anything else (an error, another shape, another request).
    static func answer(in line: String, id: String) -> QuitImpact? {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any],
              object["type"] as? String == "response", object["id"] as? String == id, object["ok"] as? Bool == true,
              let result = object["result"] as? [String: Any],
              let sessions = result["sessions"] as? Int, let meetings = result["meetings"] as? Int,
              sessions >= 0, meetings >= 0
        else { return nil }
        let queued = result["queuedMessages"] as? Int ?? 0
        guard queued >= 0 else { return nil }
        return QuitImpact(sessions: sessions, meetings: meetings, queuedMessages: queued)
    }
}
