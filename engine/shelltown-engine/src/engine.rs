//! Engine core: event loop, single model, numbered stream, merging and back-pressure.
//!
//! Everything runs on a single thread (tokio's current-thread runtime): no lock, no race. The heavy search requests, the
//! reads of paths that may stay pending (`guard.rs`) and every process a request waits for (`runs.rs`) go to other threads,
//! and come back through a channel.
//!
//! This file holds the engine's types and the helpers its parts share; the behaviour is in the parts:
//! - `startup`: the engine built, and the world restored from the database;
//! - `connections`: the client channel's connections, from accepted to closed;
//! - `real`: the real sources started, and what only the native host may say;
//! - `event_loop`: the loop, and the dispatch of what reaches it;
//! - `deadlines`: when the loop wakes next, and what is due then;
//! - `stream`: the numbered stream, its back-pressure, resumes and snapshots;
//! - `merging`: changes merged per window before they go out, sessions saved in batches;
//! - `rooms`: where a room goes in the office, when it shows and hides;
//! - `sessions`: a session in the world, from its facts to the archives;
//! - `diagnostics`: the journal, and what the engine reports about itself.
mod connections;
mod deadlines;
mod diagnostics;
mod event_loop;
mod merging;
mod real;
mod rooms;
mod sessions;
mod startup;
mod stream;

pub(crate) use sessions::capabilities_for;

use crate::args::Options;
use crate::conn::{ConnId, Inbound, Outbox};
use crate::demo::DemoRun;
use crate::local::LocalState;
use crate::settings::SettingsState;
use crate::terminal::TerminalState;
use crate::watcher::Watcher;
use serde::Serialize;
use serde_json::{Map, Value};
use shelltown_core::derive::Facts;
use shelltown_core::label::{self, Locale};
use shelltown_core::protocol::*;
use shelltown_store::{SearchOutcome, SearchRequest, Store};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Instant;
use tokio::sync::mpsc;

pub const ROOM_PAUSE: &str = "rom_pause";
pub const ROOM_HOTDESKS: &str = "rom_hotdesks";
pub const PRINCIPAL: &str = "prn_local";

/// Limits announced by `welcome.limits`.
pub const MAX_FRAME_BYTES: u64 = 8 * 1024 * 1024;
/// A request line: any message within `MAX_SEND_BYTES` fits, however JSON escapes it (at worst six bytes for one, `\u0001`),
/// with room for the rest of the request.
pub const MAX_REQUEST_BYTES: u64 = 7 * 1024 * 1024;
pub const MAX_SEND_BYTES: u64 = 1024 * 1024;
pub const MAX_MESSAGE_BYTES: u64 = shelltown_core::transcript::MAX_MESSAGE_BYTES as u64;
pub const PAGE_MAX: u64 = 200;
pub const MEDIA_CHUNK: u64 = 512 * 1024;
pub const MEDIA_MAX: u64 = 64 * 1024 * 1024;
pub const REQUESTS_PER_SECOND: u64 = 200;
pub const ALLOWED_MIMES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "application/pdf",
    "text/plain",
];

/// Refused frames in a row before the connection is closed.
pub const BAD_FRAMES_LIMIT: u32 = 16;

/// Where a connection comes from. Rights come from here, never from `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    ClientFd,
    Host,
    Notch,
    #[cfg(feature = "dev-ws")]
    DevWs,
}

impl Transport {
    fn scopes(self) -> Vec<Scope> {
        match self {
            Transport::Host => vec![Scope::Local],
            Transport::ClientFd => ALL_SCOPES.to_vec(),
            // The helper sends no request of its own on the client channel (questions are answered in the CLI's dialog).
            Transport::Notch => vec![Scope::Read, Scope::Local],
            #[cfg(feature = "dev-ws")]
            Transport::DevWs => ALL_SCOPES
                .iter()
                .copied()
                .filter(|s| *s != Scope::Local)
                .collect(),
        }
    }
}

/// A connection on the client channel.
pub struct Conn {
    pub id: ConnId,
    pub wire_id: String,
    pub transport: Transport,
    pub outbox: Rc<Outbox>,
    pub ready: bool,
    pub locale: Locale,
    pub scopes: Vec<Scope>,
    pub client_kind: String,
    pub subscriptions: HashSet<String>,
    /// Sessions whose raw journal this connection has opened (`journal.subscribe`).
    pub journal: HashSet<String>,
    pub hidden: bool,
    /// Queue overflowed: nothing is queued any more until the snapshot has gone out.
    pub stalled: bool,
    pub sent_seq: u64,
    pub bad_frames: u32,
    pub tokens: f64,
    pub tokens_at: u64,
}

/// Who receives an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    All,
    Subscribers(String),
    /// Connections that have opened this session's raw journal.
    Journal(String),
    Principal {
        except: Option<ConnId>,
    },
    Only(ConnId),
}

/// The same frame, per language. Without language-dependent text, a single string serves all of them. Only the languages of
/// the open connections are rendered (`sync_locales`): any other falls back to English.
#[derive(Debug, Clone)]
pub struct Frames {
    texts: [Option<Rc<str>>; Locale::ALL.len()],
}

impl Frames {
    fn for_locale(&self, locale: Locale) -> &Rc<str> {
        self.texts[locale.index()]
            .as_ref()
            .or(self.texts[Locale::En.index()].as_ref())
            .or_else(|| self.texts.iter().flatten().next())
            .expect("a frame has at least one text")
    }

    /// The frame's text when nothing in it depends on the language (heartbeat).
    fn any(&self) -> &Rc<str> {
        self.for_locale(Locale::En)
    }

    fn from_fn(mut render: impl FnMut(Locale) -> Rc<str>) -> Frames {
        let mut texts: [Option<Rc<str>>; Locale::ALL.len()] = Default::default();
        for locale in active_locales() {
            texts[locale.index()] = Some(render(locale));
        }
        Frames { texts }
    }
}

thread_local! {
    /// Languages of the open connections, as a bit mask (`Locale::index`). All set until the engine has said otherwise.
    static ACTIVE: Cell<u8> = const { Cell::new(0xFF) };
}

/// Languages to render: those of the open connections, and always English, the fallback.
fn active_locales() -> Vec<Locale> {
    let mask = ACTIVE.with(Cell::get);
    Locale::ALL
        .into_iter()
        .filter(|l| *l == Locale::En || mask & (1 << l.index()) != 0)
        .collect()
}

/// Event kept for resuming. A message is only kept there if it is not in the database.
struct RingEntry {
    seq: u64,
    audience: Audience,
    frames: Option<Frames>,
}

/// Renders a value in each useful language. If nothing depends on it, a single string is kept.
pub fn render_both<T: Serialize>(value: &T) -> Frames {
    let (en, dependent) = label::with_locale(Locale::En, || serde_json::to_string(value));
    let en: Rc<str> = Rc::from(en.unwrap_or_default());
    if dependent {
        Frames::from_fn(|locale| {
            if locale == Locale::En {
                return en.clone();
            }
            let (text, _) = label::with_locale(locale, || serde_json::to_string(value));
            Rc::from(text.unwrap_or_default())
        })
    } else {
        let mut texts: [Option<Rc<str>>; Locale::ALL.len()] = Default::default();
        texts[Locale::En.index()] = Some(en);
        Frames { texts }
    }
}

#[derive(Serialize)]
struct EventEnvelope<'a, T> {
    #[serde(rename = "type")]
    kind: &'static str,
    seq: u64,
    at: u64,
    event: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor: Option<&'a Actor>,
    data: &'a T,
}

#[derive(Serialize)]
struct StreamEnvelope<'a, T> {
    #[serde(rename = "type")]
    kind: &'static str,
    stream: &'a str,
    data: &'a T,
}

#[derive(Serialize)]
struct Tagged<'a, T> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(flatten)]
    body: &'a T,
}

/// Live session in the world.
pub struct SessionEntry {
    pub session: Session,
    pub provider_id: Option<String>,
    pub title_is_custom: bool,
    pub facts: Facts,
    pub last_sent: Map<String, Value>,
    pub demo: bool,
    pub dirty: bool,
    /// Current folder, engine side only.
    pub cwd: Option<String>,
    pub todos: Vec<(String, String)>,
    pub listed_in_agents: bool,
    pub stopped_at: Option<u64>,
    pub lost_at: Option<u64>,
    /// The `claude` that Shelltown drives is running (sessions launched by the app).
    pub driver_alive: bool,
    /// A conversation Shelltown drove whose process ended with the app (or the engine): it stays in the list, stopped, until the
    /// person archives it or it runs again. Never filed on its own: a relaunch loses no conversation (issue #142).
    pub ended_with_app: bool,
}

/// What a recount does to a room it finds empty (the break room excepted, which always stays).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Emptied {
    /// At startup: hidden at once and nothing announced; nobody walks out of it.
    Hide,
    /// Its last conversation went to the archives (the person's gesture or the automatic filing): nobody comes back to it, so it
    /// goes at once (`room.removed`). The page keeps it drawn while that conversation's character walks out of it.
    Close,
    /// Its last conversation moved to another room: it stays `room_linger_ms`, then goes (`archive_due`).
    Linger,
}

/// Room, visible or not.
pub struct RoomEntry {
    pub room: Room,
    pub visible: bool,
    pub demo: bool,
    pub empty_since: Option<u64>,
}

/// Known project.
pub struct ProjectEntry {
    pub project: Project,
    pub root: Option<String>,
    pub demo: bool,
    pub worktrees: BTreeSet<String>,
    /// Its folder is usable, as read on a dedicated thread; `None` until read (`projects.rs`).
    pub exists: Option<bool>,
    /// When the person chose this folder in this run ("Choose another folder…").
    pub chosen: Option<u64>,
}

impl ProjectEntry {
    /// A real project (the demo's are made apart).
    pub fn new(project: Project, root: Option<String>) -> ProjectEntry {
        ProjectEntry {
            project,
            root,
            demo: false,
            worktrees: BTreeSet::new(),
            exists: None,
            chosen: None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Window {
    open_until: u64,
    dirty: bool,
}

/// Entry of the tool bar.
pub struct ToolEntry {
    pub stat: ToolStat,
    pub demo: bool,
    pub active: BTreeMap<String, u64>,
    pub recent: BTreeSet<String>,
}

/// Internal counters (`diag.stats`).
#[derive(Debug, Default)]
pub struct Stats {
    pub emitted: u64,
    pub coalesced: u64,
    pub resets: u64,
    pub files_watched: u64,
    pub bytes_read: u64,
    pub bytes_appended: u64,
    pub full_rereads: u64,
    pub lines_parsed: u64,
    pub lines_ignored: u64,
    pub lines_broken: u64,
    pub longest_line: u64,
    pub agent_list_calls: u64,
}

/// What comes back from another thread.
pub enum Internal {
    AgentList {
        stdout: Option<Vec<u8>>,
        ok: bool,
    },
    SearchDone {
        conn: ConnId,
        id: String,
        outcome: Result<SearchOutcome, String>,
    },
    /// `decision.*`, `gesture.*` or `surface.*` line to write to the native helper, through its connection's queue.
    DecisionOut(String),
    /// Output or end of a CLI hosted in a pseudo-terminal (decision 0030).
    Pty {
        sid: String,
        generation: u64,
        event: crate::pty::PtyEvent,
    },
    /// End of a native gesture.
    Gesture {
        id: String,
        outcome: crate::decisions::GestureOutcome,
    },
    ProtectionDone(crate::decisions::GestureOutcome),
    Notice(crate::decisions::Notice),
    /// A button of the notch asks for a session's window (`surface.openSession`, `surface.openTerminal`).
    OpenSession(String),
    Observe {
        event: String,
        payload: Value,
    },
    /// A `hook.statusline` frame from the hook socket (`statusline.rs`).
    StatusLine(shelltown_core::protocol::HookStatuslineFrame),
    /// A turn ended in a hosted CLI (`turns.rs`).
    TurnOver {
        sid: String,
        end: crate::turns::TurnEnd,
        reply: Option<String>,
    },
    /// Result of a read done on a dedicated thread (`guard`): the continuation runs here, on the engine thread.
    Guarded(crate::guard::Continuation<Engine>),
}

/// Heavy read work, off the engine thread.
struct SearchJob {
    conn: ConnId,
    id: String,
    request: SearchRequest,
}

/// State of the running demo.
pub struct DemoRuntime {
    pub run: DemoRun,
    pub last_real: u64,
    pub extra: HashMap<String, Vec<Message>>,
    pub replies: Vec<crate::requests::Reply>,
    /// Already sent: same key, same answer, no new action.
    pub sent: HashMap<(String, String), String>,
    /// Deferred effects of a gesture: the real end arrives after the response.
    pub scheduled: Vec<(u64, String, SessionState)>,
}

/// The engine.
pub struct Engine {
    pub o: Options,
    pub store: Store,
    pub conns: HashMap<ConnId, Conn>,
    next_conn: ConnId,
    inbound_tx: mpsc::Sender<Inbound>,
    inbound_rx: Option<mpsc::Receiver<Inbound>>,
    pub internal_tx: mpsc::UnboundedSender<Internal>,
    internal_rx: Option<mpsc::UnboundedReceiver<Internal>>,
    /// Threads dedicated to reads that may stay pending (project paths, volumes, `~/.claude`).
    pub guard: crate::guard::Guard<Engine>,
    /// Permission decisions (module `decisions`), present when the native helper is connected.
    pub decisions: Option<std::sync::Arc<crate::decisions::Decisions>>,
    pub notch_conn: Option<ConnId>,
    pub watcher: Rc<Watcher>,
    pub stats: Stats,
    instance_id: String,
    started: Instant,
    pub seq: u64,
    oldest_seq: u64,
    ring: VecDeque<RingEntry>,

    pub rooms: HashMap<String, RoomEntry>,
    pub projects: HashMap<String, ProjectEntry>,
    /// When the projects the page gets are worked out again (0: nothing changed), `projects.rs`.
    pub(crate) projects_refresh_at: u64,
    pub sessions: HashMap<String, SessionEntry>,
    pub tools: HashMap<String, ToolEntry>,
    pub permissions: BTreeMap<String, PermissionSummary>,
    pub usage: Usage,
    pub adapters: Vec<Adapter>,
    pub protection: Protection,
    pub settings: SettingsState,
    pub demo_status: DemoStatus,
    pub demo: Option<DemoRuntime>,
    pub local: LocalState,
    pub gest: crate::gestures::GestureState,
    pub hosted: crate::hosted::HostedState,
    /// The shells of the tools' dock (`shell.rs`).
    pub shells: crate::shell::ShellState,
    pub meet: crate::meeting::MeetingBook,
    pub seals: crate::seal::SealState,
    pub codex: crate::codex_cli::CodexState,
    pub setup: crate::setup::SetupState,
    pub quota: crate::quota::QuotaState,
    pub outbox: crate::outbox::OutboxState,
    pub statusline: crate::statusline::StatusLineState,
    pub notices: crate::notices::NoticesState,
    pub memory: crate::memory::MemoryState,
    pub caps: crate::capabilities::CapsState,
    pub knowledge: crate::knowledge::KnowledgeState,
    pub handover: crate::handover::HandoverState,
    pub open: crate::open_elsewhere::OpenState,
    pub pr: crate::pullrequests::PrState,
    /// Process runs a request waits for, off the engine thread (`runs.rs`).
    pub runs: crate::runs::RunState,
    /// The person's login-shell environment, read once per run for the CLIs Shelltown launches (`login_env.rs`).
    pub login_env: crate::login_env::LoginEnvState,
    /// The CLI sessions listed in the Claude app during this run (`desktop_list.rs`).
    pub desktop_listed: crate::desktop_list::DesktopListState,
    /// Shelltown's MCP server: its rate limits and what the CLIs' configuration says (`mcp.rs`).
    pub mcp: crate::mcp::McpState,
    pub rawlog: crate::rawlog::RawLog,
    pub terminal: TerminalState,
    pub today: (String, u64),
    pub next_midnight: u64,

    session_windows: HashMap<String, Window>,
    tool_windows: HashMap<String, Window>,
    usage_window: Window,
    next_heartbeat: u64,
    next_persist: u64,
    search_tx: Option<std::sync::mpsc::Sender<SearchJob>>,
    pub in_flight: HashMap<(ConnId, String), crate::requests::InFlight>,
    pub uploads: HashMap<String, crate::requests::Upload>,
    pub stopping: bool,
    pub sleep_at: Option<u64>,
    /// Held for the life of the process; `instance_owner` is false when another engine holds the data folder.
    pub _instance_lock: Option<std::fs::File>,
    pub instance_owner: bool,
    pub inherited_alive: usize,
    #[cfg(feature = "dev-ws")]
    pub dev_token: String,
}

/// A frame without a number (`snapshot`, `heartbeat`, `goodbye`…): the body's fields beside its `type`.
fn tagged<T: Serialize>(kind: &str, body: &T) -> Frames {
    render_both(&Tagged { kind, body })
}

/// A session as a JSON object, its texts in `locale`: the last one sent is what `session.updated` patches are worked out from.
pub fn session_map(session: &Session, locale: Option<Locale>) -> Map<String, Value> {
    let render = || serde_json::to_value(session).ok();
    let value = match locale {
        Some(l) => label::with_locale(l, render).0,
        None => render(),
    };
    match value {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}
