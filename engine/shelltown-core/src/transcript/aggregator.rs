//! The `Aggregator`'s core: its state and batch, a line dispatched by its `type`, the context every line carries (entrypoint,
//! branch, folder, permission mode), and the helpers the other parts build messages with.
use super::{
    clip_text, first_line, parse_timestamp_ms, path_ref, str_field, AggConfig, AggState,
    Aggregator, Batch, MessageLookup, TranscriptEvent, MAX_TEXT,
};
use crate::fingerprint::sha256_hex;
use crate::label::Label;
use crate::neutralize::{clip_chars, home_to_tilde, neutralize_line, neutralize_text};
use crate::protocol::*;
use serde_json::{Map, Value};

impl Aggregator {
    pub fn new(cfg: AggConfig, state: AggState) -> Aggregator {
        Aggregator {
            cfg,
            state,
            batch: Batch::default(),
        }
    }

    /// State to persist with the cursor.
    pub fn state(&self) -> &AggState {
        &self.state
    }

    /// Reserves the next ordinal for a message that Shelltown itself puts in the conversation (a notice that is not in the
    /// transcript), so that the next line read from the file does not take the same place. Counts the message too.
    pub fn reserve_ordinal(&mut self) -> u64 {
        let ordinal = self.state.next_ordinal;
        self.state.next_ordinal += 1;
        self.state.messages += 1;
        ordinal
    }

    /// Shelltown now drives this conversation: the `entrypoint` of its own process no longer counts.
    pub fn mark_driven_here(&mut self) {
        self.state.driven_here = true;
    }

    /// Returns what was produced since the last call.
    pub fn finish_batch(&mut self) -> Batch {
        std::mem::take(&mut self.batch)
    }

    pub(super) fn message_id(&self, key: &str) -> String {
        let scope = self.cfg.subagent_id.as_deref().unwrap_or("");
        let hash =
            sha256_hex(format!("{}|{}|{}", self.cfg.provider_session, scope, key).as_bytes());
        format!("msg_{}", &hash[..24])
    }

    pub(super) fn relative_path(&self, raw: &str) -> PathRef {
        path_ref(raw, self.cfg.project_root.as_deref())
    }

    pub(super) fn summary_text(&self, raw: &str, max: usize) -> Option<String> {
        let line = first_line(raw, max)?;
        Some(home_to_tilde(&line, &self.cfg.home))
    }

    pub(super) fn get_or_load<'a>(
        batch: &'a mut Batch,
        id: &str,
        store: &mut dyn MessageLookup,
    ) -> Option<&'a mut Message> {
        if let Some(i) = batch.messages.iter().position(|m| m.id == id) {
            return batch.messages.get_mut(i);
        }
        let loaded = store.load(id)?;
        batch.messages.push(loaded);
        batch.messages.last_mut()
    }

    fn author(&self, role: MessageRole) -> MessageAuthor {
        let kind = match role {
            MessageRole::Human => MessageAuthorKind::Human,
            MessageRole::System => MessageAuthorKind::System,
            MessageRole::Assistant => {
                if self.cfg.subagent_id.is_some() {
                    MessageAuthorKind::Subagent
                } else {
                    MessageAuthorKind::Agent
                }
            }
        };
        MessageAuthor {
            kind,
            principal_id: None,
            label: None,
        }
    }

    pub(super) fn new_message(
        &mut self,
        key: &str,
        role: MessageRole,
        origin: MessageOrigin,
        at: u64,
        blocks: Vec<Block>,
    ) -> Message {
        let ordinal = self.state.next_ordinal;
        self.state.next_ordinal += 1;
        self.state.messages += 1;
        Message {
            id: self.message_id(key),
            session_id: self.cfg.session_id.clone(),
            rev: 0,
            ordinal,
            role,
            origin,
            author: self.author(role),
            subagent_id: self.cfg.subagent_id.clone(),
            created_at: at,
            completed_at: Some(at),
            status: MessageStatus::Complete,
            delivery: None,
            model: None,
            usage: None,
            redactions: 0,
            blocks,
        }
    }

    pub(super) fn push_new(
        &mut self,
        key: &str,
        role: MessageRole,
        origin: MessageOrigin,
        at: u64,
        blocks: Vec<Block>,
    ) {
        let message = self.new_message(key, role, origin, at, blocks);
        if self.cfg.keep_content {
            self.batch.messages.push(message);
        }
    }

    pub(super) fn text_block(text: &str, format: TextBlockFormat) -> Block {
        let clean = neutralize_text(text);
        let (body, truncated) = clip_text(&clean, MAX_TEXT);
        Block::TextBlock(TextBlock {
            kind: LitText,
            format,
            text: body,
            truncated,
            full_media: None,
        })
    }

    pub(super) fn notice(code: &str, level: NoticeBlockLevel, params: &[(&str, Value)]) -> Block {
        let label = if params.is_empty() {
            Label::new(code)
        } else {
            Label::with_params(code, params)
        };
        Block::NoticeBlock(NoticeBlock {
            kind: LitNotice,
            level,
            label,
        })
    }

    /// Reads a line. Nothing can make it fail.
    pub fn ingest(&mut self, line: &[u8], store: &mut dyn MessageLookup, now: u64) {
        if line.is_empty() {
            return;
        }
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            self.batch.lines_broken += 1;
            return;
        };
        let Some(obj) = value.as_object() else {
            self.batch.lines_broken += 1;
            return;
        };
        self.batch.lines_parsed += 1;
        let at = str_field(obj, "timestamp")
            .and_then(parse_timestamp_ms)
            .unwrap_or(now);
        self.track_line_context(obj, at);
        let kind = str_field(obj, "type").unwrap_or("");
        match kind {
            "user" => self.on_user(obj, at, store),
            "assistant" => self.on_assistant(obj, at, store),
            "system" => self.on_system(obj, at, line),
            "attachment" => self.on_attachment(obj, at, line),
            "custom-title" => self.on_title(obj, "customTitle", true),
            "agent-name" => self.on_title(obj, "agentName", true),
            "ai-title" => self.on_title(obj, "aiTitle", false),
            "summary" => self.on_title(obj, "summary", false),
            "cost-state" => self.on_cost(obj, now),
            "permission-mode" => {
                if let Some(mode) = str_field(obj, "permissionMode") {
                    self.note_permission_mode(mode);
                }
            }
            _ => self.batch.lines_ignored += 1,
        }
    }

    fn track_line_context(&mut self, obj: &Map<String, Value>, at: u64) {
        if let Some(entry) = str_field(obj, "entrypoint").filter(|_| !self.state.driven_here) {
            let gap_small = self
                .state
                .last_line_at
                .is_some_and(|last| at.saturating_sub(last) < 30_000);
            match &self.state.entrypoint {
                Some(known) if known != entry && gap_small && !self.state.two_writers => {
                    self.state.two_writers = true;
                    self.batch.events.push(TranscriptEvent::TwoWriters);
                }
                _ => {}
            }
            self.state.entrypoint = Some(neutralize_line(entry, 40));
        }
        if str_field(obj, "timestamp").is_some() {
            self.state.last_line_at = Some(at);
        }
        if let Some(branch) = str_field(obj, "gitBranch") {
            let clean = neutralize_line(branch, 200);
            if !clean.is_empty() && self.state.branch.as_deref() != Some(clean.as_str()) {
                self.state.branch = Some(clean.clone());
                self.batch.events.push(TranscriptEvent::Branch(clean));
            }
        }
        if let Some(cwd) = str_field(obj, "cwd") {
            if cwd.len() <= 4096 && self.state.cwd.as_deref() != Some(cwd) {
                self.state.cwd = Some(cwd.to_string());
                self.batch
                    .events
                    .push(TranscriptEvent::Cwd(cwd.to_string()));
            }
        }
        if let Some(mode) = str_field(obj, "permissionMode") {
            self.note_permission_mode(mode);
        }
    }

    fn note_permission_mode(&mut self, mode: &str) {
        if self.state.permission_mode.as_deref() != Some(mode) {
            self.state.permission_mode = Some(clip_chars(mode, 40).to_string());
            self.batch
                .events
                .push(TranscriptEvent::PermissionMode(map_permission_mode(mode)));
        }
    }
}

fn map_permission_mode(mode: &str) -> PermissionMode {
    match mode {
        "default" | "manual" => PermissionMode::Manual,
        "acceptEdits" => PermissionMode::AcceptEdits,
        "plan" => PermissionMode::Plan,
        "auto" => PermissionMode::Auto,
        "dontAsk" => PermissionMode::DontAsk,
        "bypassPermissions" => PermissionMode::BypassPermissions,
        _ => PermissionMode::Unknown,
    }
}
