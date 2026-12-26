// Signature check of the children before giving them a socket: a binary replaced in the bundle receives nothing.
// Ad hoc signature: no team to compare, only integrity and identifier are checked (reduced guarantee).
import Foundation
import Security

enum CodeIdentity {
    /// The host's own team, read from its own signature. `nil` with an ad hoc signature.
    static let selfTeam: String? = {
        var code: SecCode?
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code else { return nil }
        var staticCode: SecStaticCode?
        guard SecCodeCopyStaticCode(code, [], &staticCode) == errSecSuccess, let staticCode else { return nil }
        var info: CFDictionary?
        guard SecCodeCopySigningInformation(staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &info) == errSecSuccess else { return nil }
        return (info as? [String: Any])?[kSecCodeInfoTeamIdentifier as String] as? String
    }()

    /// The whole bundle: a modified or added file, nested code included, and the seal no longer holds.
    /// Outside /Applications, macOS relaunches a modified bundle without complaint.
    static func verifyOwnSeal() -> Bool {
        var code: SecStaticCode?
        guard SecStaticCodeCreateWithPath(Bundle.main.bundleURL as CFURL, [], &code) == errSecSuccess, let code else { return false }
        let flags = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSStrictValidate | kSecCSCheckNestedCode)
        return SecStaticCodeCheckValidity(code, flags, nil) == errSecSuccess
    }

    static func verify(path: String, identifier: String) -> Bool {
        var text = "identifier \"\(identifier)\""
        if let selfTeam { text += " and anchor apple generic and certificate leaf[subject.OU] = \"\(selfTeam)\"" }
        return satisfies(path: path, requirement: text, nestedCode: true)
    }

    /// The code at `path` (a binary, or a bundle with all its sealed files) is intact and satisfies `requirement`. A large bundle
    /// takes seconds (Xcode: every file is hashed): never on the main thread. `nestedCode` checks each nested bundle's own seal too.
    static func satisfies(path: String, requirement text: String, nestedCode: Bool) -> Bool {
        var code: SecStaticCode?
        guard SecStaticCodeCreateWithPath(URL(fileURLWithPath: path) as CFURL, [], &code) == errSecSuccess, let code else { return false }
        var requirement: SecRequirement?
        guard SecRequirementCreateWithString(text as CFString, [], &requirement) == errSecSuccess else { return false }
        var flags = kSecCSCheckAllArchitectures | kSecCSStrictValidate
        if nestedCode { flags |= kSecCSCheckNestedCode }
        return SecStaticCodeCheckValidity(code, SecCSFlags(rawValue: flags), requirement) == errSecSuccess
    }
}
