// The helper's strict reader: the display model sent by the engine (PROTOCOL.md, section 13).
// The helper never parses `tool_input`: it reads a typed model, refuses any unknown or missing key, recomputes
// the fingerprint of what it is about to show, and checks that nothing hidden survived neutralization.
// Unknown shape: the request is not displayed and not acknowledged, so Claude Code's normal request stays alone.
import CryptoKit
import Foundation

struct ShapeError: Error, CustomStringConvertible {
    let description: String
    init(_ d: String) { description = d }
}

struct Keys {
    /// Requires exactly these keys: none extra, none missing (apart from `optional`).
    static func object(_ v: JSONValue?, required: [String], optional: [String] = []) throws -> [String: JSONValue] {
        guard let o = v?.object else { throw ShapeError("objet attendu") }
        for k in required where o[k] == nil { throw ShapeError("missing key: \(k)") }
        for k in o.keys where !required.contains(k) && !optional.contains(k) { throw ShapeError("unknown key: \(k)") }
        return o
    }
    static func str(_ o: [String: JSONValue], _ k: String) throws -> String {
        guard let s = o[k]?.string else { throw ShapeError("text expected: \(k)") }
        return s
    }
    static func optStr(_ o: [String: JSONValue], _ k: String) throws -> String? {
        guard let v = o[k], !v.isNull else { return nil }
        guard let s = v.string else { throw ShapeError("text expected: \(k)") }
        return s
    }
    static func int(_ o: [String: JSONValue], _ k: String) throws -> UInt64 {
        guard let n = o[k]?.integer else { throw ShapeError("entier attendu : \(k)") }
        return n
    }
}

struct Flag: Equatable {
    let code: String
    let text: String
}

struct DField: Equatable {
    let path: String
    let type: String
    let value: String
    let flag: Flag?
}

enum AnalysisAction: String { case oneClick = "one_click", detailView = "detail_view", normalPrompt = "normal_prompt" }

struct DRequest: Equatable {
    var id: String
    var sessionId: String
    var title: String?
    var source: String
    var project: String?
    var branch: String?
    var seed: UInt64
    var channel: String
    var subagentId: String?
    var subagentType: String?
    var toolName: String
    var mcpServer: String?
    var mcpTool: String?
    var cwd: String
    var permissionMode: String?
    var fields: [DField]
    var analysisClass: String
    var action: AnalysisAction
    var reasons: [Flag]
    var originVerified: Bool
    var engineFingerprint: String
    var requestedAt: UInt64
    var expiresAt: UInt64?
    var armDelayMs: Int
}

struct GRequest: Equatable {
    var id: String
    var kind: String
    var title: String
    var body: String?
    var fields: [DField]
    var confirmLabel: String
    var cancelLabel: String
    /// True: confirming opens the system folder picker; the chosen path goes out with the confirmation and nowhere else.
    var folderPick: Bool
    var engineFingerprint: String
    var expiresAt: UInt64?
    var armDelayMs: Int
}

enum GestureWords {
    static func confirm(_ kind: String) -> String {
        switch kind {
        case "folder_pick": return N("notch.confirm.folder")
        case "file_pick": return N("notch.confirm.file")
        case "repo_trust": return N("notch.confirm.repo")
        case "hook_install": return N("notch.confirm.install")
        case "hook_uninstall": return N("notch.confirm.remove")
        case "permission_mode": return N("notch.confirm.start")
        case "pr_read": return N("notch.confirm.pr")
        case "open_path": return N("notch.confirm.openpath")
        default: return N("notch.confirm.default")
        }
    }
}

enum DisplayModel {
    static func flag(_ v: JSONValue?) throws -> Flag? {
        guard let v, !v.isNull else { return nil }
        let o = try Keys.object(v, required: ["code"], optional: ["text", "params"])
        return Flag(code: try Keys.str(o, "code"), text: try Keys.optStr(o, "text") ?? (try Keys.str(o, "code")))
    }

    static func fields(_ v: JSONValue?) throws -> [DField] {
        guard let a = v?.array, a.count <= 400 else { throw ShapeError("champs") }
        return try a.map { item in
            let o = try Keys.object(item, required: ["path", "type", "value"], optional: ["flagged"])
            let type = try Keys.str(o, "type")
            guard ["string", "number", "boolean", "null", "empty_object", "empty_array"].contains(type) else { throw ShapeError("type de champ") }
            return DField(path: try Keys.str(o, "path"), type: type, value: try Keys.str(o, "value"), flag: try flag(o["flagged"]))
        }
    }

    static func fingerprint(_ v: JSONValue?) throws -> String {
        let o = try Keys.object(v, required: ["algo", "value"])
        guard try Keys.str(o, "algo") == "sha256-jcs-v1" else { throw ShapeError("algorithme") }
        let value = try Keys.str(o, "value")
        guard value.count == 64, value.allSatisfy({ $0.isHexDigit && !$0.isUppercase }) else { throw ShapeError("empreinte") }
        return value
    }

    /// A request of the exact shape of `PermissionRequest`.
    static func request(_ body: JSONValue) throws -> DRequest {
        let o = try Keys.object(body, required: ["id", "session", "channel", "agent", "tool", "cwd", "permissionMode", "toolUseId", "promptId", "decisionReason", "fields", "analysis", "originVerified", "agentCanSynthesizeInput", "fingerprint", "requestedAt", "expiresAt", "armDelayMs"])
        let s = try Keys.object(o["session"], required: ["id", "title", "source", "projectName", "branch", "appearanceSeed"])
        let a = try Keys.object(o["agent"], required: ["subagentId", "subagentType"])
        let t = try Keys.object(o["tool"], required: ["name", "displayName", "mcpServer", "mcpTool"])
        let an = try Keys.object(o["analysis"], required: ["class", "action", "reasons"])
        guard let action = AnalysisAction(rawValue: try Keys.str(an, "action")) else { throw ShapeError("action") }
        guard let origin = o["originVerified"]?.bool else { throw ShapeError("origine") }
        let reasons = try (an["reasons"]?.array ?? { throw ShapeError("raisons") }()).map { try flag($0) ?? { throw ShapeError("raison") }() }
        let id = try Keys.str(o, "id")
        guard id.hasPrefix("prm_"), id.count >= 8, id.count <= 80 else { throw ShapeError("identifiant") }
        let model = DRequest(
            id: id, sessionId: try Keys.str(s, "id"), title: try Keys.optStr(s, "title"), source: try Keys.str(s, "source"),
            project: try Keys.optStr(s, "projectName"), branch: try Keys.optStr(s, "branch"), seed: try Keys.int(s, "appearanceSeed"),
            channel: try Keys.str(o, "channel"), subagentId: try Keys.optStr(a, "subagentId"), subagentType: try Keys.optStr(a, "subagentType"),
            toolName: try Keys.str(t, "name"), mcpServer: try Keys.optStr(t, "mcpServer"), mcpTool: try Keys.optStr(t, "mcpTool"),
            cwd: try Keys.str(o, "cwd"), permissionMode: try Keys.optStr(o, "permissionMode"), fields: try fields(o["fields"]),
            analysisClass: try Keys.str(an, "class"), action: action, reasons: reasons, originVerified: origin,
            engineFingerprint: try fingerprint(o["fingerprint"]), requestedAt: try Keys.int(o, "requestedAt"),
            expiresAt: o["expiresAt"]?.isNull == true ? nil : try Keys.int(o, "expiresAt"), armDelayMs: Int(try Keys.int(o, "armDelayMs")))
        try ensureNeutralized(model.fields.map(\.value) + model.fields.map(\.path) + [model.toolName, model.cwd] + [model.title, model.project, model.branch, model.mcpServer, model.mcpTool, model.subagentType].compactMap { $0 })
        return model
    }

    static func gesture(_ body: JSONValue) throws -> GRequest {
        let o = try Keys.object(body, required: ["id", "kind", "title", "body", "fields", "confirmLabel", "cancelLabel", "folderPick", "fingerprint", "expiresAt", "armDelayMs"])
        guard let folderPick = o["folderPick"]?.bool else { throw ShapeError("folderPick attendu") }
        let title = try flag(o["title"]) ?? { throw ShapeError("titre") }()
        let confirm = try flag(o["confirmLabel"]) ?? { throw ShapeError("label") }()
        let cancel = try flag(o["cancelLabel"]) ?? { throw ShapeError("label") }()
        let kind = try Keys.str(o, "kind")
        // The engine does not attach the text of a code it knows (here "gesture.confirm", whose translation is that of another
        // action): the helper then shows the verb matching the gesture, never the raw code.
        let confirmText = confirm.text == confirm.code ? GestureWords.confirm(kind) : confirm.text
        let cancelText = cancel.text == cancel.code ? N("notch.cancel") : cancel.text
        let model = GRequest(
            id: try Keys.str(o, "id"), kind: kind, title: title.text, body: try flag(o["body"])?.text, fields: try fields(o["fields"]),
            confirmLabel: confirmText, cancelLabel: cancelText, folderPick: folderPick, engineFingerprint: try fingerprint(o["fingerprint"]),
            expiresAt: o["expiresAt"]?.isNull == true ? nil : try Keys.int(o, "expiresAt"), armDelayMs: Int(try Keys.int(o, "armDelayMs")))
        guard model.id.hasPrefix("ges_") else { throw ShapeError("identifiant de geste") }
        try ensureNeutralized(model.fields.map(\.value) + model.fields.map(\.path) + [model.title] + [model.body].compactMap { $0 })
        return model
    }

    // MARK: verified neutralization

    /// The engine makes control and formatting characters visible. If one remains, something is wrong:
    /// we show nothing (no masking, no silent removal).
    static func ensureNeutralized(_ texts: [String]) throws {
        for text in texts {
            for scalar in text.unicodeScalars where isHidden(scalar) { throw ShapeError("hidden character not neutralized") }
        }
    }

    static func isHidden(_ u: Unicode.Scalar) -> Bool {
        if u == "\n" { return false }
        switch u.properties.generalCategory {
        case .control, .format, .lineSeparator, .paragraphSeparator, .privateUse: return true
        default: break
        }
        if u == "\u{00A0}" { return true }
        if u.properties.isWhitespace && u != " " { return true }
        return false
    }

    // MARK: Fingerprint (JCS, RFC 8785)

    static func jcsString(_ s: String) -> String {
        var out = "\""
        for u in s.unicodeScalars {
            switch u {
            case "\"": out += "\\\""
            case "\\": out += "\\\\"
            case "\u{08}": out += "\\b"
            case "\u{0C}": out += "\\f"
            case "\n": out += "\\n"
            case "\r": out += "\\r"
            case "\t": out += "\\t"
            default:
                if u.value < 0x20 { out += String(format: "\\u%04x", u.value) } else { out.unicodeScalars.append(u) }
            }
        }
        return out + "\""
    }

    /// Keys sorted in UTF-16 units, like JCS.
    static func jcsObject(_ pairs: [(String, String)]) -> String {
        let sorted = pairs.sorted { Array($0.0.utf16).lexicographicallyPrecedes(Array($1.0.utf16)) }
        return "{" + sorted.map { jcsString($0.0) + ":" + $0.1 }.joined(separator: ",") + "}"
    }

    static func jcsOptional(_ s: String?) -> String { s.map(jcsString) ?? "null" }

    static func fieldsJCS(_ fields: [DField]) -> String {
        "[" + fields.map { jcsObject([("path", jcsString($0.path)), ("type", jcsString($0.type)), ("value", jcsString($0.value))]) }.joined(separator: ",") + "]"
    }

    static func sha256Hex(_ s: String) -> String {
        SHA256.hash(data: Data(s.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// Permission mode on the wire. The engine sends the protocol's names.
    static func fingerprint(of r: DRequest) -> String {
        let agent = jcsObject([("subagentId", jcsOptional(r.subagentId)), ("subagentType", jcsOptional(r.subagentType))])
        let tool = jcsObject([("name", jcsString(r.toolName)), ("mcpServer", jcsOptional(r.mcpServer)), ("mcpTool", jcsOptional(r.mcpTool))])
        let doc = jcsObject([
            ("v", "1"), ("kind", jcsString("permission")), ("id", jcsString(r.id)), ("sessionId", jcsString(r.sessionId)),
            ("channel", jcsString(r.channel)), ("agent", agent), ("tool", tool), ("cwd", jcsString(r.cwd)),
            ("permissionMode", jcsOptional(r.permissionMode)), ("fields", fieldsJCS(r.fields)),
        ])
        return sha256Hex(doc)
    }

    static func fingerprint(of g: GRequest) -> String {
        sha256Hex(jcsObject([("v", "1"), ("kind", jcsString("gesture")), ("id", jcsString(g.id)), ("gestureKind", jcsString(g.kind)), ("fields", fieldsJCS(g.fields))]))
    }
}

/// Second opinion, independent of the engine: a command only gets a click if it really looks like a simple command.
/// The engine and the helper must agree for `one_click`; at the slightest doubt, we switch to the detailed view.
enum SafetyNet {
    static func effectiveAction(_ r: DRequest) -> (AnalysisAction, [String]) {
        var action = r.action
        var notes: [String] = []
        if action == .oneClick {
            if !r.originVerified { action = .detailView; notes.append(N("notch.note.origin")) }
            if r.mcpServer != nil { action = .detailView; notes.append(N("notch.note.mcp")) }
            if r.fields.contains(where: { $0.flag != nil && $0.flag!.code != "field.agent_claim" }) { action = .detailView; notes.append(N("notch.note.field")) }
            if r.toolName == "Bash" {
                let keys = Set(r.fields.map(\.path))
                if !keys.isSubset(of: ["command", "description", "timeout"]) { action = .detailView; notes.append(N("notch.note.extra")) }
                let command = r.fields.first { $0.path == "command" }?.value ?? ""
                if !isSimple(command) { action = .detailView; notes.append(N("notch.note.command")) }
            } else if !["Read", "Glob", "Grep", "LS", "NotebookRead", "TodoWrite"].contains(r.toolName) {
                action = .detailView
                notes.append(N("notch.note.tool"))
            }
        }
        return (action, notes)
    }

    static func isSimple(_ command: String) -> Bool {
        let tokens = command.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
        guard !tokens.isEmpty, !command.contains("\n") else { return false }
        let plain = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_@%+=:,./-")
        for t in tokens {
            guard !t.isEmpty, t.unicodeScalars.allSatisfy({ plain.contains($0) }) else { return false }
        }
        func local(_ t: String) -> Bool {
            !t.hasPrefix("/") && !t.hasPrefix("-") && t.split(separator: "/", omittingEmptySubsequences: false).allSatisfy { $0 != ".." && !($0.hasPrefix(".") && $0 != ".") }
        }
        let rest = Array(tokens.dropFirst())
        switch tokens[0] {
        case "pwd", "date", "whoami": return rest.isEmpty
        case "ls": return rest.allSatisfy { ["-l", "-a", "-la", "-al", "-h", "-lh", "-1"].contains($0) || local($0) }
        case "echo": return rest.allSatisfy { !$0.hasPrefix("-") }
        case "cat", "head", "tail", "wc": return !rest.isEmpty && rest.allSatisfy(local)
        default: return false
        }
    }
}
