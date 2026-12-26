// Fake engine and fake notch helper, to test the host without the real engine. Never in the bundle.
//
// Engine: --client-fd N [--host-fd H] [--notch-fd M]. Repeats every received line, except the {"t":"..."} commands below and the real
// page's own protocol frames ({"type":"hello"}, {"type":"request"}), which it drops.
// Helper: --engine-fd K. Answers the engine's pings.
// Both stop by themselves when their descriptor closes, as the real ones will.
//
//   self-report         returns pid, argv, environment and open descriptors (the helper answers through the engine)
//   log-to {path}       records its events (end of file, SIGTERM, exit) in a file
//   crash, abort        exits at once with code 42, or through abort()
//   partial-then-crash  writes an incomplete line, then exits
//   hostile             emits hostile lines, including invalid bytes
//   flood {n,size,then} emits n numbered lines, then exits at once if then is "exit"
//   ignore-eof          no longer stops at end of file
//   ignore-sigterm      also ignores SIGTERM
//   pause-reading {ms}  stops reading for a while
//   notch-ping          ping to the helper, answer {"t":"notch-pong",...}
//   notch-report        the helper's self-report
//   notch-crash         crashes the helper
//   quit-impact {sessions,meetings,queuedMessages}  what it then answers when the host asks what a quit would stop
//   quit-silent         no longer answers that question
//
// On --host-fd, the host's own connection, it answers `host.quitImpact` as the real engine does: nothing running, unless told.
import Darwin
import Foundation

// Recorded on entry, before this program changes anything.
var initialPipeAction = sigaction()
sigaction(SIGPIPE, nil, &initialPipeAction)
let sigpipeWasDefault = unsafeBitCast(initialPipeAction.__sigaction_u.__sa_handler, to: Int.self) == 0
var initialBlocked = sigset_t()
pthread_sigmask(SIG_SETMASK, nil, &initialBlocked)

let arguments = CommandLine.arguments

func value(of flag: String) -> Int32? {
    guard let i = arguments.firstIndex(of: flag), i + 1 < arguments.count else { return nil }
    return Int32(arguments[i + 1])
}

var logPath: String?

func note(_ text: String) {
    guard let logPath else { return }
    let line = "\(Date().timeIntervalSince1970) \(getpid()) \(text)\n"
    if let handle = FileHandle(forWritingAtPath: logPath) {
        handle.seekToEndOfFile()
        handle.write(Data(line.utf8))
        try? handle.close()
    } else {
        FileManager.default.createFile(atPath: logPath, contents: Data(line.utf8))
    }
}

func writeAll(_ fd: Int32, _ data: Data) {
    data.withUnsafeBytes { raw in
        var offset = 0
        while offset < raw.count {
            let n = write(fd, raw.baseAddress! + offset, raw.count - offset)
            if n < 0 {
                if errno == EINTR { continue }
                if errno == EAGAIN { usleep(200); continue }
                return
            }
            offset += n
        }
    }
}

func send(_ fd: Int32, _ object: [String: Any]) {
    guard var data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
    data.append(0x0A)
    writeAll(fd, data)
}

/// The environment as the kernel received it at exec (KERN_PROCARGS2), not `environ`: CoreFoundation adds
/// __CF_USER_TEXT_ENCODING to it when any program that loads it starts, which says nothing about what the host passed.
func environmentAtExec() -> [String: String] {
    var mib: [Int32] = [CTL_KERN, KERN_PROCARGS2, getpid()]
    var size = 0
    guard sysctl(&mib, 3, nil, &size, nil, 0) == 0, size > 0 else { return [:] }
    var buffer = [UInt8](repeating: 0, count: size)
    guard sysctl(&mib, 3, &buffer, &size, nil, 0) == 0, size > MemoryLayout<Int32>.size else { return [:] }
    let argc = buffer.withUnsafeBytes { Int($0.load(as: Int32.self)) }
    var i = MemoryLayout<Int32>.size
    // Executable path, then padding zeros.
    while i < size, buffer[i] != 0 { i += 1 }
    while i < size, buffer[i] == 0 { i += 1 }
    func nextString() -> String? {
        guard i < size else { return nil }
        let start = i
        while i < size, buffer[i] != 0 { i += 1 }
        defer { i += 1 }
        return String(decoding: buffer[start..<i], as: UTF8.self)
    }
    for _ in 0..<argc { _ = nextString() }
    var out = [String: String]()
    while let text = nextString(), !text.isEmpty {
        if let eq = text.firstIndex(of: "=") { out[String(text[..<eq])] = String(text[text.index(after: eq)...]) }
    }
    return out
}

/// Who answers for this process before TCC. Private function, reserved for this fake test engine.
func responsiblePid() -> Int {
    typealias Fn = @convention(c) (pid_t) -> pid_t
    guard let handle = dlopen(nil, RTLD_NOW), let symbol = dlsym(handle, "responsibility_get_pid_responsible_for_pid") else { return -1 }
    return Int(unsafeBitCast(symbol, to: Fn.self)(getpid()))
}

func selfReport(role: String) -> [String: Any] {
    var fds = [[String: Any]]()
    for fd in Int32(0)..<Int32(256) {
        let flags = fcntl(fd, F_GETFD)
        guard flags >= 0 else { continue }
        var info = stat()
        fstat(fd, &info)
        let type: String
        switch info.st_mode & S_IFMT {
        case S_IFSOCK: type = "socket"
        case S_IFIFO: type = "pipe"
        case S_IFCHR: type = "character"
        case S_IFREG: type = "file"
        case S_IFDIR: type = "directory"
        default: type = "other"
        }
        fds.append(["fd": Int(fd), "type": type, "cloexec": flags & FD_CLOEXEC != 0])
    }
    return [
        "t": "self-report", "role": role, "pid": Int(getpid()), "ppid": Int(getppid()), "pgid": Int(getpgrp()),
        "argv": arguments, "env": environmentAtExec(), "fds": fds,
        "responsiblePid": responsiblePid(),
        "blockedSignals": Int(initialBlocked),
        "sigpipeDefault": sigpipeWasDefault,
    ]
}

/// Reads lines until end of file. `handler` receives each line, without its line ending.
final class LineReader {
    let fd: Int32
    private var pending = Data()
    init(fd: Int32) { self.fd = fd }

    /// False at end of file.
    func pump(_ handler: (Data) -> Void) -> Bool {
        var buffer = [UInt8](repeating: 0, count: 256 * 1024)
        let n = read(fd, &buffer, buffer.count)
        if n == 0 { return false }
        if n < 0 { return errno == EINTR || errno == EAGAIN }
        pending.append(contentsOf: buffer[0..<n])
        while let newline = pending.firstIndex(of: 0x0A) {
            let line = pending[pending.startIndex..<newline]
            handler(Data(line))
            pending.removeSubrange(pending.startIndex...newline)
        }
        return true
    }
}

func command(in line: Data) -> [String: Any]? {
    (try? JSONSerialization.jsonObject(with: line)) as? [String: Any]
}

// MARK: - Helper

func runNotch(engineFD: Int32) -> Never {
    FileHandle.standardError.write(Data("fake helper: pid \(getpid())\n".utf8))
    let reader = LineReader(fd: engineFD)
    // Resynchronizes the stream after a previous helper crashed, then introduces itself.
    writeAll(engineFD, Data("\n".utf8))
    send(engineFD, ["t": "notch-hello", "pid": Int(getpid())])
    while reader.pump({ line in
        guard let object = command(in: line), let t = object["t"] as? String else { return }
        switch t {
        case "ping": send(engineFD, ["t": "notch-pong", "pid": Int(getpid()), "nonce": object["nonce"] ?? 0])
        case "report": send(engineFD, selfReport(role: "helper"))
        case "crash": _exit(43)
        case "log-to":
            logPath = object["path"] as? String
            note("helper: log opened")
        case "ignore-eof": signal(SIGTERM, SIG_IGN)
        default: break
        }
    }) {}
    note("helper: end of file, exit")
    exit(0)
}

// MARK: - Engine

func emitHostile(clientFD: Int32) {
    // Raw lines, written as is: the real engine would not emit all of them, the host must survive them.
    var lines = [Data]()
    lines.append(Data(#"{"t":"hostile","n":1,"v":"');window.__pwned=1;('"}"#.utf8))
    lines.append(Data(#"{"t":"hostile","n":2,"v":"\");window.__pwned=2;(\""}"#.utf8))
    lines.append(Data("{\"t\":\"hostile\",\"n\":3,\"v\":\"</script><script>window.__pwned=3</script>\"}".utf8))
    lines.append(Data("{\"t\":\"hostile\",\"n\":4,\"v\":\"`${window.__pwned=4}`\"}".utf8))
    // Raw U+2028 and U+2029: line endings for JavaScript before ES2019, valid in a JSON string.
    lines.append(Data("{\"t\":\"hostile\",\"n\":5,\"v\":\"a\u{2028}b\u{2029}c\"}".utf8))
    lines.append(Data("{\"t\":\"hostile\",\"n\":6,\"v\":\"😀é\\\\\"}".utf8))
    // Bytes that are not UTF-8: replaced by U+FFFD, never an invalid string in the page.
    var invalid = Data("{\"t\":\"hostile\",\"n\":7,\"v\":\"".utf8)
    invalid.append(contentsOf: [0xFF, 0xFE, 0xC0, 0x80, 0xED, 0xA0, 0x80])
    invalid.append(Data("\"}".utf8))
    lines.append(invalid)
    // Not JSON at all, and a carriage return before the line ending.
    lines.append(Data("not json at all".utf8))
    lines.append(Data("{\"t\":\"hostile\",\"n\":9}\r".utf8))
    // Empty line, ignored. NUL in the middle of a line, kept.
    lines.append(Data())
    var withNul = Data("{\"t\":\"hostile\",\"n\":10,\"v\":\"a".utf8)
    withNul.append(0)
    withNul.append(Data("b\"}".utf8))
    lines.append(withNul)
    // Recognizable end of batch.
    lines.append(Data("{\"t\":\"hostile-fin\"}".utf8))
    var all = Data()
    for line in lines {
        all.append(line)
        all.append(0x0A)
    }
    writeAll(clientFD, all)
}

func runEngine(clientFD: Int32, notchFD: Int32?, hostFD: Int32?) -> Never {
    FileHandle.standardError.write(Data("fake engine: pid \(getpid())\n".utf8))
    // Final build: no test command. If Contents/Resources/report-here exists, the report is written next to it.
    let folder = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Resources")
    if FileManager.default.fileExists(atPath: folder.appendingPathComponent("report-here").path),
       let data = try? JSONSerialization.data(withJSONObject: selfReport(role: "engine"), options: [.sortedKeys]) {
        try? data.write(to: folder.appendingPathComponent("self-report.json"))
    }
    var ignoreEOF = false
    signal(SIGTERM) { _ in
        note("engine: SIGTERM")
        exit(15)
    }
    let client = LineReader(fd: clientFD)
    let notch = notchFD.map { LineReader(fd: $0) }
    let host = hostFD.map { LineReader(fd: $0) }
    var hostOpen = host != nil
    var quitImpact: [String: Any]? = ["sessions": 0, "meetings": 0, "queuedMessages": 0]
    var clientOpen = true
    var notchOpen = notch != nil
    var pausedUntil = 0.0

    send(clientFD, ["t": "engine-hello", "pid": Int(getpid())])

    func handle(_ line: Data) {
        let object = command(in: line)
        // The real page is on this socket too: its protocol client says hello and asks for things. Never answered, never repeated,
        // so the lines the tests count are their own.
        if let type = object?["type"] as? String, type == "hello" || type == "request" { return }
        guard let object, let t = object["t"] as? String else {
            var echoed = line
            echoed.append(0x0A)
            writeAll(clientFD, echoed)
            return
        }
        switch t {
        case "self-report": send(clientFD, selfReport(role: "engine"))
        case "log-to":
            logPath = object["path"] as? String
            note("engine: log opened")
            if let notchFD { send(notchFD, ["t": "log-to", "path": object["path"] ?? ""]) }
            send(clientFD, ["t": "log-to-ok"])
        case "crash": _exit(42)
        case "abort": abort()
        case "partial-then-crash":
            writeAll(clientFD, Data("{\"t\":\"cut-line\",\"v\":\"".utf8))
            usleep(50_000)
            _exit(42)
        case "hostile": emitHostile(clientFD: clientFD)
        case "flood":
            let n = object["n"] as? Int ?? 1000
            let size = object["size"] as? Int ?? 64
            let pad = String(repeating: "x", count: max(0, size))
            var chunk = Data()
            for i in 0..<n {
                chunk.append(Data("{\"t\":\"flood\",\"i\":\(i),\"pad\":\"\(pad)\"}\n".utf8))
                if chunk.count > 256 * 1024 {
                    writeAll(clientFD, chunk)
                    chunk.removeAll(keepingCapacity: true)
                }
            }
            writeAll(clientFD, chunk)
            send(clientFD, ["t": "flood-fin", "n": n])
            // Last words: the process vanishes while its lines are still in the socket.
            if object["then"] as? String == "exit" { _exit(42) }
        case "ignore-eof":
            ignoreEOF = true
            send(clientFD, ["t": "ignore-eof-ok"])
        case "ignore-sigterm":
            signal(SIGTERM, SIG_IGN)
            send(clientFD, ["t": "ignore-sigterm-ok"])
        case "pause-reading":
            pausedUntil = Date().timeIntervalSince1970 + (object["ms"] as? Double ?? 1000) / 1000
            send(clientFD, ["t": "pause-ok"])
        case "notch-ping":
            if let notchFD { send(notchFD, ["t": "ping", "nonce": object["nonce"] ?? 0]) } else { send(clientFD, ["t": "notch-absent"]) }
        case "notch-report":
            if let notchFD { send(notchFD, ["t": "report"]) } else { send(clientFD, ["t": "notch-absent"]) }
        case "notch-crash":
            if let notchFD { send(notchFD, ["t": "crash"]) }
        case "quit-impact":
            quitImpact = ["sessions": object["sessions"] ?? 0, "meetings": object["meetings"] ?? 0, "queuedMessages": object["queuedMessages"] ?? 0]
            send(clientFD, ["t": "quit-impact-ok"])
        case "quit-silent":
            quitImpact = nil
            send(clientFD, ["t": "quit-silent-ok"])
        case "notch-ignore-sigterm":
            if let notchFD { send(notchFD, ["t": "ignore-eof"]) }
        default:
            var echoed = line
            echoed.append(0x0A)
            writeAll(clientFD, echoed)
        }
    }

    while clientOpen || ignoreEOF {
        var fds = [pollfd]()
        let canRead = Date().timeIntervalSince1970 >= pausedUntil
        if clientOpen && canRead { fds.append(pollfd(fd: clientFD, events: Int16(POLLIN), revents: 0)) }
        if notchOpen, let notchFD { fds.append(pollfd(fd: notchFD, events: Int16(POLLIN), revents: 0)) }
        if hostOpen, let hostFD { fds.append(pollfd(fd: hostFD, events: Int16(POLLIN), revents: 0)) }
        if fds.isEmpty {
            usleep(20_000)
            continue
        }
        let status = poll(&fds, nfds_t(fds.count), 100)
        if status <= 0 { continue }
        for entry in fds where entry.revents != 0 {
            if entry.fd == clientFD {
                if !client.pump(handle) {
                    note("engine: end of file")
                    clientOpen = false
                }
            } else if let notch, entry.fd == notch.fd {
                let alive = notch.pump { line in
                    // A line coming from the helper is handed to the client. An empty line serves as resynchronization.
                    if line.isEmpty { return }
                    var forwarded = line
                    forwarded.append(0x0A)
                    writeAll(clientFD, forwarded)
                }
                if !alive {
                    note("engine: the helper closed its socket")
                    notchOpen = false
                }
            } else if let host, let hostFD, entry.fd == hostFD {
                // The host's own questions. The only one it asks the fake engine: what would quitting stop?
                hostOpen = host.pump { line in
                    guard let request = command(in: line), request["type"] as? String == "request",
                          request["method"] as? String == "host.quitImpact", let id = request["id"] as? String, let quitImpact else { return }
                    send(hostFD, ["type": "response", "id": id, "ok": true, "result": quitImpact])
                }
            }
        }
    }
    note("engine: exit")
    exit(0)
}

signal(SIGPIPE, SIG_IGN)
if let engineFD = value(of: "--engine-fd") {
    runNotch(engineFD: engineFD)
} else if let clientFD = value(of: "--client-fd") {
    runEngine(clientFD: clientFD, notchFD: value(of: "--notch-fd"), hostFD: value(of: "--host-fd"))
} else {
    FileHandle.standardError.write(Data("usage: --client-fd N [--host-fd H] [--notch-fd M] | --engine-fd K\n".utf8))
    exit(2)
}
