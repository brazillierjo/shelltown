//! Tolerant reading of `~/.claude/sessions/<pid>.json` and of `claude agents --json --all`.
//!
//! Any process of the user can modify these files: they serve display, never a security decision
//! (F24). `messagingSocketPath` and any path they carry are not read.
use crate::neutralize::neutralize_line;
use serde_json::Value;

/// The process `status`. This is the fact: `state` comes out of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcStatus {
    Idle,
    Busy,
    Waiting,
    /// Value unknown to this build.
    Other,
}

/// How the session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Interactive,
    Background,
    Print,
    Sdk,
    Unknown,
}

/// Useful content of `sessions/<pid>.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub pid: i32,
    pub session_id: String,
    pub cwd: Option<String>,
    pub status: Option<ProcStatus>,
    pub waiting_for: Option<String>,
    pub entry: EntryKind,
    /// `entrypoint` as is (`cli`, `sdk-cli`, `claude-desktop`…), neutralized.
    pub entrypoint: Option<String>,
    pub version: Option<String>,
    /// Chosen name (Desktop title, rename); never the name Claude Code derives from the folder (`nameSource: derived`).
    pub name: Option<String>,
    /// Name derived from the folder ("shelltown-3f"): not a title, kept to repair a title already mistaken for one.
    pub derived_name: Option<String>,
    pub started_at: Option<u64>,
    pub status_updated_at: Option<u64>,
}

/// Entry of `claude agents --json --all`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEntry {
    pub pid: Option<i32>,
    pub session_id: String,
    pub cwd: Option<String>,
    pub status: Option<ProcStatus>,
    pub waiting_for: Option<String>,
    /// `state` of the source. Comes out of a model: only `stopped` without a process counts.
    pub source_state: Option<String>,
    pub entry: EntryKind,
    pub entrypoint: Option<String>,
    /// Chosen name (Desktop title, rename); never the name Claude Code derives from the folder (`nameSource: derived`).
    pub name: Option<String>,
    /// Name derived from the folder ("shelltown-3f"): not a title, kept to repair a title already mistaken for one.
    pub derived_name: Option<String>,
    pub started_at: Option<u64>,
}

/// Lowercase UUID, strict form. Neither a path nor an option (`--resume` also accepts a path).
pub fn is_strict_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    b.iter().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => *c == b'-',
        _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
    })
}

fn status_of(v: &Value) -> Option<ProcStatus> {
    match v.get("status")?.as_str()? {
        "idle" => Some(ProcStatus::Idle),
        "busy" => Some(ProcStatus::Busy),
        "waiting" => Some(ProcStatus::Waiting),
        _ => Some(ProcStatus::Other),
    }
}

fn entry_of(v: &Value) -> EntryKind {
    let kind = v.get("kind").and_then(Value::as_str);
    let entrypoint = v.get("entrypoint").and_then(Value::as_str);
    if kind == Some("background") {
        return EntryKind::Background;
    }
    match entrypoint {
        Some("cli") => EntryKind::Interactive,
        Some("sdk-cli") => EntryKind::Print,
        Some(other) if other.starts_with("sdk") || other.contains("desktop") => EntryKind::Sdk,
        // `claude agents` says `interactive` even for `-p`: without `entrypoint`, we cannot tell.
        _ => EntryKind::Unknown,
    }
}

fn name_is_derived(v: &Value) -> bool {
    match v.get("nameSource").and_then(Value::as_str) {
        Some(source) => source == "derived",
        // `claude agents --json` does not say where the name comes from: "<folder>-<1 to 4 hexadecimal digits>" is the derived name.
        None => {
            let (Some(name), Some(cwd)) = (
                v.get("name").and_then(Value::as_str),
                v.get("cwd").and_then(Value::as_str),
            ) else {
                return false;
            };
            let base = cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            name.strip_prefix(base)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(|h| {
                    (1..=4).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit())
                })
                && !base.is_empty()
        }
    }
}

/// The session name, if it was chosen: Claude Code derives one from the folder for messaging between sessions
/// (`nameSource: derived`), which is not a title.
fn chosen_name(v: &Value) -> Option<String> {
    if name_is_derived(v) {
        None
    } else {
        text(v, "name", 200)
    }
}

fn derived_name(v: &Value) -> Option<String> {
    if name_is_derived(v) {
        text(v, "name", 200)
    } else {
        None
    }
}

fn text(v: &Value, key: &str, max: usize) -> Option<String> {
    let clean = neutralize_line(v.get(key)?.as_str()?, max);
    (!clean.is_empty()).then_some(clean)
}

/// `cwd` is kept raw: it only serves project detection, which follows no link and reads only `.git`.
fn cwd_of(v: &Value) -> Option<String> {
    let s = v.get("cwd")?.as_str()?;
    (!s.is_empty() && s.len() <= 4096 && s.starts_with('/') && !s.contains('\0'))
        .then(|| s.to_string())
}

/// Reads a session file. `expected_pid` comes from the file name: the content must confirm it.
pub fn parse_session_file(bytes: &[u8], expected_pid: i32) -> Option<SessionFile> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    if !v.is_object() {
        return None;
    }
    let pid = v.get("pid")?.as_i64()?;
    if pid != i64::from(expected_pid) {
        return None;
    }
    let session_id = v.get("sessionId")?.as_str()?;
    if !is_strict_uuid(session_id) {
        return None;
    }
    Some(SessionFile {
        pid: expected_pid,
        session_id: session_id.to_string(),
        cwd: cwd_of(&v),
        status: status_of(&v),
        waiting_for: text(&v, "waitingFor", 80),
        entry: entry_of(&v),
        entrypoint: text(&v, "entrypoint", 40),
        version: text(&v, "version", 40),
        name: chosen_name(&v),
        derived_name: derived_name(&v),
        started_at: v.get("startedAt").and_then(Value::as_u64),
        status_updated_at: v.get("statusUpdatedAt").and_then(Value::as_u64),
    })
}

/// Reads the output of `claude agents --json --all`. An invalid entry is dropped, an invalid document gives an empty list.
pub fn parse_agent_list(bytes: &[u8]) -> Vec<AgentEntry> {
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            let session_id = v.get("sessionId")?.as_str()?;
            if !is_strict_uuid(session_id) {
                return None;
            }
            let pid = v
                .get("pid")
                .and_then(Value::as_i64)
                .filter(|p| *p > 0 && *p <= i64::from(i32::MAX))
                .map(|p| p as i32);
            Some(AgentEntry {
                pid,
                session_id: session_id.to_string(),
                cwd: cwd_of(v),
                status: status_of(v),
                waiting_for: text(v, "waitingFor", 80),
                source_state: text(v, "state", 40),
                entry: entry_of(v),
                entrypoint: text(v, "entrypoint", 40),
                name: chosen_name(v),
                derived_name: derived_name(v),
                started_at: v.get("startedAt").and_then(Value::as_u64),
            })
        })
        .collect()
}
