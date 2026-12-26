//! Raw log per session (issue #7): what the session does, line by line, as it happens.
//!
//! Four sources, all already known to the engine: hook events, state changes, conversation messages
//! and tool calls (input, result, duration).
//!
//! - **Memory only.** Nothing is written to disk: the log is emptied with the session and when the engine stops.
//! - **No secret in the clear.** Each field goes back through the chat's neutralization and masking (`neutralize.rs`), then is truncated.
//! - **Bounded.** 500 lines and 256 KiB per session, 128 sessions: beyond that, the oldest line (or the least recent session) goes.
//! - **Sent on demand.** The log always fills up, but `journal.entry` only goes to connections that opened it.
use crate::engine::{Audience, Engine};
use serde_json::Value;
use shelltown_core::neutralize::{mask_secrets, neutralize_line, neutralize_text};
use shelltown_core::protocol::*;
use std::collections::{HashMap, VecDeque};

/// Lines kept per session.
const ENTRIES_MAX: usize = 500;
/// Approximate weight kept per session, in bytes.
const BYTES_MAX: usize = 256 * 1024;
/// Sessions tracked at the same time.
const SESSIONS_MAX: usize = 128;
/// Maximum length of a text field, in characters.
const FIELD_MAX: usize = 2000;
/// Maximum length of a title, in characters.
const TITLE_MAX: usize = 200;

/// A line before its number.
#[derive(Debug, Clone)]
pub struct Draft {
    pub at: u64,
    pub kind: JournalKind,
    pub title: String,
    pub status: Option<String>,
    pub input: Option<String>,
    pub output: Option<String>,
    pub duration_ms: Option<u64>,
}

impl Draft {
    fn new(at: u64, kind: JournalKind, title: &str) -> Draft {
        Draft {
            at,
            kind,
            title: neutralize_line(title, TITLE_MAX),
            status: None,
            input: None,
            output: None,
            duration_ms: None,
        }
    }
}

/// Text of a field: neutralized, secrets masked, truncated. Empty: absent.
fn field(text: &str) -> Option<String> {
    let clean = mask_secrets(&neutralize_text(text)).text;
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    if clean.chars().count() <= FIELD_MAX {
        return Some(clean.to_string());
    }
    let mut cut: String = clean.chars().take(FIELD_MAX - 1).collect();
    cut.push('…');
    Some(cut)
}

fn weight(e: &JournalEntry) -> usize {
    64 + e.title.len()
        + e.status.as_ref().map_or(0, String::len)
        + e.input.as_ref().map_or(0, String::len)
        + e.output.as_ref().map_or(0, String::len)
}

#[derive(Default)]
struct Ring {
    entries: VecDeque<JournalEntry>,
    /// Key of an updated line (a message, a tool call) → its number.
    keys: HashMap<String, u64>,
    next_id: u64,
    dropped: u64,
    bytes: usize,
    touched: u64,
}

impl Ring {
    /// Position of a number still kept: numbers follow each other with no gap in the queue.
    fn position(&self, id: u64) -> Option<usize> {
        let first = self.entries.front()?.id;
        let index = usize::try_from(id.checked_sub(first)?).ok()?;
        (index < self.entries.len()).then_some(index)
    }

    /// Adds or updates. Returns the line to send, or nothing if it did not change.
    fn put(&mut self, key: Option<String>, draft: Draft) -> Option<JournalEntry> {
        if let Some(position) = key
            .as_ref()
            .and_then(|k| self.keys.get(k))
            .and_then(|id| self.position(*id))
        {
            let old = &mut self.entries[position];
            if old.title == draft.title
                && old.status == draft.status
                && old.input == draft.input
                && old.output == draft.output
                && old.duration_ms == draft.duration_ms
            {
                return None;
            }
            self.bytes -= weight(old);
            old.title = draft.title;
            old.status = draft.status;
            old.input = draft.input;
            old.output = draft.output;
            old.duration_ms = draft.duration_ms;
            self.bytes += weight(old);
            return Some(old.clone());
        }
        self.next_id += 1;
        let entry = JournalEntry {
            id: self.next_id,
            at: draft.at,
            kind: draft.kind,
            title: draft.title,
            status: draft.status,
            input: draft.input,
            output: draft.output,
            duration_ms: draft.duration_ms,
        };
        if let Some(k) = key {
            self.keys.insert(k, entry.id);
        }
        self.bytes += weight(&entry);
        self.entries.push_back(entry.clone());
        while self.entries.len() > ENTRIES_MAX || (self.bytes > BYTES_MAX && self.entries.len() > 1)
        {
            if let Some(old) = self.entries.pop_front() {
                self.bytes -= weight(&old);
                self.dropped += 1;
            }
        }
        if self.keys.len() > ENTRIES_MAX * 2 {
            let first = self.entries.front().map_or(0, |e| e.id);
            self.keys.retain(|_, id| *id >= first);
        }
        Some(entry)
    }
}

/// The logs of all the sessions.
#[derive(Default)]
pub struct RawLog {
    rings: HashMap<String, Ring>,
    tick: u64,
}

impl RawLog {
    pub fn put(
        &mut self,
        session: &str,
        key: Option<String>,
        draft: Draft,
    ) -> Option<JournalEntry> {
        self.tick += 1;
        if !self.rings.contains_key(session) && self.rings.len() >= SESSIONS_MAX {
            if let Some(oldest) = self
                .rings
                .iter()
                .min_by_key(|(_, r)| r.touched)
                .map(|(k, _)| k.clone())
            {
                self.rings.remove(&oldest);
            }
        }
        let ring = self.rings.entry(session.to_string()).or_default();
        ring.touched = self.tick;
        ring.put(key, draft)
    }

    /// The lines kept for a session and the number of those already forgotten.
    pub fn snapshot(&self, session: &str) -> (Vec<JournalEntry>, u64) {
        self.rings.get(session).map_or((Vec::new(), 0), |r| {
            (r.entries.iter().cloned().collect(), r.dropped)
        })
    }

    pub fn forget(&mut self, session: &str) {
        self.rings.remove(session);
    }
}

/// Readable text of a sequence of input or tool result blocks.
fn content_text(blocks: &[ContentBlock]) -> String {
    let mut out = String::new();
    for block in blocks {
        let piece = match block {
            ContentBlock::TextBlock(b) => b.text.clone(),
            ContentBlock::CodeBlock(b) => b.text.clone(),
            ContentBlock::DiffBlock(b) => format!("diff +{} -{}", b.added, b.removed),
            _ => continue,
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&piece);
        if out.len() > FIELD_MAX * 4 {
            break;
        }
    }
    out
}

fn tool_draft(message: &Message, tool: &ToolBlock) -> Draft {
    let mut d = Draft::new(
        tool.started_at.unwrap_or(message.created_at),
        JournalKind::Tool,
        &tool.name,
    );
    d.status = Some(tool.status.as_str().to_string());
    let input = tool
        .input
        .summary
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| content_text(&tool.input.blocks));
    d.input = field(&input);
    if let Some(result) = &tool.result {
        let text = content_text(&result.blocks);
        let text = if text.trim().is_empty() {
            result.summary.clone().unwrap_or_default()
        } else {
            text
        };
        d.output = field(&text);
    }
    d.duration_ms = tool.duration_ms;
    d
}

impl Engine {
    /// Sends a line to the connections that opened the session's log. Nothing to do when nobody is looking at it.
    fn rawlog_send(&mut self, session: &str, entry: JournalEntry) {
        if !self.conns.values().any(|c| c.journal.contains(session)) {
            return;
        }
        let data = JournalEntryStream {
            session_id: session.to_string(),
            entry,
        };
        self.send_stream(
            "journal.entry",
            Audience::Journal(session.to_string()),
            &data,
        );
    }

    fn rawlog_put(&mut self, session: &str, key: Option<String>, draft: Draft) {
        if let Some(entry) = self.rawlog.put(session, key, draft) {
            self.rawlog_send(session, entry);
        }
    }

    /// A created or modified message: itself if it carries text, then each of its tool calls and facts.
    pub(crate) fn rawlog_message(&mut self, session: &str, message: &Message) {
        let mut text = String::new();
        for block in &message.blocks {
            if let Block::TextBlock(b) = block {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&b.text);
            }
        }
        if !text.trim().is_empty() {
            let who = match &message.subagent_id {
                Some(sub) => format!("{} · {}", message.role.as_str(), neutralize_line(sub, 40)),
                None => message.role.as_str().to_string(),
            };
            let mut d = Draft::new(message.created_at, JournalKind::Message, &who);
            d.status = Some(message.status.as_str().to_string());
            d.input = field(&text);
            self.rawlog_put(session, Some(format!("m:{}", message.id)), d);
        }
        for (index, block) in message.blocks.iter().enumerate() {
            match block {
                Block::ToolBlock(tool) => {
                    let key = match &tool.tool_use_id {
                        Some(id) => format!("t:{}", neutralize_line(id, 80)),
                        None => format!("t:{}#{index}", message.id),
                    };
                    self.rawlog_put(session, Some(key), tool_draft(message, tool));
                }
                Block::NoticeBlock(n) => {
                    let mut d = Draft::new(message.created_at, JournalKind::Notice, &n.label.code);
                    d.status = Some(n.level.as_str().to_string());
                    self.rawlog_put(session, Some(format!("n:{}#{index}", message.id)), d);
                }
                _ => {}
            }
        }
    }

    /// An event from an observation hook: its name, the targeted tool and, for a tool, what it is asked to do.
    pub(crate) fn rawlog_hook(&mut self, session: &str, event: &str, payload: &Value) {
        let mut d = Draft::new(crate::util::now_ms(), JournalKind::Hook, event);
        let tool = payload.get("tool_name").and_then(Value::as_str);
        d.status = tool.map(|t| neutralize_line(t, 80));
        if let Some(input) = payload.get("tool_input") {
            let asked = [
                "command",
                "file_path",
                "path",
                "pattern",
                "url",
                "query",
                "description",
            ]
            .iter()
            .find_map(|k| input.get(k).and_then(Value::as_str));
            d.input = asked.and_then(field);
        }
        self.rawlog_put(session, None, d);
    }

    /// State change of a session, seen since the last send to clients.
    pub(crate) fn rawlog_state(&mut self, session: &str, from: Option<&str>, to: &str) {
        let mut d = Draft::new(crate::util::now_ms(), JournalKind::State, to);
        d.input = from.and_then(|f| field(&format!("{f} → {to}")));
        self.rawlog_put(session, None, d);
    }

    pub(crate) fn rawlog_snapshot(&self, session: &str) -> JournalSubscribeResult {
        let (entries, dropped) = self.rawlog.snapshot(session);
        JournalSubscribeResult { entries, dropped }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(title: &str) -> Draft {
        Draft::new(1, JournalKind::Hook, title)
    }

    #[test]
    fn an_updated_line_keeps_its_number() {
        let mut log = RawLog::default();
        let mut d = Draft::new(1, JournalKind::Tool, "Bash");
        d.status = Some("running".into());
        let first = log.put("s", Some("t:1".into()), d.clone()).unwrap();
        d.status = Some("done".into());
        d.duration_ms = Some(40);
        let second = log.put("s", Some("t:1".into()), d.clone()).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.status.as_deref(), Some("done"));
        // Identical: nothing to send back.
        assert!(log.put("s", Some("t:1".into()), d).is_none());
        assert_eq!(log.snapshot("s").0.len(), 1);
    }

    #[test]
    fn the_log_is_bounded() {
        let mut log = RawLog::default();
        for i in 0..(ENTRIES_MAX + 30) {
            log.put("s", None, draft(&format!("e{i}")));
        }
        let (entries, dropped) = log.snapshot("s");
        assert_eq!(entries.len(), ENTRIES_MAX);
        assert_eq!(dropped, 30);
        assert_eq!(entries[0].id, 31);
        // A line whose key was already forgotten becomes a new line.
        let again = log.put("s", Some("k".into()), draft("k")).unwrap();
        assert_eq!(again.id, (ENTRIES_MAX + 31) as u64);
    }

    #[test]
    fn the_size_in_bytes_is_bounded() {
        let mut log = RawLog::default();
        let big = "x".repeat(FIELD_MAX);
        for _ in 0..400 {
            let mut d = draft("m");
            d.input = Some(big.clone());
            log.put("s", None, d);
        }
        assert!(log.snapshot("s").0.len() < 400);
    }

    #[test]
    fn secrets_and_control_characters_do_not_get_through() {
        let text = field("export TOKEN=sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\u{1b}[31mrouge\u{1b}[0m").unwrap();
        assert!(!text.contains("AAAAAAAAAAAA"), "{text}");
        assert!(!text.contains('\u{1b}'));
        assert!(field("   ").is_none());
        let long = field(&"a".repeat(5000)).unwrap();
        assert_eq!(long.chars().count(), FIELD_MAX);
    }

    #[test]
    fn a_protocol_message_gives_its_lines() {
        // The protocol's example message: text, two tool calls, a fact.
        let raw =
            include_str!("../../../shared/protocol/examples/client.evt.message.upserted.json");
        let value: Value = serde_json::from_str(raw).unwrap();
        let message: Message = serde_json::from_value(value["data"]["message"].clone()).unwrap();
        let mut log = RawLog::default();
        let mut kinds = Vec::new();
        for block in &message.blocks {
            if let Block::ToolBlock(tool) = block {
                let d = tool_draft(&message, tool);
                assert_eq!(d.kind, JournalKind::Tool);
                assert!(d.status.is_some());
                kinds.push((
                    d.title.clone(),
                    d.input.clone(),
                    d.output.clone(),
                    d.duration_ms,
                ));
                log.put("s", tool.tool_use_id.clone().map(|i| format!("t:{i}")), d);
            }
        }
        assert_eq!(kinds.len(), 2);
        assert!(kinds.iter().any(|k| k.1.is_some()));
        assert_eq!(log.snapshot("s").0.len(), 2);
    }

    #[test]
    fn the_least_recent_sessions_leave_first() {
        let mut log = RawLog::default();
        for i in 0..(SESSIONS_MAX + 5) {
            log.put(&format!("s{i}"), None, draft("e"));
        }
        assert!(log.snapshot("s0").0.is_empty());
        assert_eq!(log.snapshot(&format!("s{}", SESSIONS_MAX + 4)).0.len(), 1);
    }
}
