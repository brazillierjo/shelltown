//! Reading of Codex threads on disk (`~/.codex`), whatever their origin: ChatGPT app, interactive CLI, `codex exec`,
//! editor extension. Pure functions: no disk and no clock, everything comes from the arguments (issue #30).
//!
//! Codex's **internal, undocumented** format, observed on `codex-cli 0.167.0`: one file
//! `sessions/YYYY/MM/DD/rollout-<timestamp>-<uuid>.jsonl` per thread, moved to `archived_sessions/` on archiving and deleted
//! with the thread. Tolerant reading: unknown fields and lines ignored, lines of 1 MB at most, nothing is ever executed.
//! All the content (title, message, command) is hostile by default: the caller neutralizes it before displaying it.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const MAX_LINE: usize = 1024 * 1024;
/// Open tools kept per thread: beyond that, the oldest are forgotten.
const TOOLS_MAX: usize = 64;
/// A turn with no write for this long (and no open tool) is no longer "in progress": the process is gone.
pub const STALE_TURN_MS: u64 = 10 * 60_000;
/// Same with an open tool: a build or a test suite can stay silent for a long time.
pub const STALE_TOOL_MS: u64 = 60 * 60_000;

/// A thread identifier: lowercase UUID (Codex writes UUID v7). Nothing else is an identifier.
pub fn is_thread_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

/// `rollout-2026-11-08T13-25-34-<uuid>.jsonl` → the uuid. Any other name is ignored.
pub fn thread_id_from_name(name: &str) -> Option<String> {
    let stem = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
    if stem.len() < 36 + 1 {
        return None;
    }
    let (head, id) = stem.split_at(stem.len() - 36);
    (head.ends_with('-') && is_thread_id(id)).then(|| id.to_string())
}

/// `2026-11-08T12:25:34.213Z` → milliseconds since 1970. Nothing but this format.
pub fn parse_iso_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |a: usize, z: usize| -> Option<i64> {
        let t = s.get(a..z)?;
        t.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| t.parse().ok())?
    };
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut ms = 0i64;
    if b.get(19) == Some(&b'.') {
        let digits: String = s[20..]
            .chars()
            .take_while(char::is_ascii_digit)
            .take(3)
            .collect();
        ms = format!("{digits:0<3}").parse().ok()?;
    }
    // Days since 1970 (Howard Hinnant's civil algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let total = ((days * 24 + h) * 60 + mi) * 60 + sec;
    u64::try_from(total * 1000 + ms).ok()
}

/// Thread names, from `session_index.jsonl` (one line `{"id","thread_name","updated_at"}` per thread). The last line
/// of a thread prevails. Unreadable lines are ignored.
pub fn parse_index(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in bytes.split(|b| *b == b'\n') {
        if line.is_empty() || line.len() > MAX_LINE {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let (Some(id), Some(name)) = (
            v.get("id").and_then(Value::as_str),
            v.get("thread_name").and_then(Value::as_str),
        ) else {
            continue;
        };
        if is_thread_id(id) {
            if name.trim().is_empty() {
                out.remove(id);
            } else {
                out.insert(id.to_string(), name.to_string());
            }
        }
    }
    out
}

/// Paths that macOS writes in two ways: `/var/tmp/x` and `/private/var/tmp/x` are the same folder. Codex keeps the one
/// it was given (the CLI resolves it), and a single folder must not make two projects.
pub fn canonical_cwd(cwd: &str) -> String {
    for top in ["var", "tmp", "etc"] {
        let prefix = format!("/{top}");
        if cwd == prefix || cwd.starts_with(&format!("{prefix}/")) {
            return format!("/private{cwd}");
        }
    }
    cwd.to_string()
}

/// An app discussion with no project: the app files these threads under `~/Documents/Codex/<date>/<name>`.
pub fn is_chat_dir(cwd: &str, home: &str) -> bool {
    let root = format!("{}/Documents/Codex", home.trim_end_matches('/'));
    cwd == root
        || cwd
            .strip_prefix(&root)
            .is_some_and(|rest| rest.starts_with('/') && !rest.split('/').any(|p| p == ".."))
}

/// What we keep from the first line (`session_meta`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub id: String,
    pub cwd: Option<String>,
    /// `Codex Desktop`, `codex_exec`, `codex-tui`, `codex_cli_rs`, editor extension…
    pub originator: Option<String>,
    /// `vscode`, `exec`, `cli`…
    pub source: Option<String>,
    pub thread_source: Option<String>,
    pub cli_version: Option<String>,
    pub started_ms: Option<u64>,
    /// Thread of a subagent or of an automatic review (`source` is then an object, `{"subagent": …}`): it works for
    /// another thread, it is not a session.
    #[serde(default)]
    pub subagent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum End {
    Completed,
    Aborted,
    Failed,
}

/// Tool called and not yet answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenCall {
    pub name: String,
    pub at: u64,
}

/// Everything that reading a thread retains. Continued line after line (`feed`): serializable to resume at an offset.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RolloutState {
    pub meta: Option<Meta>,
    /// Start of the first message typed by a person (raw, to be neutralized).
    pub first_prompt: Option<String>,
    pub model: Option<String>,
    /// `untrusted`, `on-request`, `never`, `granular`…
    pub approval: Option<String>,
    /// `read-only`, `workspace-write`, `danger-full-access`…
    pub sandbox: Option<String>,
    pub turn_open: bool,
    pub turn_started_ms: Option<u64>,
    pub last_end: Option<(End, u64)>,
    pub open_calls: BTreeMap<String, OpenCall>,
    pub last_event_ms: Option<u64>,
    pub tokens_total: Option<u64>,
    pub context_window: Option<u64>,
    /// The subscription windows of the last `token_count` that carried them (`rate_limits`, only its `primary` and
    /// `secondary`), with the time of that event. Read by the engine's quota.
    pub rate_limits: Option<(u64, Value)>,
    pub turns: u64,
    pub broken_lines: u64,
}

/// What the thread is doing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// A turn is open; `tool`: the most recent tool without an answer.
    Working { tool: Option<String> },
    /// No open turn. `ended`: how the last one finished.
    Resting { ended: Option<End> },
    /// A turn open for a long time with no write: the process is gone, nothing says how the turn ended.
    Silent,
}

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn policy_name(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.keys().next().cloned(),
        _ => None,
    }
}

/// Readable name of a called tool. Codex's names (`exec`, `apply_patch`, `shell`) become those of Claude's tools.
fn tool_name(raw: &str) -> String {
    match raw {
        "exec" | "exec_command" | "shell" | "local_shell" | "shell_command" | "container.exec" => {
            "Bash".into()
        }
        "apply_patch" => "Edit".into(),
        "web_search" => "WebSearch".into(),
        // Its question to the person (plan mode): a question, as Claude Code's is.
        "request_user_input" => "AskUserQuestion".into(),
        other => other.chars().take(64).collect(),
    }
}

impl RolloutState {
    /// Reads a line. A line that is too long or unreadable is counted and dropped, never fatal.
    pub fn feed(&mut self, line: &[u8]) {
        if line.is_empty() {
            return;
        }
        if line.len() > MAX_LINE {
            self.broken_lines += 1;
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            self.broken_lines += 1;
            return;
        };
        let at = str_of(&v, "timestamp").and_then(parse_iso_ms);
        if let Some(at) = at {
            self.last_event_ms = Some(self.last_event_ms.map_or(at, |t| t.max(at)));
        }
        let at = at.or(self.last_event_ms).unwrap_or(0);
        let Some(p) = v.get("payload") else {
            return;
        };
        match str_of(&v, "type") {
            Some("session_meta") => self.on_meta(p),
            Some("turn_context") => {
                if let Some(a) = p.get("approval_policy").and_then(policy_name) {
                    self.approval = Some(a);
                }
                if let Some(s) = p.pointer("/sandbox_policy/type").and_then(Value::as_str) {
                    self.sandbox = Some(s.to_string());
                }
                if let Some(m) = str_of(p, "model") {
                    self.model = Some(m.chars().take(80).collect());
                }
            }
            Some("event_msg") => self.on_event(p, at),
            Some("response_item") => self.on_response(p, at),
            _ => {}
        }
    }

    fn on_meta(&mut self, p: &Value) {
        if self.meta.is_some() {
            return;
        }
        let id = str_of(p, "id")
            .or_else(|| str_of(p, "session_id"))
            .unwrap_or("");
        if !is_thread_id(id) {
            return;
        }
        let text = |k: &str| str_of(p, k).map(|s| s.chars().take(300).collect::<String>());
        self.meta = Some(Meta {
            id: id.to_string(),
            cwd: text("cwd"),
            originator: text("originator"),
            source: text("source"),
            thread_source: text("thread_source"),
            cli_version: text("cli_version"),
            started_ms: str_of(p, "timestamp").and_then(parse_iso_ms),
            subagent: p.get("source").is_some_and(Value::is_object),
        });
    }

    fn on_event(&mut self, p: &Value, at: u64) {
        match str_of(p, "type") {
            Some("task_started") => {
                self.turn_open = true;
                self.turn_started_ms = Some(at);
                self.turns += 1;
            }
            Some("task_complete") => self.end(End::Completed, at),
            Some("turn_aborted") => self.end(End::Aborted, at),
            Some("thread_settings_applied") => {
                if let Some(s) = p.get("thread_settings") {
                    if let Some(a) = s.get("approval_policy").and_then(policy_name) {
                        self.approval = Some(a);
                    }
                    if let Some(m) = str_of(s, "model") {
                        self.model = Some(m.chars().take(80).collect());
                    }
                }
            }
            Some("token_count") => {
                if let Some(limits) = p.get("rate_limits").filter(|r| r.is_object()) {
                    let pick = |k: &str| limits.get(k).cloned().unwrap_or(Value::Null);
                    self.rate_limits = Some((
                        at,
                        serde_json::json!({"primary": pick("primary"), "secondary": pick("secondary")}),
                    ));
                }
                if let Some(info) = p.get("info").filter(|i| i.is_object()) {
                    if let Some(t) = info
                        .pointer("/total_token_usage/total_tokens")
                        .and_then(Value::as_u64)
                    {
                        self.tokens_total = Some(t);
                    }
                    if let Some(w) = info.get("model_context_window").and_then(Value::as_u64) {
                        self.context_window = Some(w);
                    }
                }
            }
            Some("item_completed")
                if self.first_prompt.is_none()
                    && p.pointer("/item/type").and_then(Value::as_str) == Some("UserMessage") =>
            {
                let text = p
                    .pointer("/item/content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|c| str_of(c, "text"))
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.trim().is_empty() {
                    self.first_prompt = Some(text.trim().chars().take(400).collect());
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, how: End, at: u64) {
        self.turn_open = false;
        self.open_calls.clear();
        self.last_end = Some((how, at));
    }

    fn on_response(&mut self, p: &Value, at: u64) {
        let kind = str_of(p, "type").unwrap_or("");
        if let Some(base) = kind.strip_suffix("_output") {
            // `function_call_output`, `custom_tool_call_output`, `local_shell_call_output`: the answer closes the call.
            if base.ends_with("call") {
                if let Some(id) = str_of(p, "call_id") {
                    self.open_calls.remove(id);
                }
            }
            return;
        }
        if kind.ends_with("_call") {
            let Some(id) = str_of(p, "call_id").or_else(|| str_of(p, "id")) else {
                return;
            };
            let name = str_of(p, "name").unwrap_or(match kind {
                "local_shell_call" => "shell",
                "web_search_call" => "web_search",
                _ => kind,
            });
            if self.open_calls.len() >= TOOLS_MAX {
                if let Some(oldest) = self
                    .open_calls
                    .iter()
                    .min_by_key(|(_, c)| c.at)
                    .map(|(k, _)| k.clone())
                {
                    self.open_calls.remove(&oldest);
                }
            }
            self.open_calls.insert(
                id.chars().take(120).collect(),
                OpenCall {
                    name: tool_name(name),
                    at,
                },
            );
            // A call with no `task_started` read (start of the file not read): the turn is necessarily open.
            if !self.turn_open && self.turns == 0 && self.last_end.is_none() {
                self.turn_open = true;
            }
        }
    }

    /// What the thread is doing at the instant `now`.
    pub fn phase(&self, now: u64) -> Phase {
        if !self.turn_open {
            return Phase::Resting {
                ended: self.last_end.map(|(e, _)| e),
            };
        }
        let quiet = now.saturating_sub(self.last_event_ms.unwrap_or(now));
        let tool = self
            .open_calls
            .values()
            .max_by_key(|c| c.at)
            .map(|c| c.name.clone());
        let limit = if tool.is_some() {
            STALE_TOOL_MS
        } else {
            STALE_TURN_MS
        };
        if quiet > limit {
            Phase::Silent
        } else {
            Phase::Working { tool }
        }
    }

    /// Fingerprint of what changes the displayed state: as long as it is the same, there is nothing to reapply.
    pub fn signature(&self, now: u64) -> String {
        let phase = self.phase(now);
        let mut tools: Vec<&str> = self.open_calls.keys().map(String::as_str).collect();
        tools.sort_unstable();
        format!("{phase:?}|{:?}|{}", self.last_end, tools.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01a1bb1f-0131-7971-8321-b23de074d5dc";

    fn state(lines: &[&str]) -> RolloutState {
        let mut s = RolloutState::default();
        for l in lines {
            s.feed(l.as_bytes());
        }
        s
    }

    fn meta_line() -> String {
        format!(
            r#"{{"timestamp":"2026-11-08T12:25:34.213Z","type":"session_meta","payload":{{"id":"{ID}","session_id":"{ID}","timestamp":"2026-11-08T12:25:34.213Z","cwd":"/Users/x/Documents/Codex/2026-11-08/cec","originator":"Codex Desktop","cli_version":"0.167.0","source":"vscode","thread_source":"user","base_instructions":{{"text":"…"}}}}}}"#
        )
    }

    const START: &str = r#"{"timestamp":"2026-11-08T12:25:34.300Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t1","started_at":1794140744}}"#;
    const USER: &str = r#"{"timestamp":"2026-11-08T12:25:34.400Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u1","content":[{"type":"text","text":"Bonjour, ceci est un essai"}]}}}"#;
    const CALL: &str = r#"{"timestamp":"2026-11-08T12:25:35.000Z","type":"response_item","payload":{"type":"custom_tool_call","status":"completed","call_id":"call_1","name":"exec","input":"x"}}"#;
    const OUT: &str = r#"{"timestamp":"2026-11-08T12:25:36.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_1","output":"ok"}}"#;
    const DONE: &str = r#"{"timestamp":"2026-11-08T12:25:37.000Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t1","duration_ms":3000}}"#;
    const ABORT: &str = r#"{"timestamp":"2026-11-08T12:25:38.000Z","type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}"#;
    const CTX: &str = r#"{"timestamp":"2026-11-08T12:25:34.350Z","type":"turn_context","payload":{"approval_policy":{"granular":{"rules":false}},"sandbox_policy":{"type":"workspace-write"},"model":"gpt-6.1-sol"}}"#;

    #[test]
    fn the_last_token_count_with_rate_limits_is_kept_with_its_time() {
        // The shape of codex-cli 0.167 (values made up); a `token_count` without `rate_limits` keeps the previous ones.
        let limits = r#"{"timestamp":"2026-11-08T12:25:36.500Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"used_percent":51.0,"window_minutes":300,"resets_at":1794347664},"secondary":{"used_percent":12.0,"window_minutes":10080,"resets_at":1794745233},"plan_type":"plus"}}}"#;
        let plain = r#"{"timestamp":"2026-11-08T12:25:36.900Z","type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":258400}}}"#;
        let s = state(&[&meta_line(), START, limits, plain]);
        let (at, value) = s.rate_limits.clone().unwrap();
        assert_eq!(at, parse_iso_ms("2026-11-08T12:25:36.500Z").unwrap());
        assert_eq!(value["primary"]["used_percent"], 51.0);
        assert_eq!(value["secondary"]["window_minutes"], 10080);
        assert!(value.get("credits").is_none());
        assert_eq!(s.context_window, Some(258_400));
        assert!(state(&[START, plain]).rate_limits.is_none());
    }

    #[test]
    fn ids_and_names_are_strict() {
        assert!(is_thread_id(ID));
        assert!(!is_thread_id("01A1BB1F-0131-7971-8321-B23DE074D5DC"));
        assert!(!is_thread_id("../../etc/passwd"));
        let name = format!("rollout-2026-11-08T13-25-34-{ID}.jsonl");
        assert_eq!(thread_id_from_name(&name).as_deref(), Some(ID));
        assert_eq!(thread_id_from_name(&format!("rollout-{ID}.jsonl")), None);
        assert_eq!(thread_id_from_name("rollout-x-.jsonl"), None);
        assert_eq!(thread_id_from_name(&format!("{ID}.jsonl")), None);
    }

    #[test]
    fn iso_dates_become_milliseconds() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(
            parse_iso_ms("2026-11-08T12:25:34.213Z"),
            Some(1_794_140_734_213)
        );
        assert_eq!(
            parse_iso_ms("2026-11-08T12:25:34Z"),
            Some(1_794_140_734_000)
        );
        assert_eq!(parse_iso_ms("2026-13-08T12:25:34Z"), None);
        assert_eq!(parse_iso_ms("hier"), None);
    }

    #[test]
    fn the_index_keeps_the_last_name_and_skips_garbage() {
        let raw = format!(
            "{{\"id\":\"{ID}\",\"thread_name\":\"Premier\",\"updated_at\":\"x\"}}\nnot json\n{{\"id\":\"{ID}\",\"thread_name\":\"Second\"}}\n{{\"id\":\"pas-un-uuid\",\"thread_name\":\"X\"}}\n"
        );
        let idx = parse_index(raw.as_bytes());
        assert_eq!(idx.len(), 1);
        assert_eq!(idx[ID], "Second");
    }

    #[test]
    fn a_review_or_subagent_thread_is_not_a_session() {
        let line = format!(
            r#"{{"timestamp":"2026-11-08T12:00:00.000Z","type":"session_meta","payload":{{"id":"{ID}","cwd":"/a","originator":"codex-tui","source":{{"subagent":{{"other":"guardian"}}}},"thread_source":"guardian_review"}}}}"#
        );
        let s = state(&[&line]);
        let m = s.meta.unwrap();
        assert!(m.subagent);
        assert_eq!(m.source, None);
        assert!(!state(&[&meta_line()]).meta.unwrap().subagent);
    }

    #[test]
    fn symlinked_system_folders_are_resolved_the_way_macos_does() {
        assert_eq!(canonical_cwd("/var/tmp/a"), "/private/var/tmp/a");
        assert_eq!(canonical_cwd("/private/var/tmp/a"), "/private/var/tmp/a");
        assert_eq!(canonical_cwd("/tmp/a"), "/private/tmp/a");
        assert_eq!(canonical_cwd("/tmpx/a"), "/tmpx/a");
        assert_eq!(canonical_cwd("/Users/x/var/tmp"), "/Users/x/var/tmp");
    }

    #[test]
    fn chat_dirs_are_only_under_documents_codex() {
        let home = "/Users/x";
        assert!(is_chat_dir("/Users/x/Documents/Codex/2026-11-08/cec", home));
        assert!(is_chat_dir("/Users/x/Documents/Codex", home));
        assert!(!is_chat_dir("/Users/x/Documents/CodexProjet", home));
        assert!(!is_chat_dir("/Users/x/Documents/Codex/../Secret", home));
        assert!(!is_chat_dir("/Users/y/Documents/Codex/a", home));
    }

    #[test]
    fn a_finished_turn_is_resting_with_its_title_and_settings() {
        let s = state(&[&meta_line(), START, CTX, USER, CALL, OUT, DONE]);
        let m = s.meta.clone().unwrap();
        assert_eq!(m.id, ID);
        assert_eq!(m.originator.as_deref(), Some("Codex Desktop"));
        assert_eq!(
            m.cwd.as_deref(),
            Some("/Users/x/Documents/Codex/2026-11-08/cec")
        );
        assert_eq!(
            s.first_prompt.as_deref(),
            Some("Bonjour, ceci est un essai")
        );
        assert_eq!(s.approval.as_deref(), Some("granular"));
        assert_eq!(s.sandbox.as_deref(), Some("workspace-write"));
        assert_eq!(
            s.phase(1_794_140_800_000),
            Phase::Resting {
                ended: Some(End::Completed)
            }
        );
    }

    #[test]
    fn an_open_call_means_working_with_the_tool_name() {
        let s = state(&[&meta_line(), START, CALL]);
        let now = s.last_event_ms.unwrap() + 1_000;
        assert_eq!(
            s.phase(now),
            Phase::Working {
                tool: Some("Bash".into())
            }
        );
        let s = state(&[&meta_line(), START, CALL, OUT]);
        assert_eq!(s.phase(now), Phase::Working { tool: None });
    }

    #[test]
    fn an_aborted_turn_rests_as_aborted() {
        let s = state(&[&meta_line(), START, CALL, ABORT]);
        assert!(s.open_calls.is_empty());
        assert_eq!(
            s.phase(1_794_140_800_000),
            Phase::Resting {
                ended: Some(End::Aborted)
            }
        );
    }

    #[test]
    fn a_turn_that_never_ended_goes_silent() {
        let s = state(&[&meta_line(), START]);
        let t = s.last_event_ms.unwrap();
        assert!(matches!(s.phase(t + 1_000), Phase::Working { .. }));
        assert_eq!(s.phase(t + STALE_TURN_MS + 1), Phase::Silent);
        let s = state(&[&meta_line(), START, CALL]);
        let t = s.last_event_ms.unwrap();
        assert!(matches!(
            s.phase(t + STALE_TURN_MS + 1),
            Phase::Working { .. }
        ));
        assert_eq!(s.phase(t + STALE_TOOL_MS + 1), Phase::Silent);
    }

    #[test]
    fn hostile_lines_are_counted_and_never_fatal() {
        let mut s = RolloutState::default();
        s.feed(b"{pas du json");
        s.feed(&vec![b'a'; MAX_LINE + 1]);
        s.feed(br#"{"type":"event_msg","payload":{"type":"inconnu_du_futur","x":1}}"#);
        s.feed(br#"{"type":"session_meta","payload":{"id":"../../x","cwd":"/a"}}"#);
        s.feed(b"[1,2,3]");
        s.feed(b"");
        assert_eq!(s.broken_lines, 2);
        assert!(s.meta.is_none());
        assert_eq!(s.phase(0), Phase::Resting { ended: None });
    }

    #[test]
    fn the_signature_changes_with_what_is_shown_and_only_then() {
        let a = state(&[&meta_line(), START, CALL]);
        let now = a.last_event_ms.unwrap() + 10;
        let b = state(&[&meta_line(), START, CALL, USER]);
        assert_eq!(a.signature(now), b.signature(now));
        let c = state(&[&meta_line(), START, CALL, OUT, DONE]);
        assert_ne!(a.signature(now), c.signature(now));
    }

    #[test]
    fn state_survives_a_round_trip() {
        let s = state(&[&meta_line(), START, CALL]);
        let json = serde_json::to_string(&s).unwrap();
        let back: RolloutState = serde_json::from_str(&json).unwrap();
        assert_eq!(s, back);
    }

    // Real lines captured with `codex-cli 0.167.0`, anonymized (engine/fixtures/codex/README.md).
    const DESKTOP: &str = include_str!("../../fixtures/codex/real/rollout-desktop-chat.jsonl");
    const EXEC: &str = include_str!("../../fixtures/codex/real/rollout-exec.jsonl");
    const APPROVED: &str =
        include_str!("../../fixtures/codex/real/rollout-appserver-approved.jsonl");
    const INTERRUPTED: &str = include_str!("../../fixtures/codex/real/rollout-interrupted.jsonl");
    const INDEX: &str = include_str!("../../fixtures/codex/real/session_index.jsonl");
    const LATER: u64 = 1_800_000_000_000;

    fn real(text: &str) -> RolloutState {
        let mut s = RolloutState::default();
        for l in text.lines() {
            s.feed(l.as_bytes());
        }
        s
    }

    #[test]
    fn a_real_desktop_chat_is_a_discussion_with_its_name_and_prompt() {
        let s = real(DESKTOP);
        let m = s.meta.as_ref().unwrap();
        assert_eq!(m.originator.as_deref(), Some("Codex Desktop"));
        assert_eq!(m.source.as_deref(), Some("vscode"));
        assert!(is_chat_dir(m.cwd.as_deref().unwrap(), "/Users/example"));
        assert_eq!(
            s.first_prompt.as_deref(),
            Some("Ceci est une discussion de test sans projet.")
        );
        assert_eq!(
            s.phase(LATER),
            Phase::Resting {
                ended: Some(End::Completed)
            }
        );
        assert_eq!(s.model.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(s.approval.as_deref(), Some("granular"));
        assert_eq!(s.broken_lines, 0);
        let names = parse_index(INDEX.as_bytes());
        assert_eq!(
            names.get(&m.id).map(String::as_str),
            Some("Créer une discussion de test")
        );
    }

    #[test]
    fn a_real_exec_thread_carries_its_origin_and_settings() {
        let s = real(EXEC);
        let m = s.meta.as_ref().unwrap();
        assert_eq!(m.originator.as_deref(), Some("codex_exec"));
        assert_eq!(m.source.as_deref(), Some("exec"));
        assert_eq!(s.approval.as_deref(), Some("never"));
        assert_eq!(s.sandbox.as_deref(), Some("workspace-write"));
        assert_eq!(
            s.phase(LATER),
            Phase::Resting {
                ended: Some(End::Completed)
            }
        );
        assert!(s.open_calls.is_empty());
        assert!(s.first_prompt.as_deref().unwrap().starts_with("Run: touch"));
    }

    #[test]
    fn a_real_approved_command_is_closed_by_its_output() {
        let s = real(APPROVED);
        assert_eq!(s.approval.as_deref(), Some("on-request"));
        assert_eq!(s.sandbox.as_deref(), Some("read-only"));
        assert!(s.open_calls.is_empty());
        assert_eq!(
            s.phase(LATER),
            Phase::Resting {
                ended: Some(End::Completed)
            }
        );
        // Cut right after the call (the moment of an approval): an open tool, the turn is working.
        let mut cut = RolloutState::default();
        let mut seen_call = false;
        for l in APPROVED.lines() {
            cut.feed(l.as_bytes());
            if l.contains("\"custom_tool_call\"") {
                seen_call = true;
                break;
            }
        }
        assert!(seen_call);
        let now = cut.last_event_ms.unwrap() + 2_000;
        assert_eq!(
            cut.phase(now),
            Phase::Working {
                tool: Some("Bash".into())
            }
        );
    }

    #[test]
    fn a_real_interrupted_thread_rests_as_aborted() {
        let s = real(INTERRUPTED);
        assert_eq!(
            s.phase(LATER),
            Phase::Resting {
                ended: Some(End::Aborted)
            }
        );
        assert!(s.open_calls.is_empty());
    }
}
