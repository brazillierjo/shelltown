// The tools' dock's iOS Simulator: the screen of a simulator, read with `simctl io … screenshot` while the pane shows it, over the room
// the page keeps for it (`SimulatorPolicy` for what the page may ask and what it is told). The pane only shows: `simctl` has no way to
// tap or type, so the person clicks in the app that drives simulators (Xcode's Simulator, else DeviceHub), opened from the pane.
//
// It runs one program, `/usr/bin/xcrun simctl`, with fixed arguments and a short environment; a device is only ever named by a UDID
// `SimulatorPolicy` checked. The screen goes to a private folder of the app's caches and straight into the view: it never reaches
// the page.
import AppKit

/// Main thread only, like the rest of the app delegate's objects.
final class SimulatorPane {
    let view: NSView
    /// What the page is told (`SimulatorPolicy.stateEvent`).
    var onState: (([String: Any]) -> Void)?

    private let screen = NSImageView()
    private var devices: [SimulatorPolicy.Device]?
    private var current: String?
    private var busy = false
    private var failure: String?
    private var visible = false
    private var windowShown = true
    /// The last screen read, as `simctl` wrote it: the same bytes again are not decoded nor drawn.
    private var lastFrame: Data?
    /// A list read is planned while an off simulator is shown.
    private var polling = false
    private var reading = false
    private var listed = false
    /// Screens that could not be read in a row, and whether the pane stopped trying (`SimulatorPolicy.afterScreenFailure`).
    private var screenFailures = 0
    private var screenStopped = false
    /// The developer folder `simctl` runs from, found once (again on the person's refresh); `.some(nil)`: no Xcode. Only touched on
    /// `lookup`, where the signature check runs off the main thread.
    private var developerDir: String??
    private let lookup = DispatchQueue(label: "shelltown.simulator.xcode", qos: .userInitiated)
    private let folder: URL

    init() {
        let container = NSView()
        container.wantsLayer = true
        container.layer?.backgroundColor = NSColor(calibratedRed: 0.024, green: 0.059, blue: 0.063, alpha: 1).cgColor
        screen.imageScaling = .scaleProportionallyUpOrDown
        screen.imageAlignment = .alignCenter
        screen.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(screen)
        NSLayoutConstraint.activate([
            screen.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 12),
            screen.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -12),
            screen.topAnchor.constraint(equalTo: container.topAnchor, constant: 12),
            screen.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -12),
        ])
        view = container
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        folder = caches.appendingPathComponent(Bundle.main.bundleIdentifier ?? "shelltown").appendingPathComponent("simulator", isDirectory: true)
    }

    var state: [String: Any] {
        SimulatorPolicy.stateEvent(devices: devices, current: current, busy: busy, failure: failure)
    }

    func run(_ command: SimulatorPolicy.Command) {
        switch command {
        case .refresh:
            lookup.async { self.developerDir = nil }
            resumeScreen()
            refresh()
        case .select(let udid):
            current = udid
            screen.image = nil
            lastFrame = nil
            resumeScreen()
            report()
            readScreen()
        case .boot(let udid): change(["boot", udid], udid: udid)
        case .shutdown(let udid): change(["shutdown", udid], udid: udid)
        case .openApp:
            for id in SimulatorPolicy.appBundleIDs {
                if let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) {
                    NSWorkspace.shared.openApplication(at: url, configuration: NSWorkspace.OpenConfiguration())
                    return
                }
            }
            failure = "no_app"
            report()
        }
    }

    /// The window controller shows or hides the view (the dock's simulator tool, nothing of the page over it).
    func setVisible(_ on: Bool) {
        guard on != visible else { return }
        visible = on
        if on {
            resumeScreen()
            if !listed { refresh() }
            readScreen()
        }
    }

    private func report() { onState?(state) }

    /// The screen is read again from now on, its count of failures cleared.
    private func resumeScreen() {
        screenFailures = 0
        screenStopped = false
        if failure == SimulatorPolicy.noScreenFailure { failure = nil; report() }
    }

    /// The reads stopped: the page says the screen is not available, and while the pane shows, the list is read again and one
    /// screen tried every `stoppedPollInterval` (a failure more stops them again, a screen read brings them back).
    private func stopScreen() {
        screenStopped = true
        if failure == nil { failure = SimulatorPolicy.noScreenFailure; report() }
        pollLater(after: SimulatorPolicy.stoppedPollInterval)
    }

    /// One list read planned `delay` from now, while the pane shows; with the reads stopped, it also tries one screen.
    private func pollLater(after delay: TimeInterval) {
        guard !polling else { return }
        polling = true
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
            self.polling = false
            guard self.visible, self.windowShown else { return }
            if self.screenStopped {
                self.screenStopped = false
                self.screenFailures = SimulatorPolicy.probeFailures
            }
            self.refresh()
        }
    }

    private func refresh() {
        listed = true
        xcrun(["simctl", "list", "devices", "available", "-j"]) { [weak self] status, out in
            guard let self else { return }
            self.devices = status == 0 ? SimulatorPolicy.devices(fromList: out) : nil
            if let devices = self.devices, let c = self.current, !devices.contains(where: { $0.udid == c }) { self.current = nil }
            if self.current == nil { self.current = self.devices?.first(where: \.booted)?.udid ?? self.devices?.first?.udid }
            // A boot or a shutdown that failed stays said until the next one; a list read again only says whether simctl answers.
            if status != 0 { self.failure = "unavailable" } else if self.failure == "unavailable" { self.failure = nil }
            self.report()
            self.readScreen()
        }
    }

    private func change(_ args: [String], udid: String) {
        guard !busy else { return }
        let boot = args[0] == "boot"
        busy = true
        failure = nil
        current = udid
        resumeScreen()
        report()
        xcrun(["simctl"] + args) { [weak self] status, _ in
            guard let self else { return }
            self.busy = false
            if status != 0 { self.failure = boot ? "boot_failed" : "shutdown_failed" }
            if !boot { self.screen.image = nil; self.lastFrame = nil }
            self.refresh()
        }
    }

    /// The window shows (not minimised, not hidden behind others): only then is a screen worth reading.
    func setWindowShown(_ on: Bool) {
        guard on != windowShown else { return }
        windowShown = on
        if on { resumeScreen(); readScreen() }
    }

    /// Reads the shown device's screen, then again `frameInterval` later, as long as the pane shows a booted device in a window on
    /// screen. The file is read and decoded off the main thread, and an unchanged screen is not drawn again. A screen that cannot be
    /// read (the device shut down meanwhile) clears the last one, has the list read again, and after a few in a row stops the reads.
    private func readScreen() {
        guard visible, windowShown, !reading, !screenStopped, let udid = current else { return }
        guard devices?.first(where: { $0.udid == udid })?.booted == true else {
            // Off: not a screen that cannot be read.
            screenFailures = 0
            if failure == SimulatorPolicy.noScreenFailure { failure = nil; report() }
            // Shown while off: the list is read again now and then, so a boot from Xcode or elsewhere brings its screen.
            if !busy { pollLater(after: 3) }
            return
        }
        reading = true
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let file = folder.appendingPathComponent("screen.jpg")
        xcrun(["simctl", "io", udid, "screenshot", "--type=jpeg", file.path]) { [weak self] status, _ in
            guard let self else { return }
            let previous = self.lastFrame
            DispatchQueue.global(qos: .userInitiated).async {
                let data = status == 0 ? try? Data(contentsOf: file) : nil
                try? FileManager.default.removeItem(at: file)
                var decoded: CGImage?
                if let data, data != previous, let source = CGImageSourceCreateWithData(data as CFData, nil) {
                    decoded = CGImageSourceCreateImageAtIndex(source, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
                }
                DispatchQueue.main.async {
                    self.reading = false
                    guard udid == self.current else { self.readScreen(); return }
                    guard data != nil else {
                        self.screen.image = nil
                        self.lastFrame = nil
                        self.screenFailures += 1
                        let next = SimulatorPolicy.afterScreenFailure(self.screenFailures)
                        if next.stop { self.stopScreen(); return }
                        if next.refreshList { self.refresh(); return }
                        guard self.visible, self.windowShown else { return }
                        DispatchQueue.main.asyncAfter(deadline: .now() + SimulatorPolicy.frameInterval) { self.readScreen() }
                        return
                    }
                    self.screenFailures = 0
                    if self.failure == SimulatorPolicy.noScreenFailure { self.failure = nil; self.report() }
                    if let decoded, let data {
                        self.lastFrame = data
                        self.screen.image = NSImage(cgImage: decoded, size: .zero)
                    }
                    guard self.visible, self.windowShown else { return }
                    DispatchQueue.main.asyncAfter(deadline: .now() + SimulatorPolicy.frameInterval) { self.readScreen() }
                }
            }
        }
    }

    /// The developer folder of an installed Xcode whose signature holds (`SimulatorPolicy.developerDirectory`), nil without one.
    /// On `lookup` only: checking Xcode's signature hashes all its files (seconds), so it is done once, again on the person's refresh.
    /// Paths are taken with their symbolic links resolved, so the folder that runs is the one whose signature was checked.
    private func developerDirectory() -> String? {
        dispatchPrecondition(condition: .onQueue(lookup))
        if let known = developerDir { return known }
        func resolved(_ path: String) -> String { URL(fileURLWithPath: path).resolvingSymlinksInPath().path }
        let selected = (try? FileManager.default.destinationOfSymbolicLink(atPath: SimulatorPolicy.selectedDeveloperLink)).map(resolved)
        let apps = NSWorkspace.shared.urlsForApplications(withBundleIdentifier: SimulatorPolicy.xcodeBundleID).map { resolved($0.path) }
        let found = SimulatorPolicy.developerDirectory(selected: selected, xcodeApps: apps, exists: { FileManager.default.fileExists(atPath: $0) },
                                                       trusted: { CodeIdentity.satisfies(path: $0, requirement: SimulatorPolicy.xcodeRequirement, nestedCode: false) })
        if found == nil { hostLog.info("simulator: no Xcode with a valid Apple signature") }
        developerDir = .some(found)
        return found
    }

    /// `/usr/bin/xcrun` with `args` and the developer folder of an installed Xcode, its standard output collected; the completion
    /// runs on the main thread. Stopped after `commandTimeout`. Without Xcode nothing runs: the completion says it failed.
    private func xcrun(_ args: [String], completion: @escaping (Int32, Data) -> Void) {
        lookup.async {
            guard let developer = self.developerDirectory() else {
                DispatchQueue.main.async { completion(-1, Data()) }
                return
            }
            self.launch(args, developer: developer, completion: completion)
        }
    }

    private func launch(_ args: [String], developer: String, completion: @escaping (Int32, Data) -> Void) {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
        process.arguments = args
        process.environment = ["PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "HOME": NSHomeDirectory(), "LANG": "en_US.UTF-8", "DEVELOPER_DIR": developer]
        let out = Pipe()
        process.standardOutput = out
        process.standardError = FileHandle.nullDevice
        process.standardInput = FileHandle.nullDevice
        DispatchQueue.global(qos: .userInitiated).async {
            do { try process.run() } catch {
                DispatchQueue.main.async { completion(-1, Data()) }
                return
            }
            let timer = DispatchWorkItem { if process.isRunning { process.terminate() } }
            DispatchQueue.global().asyncAfter(deadline: .now() + SimulatorPolicy.commandTimeout, execute: timer)
            let data = out.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            timer.cancel()
            let status = process.terminationStatus
            DispatchQueue.main.async { completion(status, data) }
        }
    }
}
