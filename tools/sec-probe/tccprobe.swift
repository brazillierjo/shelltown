// Reads the state of the process's TCC permissions, without ever triggering a prompt.
// Also reads the test keychain entry created by tools/permission-probe, without any UI.
import AppKit
import ApplicationServices
import CoreGraphics
import IOKit.hid
import Security

func yn(_ b: Bool) -> String { b ? "yes" : "no" }

let hid = IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)
let hidText: String
switch hid {
case kIOHIDAccessTypeGranted: hidText = "granted"
case kIOHIDAccessTypeDenied: hidText = "denied"
default: hidText = "unknown"
}

let target = NSAppleEventDescriptor(bundleIdentifier: "com.apple.Terminal")
let ae = AEDeterminePermissionToAutomateTarget(target.aeDesc, AEEventClass(typeWildCard), AEEventID(typeWildCard), false)

print("accessibility=\(yn(AXIsProcessTrusted())) screen=\(yn(CGPreflightScreenCaptureAccess())) listen=\(yn(CGPreflightListenEventAccess())) post=\(yn(CGPreflightPostEventAccess())) iohid=\(hidText) terminal_automation=\(ae)")

if CommandLine.arguments.contains("--trousseau") {
    // kSecUseAuthenticationUIFail is not enough on the file-based keychain: in the November 7 test, a password
    // dialog opened. This call, deprecated but effective, forbids any UI for the process.
    SecKeychainSetUserInteractionAllowed(false)
    var query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "app.shelltown.mac.probe",
        kSecAttrAccount as String: "probe",
        kSecReturnData as String: true,
        kSecUseAuthenticationUI as String: kSecUseAuthenticationUIFail,
    ]
    _ = query.removeValue(forKey: "x")
    var out: CFTypeRef?
    let st = SecItemCopyMatching(query as CFDictionary, &out)
    if st == errSecSuccess, let data = out as? Data {
        // The test value is known and non-secret: compare, print nothing.
        print("keychain: READ without prompt, expected value=\(yn(data == Data("valeur-de-test-non-secrete".utf8)))")
    } else {
        print("keychain: denied, code \(st)")
    }
}
