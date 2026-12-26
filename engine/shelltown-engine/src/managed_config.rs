//! Provider-specific edits. Preserve unrelated JSON values and TOML bytes; refuse ambiguous TOML rather than guess.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::managed::Change;
use crate::requests::{bad_request, not_available, not_found, Res};
use serde_json::{json, Value};
use shelltown_core::protocol::*;

/// Minimal textual JSON edit. The document was already read strictly (no comments, no duplicate keys); only the bytes of the one
/// value that changes (or one inserted member) are replaced, so the key order, the indentation and the final newline stay as they
/// are and the diff the person approves is the smallest one. Nothing is parsed into a map and written back.
fn check(text: &str) -> Res<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    match crate::strict::parse_strict(text.as_bytes()) {
        Ok(Value::Object(_)) => Ok(()),
        _ => Err(not_available()),
    }
}

struct Member {
    key: String,
    kstart: usize,
    vstart: usize,
    vend: usize,
    node: Node,
}
enum Node {
    Obj {
        open: usize,
        close: usize,
        members: Vec<Member>,
    },
    Leaf,
}
fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}
fn string_end(b: &[u8], mut i: usize) -> Option<usize> {
    // `i` is on the opening quote; returns the index after the closing one.
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}
fn parse_node(text: &str, i: usize) -> Option<(Node, usize)> {
    let b = text.as_bytes();
    match *b.get(i)? {
        b'{' => {
            let mut members = Vec::new();
            let mut j = skip_ws(b, i + 1);
            if b.get(j) == Some(&b'}') {
                return Some((
                    Node::Obj {
                        open: i,
                        close: j,
                        members,
                    },
                    j + 1,
                ));
            }
            loop {
                if b.get(j) != Some(&b'"') {
                    return None;
                }
                let kend = string_end(b, j)?;
                let key: String = serde_json::from_str(&text[j..kend]).ok()?;
                let c = skip_ws(b, kend);
                if b.get(c) != Some(&b':') {
                    return None;
                }
                let vstart = skip_ws(b, c + 1);
                let (node, vend) = parse_node(text, vstart)?;
                members.push(Member {
                    key,
                    kstart: j,
                    vstart,
                    vend,
                    node,
                });
                let n = skip_ws(b, vend);
                match b.get(n)? {
                    b',' => j = skip_ws(b, n + 1),
                    b'}' => {
                        return Some((
                            Node::Obj {
                                open: i,
                                close: n,
                                members,
                            },
                            n + 1,
                        ))
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            let (mut depth, mut j) = (0i32, i);
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = string_end(b, j)?;
                        continue;
                    }
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((Node::Leaf, j + 1));
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        b'"' => Some((Node::Leaf, string_end(b, i)?)),
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
            {
                j += 1;
            }
            (j > i).then_some((Node::Leaf, j))
        }
    }
}
/// Leading whitespace of the line holding byte `at`.
fn line_indent(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}
/// One indentation step, taken from the document (its first indented line); two spaces if it has none.
fn indent_unit(text: &str) -> String {
    text.lines()
        .find(|l| l.starts_with([' ', '\t']) && !l.trim().is_empty())
        .map_or("  ".to_string(), |l| {
            l[..l.len() - l.trim_start_matches([' ', '\t']).len()].to_string()
        })
}
/// A list of plain values is written on one line when it is new.
fn flat(v: &Value) -> bool {
    matches!(v, Value::Array(a) if a.iter().all(|x| !x.is_array() && !x.is_object()))
}
fn render(v: &Value, inline: bool, indent: &str, unit: &str) -> String {
    if inline || !matches!(v, Value::Object(_) | Value::Array(_)) {
        return match v {
            Value::Array(a) if a.iter().all(|x| !x.is_array() && !x.is_object()) => format!(
                "[{}]",
                a.iter()
                    .map(Value::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ => v.to_string(),
        };
    }
    let pretty = serde_json::to_string_pretty(v).unwrap_or_default();
    let mut out = String::new();
    for (n, line) in pretty.lines().enumerate() {
        if n > 0 {
            out.push('\n');
            out.push_str(indent);
            let body = line.trim_start_matches(' ');
            for _ in 0..(line.len() - body.len()) / 2 {
                out.push_str(unit);
            }
            out.push_str(body);
        } else {
            out.push_str(line);
        }
    }
    out
}
/// Sets `path` (objects only) to `f(old value)`. A missing key is inserted at the end of its object.
fn edit(text: &str, path: &[&str], f: &dyn Fn(Option<Value>) -> Res<Value>) -> Res<String> {
    check(text)?;
    let text = if text.trim().is_empty() { "{}\n" } else { text };
    let unit = indent_unit(text);
    let root = skip_ws(text.as_bytes(), 0);
    let (mut node, _) = parse_node(text, root).ok_or_else(not_available)?;
    for (i, key) in path.iter().enumerate() {
        let Node::Obj {
            open,
            close,
            mut members,
        } = node
        else {
            return Err(not_available());
        };
        if let Some(idx) = members.iter().position(|m| m.key == *key) {
            let m = members.swap_remove(idx);
            if i + 1 == path.len() {
                let old: Value =
                    serde_json::from_str(&text[m.vstart..m.vend]).map_err(|_| not_available())?;
                let new = f(Some(old))?;
                let multi = text[m.vstart..m.vend].contains('\n');
                let r = render(&new, !multi, line_indent(text, m.kstart), &unit);
                return Ok(format!("{}{}{}", &text[..m.vstart], r, &text[m.vend..]));
            }
            node = m.node;
            continue;
        }
        // Missing: insert the rest of the path as one new member of this object.
        let mut value = f(None)?;
        for k in path[i + 1..].iter().rev() {
            value = json!({ *k: value });
        }
        let key_text = Value::from(*key).to_string();
        let multi = text[open..close].contains('\n');
        let last = members
            .iter()
            .max_by_key(|m| m.vend)
            .map(|m| (m.kstart, m.vend));
        let (at, piece) = match last {
            None => {
                let base = line_indent(text, open).to_string();
                let inner = format!("{base}{unit}");
                let body = render(&value, flat(&value), &inner, &unit);
                (close, format!("\n{inner}{key_text}: {body}\n{base}"))
            }
            Some((kstart, vend)) if multi => {
                let inner = line_indent(text, kstart).to_string();
                let body = render(&value, flat(&value), &inner, &unit);
                (vend, format!(",\n{inner}{key_text}: {body}"))
            }
            Some((_, vend)) => (
                vend,
                format!(", {key_text}: {}", render(&value, true, "", &unit)),
            ),
        };
        let mut out = text.to_string();
        out.insert_str(at, &piece);
        return Ok(out);
    }
    Err(not_available())
}
fn toggled(old: Option<Value>, name: &str, on: bool) -> Res<Value> {
    let mut a = match old {
        None => vec![],
        Some(Value::Array(a)) => a,
        Some(_) => return Err(not_available()),
    };
    if a.iter().any(|v| !v.is_string()) {
        return Err(not_available());
    }
    a.retain(|v| v.as_str() != Some(name));
    if on {
        a.push(json!(name));
    }
    Ok(Value::Array(a))
}
/// Claude Code 2.1.292: skillOverrides (on/off), enabledPlugins, and .mcp.json approval lists in settings.
pub fn claude_settings(
    text: &str,
    kind: CapabilityItemKind,
    name: &str,
    enabled: bool,
) -> Res<String> {
    match kind {
        CapabilityItemKind::Skill => edit(text, &["skillOverrides", name], &|_| {
            Ok(json!(if enabled { "on" } else { "off" }))
        }),
        CapabilityItemKind::Plugin => {
            edit(text, &["enabledPlugins", name], &|_| Ok(json!(enabled)))
        }
        CapabilityItemKind::McpServer => {
            let step = edit(text, &["enabledMcpjsonServers"], &|o| {
                toggled(o, name, enabled)
            })?;
            edit(&step, &["disabledMcpjsonServers"], &|o| {
                toggled(o, name, !enabled)
            })
        }
        _ => Err(bad_request()),
    }
}
/// Claude's /mcp toggle for user/local servers is project-local, in .claude.json projects[root].disabledMcpServers.
pub fn claude_local_mcp(text: &str, root: &str, name: &str, enabled: bool) -> Res<String> {
    edit(text, &["projects", root, "disabledMcpServers"], &|o| {
        toggled(o, name, !enabled)
    })
}
/// A conservative lexical pass: headers only at the start of a complete TOML statement. Triple quoted strings are refused.
fn statements(text: &str) -> Res<Vec<(usize, usize, String)>> {
    if text.contains("\"\"\"") || text.contains("'''") || text.contains('\r') {
        return Err(not_available());
    }
    let mut out = Vec::new();
    let mut pos = 0;
    let mut start = 0;
    let mut quote = None;
    let mut escape = false;
    let mut depth = 0i32;
    for line in text.split_inclusive('\n') {
        for c in line.trim_end_matches('\n').chars() {
            if let Some(q) = quote {
                if escape {
                    escape = false;
                } else if c == '\\' && q == '"' {
                    escape = true;
                } else if c == q {
                    quote = None;
                }
            } else {
                if c == '#' {
                    break;
                }
                match c {
                    '"' | '\'' => quote = Some(c),
                    '[' | '{' => depth += 1,
                    ']' | '}' => depth -= 1,
                    _ => {}
                }
                if depth < 0 {
                    return Err(not_available());
                }
            }
        }
        if quote.is_some() {
            return Err(not_available());
        }
        pos += line.len();
        if depth == 0 {
            out.push((start, pos, text[start..pos].trim().to_string()));
            start = pos;
        }
    }
    if depth != 0 {
        return Err(not_available());
    }
    Ok(out)
}
fn table_parts(s: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    let mut esc = false;
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if esc {
                esc = false;
            } else if c == '\\' && q == '"' {
                esc = true;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                '"' | '\'' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '.' => {
                    parts.push(cur.trim().to_string());
                    cur.clear();
                }
                _ => cur.push(c),
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    parts.push(cur.trim().to_string());
    parts
        .into_iter()
        .map(|p| {
            if p.starts_with('"') {
                serde_json::from_str::<String>(&p).ok()
            } else if p.starts_with('\'') && p.ends_with('\'') {
                Some(p[1..p.len() - 1].to_string())
            } else if !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                Some(p)
            } else {
                None
            }
        })
        .collect()
}
/// Edit exactly one explicit MCP/plugin table. Inline and dotted declarations are refused, never duplicated.
pub fn codex_table(text: &str, category: &str, name: &str, enabled: bool) -> Res<String> {
    let stmts = statements(text)?;
    let mut in_target = false;
    let mut found = false;
    let mut end = text.len();
    let mut enabled_range = None;
    for (a, b, raw) in stmts {
        let s = raw.split('#').next().unwrap_or("").trim();
        if s.starts_with('[') {
            if in_target {
                end = a;
                in_target = false;
            }
            if s.starts_with("[[") {
                continue;
            }
            let parts = table_parts(
                s.strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .ok_or_else(not_available)?,
            )
            .ok_or_else(not_available)?;
            if parts == [category, name] {
                if found {
                    return Err(not_available());
                }
                found = true;
                in_target = true;
                end = text.len();
            }
        } else if in_target {
            // The exact key only: `enabled_tools` (an array of tool names) is another key of the same table.
            let Some((k, v)) = s.split_once('=') else {
                continue;
            };
            if k.trim() == "enabled" {
                if !matches!(v.trim(), "true" | "false") || enabled_range.is_some() {
                    return Err(not_available());
                }
                enabled_range = Some((a, b));
            }
        }
    }
    if !found {
        return Err(not_available());
    }
    let replacement = format!("enabled = {enabled}\n");
    let mut out = text.to_string();
    match enabled_range {
        Some((a, b)) => out.replace_range(a..b, &replacement),
        None => out.insert_str(
            end,
            &format!(
                "{}{}",
                if end > 0 && !text[..end].ends_with('\n') {
                    "\n"
                } else {
                    ""
                },
                replacement
            ),
        ),
    }
    Ok(out)
}
/// Name selectors are supported by the installed Codex configuration schema. Do not add a second selector to existing skills.config.
pub fn codex_skill(text: &str, name: &str, enabled: bool) -> Res<String> {
    type SkillEntry = (usize, usize, Option<String>, Option<(usize, usize)>, bool);
    let stmts = statements(text)?;
    let mut entries = Vec::new();
    let mut current: Option<SkillEntry> = None;
    for (a, b, raw) in &stmts {
        let raw = raw.trim();
        if raw.starts_with('[') {
            if let Some(mut e) = current.take() {
                e.1 = *a;
                entries.push(e);
            }
            if raw.split('#').next().unwrap_or("").trim() == "[[skills.config]]" {
                current = Some((*a, text.len(), None, None, false));
            }
        } else if let Some(e) = &mut current {
            let Some((k, v)) = raw.split_once('=') else {
                continue;
            };
            match k.trim() {
                "name" => {
                    if e.2.is_some() {
                        return Err(not_available());
                    }
                    e.2 = Some(serde_json::from_str(v.trim()).map_err(|_| not_available())?);
                }
                "path" => e.4 = true,
                "enabled" => {
                    if e.3.is_some()
                        || !matches!(v.split('#').next().unwrap_or("").trim(), "true" | "false")
                    {
                        return Err(not_available());
                    }
                    e.3 = Some((*a, *b));
                }
                _ => {}
            }
        } else if raw.starts_with("config") || raw.starts_with("skills.config") {
            return Err(not_available());
        }
    }
    if let Some(e) = current {
        entries.push(e);
    }
    // A path selector could override this name selector. Refuse rather than show a successful toggle that does nothing.
    if entries.iter().any(|e| e.4) {
        return Err(not_available());
    }
    let matches: Vec<_> = entries
        .iter()
        .filter(|e| e.2.as_deref() == Some(name))
        .collect();
    if matches.len() > 1 {
        return Err(not_available());
    }
    if let Some(e) = matches.first() {
        let mut out = text.to_string();
        let replacement = format!("enabled = {enabled}\n");
        if let Some((a, b)) = e.3 {
            out.replace_range(a..b, &replacement);
        } else {
            // The entry may end the file without a newline: the new line must not join the previous one.
            let lead = if e.1 > 0 && !text[..e.1].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            out.insert_str(e.1, &format!("{lead}{replacement}"));
        }
        // The result must still read as complete statements (a real TOML parse needs a dependency the engine does not have).
        statements(&out)?;
        return Ok(out);
    }
    let gap = if text.is_empty() {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    Ok(format!(
        "{text}{gap}[[skills.config]]\nname = {}\nenabled = {enabled}\n",
        serde_json::to_string(name).map_err(|_| not_available())?
    ))
}
impl Engine {
    pub(crate) fn h_capabilities_set(
        &mut self,
        conn: ConnId,
        p: CapabilitiesSetParams,
    ) -> Res<NeedsGesture> {
        let r = self.h_capabilities_get(
            conn,
            CapabilitiesGetParams {
                project_id: p.project_id.clone(),
                session_id: None,
            },
        )?;
        let item = r
            .items
            .into_iter()
            .find(|i| i.id == p.capability_id)
            .ok_or_else(not_found)?;
        // A name transformed for display is never used as syntax. Only closed, plain provider identifiers are writable.
        if item.name.is_empty()
            || !item
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:@/-".contains(&b))
            || item.name.contains("..")
        {
            return Err(not_available());
        }
        if item.scope == CapabilityItemScope::Session || item.scope == CapabilityItemScope::Plugin {
            return Err(not_available());
        }
        let managed_name = if item.kind == CapabilityItemKind::Plugin {
            if item.provider == CapabilityItemProvider::Claude {
                item.from
                    .strip_prefix("plugins/")
                    .ok_or_else(not_available)?
                    .to_string()
            } else {
                item.from
                    .strip_prefix(".codex/config.toml (")
                    .and_then(|s| s.strip_suffix(')'))
                    .ok_or_else(not_available)?
                    .to_string()
            }
        } else {
            item.name.clone()
        };
        if !managed_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:@/-".contains(&b))
        {
            return Err(not_available());
        }
        let scope = p.scope;
        let claude = item.provider == CapabilityItemProvider::Claude;
        let local_mcp = claude
            && item.kind == CapabilityItemKind::McpServer
            && item.from.starts_with(".claude.json");
        let target = if local_mcp {
            if scope != CapabilitiesSetParamsScope::Local {
                return Err(not_available());
            }
            // A per-project toggle is never an approval of the repository itself.
            self.managed_location(
                ManagedTarget::ClaudeProjectInstructions,
                p.project_id.as_deref(),
            )?;
            ManagedTarget::ClaudeUserState
        } else if claude {
            match scope {
                CapabilitiesSetParamsScope::User => ManagedTarget::ClaudeUserSettings,
                CapabilitiesSetParamsScope::Project => ManagedTarget::ClaudeProjectSettings,
                CapabilitiesSetParamsScope::Local => ManagedTarget::ClaudeLocalSettings,
            }
        } else {
            match scope {
                CapabilitiesSetParamsScope::User => ManagedTarget::CodexUserConfig,
                CapabilitiesSetParamsScope::Project => ManagedTarget::CodexProjectConfig,
                CapabilitiesSetParamsScope::Local => return Err(not_available()),
            }
        };
        let project = if scope == CapabilitiesSetParamsScope::User {
            None
        } else {
            p.project_id.clone()
        };
        let location = self.managed_location(target, project.as_deref())?;
        let before = location.snapshot().map_err(|_| not_available())?;
        let text = before.text.as_deref().unwrap_or("");
        let after = if local_mcp {
            let root = self
                .projects
                .get(p.project_id.as_deref().ok_or_else(bad_request)?)
                .and_then(|e| e.root.as_ref())
                .ok_or_else(not_found)?;
            claude_local_mcp(text, root, &item.name, p.enabled)?
        } else if claude {
            if item.kind == CapabilityItemKind::McpServer && item.from != ".mcp.json" {
                return Err(not_available());
            }
            claude_settings(text, item.kind, &managed_name, p.enabled)?
        } else {
            match item.kind {
                CapabilityItemKind::McpServer => {
                    codex_table(text, "mcp_servers", &item.name, p.enabled)?
                }
                CapabilityItemKind::Plugin => {
                    codex_table(text, "plugins", &managed_name, p.enabled)?
                }
                CapabilityItemKind::Skill => codex_skill(text, &item.name, p.enabled)?,
                _ => return Err(not_available()),
            }
        };
        if after.len() > location.limit() {
            return Err(not_available());
        }
        self.managed_gesture(
            conn,
            Change {
                location,
                before,
                after: Some(after),
                target,
                project,
                remember: None,
            },
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_keys_preserve_unrelated_values_and_toggle_both_ways() {
        let s = r#"{"hooks":{"Stop":[{"command":"keep"}]},"env":{"TOKEN":"private"}}"#;
        let off = claude_settings(s, CapabilityItemKind::Skill, "review", false).unwrap();
        let on = claude_settings(&off, CapabilityItemKind::Skill, "review", true).unwrap();
        let v: Value = serde_json::from_str(&on).unwrap();
        assert_eq!(v["skillOverrides"]["review"], "on");
        assert_eq!(v["env"]["TOKEN"], "private");
        assert_eq!(v["hooks"]["Stop"][0]["command"], "keep");
        let p = claude_settings(&on, CapabilityItemKind::Plugin, "tools@market", false).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&p).unwrap()["enabledPlugins"]["tools@market"],
            false
        );
        let m = claude_settings(&p, CapabilityItemKind::McpServer, "db", false).unwrap();
        let m = claude_settings(&m, CapabilityItemKind::McpServer, "db", true).unwrap();
        let v: Value = serde_json::from_str(&m).unwrap();
        assert_eq!(v["disabledMcpjsonServers"], json!([]));
        assert_eq!(v["enabledMcpjsonServers"], json!(["db"]));
        let local = claude_local_mcp("{}", "/fixture/project", "db", false).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&local).unwrap()["projects"]["/fixture/project"]
                ["disabledMcpServers"],
            json!(["db"])
        );
        assert!(claude_settings(
            r#"{"env":{},"env":{}}"#,
            CapabilityItemKind::Skill,
            "x",
            true
        )
        .is_err());
    }
    #[test]
    fn toml_changes_only_the_selected_table_and_refuses_ambiguity() {
        let text="# Keep this comment\nmodel = \"model\"\n[mcp_servers.\"db.prod\"]\ncommand = \"db\"\nargs = [\n \"[mcp_servers.decoy]\",\n]\n[mcp_servers.other]\nurl = \"https://example.test\"\n";
        let off = codex_table(text, "mcp_servers", "db.prod", false).unwrap();
        assert!(off.contains("enabled = false\n[mcp_servers.other]"));
        assert!(off.ends_with("url = \"https://example.test\"\n"));
        let on = codex_table(&off, "mcp_servers", "db.prod", true).unwrap();
        assert_eq!(on.matches("enabled =").count(), 1);
        assert!(on.contains("enabled = true\n"));
        assert!(codex_table(
            "mcp_servers.db = {enabled=true}\n",
            "mcp_servers",
            "db",
            false
        )
        .is_err());
        assert!(codex_table(
            "[mcp_servers.db]\n[mcp_servers.db]\n",
            "mcp_servers",
            "db",
            false
        )
        .is_err());
        assert!(codex_table(
            "text = '''\n[mcp_servers.db]\n'''\n",
            "mcp_servers",
            "db",
            false
        )
        .is_err());
        let off = codex_skill("# header\n", "review", false).unwrap();
        let on = codex_skill(&off, "review", true).unwrap();
        assert_eq!(on.matches("[[skills.config]]").count(), 1);
        assert!(on.contains("enabled = true"));
        assert!(codex_skill(
            "[[skills.config]]\npath = \"/fixture/SKILL.md\"\nenabled = false\n",
            "review",
            true
        )
        .is_err());
    }
    #[test]
    fn json_edits_keep_key_order_indentation_and_final_newline() {
        // Real-shaped: unsorted keys, four-space indentation, a hand-written inline array, no final newline.
        let s = "{\n    \"model\": \"opus\",\n    \"env\": {\n        \"B\": \"2\",\n        \"A\": \"1\"\n    },\n    \"enabledMcpjsonServers\": [\"x\", \"db\"],\n    \"hooks\": {}\n}";
        // Replace in place: only the one value changes.
        let off = claude_settings(s, CapabilityItemKind::McpServer, "db", false).unwrap();
        assert_eq!(
            off,
            s.replace("[\"x\", \"db\"]", "[\"x\"]").replace(
                "    \"hooks\": {}",
                "    \"hooks\": {},\n    \"disabledMcpjsonServers\": [\"db\"]"
            )
        );
        // Insert at the end of the object, with the document's own indentation, nothing else moves.
        let sk = claude_settings(s, CapabilityItemKind::Skill, "review", false).unwrap();
        assert_eq!(
            sk,
            s.replace(
                "    \"hooks\": {}\n}",
                "    \"hooks\": {},\n    \"skillOverrides\": {\n        \"review\": \"off\"\n    }\n}"
            )
        );
        assert!(!sk.ends_with('\n'));
        // Existing nested key: one line changes; with a final newline kept.
        let t = "{\n  \"skillOverrides\": {\n    \"z\": \"on\",\n    \"a\": \"on\"\n  },\n  \"model\": \"m\"\n}\n";
        let u = claude_settings(t, CapabilityItemKind::Skill, "z", false).unwrap();
        assert_eq!(u, t.replace("\"z\": \"on\"", "\"z\": \"off\""));
        let v = claude_settings(t, CapabilityItemKind::Plugin, "p@m", false).unwrap();
        assert!(
            v.starts_with(&t[..t.len() - 3])
                && v.ends_with("\"enabledPlugins\": {\n    \"p@m\": false\n  }\n}\n")
        );
        // Single-line and empty documents.
        assert_eq!(
            claude_settings("{\"b\":1,\"a\":2}", CapabilityItemKind::Plugin, "p", true).unwrap(),
            "{\"b\":1,\"a\":2, \"enabledPlugins\": {\"p\":true}}"
        );
        assert_eq!(
            claude_settings("", CapabilityItemKind::Plugin, "p", true).unwrap(),
            "{\n  \"enabledPlugins\": {\n    \"p\": true\n  }\n}\n"
        );
        // Strings that look like structure, escapes and a deep path.
        let w = "{\n  \"note\": \"}, \\\"x\\\": [\",\n  \"projects\": {\n    \"/p\": {\"k\": 1}\n  }\n}\n";
        let l = claude_local_mcp(w, "/p", "db", false).unwrap();
        assert!(l.starts_with("{\n  \"note\": \"}, \\\"x\\\": [\",\n  \"projects\": {\n    \"/p\": {\"k\": 1, \"disabledMcpServers\": [\"db\"]}"));
        let parsed: Value = serde_json::from_str(&l).unwrap();
        assert_eq!(
            parsed["projects"]["/p"]["disabledMcpServers"],
            json!(["db"])
        );
        // Not an object, or an object where a list is expected: refused, never rewritten.
        assert!(claude_settings("[1]", CapabilityItemKind::Skill, "x", true).is_err());
        assert!(claude_settings(
            "{\"skillOverrides\": 3}",
            CapabilityItemKind::Skill,
            "x",
            true
        )
        .is_err());
    }
    #[test]
    fn toml_skill_append_keeps_every_existing_byte() {
        let text = "# c\nmodel = \"m\"\n\n[mcp_servers.a]\ncommand = \"x\"\n";
        let out = codex_skill(text, "review", false).unwrap();
        assert!(out.starts_with(text));
        assert_eq!(
            &out[text.len()..],
            "\n[[skills.config]]\nname = \"review\"\nenabled = false\n"
        );
    }
}
