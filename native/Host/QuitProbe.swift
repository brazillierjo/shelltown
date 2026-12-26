// One question to the engine before quitting (see QuitPolicy). Foundation only.
import Foundation

final class QuitProbe {
    private struct Pending {
        let id: String
        let completion: (QuitImpact?) -> Void
        let deliver: (@escaping () -> Void) -> Void
    }

    private let lock = NSLock()
    private var pending: Pending?

    /// Every batch of lines read from the engine goes through here, on the channel queue. With no question pending (always,
    /// except for a moment when quitting), the lines come back untouched without being read. Our answer is taken out.
    func filter(_ lines: [String]) -> [String] {
        lock.lock()
        let current = pending
        lock.unlock()
        guard let current else { return lines }
        var kept = [String]()
        kept.reserveCapacity(lines.count)
        var answered = false
        for line in lines {
            if !answered, QuitPolicy.mentions(line, id: current.id) {
                answered = true
                finish(id: current.id, impact: QuitPolicy.answer(in: line, id: current.id))
            } else {
                kept.append(line)
            }
        }
        return kept
    }

    /// Asks. `completion` runs exactly once, through `deliver` (the main run loop): with the counts, or with nil when the engine
    /// does not answer in time or answers something else (not synchronised, refused, unreadable).
    func ask(send: (Data) -> Void, timeout: TimeInterval, deliver: @escaping (@escaping () -> Void) -> Void,
             completion: @escaping (QuitImpact?) -> Void) {
        let id = QuitPolicy.newRequestID()
        lock.lock()
        pending = Pending(id: id, completion: completion, deliver: deliver)
        lock.unlock()
        send(QuitPolicy.requestLine(id: id))
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + timeout) { [weak self] in
            self?.finish(id: id, impact: nil)
        }
    }

    private func finish(id: String, impact: QuitImpact?) {
        lock.lock()
        guard let current = pending, current.id == id else {
            lock.unlock()
            return
        }
        pending = nil
        lock.unlock()
        current.deliver { current.completion(impact) }
    }
}
