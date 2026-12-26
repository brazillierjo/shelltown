// Child launch: posix_spawn, descriptors closed by default, allowlisted environment, default signals.
import Darwin
import Foundation

struct SpawnRequest {
    let path: String
    /// Without argv[0].
    let arguments: [String]
    let environment: [String]
    /// Descriptors passed on, with the same number as in the host. All the others are closed.
    let inherited: [Int32]
    /// Receives the child's standard error.
    let stderrWriteFD: Int32?
    /// The child answers for itself before TCC, instead of inheriting the host's rights (decision 0004, point 5).
    var disclaimResponsibility = false
}

enum ChildSpawner {
    private typealias SetDisclaim = @convention(c) (UnsafeMutablePointer<posix_spawnattr_t?>, Int32) -> Int32
    /// Private API, resolved at run time. If it disappears, the child restarts with the host as the responsible process, and the log says so.
    private static let setDisclaim: SetDisclaim? = {
        guard let handle = dlopen(nil, RTLD_NOW), let symbol = dlsym(handle, "responsibility_spawnattrs_setdisclaim") else { return nil }
        return unsafeBitCast(symbol, to: SetDisclaim.self)
    }()

    struct Failure: Error {
        let code: Int32
    }

    /// Returns the pid or the posix_spawn error code.
    static func spawn(_ request: SpawnRequest) -> Result<pid_t, Failure> {
        var actions: posix_spawn_file_actions_t?
        posix_spawn_file_actions_init(&actions)
        defer { posix_spawn_file_actions_destroy(&actions) }
        posix_spawn_file_actions_addopen(&actions, STDIN_FILENO, "/dev/null", O_RDONLY, 0)
        posix_spawn_file_actions_addopen(&actions, STDOUT_FILENO, "/dev/null", O_WRONLY, 0)
        if let stderrFD = request.stderrWriteFD {
            posix_spawn_file_actions_adddup2(&actions, stderrFD, STDERR_FILENO)
        } else {
            posix_spawn_file_actions_addopen(&actions, STDERR_FILENO, "/dev/null", O_WRONLY, 0)
        }
        for fd in request.inherited {
            posix_spawn_file_actions_addinherit_np(&actions, fd)
        }

        var attributes: posix_spawnattr_t?
        posix_spawnattr_init(&attributes)
        defer { posix_spawnattr_destroy(&attributes) }
        let flags = POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGDEF | POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETPGROUP
        posix_spawnattr_setflags(&attributes, Int16(flags))
        var allSignals = sigset_t()
        sigfillset(&allSignals)
        posix_spawnattr_setsigdefault(&attributes, &allSignals)
        var noSignals = sigset_t()
        sigemptyset(&noSignals)
        posix_spawnattr_setsigmask(&attributes, &noSignals)
        // Its own group: a Ctrl-C in a development terminal only affects the host.
        posix_spawnattr_setpgroup(&attributes, 0)
        if request.disclaimResponsibility {
            if let setDisclaim {
                _ = setDisclaim(&attributes, 1)
            } else {
                hostLog.error("responsibility disclaim unavailable: the helper inherits the host's TCC rights")
            }
        }

        var pid: pid_t = 0
        let status = withCStringArray([request.path] + request.arguments) { argv in
            withCStringArray(request.environment) { envp in
                posix_spawn(&pid, request.path, &actions, &attributes, argv, envp)
            }
        }
        guard status == 0 else { return .failure(Failure(code: status)) }
        return .success(pid)
    }

    private static func withCStringArray<R>(_ strings: [String], _ body: (UnsafePointer<UnsafeMutablePointer<CChar>?>) -> R) -> R {
        var pointers: [UnsafeMutablePointer<CChar>?] = strings.map { strdup($0) }
        pointers.append(nil)
        defer { pointers.forEach { free($0) } }
        return pointers.withUnsafeBufferPointer { body($0.baseAddress!) }
    }
}

/// Socket and descriptors: everything is close-on-exec from creation, transmissions go through posix_spawn.
enum Descriptors {
    static func setCloseOnExec(_ fd: Int32) {
        _ = fcntl(fd, F_SETFD, FD_CLOEXEC)
    }

    static func setNonBlocking(_ fd: Int32) {
        let flags = fcntl(fd, F_GETFL)
        if flags >= 0 { _ = fcntl(fd, F_SETFL, flags | O_NONBLOCK) }
    }

    /// Local socket pair. The path exists nowhere on disk: no other process can connect to it.
    static func makeSocketPair(bufferBytes: Int32 = 1024 * 1024) -> (Int32, Int32)? {
        var pair: [Int32] = [-1, -1]
        guard socketpair(AF_UNIX, SOCK_STREAM, 0, &pair) == 0 else { return nil }
        for fd in pair {
            setCloseOnExec(fd)
            var on: Int32 = 1
            setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
            // The default for local sockets (8 KiB) would force a wake-up for every small packet.
            var size = bufferBytes
            setsockopt(fd, SOL_SOCKET, SO_SNDBUF, &size, socklen_t(MemoryLayout<Int32>.size))
            setsockopt(fd, SOL_SOCKET, SO_RCVBUF, &size, socklen_t(MemoryLayout<Int32>.size))
        }
        return (pair[0], pair[1])
    }

    static func makePipe() -> (read: Int32, write: Int32)? {
        var fds: [Int32] = [-1, -1]
        guard pipe(&fds) == 0 else { return nil }
        setCloseOnExec(fds[0])
        setCloseOnExec(fds[1])
        return (fds[0], fds[1])
    }
}

/// Reads a child's standard error and files it in the unified log, at debug level and as private data:
/// nothing is written to disk. The test build also copies it to its own standard error.
/// Lives until the end of the stream, that is, the end of the child.
final class ChildStderrPump {
    private var source: DispatchSourceRead?
    private var retained: ChildStderrPump?

    @discardableResult
    init(fd: Int32, label: String) {
        Descriptors.setNonBlocking(fd)
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: DispatchQueue(label: "app.shelltown.host.stderr", qos: .utility))
        source.setEventHandler { [weak self] in
            var buffer = [UInt8](repeating: 0, count: 16 * 1024)
            let n = read(fd, &buffer, buffer.count)
            if n > 0 {
                let text = String(decoding: buffer[0..<n], as: UTF8.self)
                hostLog.debug("\(label, privacy: .public) : \(text, privacy: .private)")
                #if SHELLTOWN_TEST_BUILD
                FileHandle.standardError.write(Data("[\(label)] \(text)".utf8))
                #endif
            } else if n == 0 || (errno != EAGAIN && errno != EINTR) {
                self?.source?.cancel()
            }
        }
        source.setCancelHandler { [weak self] in
            close(fd)
            self?.retained = nil
        }
        self.source = source
        retained = self
        source.resume()
    }
}
