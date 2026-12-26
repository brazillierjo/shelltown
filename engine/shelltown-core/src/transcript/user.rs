//! The person's side: what they typed (or a command, an interruption, a compaction summary), a message queued during a turn
//! (`attachment`), and task notifications. The results of tool calls come in these lines too: they go to `tool_calls`.
use super::images::mask_image_sources;
use super::{
    first_line, str_field, tag_content, unsupported_block, Aggregator, MessageLookup,
    TranscriptEvent,
};
use crate::fingerprint::sha256_hex;
use crate::neutralize::{mask_secrets, neutralize_line};
use crate::protocol::*;
use serde_json::{Map, Value};

/// Length of the excerpt of the first message kept as a fallback title.
const FIRST_PROMPT_MAX: usize = 100;

impl Aggregator {
    pub(super) fn on_attachment(&mut self, obj: &Map<String, Value>, at: u64, line: &[u8]) {
        let Some(attachment) = obj.get("attachment").and_then(Value::as_object) else {
            self.batch.lines_ignored += 1;
            return;
        };
        if str_field(attachment, "type") != Some("queued_command") {
            self.batch.lines_ignored += 1;
            return;
        }
        let key = str_field(obj, "uuid").map_or_else(|| sha256_hex(line), str::to_string);
        let Some(prompt) = str_field(attachment, "prompt") else {
            self.batch.lines_ignored += 1;
            return;
        };
        if prompt.trim_start().starts_with("<task-notification>") {
            self.on_task_notification(prompt, &key, at);
        } else {
            // Message sent during a turn: it goes to the model at the next tool boundary, without opening a turn. A report another
            // agent sends (a subagent handing its work back) is not the person's.
            let origin = if is_agent_message(prompt) {
                MessageOrigin::PeerMessage
            } else {
                MessageOrigin::Terminal
            };
            if self.cfg.keep_content {
                let block = Self::text_block(prompt, TextBlockFormat::Plain);
                self.push_new(&key, MessageRole::Human, origin, at, vec![block]);
            } else {
                self.state.next_ordinal += 1;
                self.state.messages += 1;
            }
        }
    }

    fn on_task_notification(&mut self, text: &str, key: &str, at: u64) {
        let task_id = tag_content(text, "task-id")
            .map(|s| neutralize_line(s, 120))
            .unwrap_or_default();
        let status = tag_content(text, "status")
            .map(|s| neutralize_line(s, 40))
            .unwrap_or_default();
        let summary = if self.cfg.keep_content {
            tag_content(text, "summary").map(|s| neutralize_line(s, 300))
        } else {
            None
        };
        let mut blocks = vec![Self::notice(
            "notice.task_notification",
            NoticeBlockLevel::Info,
            &[],
        )];
        if let Some(s) = &summary {
            blocks.push(Self::text_block(s, TextBlockFormat::Plain));
        }
        self.push_new(
            key,
            MessageRole::System,
            MessageOrigin::TaskNotification,
            at,
            blocks,
        );
        self.batch.events.push(TranscriptEvent::TaskNotification {
            at,
            task_id,
            status,
            summary,
        });
        self.batch.events.push(TranscriptEvent::TurnStarted {
            at,
            origin: MessageOrigin::TaskNotification,
            activity: None,
        });
    }

    pub(super) fn on_user(
        &mut self,
        obj: &Map<String, Value>,
        at: u64,
        store: &mut dyn MessageLookup,
    ) {
        let key = str_field(obj, "uuid")
            .map_or_else(|| format!("u{}", self.state.next_ordinal), str::to_string);
        let Some(message) = obj.get("message").and_then(Value::as_object) else {
            self.batch.lines_ignored += 1;
            return;
        };
        let is_meta = obj.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
        let is_compact = obj
            .get("isCompactSummary")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let origin_kind = obj
            .get("origin")
            .and_then(Value::as_object)
            .and_then(|o| str_field(o, "kind"))
            .unwrap_or("");
        match message.get("content") {
            Some(Value::String(text)) => {
                self.on_user_text(text, &key, at, is_meta, is_compact, origin_kind, Vec::new());
            }
            Some(Value::Array(items)) => {
                let mut text = String::new();
                let mut extra = Vec::new();
                for item in items {
                    let Some(block) = item.as_object() else {
                        continue;
                    };
                    match str_field(block, "type").unwrap_or("") {
                        "text" => {
                            if let Some(t) = str_field(block, "text") {
                                if !text.is_empty() {
                                    text.push('\n');
                                }
                                text.push_str(t);
                            }
                        }
                        "tool_result" => self.on_tool_result(block, obj, at, store),
                        "image" => {
                            if let Some(b) = self.image_block(block) {
                                extra.push(Block::ImageBlock(b));
                            }
                        }
                        other => {
                            if self.cfg.keep_content {
                                extra.push(unsupported_block(other));
                            }
                        }
                    }
                }
                if !text.is_empty() || !extra.is_empty() {
                    self.on_user_text(&text, &key, at, is_meta, is_compact, origin_kind, extra);
                }
            }
            _ => self.batch.lines_ignored += 1,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_user_text(
        &mut self,
        text: &str,
        key: &str,
        at: u64,
        is_meta: bool,
        is_compact: bool,
        origin_kind: &str,
        extra: Vec<Block>,
    ) {
        let trimmed = text.trim_start();
        if trimmed.starts_with("<local-command-caveat>")
            || trimmed.starts_with("Caveat: The messages below")
        {
            return;
        }
        if trimmed.starts_with("[Request interrupted") {
            let block = Self::notice("notice.interrupted", NoticeBlockLevel::Info, &[]);
            self.push_new(
                key,
                MessageRole::System,
                MessageOrigin::Unknown,
                at,
                vec![block],
            );
            self.batch.events.push(TranscriptEvent::Interrupted { at });
            return;
        }
        if trimmed.starts_with("<task-notification>") || origin_kind == "task-notification" {
            self.on_task_notification(text, key, at);
            return;
        }
        if is_compact {
            let mut blocks = vec![Self::notice(
                "notice.compact_summary",
                NoticeBlockLevel::Info,
                &[],
            )];
            if self.cfg.keep_content {
                blocks.push(Self::text_block(text, TextBlockFormat::Plain));
            }
            self.push_new(key, MessageRole::System, MessageOrigin::Unknown, at, blocks);
            return;
        }
        if is_meta {
            if self.cfg.keep_content {
                let masked = mask_image_sources(text);
                let block = Self::text_block(&masked, TextBlockFormat::Plain);
                self.push_new(
                    key,
                    MessageRole::System,
                    MessageOrigin::Unknown,
                    at,
                    vec![block],
                );
            }
            return;
        }
        if trimmed.starts_with("<local-command-stdout>")
            || trimmed.starts_with("<local-command-stderr>")
        {
            if self.cfg.keep_content {
                let body = tag_content(text, "local-command-stdout")
                    .or_else(|| tag_content(text, "local-command-stderr"))
                    .unwrap_or(text);
                let block = Self::text_block(body, TextBlockFormat::Plain);
                self.push_new(
                    key,
                    MessageRole::System,
                    MessageOrigin::Unknown,
                    at,
                    vec![block],
                );
            }
            return;
        }
        // `/command arguments` typed in the terminal.
        let shown: String = match tag_content(text, "command-name") {
            Some(name) => match tag_content(text, "command-args")
                .map(str::trim)
                .filter(|a| !a.is_empty())
            {
                Some(args) => format!("{} {}", name.trim(), args),
                None => name.trim().to_string(),
            },
            None => text.to_string(),
        };
        let is_peer = origin_kind == "peer"
            || trimmed.starts_with("Another Claude session sent a message")
            || is_agent_message(trimmed);
        let origin = match origin_kind {
            _ if is_peer => MessageOrigin::PeerMessage,
            // `origin.kind` absent or `human`: typed by a person. Any other type (`coordinator`…): unknown.
            "" | "human" => MessageOrigin::Terminal,
            _ => MessageOrigin::Unknown,
        };
        // What the session works on is what the person asked: another agent's message leaves it as it was.
        let activity = if self.cfg.keep_content && !is_peer {
            self.summary_text(&shown, 160)
        } else {
            None
        };
        self.state.turns += 1;
        if self.cfg.keep_content
            && self.state.first_prompt.is_none()
            // A command (`/clear`, `/model`) does not say what the session is about.
            && !shown.trim_start().starts_with('/')
            && matches!(origin, MessageOrigin::Terminal)
        {
            self.state.first_prompt = first_line(&mask_secrets(&shown).text, FIRST_PROMPT_MAX);
        }
        if self.cfg.keep_content {
            let mut blocks = Vec::with_capacity(extra.len() + 2);
            if is_peer {
                blocks.push(Self::notice(
                    "notice.peer_message",
                    NoticeBlockLevel::Warning,
                    &[],
                ));
            }
            if !shown.is_empty() {
                blocks.push(Self::text_block(&shown, TextBlockFormat::Plain));
            }
            blocks.extend(extra);
            self.push_new(key, MessageRole::Human, origin, at, blocks);
        } else {
            self.state.next_ordinal += 1;
            self.state.messages += 1;
        }
        self.batch.events.push(TranscriptEvent::TurnStarted {
            at,
            origin,
            activity,
        });
    }
}

/// A message one agent sends another (`<agent-message from="…">`, a subagent's report handed back): never the person's words.
fn is_agent_message(text: &str) -> bool {
    text.trim_start().starts_with("<agent-message")
}
