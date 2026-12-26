// Channel with the engine: the inherited descriptor (`--engine-fd`), JSON lines. Nothing on disk, no name to guess.
// Incoming frames go through the strict reader (StrictJSON); an unreadable line is dropped, never interpreted.
import Foundation

final class EngineLink {
    private let fd: Int32
    private let writeQueue = DispatchQueue(label: "shelltown.notch.write")
    var onFrame: ((String, JSONValue) -> Void)?
    var onClose: (() -> Void)?
    static let maxLine = 8 * 1024 * 1024

    init(fd: Int32) {
        self.fd = fd
    }

    func start() {
        // An empty line first: if the previous helper cut a line, the engine drops it (hote-natif.md).
        writeRaw(Data("\n".utf8))
        let thread = Thread { [weak self] in self?.readLoop() }
        thread.name = "shelltown-notch-read"
        thread.start()
    }

    private func readLoop() {
        var buffer = Data()
        var chunk = [UInt8](repeating: 0, count: 65536)
        var skipping = false
        while true {
            let n = read(fd, &chunk, chunk.count)
            if n <= 0 { break }
            buffer.append(chunk, count: n)
            while let nl = buffer.firstIndex(of: 0x0A) {
                let line = buffer[buffer.startIndex..<nl]
                buffer.removeSubrange(buffer.startIndex...nl)
                if skipping { skipping = false; continue }
                deliver(Data(line))
            }
            if buffer.count > EngineLink.maxLine { buffer.removeAll(); skipping = true; Log.event("ligne-trop-longue") }
        }
        DispatchQueue.main.async { [weak self] in self?.onClose?() }
    }

    private func deliver(_ line: Data) {
        guard !line.isEmpty else { return }
        guard let value = try? StrictJSON.parse(line), var object = value.object, let type = object["type"]?.string else {
            Log.event("trame-illisible")
            return
        }
        object["type"] = nil
        DispatchQueue.main.async { [weak self] in self?.onFrame?(type, .object(object)) }
    }

    func send(_ type: String, _ body: [String: Any] = [:]) {
        var frame = body
        frame["type"] = type
        guard JSONSerialization.isValidJSONObject(frame), let data = try? JSONSerialization.data(withJSONObject: frame, options: [.sortedKeys, .withoutEscapingSlashes]) else { return }
        writeRaw(data + Data("\n".utf8))
    }

    private func writeRaw(_ data: Data) {
        writeQueue.async { [fd] in
            var offset = 0
            data.withUnsafeBytes { raw in
                while offset < data.count {
                    let n = write(fd, raw.baseAddress!.advanced(by: offset), data.count - offset)
                    if n <= 0 { return }
                    offset += n
                }
            }
        }
    }
}
