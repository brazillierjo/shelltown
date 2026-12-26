//! Tolerant reader of Claude Code `.jsonl` transcripts.
//!
//! Internal format, liable to change: anything not understood is counted and ignored, nothing breaks, and the
//! content stays hostile from start to finish. Reading is incremental by offset: a file is never read again,
//! unless it was truncated or replaced. A partial line at the end of the file waits for its end.
//!
//! Parts: `tail` reads a growing file line by line, `timestamp` reads the dates, `masking` hides secrets before the
//! database. The `Aggregator`, declared here, turns lines into messages and events: `aggregator` holds its core and the
//! dispatch of a line by its `type`, then one part per kind of content: `system`, `user` (with `images`), `assistant`,
//! `tool_calls`; `clamp` keeps a message under its size bound.
mod aggregator;
mod assistant;
mod clamp;
mod images;
mod masking;
mod system;
mod tail;
mod timestamp;
mod tool_calls;
mod user;

use crate::label::Label;
use crate::neutralize::neutralize_line;
use crate::protocol::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, VecDeque};

pub use crate::derive::TurnEvidence;
pub use clamp::{clamp_message, MAX_MESSAGE_BYTES};
pub use images::sniff_image;
pub use masking::{mask_message, search_text};
pub use tail::{ReadOutcome, TailReader, TailStats, MAX_LINE_BYTES};
pub use timestamp::parse_timestamp_ms;
pub use tool_calls::MAX_TOOL_TEXT;

/// Text of a message kept in the database.
const MAX_TEXT: usize = 128 * 1024;

/// Parameters of a reader.
#[derive(Debug, Clone, Default)]
pub struct AggConfig {
    /// Shelltown's `Session.id`.
    pub session_id: String,
    /// Validated UUID of the source. Used for stable message identifiers.
    pub provider_session: String,
    pub subagent_id: Option<String>,
    /// Project root, to make cited paths relative. Stays on the engine side.
    pub project_root: Option<String>,
    /// Home folder, replaced by `~` in the summaries.
    pub home: String,
    /// False in counting mode: no text is kept, only the signals come out.
    pub keep_content: bool,
}

/// Open tool, kept in the persisted state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenToolState {
    pub message_id: String,
    pub name: String,
    pub started_at: u64,
    #[serde(default)]
    pub summary: Option<String>,
}

/// State persisted with the cursor, in the same transaction as the messages.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AggState {
    pub next_ordinal: u64,
    pub open_tools: BTreeMap<String, OpenToolState>,
    #[serde(default)]
    pub turns: u64,
    #[serde(default)]
    pub messages: u64,
    #[serde(default)]
    pub entrypoint: Option<String>,
    #[serde(default)]
    pub last_line_at: Option<u64>,
    #[serde(default)]
    pub two_writers: bool,
    /// Shelltown drives this conversation now (a takeover, decision 0025): its own process writes another `entrypoint`, which is
    /// expected, so it is neither a second writer nor the application the conversation began in.
    #[serde(default)]
    pub driven_here: bool,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<String>,
    /// Recent identifiers, to deduplicate `usage` without reading the database.
    #[serde(default)]
    pub recent_ids: VecDeque<String>,
    #[serde(default)]
    pub duration_ms: u64,
    /// Start of the first message typed by a person, neutralized: serves as the title when there is no other.
    #[serde(default)]
    pub first_prompt: Option<String>,
}

/// Read of an already-written message, to add a block or a result to it.
pub trait MessageLookup {
    fn load(&mut self, id: &str) -> Option<Message>;
}

/// Outcome of a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOutcome {
    Done,
    Failed,
    Denied,
    Interrupted,
}

/// Start of a tool.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolOpen {
    pub at: u64,
    pub tool_use_id: String,
    pub name: String,
    pub summary: Option<String>,
    pub subagent: Option<String>,
}

/// End of a tool.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolClose {
    pub at: u64,
    pub tool_use_id: String,
    pub name: String,
    pub outcome: ToolOutcome,
}

/// Fact drawn from a transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptEvent {
    TurnStarted {
        at: u64,
        origin: MessageOrigin,
        activity: Option<String>,
    },
    ToolOpened(ToolOpen),
    ToolClosed(ToolClose),
    TurnEnded {
        at: u64,
        evidence: TurnEvidence,
    },
    Interrupted {
        at: u64,
    },
    ApiError {
        at: u64,
    },
    ApiRetry {
        at: u64,
    },
    /// Counted only once per `message.id`.
    Usage {
        at: u64,
        model: Option<String>,
        usage: TokenUsage,
        context_tokens: u64,
    },
    Cost {
        at: u64,
        usd: f64,
        lines_added: Option<u64>,
        lines_removed: Option<u64>,
        duration_ms: Option<u64>,
    },
    Title {
        text: String,
        custom: bool,
    },
    PermissionMode(PermissionMode),
    Branch(String),
    Cwd(String),
    TwoWriters,
    Compacted {
        at: u64,
    },
    SubagentSpawned {
        at: u64,
        tool_use_id: String,
        description: Option<String>,
        agent_type: Option<String>,
        background: bool,
    },
    TaskNotification {
        at: u64,
        task_id: String,
        status: String,
        summary: Option<String>,
    },
    FileTouched(String),
    Todos(Vec<(String, String)>),
    /// Inline image, type checked from its content.
    MediaInline {
        media: MediaRef,
        bytes: Vec<u8>,
    },
    /// Full output kept by the session: a plain file name, to look up in the session folder.
    PersistedOutput {
        media: MediaRef,
        file_name: String,
        size: Option<u64>,
    },
}

/// What a series of lines produced.
#[derive(Debug, Default)]
pub struct Batch {
    pub messages: Vec<Message>,
    pub events: Vec<TranscriptEvent>,
    pub lines_parsed: u64,
    pub lines_ignored: u64,
    pub lines_broken: u64,
}

/// Turns lines into messages and signals. Writes nothing: the engine persists.
pub struct Aggregator {
    cfg: AggConfig,
    state: AggState,
    batch: Batch,
}

/// A path as a client sees it: relative to the project when it is inside it, otherwise the last two segments.
/// Never an absolute path.
pub fn path_ref(raw: &str, project_root: Option<&str>) -> PathRef {
    let clean = neutralize_line(raw, 400);
    if let Some(root) = project_root {
        // At a folder boundary: `/proj-x/a.md` is not inside `/proj`.
        if let Some(rest) = clean
            .strip_prefix(root)
            .filter(|rest| root.ends_with('/') || rest.is_empty() || rest.starts_with('/'))
        {
            let rest = rest.trim_start_matches('/');
            if !rest.is_empty() {
                return PathRef {
                    display: rest.to_string(),
                    scope: PathRefScope::Project,
                    ref_: None,
                };
            }
        }
    }
    if !clean.starts_with('/') && !clean.contains("..") {
        return PathRef {
            display: clean,
            scope: PathRefScope::Project,
            ref_: None,
        };
    }
    let segments: Vec<&str> = clean
        .rsplit('/')
        .filter(|s| !s.is_empty())
        .take(2)
        .collect();
    let tail: Vec<&str> = segments.into_iter().rev().collect();
    PathRef {
        display: format!("…/{}", tail.join("/")),
        scope: PathRefScope::External,
        ref_: None,
    }
}

fn str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn u64_field(obj: &Map<String, Value>, key: &str) -> Option<u64> {
    obj.get(key).and_then(Value::as_u64)
}

fn clip_text(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

fn first_line(text: &str, max: usize) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let clean = neutralize_line(line, max);
    (!clean.is_empty()).then_some(clean)
}

fn tag_content<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(&text[start..end])
}

/// A block of a type this reader does not know, from the person or the model: shown as such, with its type.
fn unsupported_block(source_type: &str) -> Block {
    Block::UnsupportedBlock(UnsupportedBlock {
        kind: LitUnsupported,
        source_type: Some(neutralize_line(source_type, 80)),
        label: Label::new("block.unsupported"),
    })
}

#[cfg(test)]
mod path_ref_tests {
    use super::*;

    #[test]
    fn a_path_is_inside_the_project_only_at_a_folder_boundary() {
        let inside = path_ref("/w/proj/docs/a.md", Some("/w/proj"));
        assert_eq!(
            (inside.display.as_str(), inside.scope),
            ("docs/a.md", PathRefScope::Project)
        );
        let slash = path_ref("/w/proj/docs/a.md", Some("/w/proj/"));
        assert_eq!(slash.display, "docs/a.md");
        let sibling = path_ref("/w/proj-x/a.md", Some("/w/proj"));
        assert_ne!(
            sibling.scope,
            PathRefScope::Project,
            "a sibling folder is not the project"
        );
        assert!(!sibling.display.starts_with('-'));
    }
}
