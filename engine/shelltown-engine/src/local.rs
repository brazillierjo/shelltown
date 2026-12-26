//! Claude-local adapter, read-only.
//!
//! Sources: `~/.claude/sessions/<pid>.json` (fast, through file events), `claude agents --json --all` (reference, rarely,
//! absence tolerated), transcripts read by offset, subagents. Everything in it is hostile: no path read from a file is
//! opened, paths are rebuilt from the root and a strict UUID (F24). No call to a model.
//!
//! This root holds the adapter's state and what its parts share:
//! * `startup` opens and watches the folders of `~/.claude`; `events` leads a watch event or the clock to the right part;
//! * `session_files` reads `sessions/` (one file per live `claude`) and follows the processes they name;
//! * `sessions` binds each conversation to a Shelltown session, and says what Shelltown may do with it;
//! * `transcripts` finds and opens each conversation's transcript, `reading` turns its lines into messages, and
//!   `transcript_events` applies what they say to the session;
//! * `subagents` follows a session's subagents, `agents` reads `claude agents`, `claude_bin` finds `claude` and checks its
//!   signature, `history` indexes past transcripts in the background;
//! * `desktop` follows what Claude Desktop shows, `place` finds a session's room (its project), and `codexwatch` (with
//!   `codexdaemon`) observes Codex threads.
mod agents;
mod claude_bin;
mod codexdaemon;
pub(crate) mod codexwatch;
mod desktop;
mod events;
mod history;
mod place;
mod reading;
mod session_files;
mod sessions;
mod startup;
mod subagents;
mod transcript_events;
mod transcripts;
pub(crate) use claude_bin::{claude_signature_ok, file_id, runnable, still_verified, FileId};
pub(crate) use sessions::{local_capabilities, takeover_possible};
pub(crate) use subagents::{end_if_at_work, is_at_work};

use crate::args::Options;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
// `place` names `SessionFile` through this root.
use shelltown_core::sessionfile::{EntryKind, ProcStatus, SessionFile};
use shelltown_core::transcript::{AggState, Aggregator, MessageLookup, TailReader};
use shelltown_store::Store;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::path::PathBuf;
use std::time::Duration;

/// What one read of a transcript takes at most: the rest waits for the next slice.
const SLICE_BYTES: usize = 256 * 1024;
/// Wait for a read of `~/.claude` requested by an event, before coming back to it later.
const FILE_WAIT: Duration = Duration::from_millis(250);
/// A read of `~/.claude` that did not respond in time is tried again after this long.
const CLAUDE_RETRY_MS: u64 = 2_000;

/// What a kqueue token designates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `~/.claude`, or its nearest existing parent, as long as `sessions/` or `projects/` are missing.
    ParentDir,
    SessionsDir,
    ProjectsRoot,
    ProjectDir,
    SessionFile(i32),
    ProcExit(i32),
    Transcript(String),
    SubagentsDir(String),
    /// The Claude Desktop index (folders and files).
    Desktop,
    /// The Codex files (`~/.codex`): thread folders, recent threads, index.
    Codex,
    /// A memory folder of Claude Code (`projects/<dir>/memory`).
    MemoryDir,
}

/// A `claude` process, named by its file in `sessions/`.
struct Proc {
    session_id: String,
    uuid: String,
    file: Option<File>,
    token: Option<u64>,
    /// The process is alive, according to kqueue and its start time.
    alive: bool,
    file_gone: bool,
    entry: EntryKind,
    fingerprint: (u64, i64, u64),
    last_status: Option<ProcStatus>,
}

/// Read in progress of a transcript.
struct Tail {
    key: String,
    session_id: String,
    uuid: String,
    subagent: Option<String>,
    file: File,
    path: PathBuf,
    reader: TailReader,
    agg: Aggregator,
    token: u64,
    live: bool,
    seen_size: u64,
    counted_read: u64,
}

/// A transcript that is not there yet: its session waits for it (`check_pending`).
struct Pending {
    session_id: String,
    cwd: Option<String>,
    state: Option<AggState>,
}

/// A past transcript being indexed, a slice at a time (`history`).
struct HistoryJob {
    uuid: String,
    session: Session,
    title_is_custom: bool,
    file: File,
    reader: TailReader,
    agg: Aggregator,
    seen_project: bool,
}

/// State of the adapter.
pub struct LocalState {
    pub by_provider: HashMap<String, String>,
    procs: HashMap<i32, Proc>,
    session_proc: HashMap<String, i32>,
    tails: HashMap<String, Tail>,
    backlog: VecDeque<String>,
    next_backlog_at: u64,
    pending: HashMap<String, Pending>,
    pub targets: HashMap<u64, Target>,
    next_token: u64,
    sessions_dir: Option<File>,
    projects_dir: Option<File>,
    project_dirs: HashMap<PathBuf, File>,
    subagent_dirs: HashMap<PathBuf, (String, File)>,
    /// Sessions whose `subagents/` folder does not exist yet.
    awaiting_subagents: HashSet<String>,
    known_subagents: HashSet<String>,
    parent_watch: Option<(PathBuf, File)>,
    sessions_path: PathBuf,
    projects_path: PathBuf,
    uid: u32,
    next_agents_at: u64,
    last_agents_at: u64,
    agents_running: bool,
    agents_seen: HashSet<String>,
    /// The last readable list of `claude agents`: (session identifier, pid) and when it was read. A takeover trusts it only when fresh.
    agents_listed: Vec<(String, Option<i32>)>,
    agents_listed_at: u64,
    agents_ok_once: bool,
    /// File whose signature was verified: (path, device, inode, mtime, size). Another file at the same path (replaced,
    /// another `claude` resolved) is verified again.
    pub claude_verified: Option<FileId>,
    /// File whose signature check failed: never run, and Settings says why. Another file is checked again.
    pub claude_refused: Option<FileId>,
    history_queue: VecDeque<(String, PathBuf)>,
    history_job: Option<HistoryJob>,
    next_history_at: u64,
    next_history_scan: u64,
    pub indexing: bool,
    started: bool,
    place: place::PlaceState,
    desktop: desktop::DesktopState,
    codexw: codexwatch::CodexWatchState,
    /// A scan of `sessions/` is in progress on a dedicated thread; another is requested as soon as it hands back control.
    scan_inflight: bool,
    scan_again: bool,
    /// A read of `~/.claude` did not complete within its delay: we come back to it at this time.
    retry_at: u64,
    /// `~/.claude` is a folder, according to the last probe (made on a dedicated thread).
    home_exists: Option<bool>,
    history_listing: bool,
    /// Sessions whose subagents are being scanned on a dedicated thread, and those to rescan afterwards.
    subscan_inflight: HashSet<String>,
    subscan_again: HashSet<String>,
}

/// A message of Shelltown's own in a conversation (a notice that is not in the transcript): role `system`, one `notice` block.
pub(crate) fn system_notice(
    session_id: &str,
    id: String,
    ordinal: u64,
    rev: u64,
    now: u64,
    code: &str,
) -> Message {
    system_notice_label(session_id, id, ordinal, rev, now, Label::new(code))
}

/// The same with a label that has parameters.
pub(crate) fn system_notice_label(
    session_id: &str,
    id: String,
    ordinal: u64,
    rev: u64,
    now: u64,
    label: Label,
) -> Message {
    Message {
        id,
        session_id: session_id.to_string(),
        rev,
        ordinal,
        role: MessageRole::System,
        origin: MessageOrigin::Unknown,
        author: MessageAuthor {
            kind: MessageAuthorKind::System,
            principal_id: None,
            label: None,
        },
        subagent_id: None,
        created_at: now,
        completed_at: Some(now),
        status: MessageStatus::Complete,
        delivery: None,
        model: None,
        usage: None,
        redactions: 0,
        blocks: vec![Block::NoticeBlock(NoticeBlock {
            kind: LitNotice,
            level: NoticeBlockLevel::Info,
            label,
        })],
    }
}

/// How a session runs (interactive, the daemon's `--bg`, a script's `-p`, the SDK), as the protocol says it.
fn entry_kind(entry: EntryKind) -> ProviderRefEntry {
    match entry {
        EntryKind::Interactive => ProviderRefEntry::Interactive,
        EntryKind::Background => ProviderRefEntry::Background,
        EntryKind::Print => ProviderRefEntry::Print,
        EntryKind::Sdk => ProviderRefEntry::Sdk,
        EntryKind::Unknown => ProviderRefEntry::Unknown,
    }
}

/// A Claude model's identifier as people read it (`None` for anything else).
fn model_label(id: &str) -> Option<String> {
    // `claude-haiku-4-5-20251001` becomes `Haiku 4.5`.
    let rest = id.strip_prefix("claude-")?;
    let mut parts = rest.split('-');
    let family = parts.next()?;
    let major = parts
        .next()
        .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 2)?;
    let minor = parts
        .next()
        .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 2);
    let mut chars = family.chars();
    let name: String = chars.next()?.to_uppercase().chain(chars).collect();
    Some(match minor {
        Some(minor) => format!("{name} {major}.{minor}"),
        None => format!("{name} {major}"),
    })
}

/// The messages already stored, read again by a transcript's aggregator to add a block or a result to one.
struct StoreLookup<'a>(&'a Store);
impl MessageLookup for StoreLookup<'_> {
    fn load(&mut self, id: &str) -> Option<Message> {
        self.0.message(id).ok().flatten()
    }
}

impl LocalState {
    /// The next place in a transcript Shelltown reads, for a line of its own (a notice): the lines that follow come after it.
    pub(crate) fn reserve_ordinal(&mut self, uuid: &str) -> Option<u64> {
        self.tails.get_mut(uuid).map(|t| t.agg.reserve_ordinal())
    }

    pub fn new(o: &Options) -> LocalState {
        LocalState {
            by_provider: HashMap::new(),
            procs: HashMap::new(),
            session_proc: HashMap::new(),
            tails: HashMap::new(),
            backlog: VecDeque::new(),
            next_backlog_at: 0,
            pending: HashMap::new(),
            targets: HashMap::new(),
            next_token: 1,
            sessions_dir: None,
            projects_dir: None,
            project_dirs: HashMap::new(),
            subagent_dirs: HashMap::new(),
            awaiting_subagents: HashSet::new(),
            known_subagents: HashSet::new(),
            parent_watch: None,
            sessions_path: o.claude_home.join("sessions"),
            projects_path: o.claude_home.join("projects"),
            uid: unsafe { libc::getuid() },
            next_agents_at: 0,
            last_agents_at: 0,
            agents_running: false,
            agents_seen: HashSet::new(),
            agents_listed: Vec::new(),
            agents_listed_at: 0,
            agents_ok_once: false,
            claude_verified: None,
            claude_refused: None,
            history_queue: VecDeque::new(),
            history_job: None,
            next_history_at: 0,
            next_history_scan: 0,
            indexing: false,
            started: false,
            place: place::PlaceState::default(),
            desktop: desktop::DesktopState::default(),
            codexw: codexwatch::CodexWatchState::default(),
            scan_inflight: false,
            scan_again: false,
            retry_at: 0,
            home_exists: None,
            history_listing: false,
            subscan_inflight: HashSet::new(),
            subscan_again: HashSet::new(),
        }
    }

    pub fn new_token(&mut self, target: Target) -> u64 {
        let token = self.next_token;
        self.next_token += 1;
        self.targets.insert(token, target);
        token
    }

    pub fn proc_alive(&self, session_id: &str) -> bool {
        self.session_proc
            .get(session_id)
            .and_then(|pid| self.procs.get(pid))
            .is_some_and(|p| p.alive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_label_is_readable_or_absent() {
        assert_eq!(
            model_label("claude-haiku-4-5-20251001").as_deref(),
            Some("Haiku 4.5")
        );
        assert_eq!(model_label("claude-opus-5-5").as_deref(), Some("Opus 5.5"));
        assert_eq!(
            model_label("claude-sonnet-4-20250514").as_deref(),
            Some("Sonnet 4")
        );
        assert_eq!(model_label("autre"), None);
        assert_eq!(model_label("<synthetic>"), None);
    }
}
