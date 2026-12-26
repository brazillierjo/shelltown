//! Shelltown's local database.
//!
//! SQLite, permissions 0600, hardened against a booby-trapped database (F37): `trusted_schema=OFF`, defensive flag, triggers and
//! views disabled, schema compared to the expected one. A suspect database is set aside, never erased. The database holds nothing
//! that the transcripts do not already hold, and detected secrets are masked before writing and before the index.
//!
//! This file holds the public types. The `Store` methods are spread by what they keep: `open` (opening, hardening, quarantine,
//! the `meta` table, the read-only `Reader`), `migrations` (the schema, in order), `messages` (a conversation and its pages),
//! `search`, `sessions` (with handovers and visibility), `projects` (and their rooms), `journal` (chained), `cursors` (where
//! each transcript was read up to) and `records` (settings, media, pending sends, idempotency, counters).
mod cursors;
mod journal;
mod messages;
mod migrations;
mod open;
mod projects;
mod records;
mod search;
mod sessions;

use rusqlite::Connection;
use shelltown_core::protocol::*;
use std::path::PathBuf;

pub use migrations::MIGRATIONS;

/// Name of the database file.
pub const DB_NAME: &str = "shelltown.db";

/// One handover: work the person passed from a conversation to the other agent's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverRow {
    pub from_id: String,
    pub to_id: String,
    pub at: u64,
    /// `claude` or `codex`.
    pub from_agent: String,
    pub to_agent: String,
    /// Titles when the handover was made.
    pub from_title: Option<String>,
    pub to_title: Option<String>,
}

/// Database error. The message contains no conversation content.
#[derive(Debug)]
pub enum StoreError {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    /// The data folder is not safe (link, other owner).
    UnsafeDir,
    /// Unreadable or forged cursor.
    BadCursor,
    NotFound,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Sql(e) => write!(f, "database: {e}"),
            StoreError::Io(e) => write!(f, "file: {e}"),
            StoreError::UnsafeDir => write!(f, "unsafe data folder"),
            StoreError::BadCursor => write!(f, "unreadable cursor"),
            StoreError::NotFound => write!(f, "unknown"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sql(e)
    }
}
impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Journal line.
#[derive(Debug, Clone)]
pub struct JournalEntry<'a> {
    pub at: u64,
    pub kind: &'a str,
    pub code: &'a str,
    pub session_id: Option<&'a str>,
    /// Short text, without conversation content. Masked as well, out of caution.
    pub detail: &'a str,
}

/// Request for a page of messages.
#[derive(Debug, Clone, Default)]
pub struct PageRequest {
    pub session_id: String,
    pub subagent: Option<String>,
    pub cursor: Option<String>,
    /// True: towards the most recent. False: towards the oldest.
    pub newer: bool,
    pub around: Option<String>,
    pub limit: u64,
    /// The page is also cut at this size. At least one message passes.
    pub max_bytes: usize,
}

impl PageRequest {
    /// The end of the conversation.
    pub fn last(session_id: &str, limit: u64) -> PageRequest {
        PageRequest {
            session_id: session_id.to_string(),
            limit,
            max_bytes: usize::MAX,
            ..PageRequest::default()
        }
    }
}

/// Page of messages, by increasing `ordinal`.
#[derive(Debug, Clone)]
pub struct PageResult {
    pub messages: Vec<Message>,
    pub older_cursor: Option<String>,
    pub newer_cursor: Option<String>,
    pub total: u64,
    pub head_rev: u64,
}

/// Messages modified since a `rev`.
#[derive(Debug, Clone)]
pub struct Changes {
    pub messages: Vec<Message>,
    pub resync_required: bool,
    pub head_rev: u64,
}

/// Full-text search.
#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    pub query: String,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    /// Empty: all kinds.
    pub kinds: Vec<SearchHitKind>,
    pub cursor: Option<String>,
    pub limit: u64,
}

impl SearchRequest {
    pub fn text(query: &str) -> SearchRequest {
        SearchRequest {
            query: query.to_string(),
            limit: 20,
            ..SearchRequest::default()
        }
    }

    fn wants(&self, kind: SearchHitKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }
}

/// Result of a search.
#[derive(Debug, Clone)]
pub struct SearchOutcome {
    pub hits: Vec<SearchHit>,
    pub next_cursor: Option<String>,
}

/// Room and its presence in the world. An empty room stays in the database: it keeps its slot.
#[derive(Debug, Clone)]
pub struct RoomRow {
    pub room: Room,
    pub visible: bool,
}

/// Project and its root. The root stays on the engine side.
#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub project: Project,
    pub root: Option<String>,
}

/// What the sessions of a project (it has at least one) say about it, without reading their content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectUsage {
    /// Its sessions that are not hidden.
    pub shown: u64,
    /// Last activity of a session that is not hidden (last signal, end or start).
    pub last_used: Option<u64>,
}

/// Read cursor of a transcript, written in the same transaction as its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    /// UUID of the session, or `uuid:agent` for a subagent. Never a path.
    pub key: String,
    pub session_id: String,
    pub offset: u64,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    /// When the cursor was written (ms), not the file's own modification time: the visibility rule reads it as "last read at".
    pub mtime: u64,
    pub state: String,
}

/// Setting.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingRow {
    pub scope: String,
    pub principal: String,
    pub key: String,
    pub value: serde_json::Value,
}

/// Media.
#[derive(Debug, Clone)]
pub struct MediaRow {
    pub media: MediaRef,
    pub session_id: String,
    pub bytes: Option<Vec<u8>>,
    /// File name relative to the session folder, never a path.
    pub file: Option<String>,
}

/// Session kept in the database.
#[derive(Debug, Clone)]
pub struct SessionRow {
    pub session: Session,
    pub provider_id: Option<String>,
    pub title_is_custom: bool,
}

/// A session as seen for deciding its visibility.
#[derive(Debug, Clone)]
pub struct VisibilityRow {
    pub id: String,
    pub provider_id: String,
    pub source: String,
    pub hidden: bool,
    pub title: Option<String>,
    pub title_is_custom: bool,
    /// `provider.entry` : `sdk`, `print`, `interactive`…
    pub entry: Option<String>,
    pub entrypoint: Option<String>,
    pub cwd: Option<String>,
    pub first_prompt: Option<String>,
    /// When Shelltown last read the transcript (ms): a listing of the disk made after it, without it, means it was deleted.
    pub transcript_read_at: Option<u64>,
}

/// Page of sessions.
#[derive(Debug, Clone)]
pub struct SessionPage {
    pub sessions: Vec<Session>,
    pub next_cursor: Option<String>,
    pub total: Option<u64>,
}

/// A `u64` as SQLite keeps it (signed): clamped to `i64::MAX`.
fn to_i64(v: u64) -> i64 {
    v.min(i64::MAX as u64) as i64
}

/// A SQLite integer read back: a negative value reads as 0.
fn to_u64(v: i64) -> u64 {
    v.max(0) as u64
}

/// Local database, write side. A single instance, on the engine thread.
pub struct Store {
    conn: Connection,
    quarantined: Option<PathBuf>,
    stream_id: String,
    project_salt: String,
    seq_ceiling: u64,
}

/// Read connection, for heavy queries off the engine thread. It cannot write.
pub struct Reader {
    conn: Connection,
}
