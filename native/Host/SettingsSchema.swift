// The settings the page describes (window.__shelltownSettingsGet), read strictly: types, sizes and counts bounded, anything else
// refused whole. Pure Foundation, so the host's unit tests read it too; SettingsWindowController draws what it returns.
import Foundation

struct SettingsOption: Equatable { let value: String; let label: String }

enum SettingsRow: Equatable {
    case toggle(key: String, label: String, help: String?, value: Bool)
    case popup(key: String, label: String, help: String?, value: String, options: [SettingsOption])
    case slider(key: String, label: String, help: String?, value: Double, min: Double, max: Double, step: Double)
    case info(key: String, label: String, help: String?, value: String)
    case button(key: String, label: String, help: String?, title: String)
    /// Text field. `secure`: dots while typing. The page never sends back a secret value: `value` is then empty.
    case field(key: String, label: String, help: String?, value: String, placeholder: String, secure: Bool)
    /// A heading over the rows that follow, across both columns: it groups them (Claude Code, Codex…) inside a pane.
    case section(key: String, label: String)

    var key: String {
        switch self {
        case .toggle(let k, _, _, _), .popup(let k, _, _, _, _), .slider(let k, _, _, _, _, _, _), .info(let k, _, _, _), .button(let k, _, _, _), .field(let k, _, _, _, _, _), .section(let k, _): return k
        }
    }

    var label: String {
        switch self {
        case .toggle(_, let l, _, _), .popup(_, let l, _, _, _), .slider(_, let l, _, _, _, _, _), .info(_, let l, _, _), .button(_, let l, _, _), .field(_, let l, _, _, _, _), .section(_, let l): return l
        }
    }

    var help: String? {
        switch self {
        case .toggle(_, _, let h, _), .popup(_, _, let h, _, _), .slider(_, _, let h, _, _, _, _), .info(_, _, let h, _), .button(_, _, let h, _), .field(_, _, let h, _, _, _): return h
        case .section: return nil
        }
    }
}

struct SettingsPane: Equatable { let id: String; let title: String; let symbol: String; let rows: [SettingsRow] }

extension Array where Element == SettingsPane {
    /// The panes without the rows whose key begins with one of `prefixes`: settings that are the host's alone (the
    /// weather), which a page's description never brings.
    func withoutRows(prefixes: [String]) -> [SettingsPane] {
        map { pane in
            SettingsPane(id: pane.id, title: pane.title, symbol: pane.symbol, rows: pane.rows.filter { row in !prefixes.contains { row.key.hasPrefix($0) } })
        }
    }
}

/// Strict reading of the description sent by the page. Any unexpected shape returns nil: the window keeps the previous state.
enum SettingsSchema {
    static func parse(_ any: Any?) -> [SettingsPane]? {
        guard let root = any as? [String: Any], (root["version"] as? NSNumber)?.intValue == 1, let panes = root["panes"] as? [Any], (1...12).contains(panes.count) else { return nil }
        var out: [SettingsPane] = []
        for p in panes {
            guard let o = p as? [String: Any], let id = text(o["id"], 40), let title = text(o["title"], 60), let symbol = text(o["symbol"], 80),
                  let rows = o["rows"] as? [Any], rows.count <= 24 else { return nil }
            var parsed: [SettingsRow] = []
            for r in rows {
                guard let row = parseRow(r) else { return nil }
                parsed.append(row)
            }
            out.append(SettingsPane(id: id, title: title, symbol: symbol, rows: parsed))
        }
        return out
    }

    /// The pane the page wants to show on opening, if there is one.
    static func focus(_ any: Any?) -> String? { text((any as? [String: Any])?["focus"], 40) }

    private static func text(_ v: Any?, _ max: Int) -> String? {
        guard let s = v as? String, s.count <= max else { return nil }
        return s.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) } ? nil : s
    }

    private static func parseRow(_ any: Any) -> SettingsRow? {
        guard let o = any as? [String: Any], let kind = o["kind"] as? String, let key = text(o["key"], 60), let label = text(o["label"], 120) else { return nil }
        let help: String? = o["help"] == nil ? nil : text(o["help"], 400)
        if o["help"] != nil && help == nil { return nil }
        switch kind {
        case "switch":
            guard let n = o["value"] as? NSNumber, CFGetTypeID(n) == CFBooleanGetTypeID() else { return nil }
            return .toggle(key: key, label: label, help: help, value: n.boolValue)
        case "popup":
            guard let value = text(o["value"], 80), let list = o["options"] as? [Any], (1...24).contains(list.count) else { return nil }
            var options: [SettingsOption] = []
            for item in list {
                guard let io = item as? [String: Any], let v = text(io["value"], 80), let l = text(io["label"], 80) else { return nil }
                options.append(SettingsOption(value: v, label: l))
            }
            return .popup(key: key, label: label, help: help, value: value, options: options)
        case "slider":
            guard let v = StrictValue.number(o["value"]), let lo = StrictValue.number(o["min"]), let hi = StrictValue.number(o["max"]),
                  let st = StrictValue.number(o["step"]), lo < hi, st > 0 else { return nil }
            return .slider(key: key, label: label, help: help, value: min(hi, max(lo, v)), min: lo, max: hi, step: st)
        case "info":
            guard let v = text(o["value"], 120) else { return nil }
            return .info(key: key, label: label, help: help, value: v)
        case "button":
            guard let t = text(o["title"], 80) else { return nil }
            return .button(key: key, label: label, help: help, title: t)
        case "field":
            guard let v = text(o["value"], 1024), let ph = text(o["placeholder"], 120) else { return nil }
            var secure = false
            if let raw = o["secure"] {
                guard let n = raw as? NSNumber, CFGetTypeID(n) == CFBooleanGetTypeID() else { return nil }
                secure = n.boolValue
            }
            return .field(key: key, label: label, help: help, value: v, placeholder: ph, secure: secure)
        case "section":
            guard help == nil else { return nil }
            return .section(key: key, label: label)
        default:
            return nil
        }
    }
}
