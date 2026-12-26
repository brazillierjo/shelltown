// Helper log: one JSON line per event, on stderr (unified log, private data on the host side).
// Never any request content, command or secret: states, verdicts and fingerprint identifiers.
import Foundation

enum Log {
    private static let lock = NSLock()
    private static let start = ProcessInfo.processInfo.systemUptime
    static var path: String? = {
        #if SHELLTOWN_TEST_BUILD
        return ProcessInfo.processInfo.environment["SHELLTOWN_NOTCH_LOG"]
        #else
        return nil
        #endif
    }()
    private static var handle: FileHandle? = {
        guard let p = path else { return nil }
        FileManager.default.createFile(atPath: p, contents: nil, attributes: [.posixPermissions: 0o600])
        return FileHandle(forWritingAtPath: p)
    }()

    static func event(_ name: String, _ fields: [String: Any] = [:]) {
        var line = fields
        line["ev"] = name
        line["t"] = ((ProcessInfo.processInfo.systemUptime - start) * 1000).rounded() / 1000
        guard JSONSerialization.isValidJSONObject(line), let data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys]) else { return }
        lock.lock()
        defer { lock.unlock() }
        let out = data + Data("\n".utf8)
        if let handle { handle.write(out) } else { FileHandle.standardError.write(out) }
    }
}

func rectFields(_ r: CGRect) -> [Double] {
    [Double(r.origin.x), Double(r.origin.y), Double(r.size.width), Double(r.size.height)]
}
