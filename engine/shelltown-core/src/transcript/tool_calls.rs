//! A tool call: its start, in an assistant line (summary, input shown as code or a diff, side effects such as a file
//! touched or the todo list), and its result, in a user line (outcome, output, a full output the session kept aside).
use super::{
    clamp_message, clip_text, str_field, u64_field, Aggregator, MessageLookup, OpenToolState,
    ToolClose, ToolOpen, ToolOutcome, TranscriptEvent,
};
use crate::fingerprint::sha256_hex;
use crate::label::LocalText;
use crate::neutralize::{neutralize_line, neutralize_text};
use crate::protocol::*;
use crate::tools::{classify_tool, tool_id};
use serde_json::{Map, Value};

/// Tool input or output kept in the database.
pub const MAX_TOOL_TEXT: usize = 32 * 1024;
/// Edits of a `MultiEdit` that become pieces of its diff.
const MAX_EDIT_PAIRS: usize = 50;

impl Aggregator {
    pub(super) fn on_tool_use(
        &mut self,
        block: &Map<String, Value>,
        at: u64,
        message_id: &str,
    ) -> Option<ToolBlock> {
        let raw_id = str_field(block, "id")?;
        let tool_use_id = clean_tool_use_id(raw_id)?;
        let name = neutralize_line(str_field(block, "name")?, 120);
        if name.is_empty() {
            return None;
        }
        let empty = Map::new();
        let input = block
            .get("input")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let class = classify_tool(&name);
        let keep = self.cfg.keep_content;
        let summary = if keep {
            self.input_summary(&name, input)
        } else {
            None
        };
        let blocks = if keep {
            self.input_blocks(&name, input)
        } else {
            Vec::new()
        };
        self.note_tool_side_effects(&name, input, &tool_use_id, at);
        self.state.open_tools.insert(
            tool_use_id.clone(),
            OpenToolState {
                message_id: message_id.to_string(),
                name: name.clone(),
                started_at: at,
                summary: summary.clone(),
            },
        );
        self.batch
            .events
            .push(TranscriptEvent::ToolOpened(ToolOpen {
                at,
                tool_use_id: tool_use_id.clone(),
                name: name.clone(),
                summary: summary.clone(),
                subagent: self.cfg.subagent_id.clone(),
            }));
        Some(ToolBlock {
            kind: LitTool,
            tool_use_id: Some(tool_use_id),
            tool_id: Some(tool_id(&name)),
            label: LocalText::tool(&name),
            icon: class.icon,
            mcp_server: class.mcp_server,
            name,
            status: ToolBlockStatus::Running,
            started_at: Some(at),
            ended_at: None,
            duration_ms: None,
            output_timing: ToolBlockOutputTiming::FinalOnly,
            input: ToolBlockInput { summary, blocks },
            result: None,
        })
    }

    fn note_tool_side_effects(
        &mut self,
        name: &str,
        input: &Map<String, Value>,
        tool_use_id: &str,
        at: u64,
    ) {
        match name {
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
                if self.cfg.keep_content {
                    if let Some(path) =
                        str_field(input, "file_path").or_else(|| str_field(input, "notebook_path"))
                    {
                        let rel = self.relative_path(path);
                        self.batch
                            .events
                            .push(TranscriptEvent::FileTouched(rel.display));
                    }
                }
            }
            "TodoWrite" => {
                if self.cfg.keep_content {
                    if let Some(items) = input.get("todos").and_then(Value::as_array) {
                        let todos = items
                            .iter()
                            .filter_map(Value::as_object)
                            .map(|t| {
                                (
                                    neutralize_line(str_field(t, "content").unwrap_or(""), 300),
                                    neutralize_line(
                                        str_field(t, "status").unwrap_or("pending"),
                                        20,
                                    ),
                                )
                            })
                            .collect();
                        self.batch.events.push(TranscriptEvent::Todos(todos));
                    }
                }
            }
            "Agent" | "Task" => {
                let description = if self.cfg.keep_content {
                    str_field(input, "description").map(|d| neutralize_line(d, 200))
                } else {
                    None
                };
                self.batch.events.push(TranscriptEvent::SubagentSpawned {
                    at,
                    tool_use_id: tool_use_id.to_string(),
                    description,
                    agent_type: str_field(input, "subagent_type").map(|t| neutralize_line(t, 80)),
                    background: input
                        .get("run_in_background")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                });
            }
            _ => {}
        }
    }

    fn input_summary(&self, name: &str, input: &Map<String, Value>) -> Option<String> {
        let by_key = |key: &str| str_field(input, key);
        let raw = match name {
            "Bash" => by_key("command"),
            "Read" | "Edit" | "MultiEdit" | "Write" => {
                return by_key("file_path").map(|p| self.relative_path(p).display);
            }
            "NotebookEdit" => {
                return by_key("notebook_path").map(|p| self.relative_path(p).display)
            }
            "Grep" | "Glob" => by_key("pattern"),
            "WebFetch" => by_key("url"),
            "WebSearch" => by_key("query"),
            "Agent" | "Task" => by_key("description"),
            "Skill" => by_key("skill"),
            _ => input.values().find_map(Value::as_str),
        };
        raw.and_then(|t| self.summary_text(t, 300))
    }

    fn input_blocks(&self, name: &str, input: &Map<String, Value>) -> Vec<ContentBlock> {
        let code = |language: Option<&str>, text: &str, path: Option<PathRef>| {
            let clean = neutralize_text(text);
            let (body, truncated) = clip_text(&clean, MAX_TOOL_TEXT);
            ContentBlock::CodeBlock(CodeBlock {
                kind: LitCode,
                language: language.map(str::to_string),
                text: body,
                path,
                truncated,
                full_media: None,
            })
        };
        match name {
            "Bash" => str_field(input, "command")
                .map(|c| vec![code(Some("bash"), c, None)])
                .unwrap_or_default(),
            "Write" => {
                let path = str_field(input, "file_path").map(|p| self.relative_path(p));
                str_field(input, "content")
                    .map(|c| vec![code(None, c, path)])
                    .unwrap_or_default()
            }
            "Edit" => {
                let path = str_field(input, "file_path").map(|p| self.relative_path(p));
                match (
                    str_field(input, "old_string"),
                    str_field(input, "new_string"),
                ) {
                    (Some(old), Some(new)) => vec![edits_diff(path, &[(old, new)])],
                    _ => Vec::new(),
                }
            }
            "MultiEdit" => {
                let path = str_field(input, "file_path").map(|p| self.relative_path(p));
                let pairs: Vec<(&str, &str)> = input
                    .get("edits")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_object)
                    .filter_map(|e| {
                        Some((str_field(e, "old_string")?, str_field(e, "new_string")?))
                    })
                    .take(MAX_EDIT_PAIRS)
                    .collect();
                if pairs.is_empty() {
                    Vec::new()
                } else {
                    vec![edits_diff(path, &pairs)]
                }
            }
            "NotebookEdit" => {
                // The new source of a cell: what the edit adds. A deleted cell has no text to show.
                let path = str_field(input, "notebook_path").map(|p| self.relative_path(p));
                match (
                    str_field(input, "edit_mode"),
                    str_field(input, "new_source"),
                ) {
                    (Some("delete"), _) | (_, None) => Vec::new(),
                    (_, Some(source)) => vec![edits_diff(path, &[("", source)])],
                }
            }
            "Read" | "Grep" | "Glob" | "WebFetch" | "WebSearch" => Vec::new(),
            _ => {
                if input.is_empty() {
                    return Vec::new();
                }
                let pretty = serde_json::to_string_pretty(input).unwrap_or_default();
                vec![code(Some("json"), &pretty, None)]
            }
        }
    }

    pub(super) fn on_tool_result(
        &mut self,
        block: &Map<String, Value>,
        line: &Map<String, Value>,
        at: u64,
        store: &mut dyn MessageLookup,
    ) {
        let tool_use_id = str_field(block, "tool_use_id").and_then(clean_tool_use_id);
        let is_error = block
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let result_obj = line.get("toolUseResult").and_then(Value::as_object);
        let denied = line.get("toolDenialKind").is_some();
        let interrupted = result_obj
            .and_then(|r| r.get("interrupted"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let content_text = tool_result_text(block.get("content"));
        let persisted_name = result_obj
            .and_then(|r| str_field(r, "persistedOutputPath"))
            .and_then(strict_output_name);
        let persisted_size = result_obj.and_then(|r| u64_field(r, "persistedOutputSize"));
        let persisted = content_text.trim_start().starts_with("<persisted-output>")
            || result_obj.is_some_and(|r| r.contains_key("persistedOutputPath"));

        let media = persisted_name
            .as_ref()
            .map(|file_name| self.persisted_output(file_name, persisted_size));
        if let (Some(media), Some(file_name)) = (&media, &persisted_name) {
            self.batch.events.push(TranscriptEvent::PersistedOutput {
                media: media.clone(),
                file_name: file_name.clone(),
                size: persisted_size,
            });
        }

        let Some(tool_use_id) = tool_use_id else {
            self.batch.lines_ignored += 1;
            return;
        };
        let Some(open) = self.state.open_tools.remove(&tool_use_id) else {
            return;
        };
        let outcome = if denied {
            ToolOutcome::Denied
        } else if interrupted {
            ToolOutcome::Interrupted
        } else if is_error {
            ToolOutcome::Failed
        } else {
            ToolOutcome::Done
        };
        let exit_code = if is_error {
            parse_exit_code(&content_text)
        } else if open.name == "Bash" {
            Some(0)
        } else {
            None
        };
        let duration_ms = at.checked_sub(open.started_at);

        let output_raw = visible_output(result_obj, &content_text);
        let keep = self.cfg.keep_content;
        let output = if keep {
            Some(neutralize_text(&output_raw))
        } else {
            None
        };
        let (shown, clipped) = output
            .as_deref()
            .map_or((String::new(), false), |o| clip_text(o, MAX_TOOL_TEXT));
        let truncated = clipped || persisted;

        self.batch
            .events
            .push(TranscriptEvent::ToolClosed(ToolClose {
                at,
                tool_use_id: tool_use_id.clone(),
                name: open.name.clone(),
                outcome,
            }));

        if !keep {
            return;
        }
        let summary = self.summary_text(&shown, 300);
        let result = ToolBlockResult {
            is_error: is_error || denied,
            summary,
            exit_code,
            interrupted,
            blocks: output_blocks(&open.name, shown, truncated),
            truncated,
            full_media: media,
        };
        let Some(message) = Self::get_or_load(&mut self.batch, &open.message_id, store) else {
            return;
        };
        for b in &mut message.blocks {
            if let Block::ToolBlock(t) = b {
                if t.tool_use_id.as_deref() == Some(tool_use_id.as_str()) {
                    t.status = match outcome {
                        ToolOutcome::Done => ToolBlockStatus::Done,
                        ToolOutcome::Failed => ToolBlockStatus::Failed,
                        ToolOutcome::Denied => ToolBlockStatus::Denied,
                        ToolOutcome::Interrupted => ToolBlockStatus::Interrupted,
                    };
                    t.ended_at = Some(at);
                    t.duration_ms = duration_ms;
                    t.result = Some(result);
                    break;
                }
            }
        }
        clamp_message(message);
    }

    /// The media of a full output the session kept aside: a file name to look up in the session folder, never a path.
    fn persisted_output(&self, file_name: &str, size: Option<u64>) -> MediaRef {
        MediaRef {
            id: format!(
                "med_{}",
                &sha256_hex(
                    format!("{}|tool-results|{file_name}", self.cfg.provider_session).as_bytes()
                )[..32]
            ),
            mime: "text/plain".to_string(),
            size: size.unwrap_or(0),
            sha256: None,
            name: Some(file_name.to_string()),
            width: None,
            height: None,
            origin: MediaRefOrigin::ToolResult,
            expires_at: None,
        }
    }
}

/// Tool call identifier: opaque, but restricted to a safe alphabet.
fn clean_tool_use_id(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(128)
        .collect();
    (!clean.is_empty() && clean.len() == raw.len()).then_some(clean)
}

/// Strict file name. Any folder is removed; a `..` or an unexpected character rejects everything.
fn strict_output_name(path: &str) -> Option<String> {
    if path.contains("..") {
        return None;
    }
    let name = path.rsplit('/').next()?;
    let stem = name.strip_suffix(".txt")?;
    let valid = !stem.is_empty()
        && stem.len() <= 64
        && stem
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    valid.then(|| name.to_string())
}

fn parse_exit_code(text: &str) -> Option<i64> {
    let rest = text.trim_start().strip_prefix("Exit code ")?;
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse().ok()
}

fn tool_result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => {
            let mut out = String::new();
            for item in items {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// Visible output: `stdout` if present, `stderr` after it, otherwise the text of the result.
fn visible_output(result: Option<&Map<String, Value>>, content_text: &str) -> String {
    result.and_then(|r| str_field(r, "stdout")).map_or_else(
        || content_text.to_string(),
        |out| match result
            .and_then(|r| str_field(r, "stderr"))
            .filter(|e| !e.is_empty())
        {
            Some(err) if !out.is_empty() => format!("{out}\n{err}"),
            Some(err) => err.to_string(),
            None => out.to_string(),
        },
    )
}

/// The output as shown: code for a command or a file read, plain text otherwise.
fn output_blocks(tool_name: &str, shown: String, truncated: bool) -> Vec<ContentBlock> {
    if shown.is_empty() {
        Vec::new()
    } else if tool_name == "Bash" || tool_name == "Read" {
        vec![ContentBlock::CodeBlock(CodeBlock {
            kind: LitCode,
            language: None,
            text: shown,
            path: None,
            truncated,
            full_media: None,
        })]
    } else {
        vec![ContentBlock::TextBlock(TextBlock {
            kind: LitText,
            format: TextBlockFormat::Plain,
            text: shown,
            truncated,
            full_media: None,
        })]
    }
}

/// Diff of an `Edit` (one pair), of a `MultiEdit` (one piece per pair) or of a notebook cell (nothing removed): for each pair,
/// all the removed lines, then all the added lines. The text of the pairs shares the budget of one tool call.
fn edits_diff(path: Option<PathRef>, pairs: &[(&str, &str)]) -> ContentBlock {
    let mut budget = MAX_TOOL_TEXT;
    let mut truncated = false;
    let mut hunks = Vec::new();
    let (mut added, mut removed) = (0u64, 0u64);
    for (old, new) in pairs {
        let share = (budget / 2).max(1);
        let (old_text, clipped_old) = clip_text(&neutralize_text(old), share);
        let (new_text, clipped_new) = clip_text(&neutralize_text(new), share);
        budget = budget.saturating_sub(old_text.len() + new_text.len());
        truncated |= clipped_old || clipped_new;
        let old_n = old_text.lines().count() as u64;
        let new_n = new_text.lines().count() as u64;
        let mut lines = Vec::new();
        lines.extend(old_text.lines().map(|l| format!("-{l}")));
        lines.extend(new_text.lines().map(|l| format!("+{l}")));
        removed += old_n;
        added += new_n;
        hunks.push(DiffHunk {
            old_start: 1,
            old_lines: old_n,
            new_start: 1,
            new_lines: new_n,
            lines,
        });
    }
    ContentBlock::DiffBlock(DiffBlock {
        kind: LitDiff,
        path,
        change: DiffBlockChange::Modify,
        language: None,
        added,
        removed,
        binary: false,
        hunks,
        truncated,
        full_media: None,
    })
}
