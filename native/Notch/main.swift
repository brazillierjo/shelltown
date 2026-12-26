// Shelltown Notch: native .accessory helper. Notch panel and decision surface.
// Launched by the host with `posix_spawn` and `--engine-fd K`: the descriptor is its only channel with the engine.
// It opens no socket, reads no settings file and never takes focus. The only process it launches is its media bridge (MediaBridge.swift).
import AppKit

signal(SIGPIPE, SIG_IGN)

#if SHELLTOWN_TEST_BUILD
if CommandLine.arguments.contains("--selftest") {
    exit(SelfTest.run() ? 0 : 1)
}
#endif

func parseEngineFD() -> Int32 {
    let args = CommandLine.arguments
    guard let flag = args.firstIndex(of: "--engine-fd"), args.indices.contains(flag + 1), let n = Int32(args[flag + 1]), n > 2 else {
        FileHandle.standardError.write(Data("shelltown-notch : --engine-fd N attendu\n".utf8))
        exit(2)
    }
    return n
}

let engineFD = parseEngineFD()
// The decision channel never goes to a process the helper launches (its media bridge).
_ = fcntl(engineFD, F_SETFD, FD_CLOEXEC)

final class AppDelegate: NSObject, NSApplicationDelegate {
    var controller: NotchController?
    func applicationDidFinishLaunching(_ notification: Notification) {
        let link = EngineLink(fd: engineFD)
        controller = NotchController(link: link)
        controller?.start()
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = AppDelegate()
app.delegate = delegate
app.run()
