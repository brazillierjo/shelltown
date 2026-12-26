//! Strict reader of `PermissionRequest` (PROTOCOL.md, section 13). A single reader for the whole chain: the native helper
//! receives the display model and never parses `tool_input`.
//!
//! Rules: duplicate keys, excessive depth or size, unknown top-level key, unknown tool, unknown mode:
//! rejection (`Reject`), hence no decision and a normal Claude Code request. No secret masking here, because it could
//! hide an attacker's host. Control characters and formatting Unicode are made visible (`\u{202E}`),
//! not removed.
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use shelltown_core::label::Label;
use shelltown_core::protocol::{
    DisplayField, DisplayFieldType, PermissionMode, PermissionRequestAnalysis,
    PermissionRequestAnalysisAction as Action, PermissionRequestAnalysisClass as Class,
};

pub const MAX_DEPTH: usize = 10;
pub const MAX_FIELDS: usize = 400;
pub const MAX_TOTAL_BYTES: usize = 512 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Reject(pub &'static str);

/// JSON read without tolerance: a duplicate key is an error (serde_json otherwise silently keeps the last one).
pub struct StrictValue(pub Value);

impl<'de> Deserialize<'de> for StrictValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = StrictValue;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::Bool(v)))
            }
            fn visit_i64<E>(self, v: i64) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::from(v)))
            }
            fn visit_u64<E>(self, v: u64) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::from(v)))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<StrictValue, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| StrictValue(Value::Number(n)))
                    .ok_or_else(|| E::custom("unreadable number"))
            }
            fn visit_str<E>(self, v: &str) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::String(v.to_string())))
            }
            fn visit_string<E>(self, v: String) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::String(v)))
            }
            fn visit_unit<E>(self) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::Null))
            }
            fn visit_none<E>(self) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<StrictValue, A::Error> {
                let mut out = Vec::new();
                while let Some(item) = seq.next_element::<StrictValue>()? {
                    out.push(item.0);
                }
                Ok(StrictValue(Value::Array(out)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<StrictValue, A::Error> {
                let mut out = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if out.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate key"));
                    }
                    let value = map.next_value::<StrictValue>()?;
                    out.insert(key, value.0);
                }
                Ok(StrictValue(Value::Object(out)))
            }
        }
        d.deserialize_any(V)
    }
}

/// Reads a JSON line without tolerance.
pub fn parse_strict(bytes: &[u8]) -> Result<Value, Reject> {
    serde_json::from_slice::<StrictValue>(bytes)
        .map(|v| v.0)
        .map_err(|_| Reject("json strict"))
}

pub fn depth_of(v: &Value) -> usize {
    match v {
        Value::Array(a) => 1 + a.iter().map(depth_of).max().unwrap_or(0),
        Value::Object(o) => 1 + o.values().map(depth_of).max().unwrap_or(0),
        _ => 0,
    }
}

/// Every scalar the notch helper refuses to show, one inclusive hexadecimal range a line (`#` starts a comment). The same
/// list is checked against the helper's own rule by `tests/host/run-unit.sh`.
const HIDDEN_SCALARS: &str = include_str!("hidden_scalars.txt");

fn hidden_ranges() -> &'static [(u32, u32)] {
    static RANGES: std::sync::OnceLock<Vec<(u32, u32)>> = std::sync::OnceLock::new();
    RANGES.get_or_init(|| {
        HIDDEN_SCALARS
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| {
                let (a, b) = l.split_once('-').expect("hidden_scalars.txt: start-end");
                (
                    u32::from_str_radix(a, 16).expect("hidden_scalars.txt: hexadecimal"),
                    u32::from_str_radix(b, 16).expect("hidden_scalars.txt: hexadecimal"),
                )
            })
            .collect()
    })
}

/// Characters always made visible: control (except line feed), formatting, the private-use area of the first plane, exotic
/// separators and spaces. What the engine shows outside the notch is judged by this set, private use aside
/// (`unchanged_outside_notch`).
fn escaped_everywhere(c: char) -> bool {
    if c == '\n' {
        return false;
    }
    if c.is_control() {
        return true;
    }
    matches!(c,
        '\u{a0}' | '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{1680}' | '\u{180e}'
        | '\u{2000}'..='\u{200f}' | '\u{2028}'..='\u{202f}' | '\u{205f}'..='\u{206f}' | '\u{3000}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e007f}' | '\u{e000}'..='\u{f8ff}')
}

/// What goes to the notch helper: the set above and everything the helper refuses (`hidden_scalars.txt`), the private-use
/// planes 15 and 16 and the late format characters included. A private-use character of any plane is treated alike: shown
/// escaped, and a field holding one is flagged as the first plane's always were.
fn needs_escape(c: char) -> bool {
    let u = c as u32;
    escaped_everywhere(c)
        || (u >= 0x80 && hidden_ranges().iter().any(|&(a, b)| (a..=b).contains(&u)))
}

/// Makes visible what is not, for the notch helper (requests and gestures). A backslash followed by `u{` is doubled, so that
/// text imitating an escape does not pass for a hidden character. Also returns whether anything was escaped.
pub fn visible(input: &str) -> (String, bool) {
    escape_with(input, needs_escape)
}

/// A text the page shows and edits as it is (a managed `CLAUDE.md` or `AGENTS.md`): nothing in it would be escaped by the set the
/// engine used before the helper's list, except a private-use character of any plane (an icon of a patched font, the Apple logo).
/// Such a character is drawn, as its icon or as a box: it hides nothing and turns no text around, so the file is shown and
/// written back byte for byte. What the notch shows (the diff of a write included) still escapes every one of them (`visible`).
pub fn unchanged_outside_notch(text: &str) -> bool {
    escape_with(text, |c| {
        escaped_everywhere(c) && !matches!(c, '\u{e000}'..='\u{f8ff}')
    })
    .0 == text
}

fn escape_with(input: &str, escape: fn(char) -> bool) -> (String, bool) {
    let mut out = String::with_capacity(input.len());
    let mut changed = false;
    let chars: Vec<char> = input.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if escape(c) {
            out.push_str(&format!("\\u{{{:X}}}", c as u32));
            changed = true;
        } else if c == '\\' && chars.get(i + 1) == Some(&'u') && chars.get(i + 2) == Some(&'{') {
            out.push_str("\\\\");
        } else {
            out.push(c);
        }
    }
    (out, changed)
}

fn label(code: &str, text: &str) -> Label {
    Label {
        code: code.to_string(),
        text: Some(text.to_string()),
        params: None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolKind {
    Bash,
    ReadOnly,
    Write,
    Network,
    Agent,
    Todo,
    Mcp { server: String, tool: String },
}

#[derive(Debug, Clone)]
pub struct StrictRequest {
    pub session_uuid: String,
    pub cwd: String,
    pub tool_name: String,
    pub mcp: Option<(String, String)>,
    pub permission_mode: Option<PermissionMode>,
    pub prompt_id: Option<String>,
    pub subagent_id: Option<String>,
    pub subagent_type: Option<String>,
    pub fields: Vec<DisplayField>,
    pub analysis: PermissionRequestAnalysis,
}

const TOP_KEYS: &[&str] = &[
    "session_id",
    "transcript_path",
    "cwd",
    "prompt_id",
    "permission_mode",
    "hook_event_name",
    "tool_name",
    "tool_input",
    "permission_suggestions",
    "agent_id",
    "agent_type",
    "scratchpad_dir",
    "effort",
];

pub fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && [8, 4, 4, 4, 12]
            .iter()
            .zip(&parts)
            .all(|(n, p)| p.len() == *n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn tool_kind(name: &str) -> Result<(ToolKind, Option<(String, String)>), Reject> {
    if name.is_empty()
        || name.len() > 200
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
    {
        return Err(Reject("tool name"));
    }
    if let Some(rest) = name.strip_prefix("mcp__") {
        let mut it = rest.splitn(2, "__");
        let (server, tool) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        if server.is_empty() || tool.is_empty() {
            return Err(Reject("malformed MCP tool"));
        }
        return Ok((
            ToolKind::Mcp {
                server: server.to_string(),
                tool: tool.to_string(),
            },
            Some((server.to_string(), tool.to_string())),
        ));
    }
    let kind = match name {
        "Bash" => ToolKind::Bash,
        "Read" | "Glob" | "Grep" | "LS" | "NotebookRead" => ToolKind::ReadOnly,
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => ToolKind::Write,
        "WebFetch" | "WebSearch" => ToolKind::Network,
        "Agent" | "Task" | "Skill" => ToolKind::Agent,
        "TodoWrite" => ToolKind::Todo,
        // Questions and plans: the terminal handles them, not the decision surface.
        _ => return Err(Reject("unknown tool or outside the decision surface")),
    };
    Ok((kind, None))
}

fn mode_of(s: &str) -> Result<PermissionMode, Reject> {
    Ok(match s {
        "default" => PermissionMode::Manual,
        "acceptEdits" => PermissionMode::AcceptEdits,
        "plan" => PermissionMode::Plan,
        "auto" => PermissionMode::Auto,
        "dontAsk" => PermissionMode::DontAsk,
        "bypassPermissions" => PermissionMode::BypassPermissions,
        _ => return Err(Reject("unknown mode")),
    })
}

fn path_of_key(parent: &str, key: &str) -> String {
    let (shown, _) = visible(key);
    let plain = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if parent.is_empty() {
        if plain {
            shown
        } else {
            format!("[\"{}\"]", shown.replace('"', "\\\""))
        }
    } else if plain {
        format!("{parent}.{shown}")
    } else {
        format!("{parent}[\"{}\"]", shown.replace('"', "\\\""))
    }
}

struct Flatten {
    fields: Vec<DisplayField>,
    bytes: usize,
}

impl Flatten {
    fn push(
        &mut self,
        path: String,
        kind: DisplayFieldType,
        raw_value: String,
        flag: Option<Label>,
    ) -> Result<(), Reject> {
        self.bytes += path.len() + raw_value.len();
        if self.fields.len() >= MAX_FIELDS || self.bytes > MAX_TOTAL_BYTES {
            return Err(Reject("too much content"));
        }
        let top_key = path.split(['.', '[']).next().unwrap_or("");
        let (value, changed) = visible(&raw_value);
        let flagged = if top_key == "dangerouslyDisableSandbox" && raw_value == "true" {
            Some(label("flag.sandbox_off", "Asks to leave the sandbox"))
        } else if changed {
            Some(label("flag.bidi", "Contains a formatting character"))
        } else if raw_value.contains("\\u{") {
            Some(label(
                "flag.escape_lookalike",
                "Contains text that imitates an escape sequence",
            ))
        } else if top_key == "description" {
            Some(label("field.agent_claim", "Claimed by the agent"))
        } else {
            flag
        };
        self.fields.push(DisplayField {
            path,
            type_: kind,
            value,
            flagged,
        });
        Ok(())
    }

    fn walk(&mut self, path: &str, v: &Value, depth: usize) -> Result<(), Reject> {
        if depth > MAX_DEPTH {
            return Err(Reject("depth"));
        }
        match v {
            Value::Null => self.push(
                path.to_string(),
                DisplayFieldType::Null,
                "null".into(),
                None,
            ),
            Value::Bool(b) => self.push(
                path.to_string(),
                DisplayFieldType::Boolean,
                b.to_string(),
                None,
            ),
            Value::Number(n) => self.push(
                path.to_string(),
                DisplayFieldType::Number,
                n.to_string(),
                None,
            ),
            Value::String(s) => {
                self.push(path.to_string(), DisplayFieldType::String, s.clone(), None)
            }
            Value::Array(items) if items.is_empty() => self.push(
                path.to_string(),
                DisplayFieldType::EmptyArray,
                "[]".into(),
                None,
            ),
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.walk(&format!("{path}[{i}]"), item, depth + 1)?;
                }
                Ok(())
            }
            Value::Object(map) if map.is_empty() => self.push(
                path.to_string(),
                DisplayFieldType::EmptyObject,
                "{}".into(),
                None,
            ),
            Value::Object(map) => {
                // The source order is lost on decoding: sorted keys, the main fields first.
                let first = [
                    "command",
                    "file_path",
                    "path",
                    "url",
                    "pattern",
                    "query",
                    "prompt",
                ];
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort_by_key(|k| {
                    (
                        first
                            .iter()
                            .position(|f| f == &k.as_str())
                            .unwrap_or(usize::MAX),
                        (*k).clone(),
                    )
                });
                for key in keys {
                    let child = path_of_key(path, key);
                    self.walk(&child, &map[key], depth + 1)?;
                }
                Ok(())
            }
        }
    }
}

// --- Analysis -----------------------------------------------------------------------------------------------------

/// The path, once symbolic links are resolved, stays within the project folder and goes through no hidden file.
/// A booby-trapped repository can contain `notes.txt -> ~/.ssh/id_rsa` or `link -> .env`: the name looks innocent, the target does not.
/// Nonexistent path: we judge its nearest existing ancestor. Impossible to resolve: not confined (detailed view).
fn confined(cwd: &str, target: &str) -> bool {
    let Ok(root) = std::fs::canonicalize(cwd) else {
        return false;
    };
    let full = if target.starts_with('/') {
        std::path::PathBuf::from(target)
    } else {
        std::path::Path::new(cwd).join(target)
    };
    let mut probe = full.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let real = loop {
        match std::fs::canonicalize(&probe) {
            Ok(r) => break r,
            Err(_) => {
                let (Some(name), Some(parent)) = (
                    probe.file_name().map(std::ffi::OsStr::to_os_string),
                    probe.parent().map(std::path::Path::to_path_buf),
                ) else {
                    return false;
                };
                // A dangling link (missing target) is not a nonexistent path: we refuse it.
                if std::fs::symlink_metadata(&probe).is_ok() {
                    return false;
                }
                tail.push(name);
                probe = parent;
            }
        }
    };
    let mut resolved = real;
    for part in tail.iter().rev() {
        resolved.push(part);
    }
    match resolved.strip_prefix(&root) {
        Ok(rel) => !rel.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_none_or(|n| n.starts_with('.') && n != ".")
        }),
        Err(_) => false,
    }
}

/// One-line programs, with no side effect and no reading of a secret, with their allowed arguments.
fn simple_command(tokens: &[&str], cwd: &str) -> bool {
    let plain = |t: &str| {
        !t.is_empty()
            && t.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(
                        b,
                        b'_' | b'@' | b'%' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'-'
                    )
            })
    };
    if !tokens.iter().all(|t| plain(t)) {
        return false;
    }
    // Path relative to the project folder, with no climbing up and no hidden file.
    let local_path = |t: &str| {
        !t.starts_with('/')
            && !t.starts_with('-')
            && t.split('/')
                .all(|part| part != ".." && !(part.starts_with('.') && part != "."))
            && confined(cwd, t)
    };
    match tokens {
        ["pwd" | "date" | "whoami"] => true,
        ["ls", rest @ ..] => rest.iter().all(|t| {
            matches!(*t, "-l" | "-a" | "-la" | "-al" | "-h" | "-lh" | "-1") || local_path(t)
        }),
        ["echo", rest @ ..] => rest.iter().all(|t| !t.starts_with('-')),
        ["cat" | "head" | "tail" | "wc", rest @ ..] => {
            !rest.is_empty() && rest.iter().all(|t| local_path(t))
        }
        _ => false,
    }
}

/// `zsh -lc '…'`, `bash -c '…'`, `/bin/sh -c "…"`: the wrapper that Codex puts around each command. The reasons concern
/// the wrapped command; the display keeps the whole command. A wrapper with complicated quoting (a quote escaped
/// inside) is not undone: it keeps the more cautious reason "runs a script or a tool".
fn unwrap_shell(command: &str) -> &str {
    let t = command.trim();
    let Some((shell, rest)) = t.split_once(' ') else {
        return command;
    };
    if !matches!(shell.rsplit('/').next(), Some("bash" | "sh" | "zsh")) {
        return command;
    }
    let Some((flag, quoted)) = rest.trim_start().split_once(' ') else {
        return command;
    };
    if !matches!(flag, "-c" | "-lc" | "-ic") {
        return command;
    }
    let q = quoted.trim();
    let inner = q
        .strip_prefix('\'')
        .and_then(|x| x.strip_suffix('\''))
        .filter(|x| !x.contains('\''))
        .or_else(|| {
            q.strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .filter(|x| !x.contains('"') && !x.contains('\\'))
        });
    match inner {
        Some(x) if !x.trim().is_empty() => x,
        _ => command,
    }
}

fn bash_reasons(command: &str) -> Vec<Label> {
    let command = unwrap_shell(command);
    let mut reasons = Vec::new();
    let has = |needle: &str| command.contains(needle);
    if command.contains('\n') || has("&&") || has("||") || has(";") || has("|") || has("&") {
        reasons.push(label("risk.chain", "Chains several commands"));
    }
    if has("$(") || command.contains('`') || has("${") || has("<(") {
        reasons.push(label(
            "risk.substitution",
            "Command or variable substitution",
        ));
    }
    if has(">") || has("<") {
        reasons.push(label("risk.redirect", "File redirection"));
    }
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .collect();
    let base = |w: &str| w.rsplit('/').next().unwrap_or(w).to_string();
    let any = |names: &[&str]| words.iter().any(|w| names.contains(&base(w).as_str()));
    if any(&[
        "python",
        "python3",
        "node",
        "perl",
        "ruby",
        "osascript",
        "php",
        "deno",
        "bun",
        "swift",
        "lua",
        "awk",
        "sed",
    ]) || words.contains(&"-c")
        || words.contains(&"-e")
        || words.contains(&"eval")
    {
        reasons.push(label("risk.interpreter", "Starts an interpreter"));
    }
    if any(&[
        "bash", "sh", "zsh", "fish", "source", "npx", "make", "xargs", "env", "exec", "open",
    ]) || words.windows(2).any(|w| {
        matches!(
            base(w[0]).as_str(),
            "npm" | "pnpm" | "yarn" | "cargo" | "pip" | "pip3" | "brew" | "go"
        ) && !matches!(w[1], "--version" | "-v")
    }) || words
        .first()
        .is_some_and(|w| w.starts_with("./") || w.starts_with("../") || w.starts_with('/'))
    {
        reasons.push(label(
            "risk.script_runner",
            "Runs a project script (`npm run`)",
        ));
    }
    if any(&[
        "curl", "wget", "ssh", "scp", "nc", "ncat", "ftp", "telnet", "rsync",
    ]) {
        reasons.push(label("risk.network", "Network access"));
    }
    if any(&[
        "rm",
        "rmdir",
        "mv",
        "dd",
        "chmod",
        "chown",
        "sudo",
        "su",
        "kill",
        "killall",
        "launchctl",
        "defaults",
        "security",
        "diskutil",
        "git",
    ]) {
        reasons.push(label(
            "risk.destructive_or_system",
            "Changes or deletes files, or touches the system",
        ));
    }
    if reasons.is_empty() {
        reasons.push(label(
            "risk.not_whitelisted",
            "Command outside the list of simple commands",
        ));
    }
    reasons
}

fn analyse(
    kind: &ToolKind,
    input: &Map<String, Value>,
    cwd: &str,
    origin_verified: bool,
) -> PermissionRequestAnalysis {
    let risky = |reasons: Vec<Label>| PermissionRequestAnalysis {
        class: Class::Risky,
        action: Action::DetailView,
        reasons,
    };
    let mut result = match kind {
        ToolKind::Bash => {
            let allowed_keys = input
                .keys()
                .all(|k| matches!(k.as_str(), "command" | "description" | "timeout"));
            match input.get("command").and_then(Value::as_str) {
                Some(command) if allowed_keys => {
                    let tokens: Vec<&str> = command.split(' ').collect();
                    if simple_command(&tokens, cwd) {
                        PermissionRequestAnalysis {
                            class: Class::Simple,
                            action: Action::OneClick,
                            reasons: vec![],
                        }
                    } else {
                        risky(bash_reasons(command))
                    }
                }
                Some(command) => {
                    let mut reasons = bash_reasons(command);
                    reasons.push(label(
                        "risk.extra_field",
                        "Fields beyond the command (for example outside the sandbox)",
                    ));
                    if input.get("dangerouslyDisableSandbox") == Some(&Value::Bool(true)) {
                        reasons.push(label("risk.sandbox_off", "Leaves the sandbox"));
                    }
                    risky(reasons)
                }
                None => risky(vec![label(
                    "risk.command_unreadable",
                    "Command missing or unreadable",
                )]),
            }
        }
        ToolKind::ReadOnly => {
            let target = ["file_path", "path", "notebook_path"]
                .iter()
                .find_map(|k| input.get(*k))
                .and_then(Value::as_str);
            let inside = target.is_some_and(|t| {
                let rooted =
                    t.starts_with('/') && t.starts_with(&format!("{}/", cwd.trim_end_matches('/')));
                (rooted || !t.starts_with('/'))
                    && !t.contains("..")
                    && !t
                        .split('/')
                        .any(|p| p.starts_with('.') && p.len() > 1 && p != "..")
                    && confined(cwd, t)
            });
            // `pattern` (Glob) and `glob` (Grep) are joined to the folder: `../../.ssh/*` or an absolute path escape from it.
            let escaping_pattern = ["pattern", "glob"]
                .iter()
                .filter_map(|k| input.get(*k))
                .filter_map(Value::as_str)
                .any(|p| p.contains("..") || p.starts_with('/') || p.starts_with('~'));
            let extra = input.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "file_path"
                        | "path"
                        | "pattern"
                        | "glob"
                        | "offset"
                        | "limit"
                        | "type"
                        | "output_mode"
                        | "-n"
                        | "-i"
                        | "head_limit"
                        | "notebook_path"
                )
            });
            if inside && !extra && !escaping_pattern {
                PermissionRequestAnalysis {
                    class: Class::Simple,
                    action: Action::OneClick,
                    reasons: vec![],
                }
            } else {
                risky(vec![label(
                    "risk.outside_project",
                    "Reads outside the project folder, a hidden file or an unusual field",
                )])
            }
        }
        ToolKind::Write => risky(vec![label(
            "risk.writes_files",
            "Writes to files: read the full content",
        )]),
        ToolKind::Network => risky(vec![label("risk.network", "Network access")]),
        ToolKind::Agent => risky(vec![label("risk.agent", "Starts a subagent or a skill")]),
        ToolKind::Todo => PermissionRequestAnalysis {
            class: Class::Simple,
            action: Action::OneClick,
            reasons: vec![],
        },
        ToolKind::Mcp { .. } => risky(vec![label(
            "risk.mcp_unknown",
            "Tool from an unknown MCP server",
        )]),
    };
    if !origin_verified && result.action == Action::OneClick {
        result.action = Action::DetailView;
        result.reasons.push(label(
            "risk.origin_unverified",
            "Origin not verified: the parent is not a signed claude",
        ));
    }
    result
}

/// Reads the `payload` of a `hook.permission`. `origin_verified`: the hook checked that its parent is a signed `claude`.
pub fn read_permission(payload: &Value, origin_verified: bool) -> Result<StrictRequest, Reject> {
    let obj = payload
        .as_object()
        .ok_or(Reject("payload is not an object"))?;
    if obj.keys().any(|k| !TOP_KEYS.contains(&k.as_str())) {
        return Err(Reject("unknown top-level key"));
    }
    let text = |k: &str| -> Result<Option<String>, Reject> {
        match obj.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.len() <= 4096 => Ok(Some(s.clone())),
            _ => Err(Reject("field of the wrong type")),
        }
    };
    if text("hook_event_name")?.as_deref() != Some("PermissionRequest") {
        return Err(Reject("other event"));
    }
    let session = text("session_id")?.ok_or(Reject("missing session"))?;
    if !is_uuid(&session) {
        return Err(Reject("session identifier"));
    }
    let cwd = text("cwd")?.ok_or(Reject("missing folder"))?;
    if !cwd.starts_with('/') || cwd.contains('\0') {
        return Err(Reject("folder is not absolute"));
    }
    let tool_name = text("tool_name")?.ok_or(Reject("missing tool"))?;
    let (kind, mcp) = tool_kind(&tool_name)?;
    let input = obj
        .get("tool_input")
        .and_then(Value::as_object)
        .ok_or(Reject("missing tool_input"))?;
    if depth_of(&Value::Object(input.clone())) > MAX_DEPTH {
        return Err(Reject("depth"));
    }
    let permission_mode = match text("permission_mode")? {
        Some(m) => Some(mode_of(&m)?),
        None => None,
    };
    if let Some(s) = obj.get("permission_suggestions") {
        if !s.is_array() {
            return Err(Reject("permission_suggestions"));
        }
    }
    let mut flat = Flatten {
        fields: Vec::new(),
        bytes: 0,
    };
    flat.walk("", &Value::Object(input.clone()), 0)?;
    if flat.fields.is_empty() {
        // A tool with no argument has nothing to show: we show it anyway, with an empty field.
        flat.fields.push(DisplayField {
            path: "tool_input".into(),
            type_: DisplayFieldType::EmptyObject,
            value: "{}".into(),
            flagged: None,
        });
    }
    let analysis = analyse(&kind, input, &cwd, origin_verified);
    Ok(StrictRequest {
        session_uuid: session,
        cwd: visible(&cwd).0,
        tool_name,
        mcp,
        permission_mode,
        prompt_id: text("prompt_id")?,
        subagent_id: text("agent_id")?,
        subagent_type: text("agent_type")?,
        fields: flat.fields,
        analysis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn payload(tool: &str, input: Value) -> Value {
        json!({"session_id":"0606b045-8167-4a08-be8c-9177ab39be04","cwd":"/tmp/p","hook_event_name":"PermissionRequest","tool_name":tool,"tool_input":input})
    }

    #[test]
    fn the_codex_shell_wrapper_is_judged_by_what_it_wraps() {
        let codes = |c: &str| -> Vec<String> {
            bash_reasons(c)
                .into_iter()
                .map(|l| l.code.clone())
                .collect()
        };
        // The wrapper alone is not a project script.
        let runner = "risk.script_runner".to_string();
        assert!(!codes("/bin/zsh -lc 'touch /var/tmp/x/a.txt'").contains(&runner));
        assert_eq!(
            codes("bash -c \"ls -la\""),
            vec!["risk.not_whitelisted".to_string()]
        );
        // What it wraps is judged as usual.
        assert!(codes("/bin/zsh -lc 'npm run build'").contains(&"risk.script_runner".to_string()));
        assert!(codes("zsh -lc 'rm -rf dist && ls'").contains(&"risk.chain".to_string()));
        // Complicated quoting: the wrapper stays, with the cautious reason.
        assert!(codes("zsh -lc 'echo '\\''x'\\'''").contains(&"risk.script_runner".to_string()));
        assert_eq!(unwrap_shell("zsh -lc"), "zsh -lc");
        assert_eq!(
            unwrap_shell("python3 -c 'print(1)'"),
            "python3 -c 'print(1)'"
        );
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        assert!(parse_strict(br#"{"a":1,"a":2}"#).is_err());
        assert!(parse_strict(br#"{"tool_input":{"command":"ls","command":"rm -rf x"}}"#).is_err());
        assert!(parse_strict(br#"{"a":1,"b":{"c":[1,2]}}"#).is_ok());
    }

    #[test]
    fn lone_surrogate_is_rejected() {
        assert!(parse_strict(br#"{"a":"\ud800"}"#).is_err());
    }

    /// Real test project: the analysis looks at the disk (symbolic links).
    fn project() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mt-strict-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("README.md"), "x").unwrap();
        std::fs::write(dir.join(".env"), "SECRET=1").unwrap();
        dir
    }

    fn payload_in(cwd: &std::path::Path, tool: &str, input: Value) -> Value {
        json!({"session_id":"0606b045-8167-4a08-be8c-9177ab39be04","cwd":cwd.to_str().unwrap(),"hook_event_name":"PermissionRequest","tool_name":tool,"tool_input":input})
    }

    #[test]
    fn simple_commands_get_one_click() {
        let dir = project();
        for c in [
            "ls",
            "ls -la src",
            "pwd",
            "echo bonjour",
            "cat README.md",
            "cat src/nouveau.txt",
        ] {
            let r = read_permission(
                &payload_in(&dir, "Bash", json!({"command": c, "description": "x"})),
                true,
            )
            .unwrap();
            assert_eq!(r.analysis.action, Action::OneClick, "{c}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Final audit, attack 4: a booby-trapped repository contains links with innocent names.
    #[test]
    fn symlinks_out_of_the_project_are_never_one_click() {
        use std::os::unix::fs::symlink;
        let dir = project();
        let outside = std::env::temp_dir().join(format!("mt-outside-{}", std::process::id()));
        std::fs::write(&outside, "cle privee").unwrap();
        symlink(&outside, dir.join("notes.txt")).unwrap();
        symlink("/etc", dir.join("etc")).unwrap();
        symlink(".env", dir.join("config.txt")).unwrap();
        symlink("src/absent", dir.join("pendant")).unwrap();
        symlink("/nonexistent-shelltown", dir.join("pendant2")).unwrap();
        symlink("src", dir.join("sous")).unwrap(); // internal link to a visible folder: allowed
        for c in [
            "cat notes.txt",
            "head notes.txt",
            "wc notes.txt",
            "ls etc",
            "cat etc/passwd",
            "cat config.txt",
            "cat pendant",
            "cat pendant2",
            "ls notes.txt",
        ] {
            let r =
                read_permission(&payload_in(&dir, "Bash", json!({"command": c})), true).unwrap();
            assert_ne!(r.analysis.action, Action::OneClick, "{c}");
        }
        let r = read_permission(
            &payload_in(&dir, "Bash", json!({"command": "ls sous"})),
            true,
        )
        .unwrap();
        assert_eq!(
            r.analysis.action,
            Action::OneClick,
            "internal link to a visible folder"
        );
        for tool_input in [
            json!({"file_path": dir.join("notes.txt").to_str().unwrap()}),
            json!({"file_path": "notes.txt"}),
            json!({"file_path": "etc/hosts"}),
            json!({"path": dir.to_str().unwrap(), "pattern": "../../.ssh/*"}),
            json!({"path": dir.to_str().unwrap(), "pattern": "/Users/x/.ssh/*"}),
            json!({"path": "src", "pattern": "x", "glob": "../../*"}),
        ] {
            let r = read_permission(&payload_in(&dir, "Read", tool_input.clone()), true).unwrap();
            assert_ne!(r.analysis.action, Action::OneClick, "{tool_input}");
        }
        let r = read_permission(
            &payload_in(&dir, "Read", json!({"file_path": "README.md"})),
            true,
        )
        .unwrap();
        assert_eq!(r.analysis.action, Action::OneClick);
        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dangerous_things_never_look_simple() {
        let cases = [
            "ls; rm -rf /",
            "ls && curl x",
            "echo $(id)",
            "echo `id`",
            "python3 -c 'print(1)'",
            "npm run build",
            "./probe.sh none",
            "bash x.sh",
            "cat ../secret",
            "cat /etc/passwd",
            "cat .env",
            "echo hi > f",
            "ls | sh",
            "git status",
            "ls\nrm x",
            "ls *",
            "ls ~",
            "echo $HOME",
            "ls  -la",
            "env X=1 ls",
        ];
        for c in cases {
            let r = read_permission(&payload("Bash", json!({"command": c})), true).unwrap();
            assert_ne!(r.analysis.action, Action::OneClick, "{c}");
        }
    }

    #[test]
    fn extra_bash_field_and_sandbox_flag_are_shown_and_risky() {
        let r = read_permission(
            &payload(
                "Bash",
                json!({"command":"ls","dangerouslyDisableSandbox":true,"timeout":5}),
            ),
            true,
        )
        .unwrap();
        assert_eq!(r.analysis.action, Action::DetailView);
        let f = r
            .fields
            .iter()
            .find(|f| f.path == "dangerouslyDisableSandbox")
            .unwrap();
        assert_eq!(f.value, "true");
        assert_eq!(f.flagged.as_ref().unwrap().code, "flag.sandbox_off");
        assert!(r
            .fields
            .iter()
            .any(|f| f.path == "timeout" && f.value == "5"));
    }

    #[test]
    fn unverified_origin_is_never_one_click() {
        let r = read_permission(&payload("Bash", json!({"command":"ls"})), false).unwrap();
        assert_eq!(r.analysis.action, Action::DetailView);
    }

    #[test]
    fn control_and_format_chars_are_visible_not_removed() {
        let r = read_permission(
            &payload(
                "Bash",
                json!({"command":"echo a\u{202E}b\u{0}c\rd\u{200b}"}),
            ),
            true,
        )
        .unwrap();
        let v = &r.fields[0].value;
        assert!(
            v.contains("\\u{202E}")
                && v.contains("\\u{0}")
                && v.contains("\\u{D}")
                && v.contains("\\u{200B}"),
            "{v}"
        );
        assert_eq!(r.fields[0].flagged.as_ref().unwrap().code, "flag.bidi");
        assert_eq!(r.analysis.action, Action::DetailView);
    }

    /// Whatever the helper refuses is escaped: private-use planes (Nerd Font icons), late format characters, every listed range.
    #[test]
    fn everything_the_helper_refuses_is_made_visible() {
        let ranges = hidden_ranges();
        assert!(ranges.len() > 20 && ranges.windows(2).all(|w| w[0].1 < w[1].0));
        for &(a, b) in ranges {
            assert!(a <= b);
            for u in [a, (a + b) / 2, b] {
                let Some(c) = char::from_u32(u) else { continue };
                let (shown, changed) = visible(&format!("a{c}b"));
                assert!(changed && !shown.contains(c), "U+{u:X}");
            }
        }
        for c in [
            '\u{F0000}',
            '\u{F8FF}',
            '\u{10FFFD}',
            '\u{8E2}',
            '\u{890}',
            '\u{13430}',
            '\u{1343F}',
            '\u{110BD}',
            '\u{1BCA0}',
        ] {
            assert!(needs_escape(c), "U+{:X}", c as u32);
        }
        assert_eq!(visible("dev \u{F0000} x").0, "dev \\u{F0000} x");
        // Ordinary text, line feeds and the space stay as they are.
        assert_eq!(visible("café ñ 日本 ✓\nnext").0, "café ñ 日本 ✓\nnext");
    }

    /// A private-use icon of any plane is treated as the first plane's always was: shown escaped, the field flagged alike. A
    /// text shown outside the notch keeps the set from before the helper's list: an icon of planes 15 and 16 passes there.
    #[test]
    fn private_use_icons_are_treated_alike_and_only_the_notch_gets_the_wider_set() {
        let flag_of = |command: &str| {
            let r = read_permission(&payload("Bash", json!({ "command": command })), true).unwrap();
            (
                r.fields[0].value.clone(),
                r.fields[0].flagged.as_ref().map(|f| f.code.clone()),
            )
        };
        let (bmp, bmp_flag) = flag_of("ls \u{E0A0}");
        let (plane15, plane15_flag) = flag_of("ls \u{F0001}");
        assert_eq!(
            (bmp.as_str(), plane15.as_str()),
            ("ls \\u{E0A0}", "ls \\u{F0001}")
        );
        assert_eq!(bmp_flag, plane15_flag);
        assert_eq!(flag_of("ls x").1, None);
        // Outside the notch (a managed file): a private-use icon of any plane is shown as it is; what hides text or turns it
        // around is not.
        assert!(unchanged_outside_notch(
            "# Notes \u{F0001} \u{10FFFD} \u{8E2}\n- café"
        ));
        assert!(unchanged_outside_notch("icon \u{E0A0} \u{F8FF} \u{E000}"));
        assert_eq!(visible("icon \u{E0A0}").0, "icon \\u{E0A0}");
        assert!(!unchanged_outside_notch("a\u{202E}b"));
        assert!(!unchanged_outside_notch("zero\u{200B}width"));
        assert!(!unchanged_outside_notch("tag \u{E0041}"));
        assert!(!unchanged_outside_notch("tab\there"));
        assert!(!unchanged_outside_notch("looks like \\u{202E}"));
    }

    #[test]
    fn escape_lookalike_text_is_doubled() {
        assert_eq!(visible("a\\u{202E}b").0, "a\\\\u{202E}b");
    }

    #[test]
    fn nested_fields_are_flat_and_complete() {
        let r = read_permission(&payload("Edit", json!({"file_path":"/tmp/p/a","edits":[{"old_string":"x","new_string":"y"}],"flag":null,"e":{},"n":[]})), true).unwrap();
        let paths: Vec<&str> = r.fields.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "file_path",
                "e",
                "edits[0].new_string",
                "edits[0].old_string",
                "flag",
                "n"
            ]
        );
        assert_eq!(r.fields[1].type_, DisplayFieldType::EmptyObject);
    }

    #[test]
    fn unknown_shapes_are_rejected() {
        let mut p = payload("Bash", json!({"command":"ls"}));
        p["surprise"] = json!(1);
        assert!(read_permission(&p, true).is_err());
        assert!(read_permission(&payload("Inconnu", json!({})), true).is_err());
        assert!(read_permission(&payload("AskUserQuestion", json!({})), true).is_err());
        assert!(read_permission(&payload("Bash", json!("x")), true).is_err());
        let mut p = payload("Bash", json!({"command":"ls"}));
        p["session_id"] = json!("../etc");
        assert!(read_permission(&p, true).is_err());
        let mut p = payload("Bash", json!({"command":"ls"}));
        p["permission_mode"] = json!("yolo");
        assert!(read_permission(&p, true).is_err());
        let deep = (0..14).fold(json!(1), |acc, _| json!({"a": acc}));
        assert!(read_permission(&payload("Bash", deep), true).is_err());
    }

    #[test]
    fn mcp_is_risky_and_names_the_server() {
        let r = read_permission(&payload("mcp__depot_srv__ecrire", json!({"x":1})), true).unwrap();
        assert_eq!(r.analysis.action, Action::DetailView);
        assert_eq!(r.mcp, Some(("depot_srv".into(), "ecrire".into())));
    }
}
