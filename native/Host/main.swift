// Entry point of the native host.
import AppKit

// A vanished engine must never kill the host through SIGPIPE. Children restart with default signals
// (POSIX_SPAWN_SETSIGDEF in ChildSpawner).
signal(SIGPIPE, SIG_IGN)

let application = NSApplication.shared
let appDelegate = AppDelegate()
application.delegate = appDelegate
application.setActivationPolicy(.regular)
application.run()
