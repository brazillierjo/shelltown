//! Lines that are neither the person's nor the model's: titles, the cost of the session, and system events (a compaction,
//! the end of a turn, an API error and its retry, the output of a local command).
use super::{str_field, tag_content, u64_field, Aggregator, TranscriptEvent};
use crate::derive::TurnEvidence as Evidence;
use crate::fingerprint::sha256_hex;
use crate::neutralize::neutralize_line;
use crate::protocol::*;
use serde_json::{Map, Value};

impl Aggregator {
    pub(super) fn on_title(&mut self, obj: &Map<String, Value>, key: &str, custom: bool) {
        if !self.cfg.keep_content {
            return;
        }
        match str_field(obj, key) {
            Some(raw) => {
                let text = neutralize_line(raw, 200);
                if !text.is_empty() {
                    self.batch
                        .events
                        .push(TranscriptEvent::Title { text, custom });
                }
            }
            None => self.batch.lines_ignored += 1,
        }
    }

    pub(super) fn on_cost(&mut self, obj: &Map<String, Value>, now: u64) {
        let Some(usd) = obj
            .get("totalCostUSD")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
        else {
            self.batch.lines_ignored += 1;
            return;
        };
        self.batch.events.push(TranscriptEvent::Cost {
            at: now,
            usd,
            lines_added: u64_field(obj, "totalLinesAdded"),
            lines_removed: u64_field(obj, "totalLinesRemoved"),
            duration_ms: u64_field(obj, "totalDuration"),
        });
    }

    pub(super) fn on_system(&mut self, obj: &Map<String, Value>, at: u64, line: &[u8]) {
        let key = str_field(obj, "uuid").map_or_else(|| sha256_hex(line), str::to_string);
        match str_field(obj, "subtype").unwrap_or("") {
            "compact_boundary" => {
                let meta = obj.get("compactMetadata").and_then(Value::as_object);
                let pre = meta.and_then(|m| u64_field(m, "preTokens"));
                let post = meta.and_then(|m| u64_field(m, "postTokens"));
                let mut params: Vec<(&str, Value)> = Vec::new();
                if let Some(pre) = pre {
                    params.push(("pre", pre.into()));
                }
                if let Some(post) = post {
                    params.push(("post", post.into()));
                }
                let block =
                    Self::notice("notice.compact_boundary", NoticeBlockLevel::Info, &params);
                self.push_new(
                    &key,
                    MessageRole::System,
                    MessageOrigin::Unknown,
                    at,
                    vec![block],
                );
                self.batch.events.push(TranscriptEvent::Compacted { at });
            }
            "turn_duration" => {
                self.state.duration_ms += u64_field(obj, "durationMs").unwrap_or(0);
                self.batch.events.push(TranscriptEvent::TurnEnded {
                    at,
                    evidence: Evidence::TurnDuration,
                });
            }
            "stop_hook_summary" => self.batch.events.push(TranscriptEvent::TurnEnded {
                at,
                evidence: Evidence::StopSummary,
            }),
            "api_error" => {
                let block = Self::notice("notice.api_retry", NoticeBlockLevel::Warning, &[]);
                self.push_new(
                    &key,
                    MessageRole::System,
                    MessageOrigin::Unknown,
                    at,
                    vec![block],
                );
                self.batch.events.push(TranscriptEvent::ApiRetry { at });
            }
            "local_command" => {
                let raw = str_field(obj, "content").unwrap_or("");
                let body = tag_content(raw, "local-command-stdout")
                    .or_else(|| tag_content(raw, "local-command-stderr"))
                    .unwrap_or(raw);
                if self.cfg.keep_content && !body.trim().is_empty() {
                    let block = Self::text_block(body, TextBlockFormat::Plain);
                    self.push_new(
                        &key,
                        MessageRole::System,
                        MessageOrigin::Unknown,
                        at,
                        vec![block],
                    );
                }
            }
            _ => self.batch.lines_ignored += 1,
        }
    }
}
