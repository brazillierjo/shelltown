// Product identifiers. Single source: shared/product.json, copied into Info.plist by scripts/build-app.sh.
import AppKit
import os

enum Product {
    static let startURL = URL(string: "\(ResourcePolicy.scheme)://\(ResourcePolicy.host)/\(ResourcePolicy.indexDocument)")!

    static var name: String { info("CFBundleName") }
    static var bundleIdentifier: String { info("CFBundleIdentifier") }
    static var dataDirName: String { info("ShelltownDataDirName") }
    static var engineIdentifier: String { info("ShelltownEngineIdentifier") }
    static var notchBundleIdentifier: String { info("ShelltownNotchBundleId") }
    /// The project's page: where the menus' issues and source links lead.
    static var repository: String { info("ShelltownRepository") }
    static var version: String { info("CFBundleShortVersionString") }
    static var build: String { info("CFBundleVersion") }

    /// The app's data folder, the engine's too: `Application Support/<dataDirName>`.
    static var dataDirectory: URL {
        #if SHELLTOWN_TEST_BUILD
        // The test bench can move the data folder (`--data-dir`).
        if let extra = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_ENGINE_ARGS"] {
            let parts = extra.split(separator: " ").map(String.init)
            if let i = parts.firstIndex(of: "--data-dir"), parts.indices.contains(i + 1) { return URL(fileURLWithPath: parts[i + 1], isDirectory: true) }
        }
        #endif
        return (FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support", isDirectory: true))
            .appendingPathComponent(dataDirName, isDirectory: true)
    }

    private static func info(_ key: String) -> String {
        guard let value = Bundle.main.object(forInfoDictionaryKey: key) as? String, !value.isEmpty else {
            fatalError("Info.plist incomplet : \(key)")
        }
        return value
    }
}

/// Black scene background (--bg of web/src/styles/tokens.css, graphite #000000): this is what shows before the first frame.
enum SceneColor {
    static let background = NSColor(srgbRed: 0.0 / 255, green: 0.0 / 255, blue: 0.0 / 255, alpha: 1)
}

/// The system "Reduce Motion", followed by default (decision 0003). Test build: SHELLTOWN_MOTION=full|reduced forces it,
/// and the host passes it on to the page through ?motion=, to film both versions on this Mac, where the setting is active.
enum MotionPreference {
    #if SHELLTOWN_TEST_BUILD
    static let testOverride = ProcessInfo.processInfo.environment["SHELLTOWN_MOTION"]
    #endif

    static var shouldReduce: Bool {
        #if SHELLTOWN_TEST_BUILD
        if testOverride == "full" { return false }
        if testOverride == "reduced" { return true }
        #endif
        return NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }

    static var hostEvent: [String: Any] { ["type": "motion", "reduce": shouldReduce] }
}

/// Host log. Nothing coming from the page, the engine or a link is logged in clear.
let hostLog = Logger(subsystem: "app.shelltown.host", category: "hote")

/// Translated text (one `.lproj` folder per language), in the language chosen in Settings or the system's.
func L(_ key: String) -> String {
    Language.text(key)
}
