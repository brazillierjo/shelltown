// The tools' dock's iOS Simulator (SimulatorPane.swift): what the page may ask of it, what `simctl` says, what the page is told. Pure
// logic, Foundation only, tested by tests/host/unit.
//
// The page may ask for the list of simulators, to boot or shut one down, to show one, or to open the app that drives them (Xcode's
// Simulator, or DeviceHub). A device is named by its UDID, checked here; nothing else the page sends reaches `simctl`. The page is
// told each device's UDID, name, runtime and state, never a path (`simctl` lists their data folders: dropped here).
import Foundation

enum SimulatorPolicy {
    enum Command: Equatable {
        case refresh
        case boot(String), shutdown(String)
        /// The device whose screen the pane shows, or none.
        case select(String?)
        /// The app where the person clicks and types into the simulator: Xcode's Simulator, else DeviceHub.
        case openApp
    }

    struct Device: Equatable {
        let udid: String
        let name: String
        let runtime: String
        let booted: Bool
    }

    /// A message longer than this is refused before it is parsed.
    static let maxSignalBytes = 512
    /// The screen is read again this long after the last read ended, while the pane shows a booted device.
    static let frameInterval: TimeInterval = 0.4
    /// A `simctl` command that has not answered after this long is stopped.
    static let commandTimeout: TimeInterval = 60
    /// The apps that drive simulators, in order of preference.
    static let appBundleIDs = ["com.apple.iphonesimulator", "com.apple.dt.Devices"]
    /// Xcode, found by its bundle identifier wherever it is installed.
    static let xcodeBundleID = "com.apple.dt.Xcode"
    /// The code signature a candidate Xcode must carry before anything of it runs: Xcode's identifier, signed by Apple itself (the
    /// download from Apple's developer site) or by the Mac App Store (whose leaf certificate has Apple's App Store marker; the store
    /// only signs this identifier for Apple). An app anyone else signed under that identifier, or a real Xcode changed afterwards,
    /// is not Xcode: any app can register itself with LaunchServices under any bundle identifier.
    static let xcodeRequirement = #"identifier "com.apple.dt.Xcode" and (anchor apple or anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9] exists)"#
    /// What follows the `.app` bundle in a developer folder.
    static let developerSuffix = "/Contents/Developer"
    /// Where `xcode-select` keeps the chosen developer folder (a symbolic link; read, never run).
    static let selectedDeveloperLink = "/var/db/xcode_select_link"
    /// Screens that could not be read in a row before the pane stops trying (until the person selects, refreshes, boots, or the pane
    /// shows again).
    static let maxScreenFailures = 3
    /// While the reads are stopped (the page says the screen is not available), the list is read again and one screen tried this
    /// often, as long as the pane shows: a device that boots later, or answers again, brings its screen back.
    static let stoppedPollInterval: TimeInterval = 10
    /// The failures counted before such a try: one more, and the reads stop again until the next try.
    static let probeFailures = maxScreenFailures - 1
    /// The failure the page is told while the reads are stopped.
    static let noScreenFailure = "no_screen"

    /// The developer folder `simctl` runs from (`DEVELOPER_DIR`), or nil when there is no Xcode: then nothing runs (`/usr/bin/xcrun`
    /// with no developer tools raises macOS's "install the command line developer tools?" dialog, and the Command Line Tools have
    /// no `simctl`). The folder `xcode-select` chose, when it is inside an Xcode that exists; else the first Xcode found by its
    /// bundle identifier (`xcodeApps`, absolute paths of `.app` bundles), `/Applications/Xcode.app` first. Either way, only an
    /// Xcode whose `.app` bundle is `trusted` (its signature satisfies `xcodeRequirement`): what `simctl` runs is a child of the app,
    /// with the app's rights, so a bundle that merely says it is Xcode never gets there.
    static func developerDirectory(selected: String?, xcodeApps: [String], exists: (String) -> Bool, trusted: (String) -> Bool) -> String? {
        func usable(_ path: String) -> Bool {
            path.hasPrefix("/") && path.hasSuffix(".app" + developerSuffix) && !path.contains("\n") && !path.contains("\0") && exists(path)
                && trusted(String(path.dropLast(developerSuffix.count)))
        }
        if let selected, usable(selected) { return selected }
        let apps = xcodeApps.filter { $0.hasPrefix("/") && $0.hasSuffix(".app") }
        let ordered = apps.filter { $0 == "/Applications/Xcode.app" } + apps.filter { $0 != "/Applications/Xcode.app" }
        return ordered.map { $0 + developerSuffix }.first(where: usable)
    }

    /// After `failures` screens in a row could not be read: whether the device list is read again (the first failure: the device
    /// may have shut down) and whether the pane stops reading the screen.
    static func afterScreenFailure(_ failures: Int) -> (refreshList: Bool, stop: Bool) {
        (failures == 1, failures >= maxScreenFailures)
    }

    /// `simulator:{"op":"refresh"}` (or `boot`, `shutdown`, `select` with `"udid"`, `select` with `null`, `open-app`). Nil otherwise.
    static func parseSignal(_ signal: String) -> Command? {
        guard let object = BrowserPolicy.signalObject(signal, prefix: "simulator", maxBytes: maxSignalBytes),
              let op = object["op"] as? String else { return nil }
        let udid = object["udid"] as? String
        switch op {
        case "refresh": return .refresh
        case "open-app": return .openApp
        case "boot": return udid.flatMap { validUDID($0) ? .boot($0) : nil }
        case "shutdown": return udid.flatMap { validUDID($0) ? .shutdown($0) : nil }
        case "select":
            if object["udid"] is NSNull { return .select(nil) }
            return udid.flatMap { validUDID($0) ? .select($0) : nil }
        default: return nil
        }
    }

    /// A simulator's UDID: eight, four, four, four and twelve uppercase hexadecimal digits.
    static func validUDID(_ text: String) -> Bool {
        let parts = text.split(separator: "-", omittingEmptySubsequences: false)
        guard parts.map(\.count) == [8, 4, 4, 4, 12] else { return false }
        return parts.allSatisfy { $0.allSatisfy { ("0"..."9").contains($0) || ("A"..."F").contains($0) } }
    }

    /// The devices of `simctl list devices available -j`: booted ones first, then the newest runtime, then by name. Nil when the
    /// output cannot be read.
    static func devices(fromList data: Data) -> [Device]? {
        guard let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let byRuntime = object["devices"] as? [String: Any] else { return nil }
        var out: [Device] = []
        for (key, value) in byRuntime {
            guard let list = value as? [[String: Any]] else { continue }
            let runtime = runtimeName(key)
            for d in list {
                guard let udid = d["udid"] as? String, validUDID(udid), let name = d["name"] as? String, d["isAvailable"] as? Bool != false
                else { continue }
                out.append(Device(udid: udid, name: clean(name), runtime: runtime, booted: d["state"] as? String == "Booted"))
            }
        }
        return out.sorted { a, b in
            if a.booted != b.booted { return a.booted }
            if a.runtime != b.runtime { return a.runtime.compare(b.runtime, options: .numeric) == .orderedDescending }
            return a.name.localizedStandardCompare(b.name) == .orderedAscending
        }
    }

    /// `com.apple.CoreSimulator.SimRuntime.iOS-27-2` (or `…iOS-27-2-iPhone19-4`) → `iOS 27.2`.
    static func runtimeName(_ key: String) -> String {
        let tail = key.components(separatedBy: "SimRuntime.").last ?? key
        let parts = tail.split(separator: "-").map(String.init)
        guard let platform = parts.first else { return clean(tail) }
        let numbers = parts.dropFirst().prefix { !$0.isEmpty && $0.allSatisfy(\.isNumber) }
        return clean(numbers.isEmpty ? platform : "\(platform) \(numbers.joined(separator: "."))")
    }

    /// The state the page gets: `{type: "simulator", available, devices: [{udid, name, runtime, booted}], current, busy, failure}`.
    /// `available` false: `simctl` could not be run (no Xcode).
    static func stateEvent(devices: [Device]?, current: String?, busy: Bool, failure: String?) -> [String: Any] {
        [
            "type": "simulator",
            "available": devices != nil,
            "devices": (devices ?? []).map { ["udid": $0.udid, "name": $0.name, "runtime": $0.runtime, "booted": $0.booted] as [String: Any] },
            "current": current.map { $0 as Any } ?? NSNull(),
            "busy": busy,
            "failure": failure.map { $0 as Any } ?? NSNull(),
        ]
    }

    /// A name from `simctl`, for the page: control characters and bidirectional overrides removed, at most 80 characters.
    static func clean(_ text: String) -> String {
        BrowserPolicy.clean(text, max: 80)
    }
}
