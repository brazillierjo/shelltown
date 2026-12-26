//! The model's lines: one message per API message, made of its text, its thinking and its tool calls, whose usage is
//! counted once even when the message spans several lines.
use super::{
    clamp_message, clip_text, str_field, u64_field, unsupported_block, Aggregator, MessageLookup,
    TranscriptEvent, MAX_TEXT,
};
use crate::derive::TurnEvidence as Evidence;
use crate::neutralize::{neutralize_line, neutralize_text};
use crate::protocol::*;
use serde_json::{Map, Value};

impl Aggregator {
    pub(super) fn on_assistant(
        &mut self,
        obj: &Map<String, Value>,
        at: u64,
        store: &mut dyn MessageLookup,
    ) {
        let Some(message) = obj.get("message").and_then(Value::as_object) else {
            self.batch.lines_ignored += 1;
            return;
        };
        let raw_id = str_field(message, "id")
            .or_else(|| str_field(obj, "uuid"))
            .map_or_else(|| format!("a{}", self.state.next_ordinal), str::to_string);
        let key = format!("a:{raw_id}");
        let id = self.message_id(&key);
        let is_error = obj
            .get("isApiErrorMessage")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let aborted = obj
            .get("isAbortedMidStream")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let model = str_field(message, "model")
            .filter(|m| *m != "<synthetic>")
            .map(|m| neutralize_line(m, 120));
        let usage = message
            .get("usage")
            .and_then(Value::as_object)
            .map(|u| TokenUsage {
                input: u64_field(u, "input_tokens").unwrap_or(0),
                output: u64_field(u, "output_tokens").unwrap_or(0),
                cache_read: u64_field(u, "cache_read_input_tokens").unwrap_or(0),
                cache_write: u64_field(u, "cache_creation_input_tokens").unwrap_or(0),
            });
        let known_before = self.state.recent_ids.iter().any(|r| *r == id)
            || (self.cfg.keep_content && Self::get_or_load(&mut self.batch, &id, store).is_some());
        if !known_before {
            self.state.recent_ids.push_back(id.clone());
            if self.state.recent_ids.len() > 32 {
                self.state.recent_ids.pop_front();
            }
            if let Some(usage) = &usage {
                let context_tokens =
                    usage.input + usage.cache_read + usage.cache_write + usage.output;
                self.batch.events.push(TranscriptEvent::Usage {
                    at,
                    model: model.clone(),
                    usage: usage.clone(),
                    context_tokens,
                });
            }
        }

        let mut new_blocks = Vec::new();
        let mut has_tool = false;
        if let Some(items) = message.get("content").and_then(Value::as_array) {
            for item in items {
                let Some(block) = item.as_object() else {
                    continue;
                };
                let kind = str_field(block, "type").unwrap_or("");
                match kind {
                    "text" => {
                        if self.cfg.keep_content {
                            if let Some(t) = str_field(block, "text") {
                                new_blocks.push(Self::text_block(t, TextBlockFormat::Markdown));
                            }
                        }
                    }
                    "thinking" => {
                        if self.cfg.keep_content {
                            if let Some(t) = str_field(block, "thinking") {
                                let (text, _) = clip_text(&neutralize_text(t), MAX_TEXT);
                                new_blocks.push(Block::ThinkingBlock(ThinkingBlock {
                                    kind: LitThinking,
                                    text,
                                }));
                            }
                        }
                    }
                    "redacted_thinking" => {}
                    "tool_use" | "server_tool_use" => {
                        has_tool = true;
                        if let Some(tool) = self.on_tool_use(block, at, &id) {
                            if self.cfg.keep_content {
                                new_blocks.push(Block::ToolBlock(tool));
                            }
                        }
                    }
                    other => {
                        if self.cfg.keep_content {
                            new_blocks.push(unsupported_block(other));
                        }
                    }
                }
            }
        } else if let Some(text) = str_field(message, "content") {
            if self.cfg.keep_content {
                new_blocks.push(Self::text_block(text, TextBlockFormat::Markdown));
            }
        }

        if self.cfg.keep_content {
            if Self::get_or_load(&mut self.batch, &id, store).is_none() {
                let created = self.new_message(
                    &key,
                    MessageRole::Assistant,
                    MessageOrigin::Model,
                    at,
                    Vec::new(),
                );
                self.batch.messages.push(created);
            }
            if let Some(m) = Self::get_or_load(&mut self.batch, &id, store) {
                m.blocks.extend(new_blocks);
                if model.is_some() {
                    m.model = model;
                }
                if m.usage.is_none() {
                    m.usage = usage;
                }
                m.completed_at = Some(at);
                if is_error {
                    m.status = MessageStatus::Error;
                } else if aborted {
                    m.status = MessageStatus::Interrupted;
                }
                clamp_message(m);
            }
        } else if !known_before {
            self.state.next_ordinal += 1;
            self.state.messages += 1;
        }

        if is_error {
            self.batch.events.push(TranscriptEvent::ApiError { at });
        } else if !has_tool && str_field(message, "stop_reason") == Some("end_turn") {
            self.batch.events.push(TranscriptEvent::TurnEnded {
                at,
                evidence: Evidence::EndTurn,
            });
        }
    }
}
