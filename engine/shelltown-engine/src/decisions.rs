//! Authorisation decisions: hook socket, helper channel, queue, fingerprint, journal (PROTOCOL.md, sections 13 and 14).
//!
//! Trust rules, in this order:
//! - The hook (`hook.sock`, 0600) can only submit and wait for the answer to its own request. None of its frames
//!   can decide: a `decision.*` frame received from the hook is ignored.
//! - A decision is accepted only from the helper's descriptor (`--notch-fd`), never from a named socket. Peer checked before
//!   and after each read when a requirement is compiled in.
//! - Each decision is tied to the request identifier (128 bits, single use) and to the fingerprint of what is displayed.
//! - `allow` requires: everything displayed, analysis different from `normal_prompt`, hardware input (`test_build` only if this
//!   build accepts it), rate limit not exceeded. `deny` is always possible.
//! - Any failure, timeout or anomaly: `none`, hence Claude Code's normal prompt. Never an implicit approval.
//!
//! Wiring in the engine: see `Decisions::start`. This module only needs `strict.rs` and `peer.rs`
//! (`crate::strict`, `crate::peer`).
//!
//! Parts: `api` (what the engine calls), `hook` (the hook socket, one thread per request), `helper` (the helper channel,
//! where decisions come from), `frames` (the lines written to both) and `journal`. The queue and how a request is settled
//! are here.

// Each part names its file: `tests/notch_decisions.rs` and `examples/decisions_harness.rs` include this module by `#[path]`,
// where a plain `mod` would look for the parts next to this file.
#[path = "decisions/api.rs"]
mod api;
#[path = "decisions/frames.rs"]
mod frames;
#[path = "decisions/helper.rs"]
mod helper;
#[path = "decisions/hook.rs"]
mod hook;
#[path = "decisions/journal.rs"]
mod journal;

use crate::peer;
use frames::{frame_line, send_helper, StateWire};
use serde_json::{json, Value};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::label::Locale;
use shelltown_core::protocol::*;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::os::fd::RawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Which screens the notch opens on, from the setting `notch.screen` (decision 0031). Parsed once, here: the setting's validation,
/// the engine state and the frame sent to the helper all use this type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotchScreen {
    /// Every connected screen at once.
    #[default]
    All,
    /// The screen that shows Shelltown's main window.
    Shelltown,
    /// The main display (the one with the menu bar).
    Main,
    /// The Mac's own display.
    Builtin,
}

impl NotchScreen {
    pub fn parse(text: &str) -> Option<NotchScreen> {
        match text {
            "all" => Some(NotchScreen::All),
            "shelltown" => Some(NotchScreen::Shelltown),
            "main" => Some(NotchScreen::Main),
            "builtin" => Some(NotchScreen::Builtin),
            _ => None,
        }
    }

    /// The value of the setting and of `decision.settings.screen`.
    pub fn as_str(self) -> &'static str {
        match self {
            NotchScreen::All => "all",
            NotchScreen::Shelltown => "shelltown",
            NotchScreen::Main => "main",
            NotchScreen::Builtin => "builtin",
        }
    }
}
#[derive(Clone)]
pub struct SessionInfo {
    pub id: SessionId,
    pub title: Option<String>,
    pub source: SessionSource,
    pub project_name: Option<String>,
    pub branch: Option<String>,
}

/// What the engine learns from a request, for the web clients (`permission.requested`, `permission.resolved`).
#[derive(Clone, Debug)]
pub enum Notice {
    Requested {
        id: PermissionId,
        session_uuid: String,
        tool: String,
        requested_at: u64,
        /// Null for a question asked in the terminal (`terminal_request`): it waits as long as the CLI does.
        expires_at: Option<u64>,
        /// Answered in the CLI's own terminal only, never on the notch (`channel: terminal`).
        in_terminal: bool,
    },
    Resolved {
        id: PermissionId,
        state: PermissionState,
        resolved_by: &'static str,
    },
}

/// Retrieves the display information of a session from its identifier and its folder.
type DescribeSession = Arc<dyn Fn(&str, &str) -> SessionInfo + Send + Sync>;

pub struct Config {
    /// Hook socket. Its folder is created with 0700.
    pub hook_socket: PathBuf,
    /// Descriptor inherited from the helper (`--notch-fd`). `None`: no helper, everything is "no decision".
    pub notch_fd: Option<RawFd>,
    /// The engine already reads this descriptor (the helper's client channel): it passes the `decision.*` lines to `helper_line` and
    /// provides a writer through `attach_writer`. Without this, this module reads and writes the descriptor itself.
    pub routed: bool,
    /// Helper signature requirement (cdhash compiled into the final build). `None` only in tests.
    pub pin_notch: Option<String>,
    /// Test build: accepts `test_build` as input proof. Never in the final build.
    pub accept_test_input: bool,
    /// Decision journal, without `tool_input` or secrets. Chained by fingerprints.
    pub journal: Option<PathBuf>,
    pub ack_wait: Duration,
    pub max_wait: Duration,
    pub arm_delay_ms: u64,
    pub rate_per_session: usize,
    pub rate_window: Duration,
    pub max_pending: usize,
    pub describe: DescribeSession,
    pub on_notice: Arc<dyn Fn(Notice) + Send + Sync>,
    pub on_observe: Arc<dyn Fn(String, Value) + Send + Sync>,
    /// A `hook.statusline` frame (`statusline.rs`): its values are checked again on the engine thread.
    pub on_statusline: Arc<dyn Fn(HookStatuslineFrame) + Send + Sync>,
    /// Opens the conversation and brings Shelltown to the front (helper request).
    pub on_open_session: Arc<dyn Fn(String) + Send + Sync>,
    pub on_open_terminal: Arc<dyn Fn(String) + Send + Sync>,
}

impl Config {
    pub fn new(hook_socket: PathBuf) -> Config {
        Config {
            hook_socket,
            notch_fd: None,
            routed: false,
            pin_notch: None,
            accept_test_input: false,
            journal: None,
            ack_wait: Duration::from_millis(400),
            max_wait: Duration::from_millis(120_000),
            arm_delay_ms: 800,
            rate_per_session: 6,
            rate_window: Duration::from_millis(10_000),
            max_pending: 16,
            describe: Arc::new(default_session),
            on_notice: Arc::new(|_| {}),
            on_observe: Arc::new(|_, _| {}),
            on_statusline: Arc::new(|_| {}),
            on_open_session: Arc::new(|_| {}),
            on_open_terminal: Arc::new(|_| {}),
        }
    }
}

pub fn default_session(uuid: &str, cwd: &str) -> SessionInfo {
    let hash = sha256_hex(uuid.as_bytes());
    let project = cwd
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|p| !p.is_empty())
        // Made visible with the rest of the request (`hook::permission_request`), not twice.
        .map(str::to_string);
    SessionInfo {
        id: format!("ses_{}", hash[..12].to_uppercase()),
        title: None,
        source: SessionSource::ClaudeLocal,
        project_name: project,
        branch: None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    Allow,
    Deny,
    /// No decision: the hook exits without writing anything.
    NoDecision(Resolver),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Resolver {
    AnsweredElsewhere,
    HookEnded,
    Timeout,
    SessionEnded,
    HostCancelled,
    EngineStopping,
}

impl Resolver {
    fn reason(self) -> &'static str {
        match self {
            Resolver::AnsweredElsewhere => "answered_elsewhere",
            Resolver::HookEnded => "hook_ended",
            Resolver::Timeout => "hook_timeout",
            Resolver::SessionEnded => "session_ended",
            Resolver::HostCancelled => "host_cancelled",
            Resolver::EngineStopping => "engine_stopping",
        }
    }
    fn state(self) -> PermissionState {
        match self {
            Resolver::Timeout => PermissionState::Expired,
            Resolver::AnsweredElsewhere => PermissionState::Unknown,
            _ => PermissionState::Withdrawn,
        }
    }
}

struct Pending {
    req: PermissionRequest,
    session_uuid: String,
    /// Fingerprint returned by the helper in the acknowledgement. `None` until it has answered.
    helper_fp: Option<String>,
    deadline: Instant,
    outcome: Option<Outcome>,
    seen_waiting: bool,
    created: Instant,
    wake: UnixStream,
    spent: bool,
}

struct GesturePending {
    req: GestureRequest,
    tx: mpsc::Sender<GestureOutcome>,
    spent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GestureOutcome {
    Confirmed,
    Cancelled,
    Refused(&'static str),
    Withdrawn,
    /// Confirmed `folder_pick` gesture: chosen folder (to be validated by the engine, it never leaves this channel).
    Folder(String),
}

/// Writes a complete line to the helper. In the engine, it is the outgoing queue of the helper connection (a single writer).
pub type Writer = Arc<dyn Fn(&[u8]) -> bool + Send + Sync>;

struct Helper {
    send: Writer,
    build_test: bool,
}

struct State {
    helper: Option<Helper>,
    pending: HashMap<PermissionId, Pending>,
    order: VecDeque<PermissionId>,
    gestures: HashMap<GestureId, GesturePending>,
    requests_log: HashMap<String, VecDeque<Instant>>,
    submits_log: HashMap<String, VecDeque<Instant>>,
    journal_last: String,
    routed_writer: Option<Writer>,
    routed_ctx: Option<peer::Token>,
    sessions: HashMap<String, SessionInfo>,
    /// Sessions whose `claude` runs in a terminal of the engine (decision 0030): its own dialog shows at the same time as the
    /// request, so a request closed by the CLI was answered there.
    hosted: std::collections::HashSet<String>,
    /// Sound of the notch chime, passed to the helper by `decision.settings`.
    sound: shelltown_core::protocol::DecisionSettingsFrameSound,
    /// `notch.screen` setting, passed to the helper by `decision.settings`.
    screen: NotchScreen,
    /// The screen that holds Shelltown's main window, as the host reported it (`host.windowScreen`): a display identifier.
    shelltown_display: Option<u32>,
    /// `notify.notch` setting: false, requests from sessions launched elsewhere do not go to the notch (normal prompt).
    notch_external: bool,
}

struct Shared {
    cfg: Config,
    st: Mutex<State>,
    cv: Condvar,
    stop: AtomicBool,
    hook_conns: AtomicUsize,
}

pub struct Decisions {
    shared: Arc<Shared>,
}

// Copy of `util::now_ms`: this module is also included by path in tests and examples, without `util`.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared
        .st
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Language of the texts sent to the helper: the Settings one, `Locale::index` (English until it has been told).
static LOCALE: AtomicU8 = AtomicU8::new(0);

fn current_locale() -> Locale {
    Locale::ALL
        .get(LOCALE.load(Ordering::Relaxed) as usize)
        .copied()
        .unwrap_or(Locale::En)
}

/// Catalog text in the Settings language, for what is displayed on the helper (titles, fields and warnings of the
/// confirmation gestures): these texts enter the gesture fingerprint, so they are rendered at creation, not at send time.
pub fn helper_text(code: &str, params: &[(&str, &str)]) -> String {
    let map: std::collections::BTreeMap<String, Value> = params
        .iter()
        .map(|(k, v)| ((*k).to_string(), Value::String((*v).to_string())))
        .collect();
    shelltown_core::label::text_for(code, (!map.is_empty()).then_some(&map), current_locale())
        .unwrap_or_else(|| code.to_string())
}

/// Sets the outcome of a request, wakes its thread, warns the helper and the clients. Called with the lock held.
fn resolve(shared: &Shared, st: &mut State, id: &str, outcome: Outcome) {
    let Some(p) = st.pending.get_mut(id) else {
        return;
    };
    if p.outcome.is_some() {
        return;
    }
    p.outcome = Some(outcome);
    let hosted = st.hosted.contains(&p.session_uuid);
    let (state, by) = match outcome {
        Outcome::Allow => (PermissionState::Allowed, "native_surface"),
        Outcome::Deny => (PermissionState::Denied, "native_surface"),
        Outcome::NoDecision(r) => (
            r.state(),
            match r {
                Resolver::Timeout => "timeout",
                Resolver::SessionEnded => "session_end",
                Resolver::HostCancelled | Resolver::EngineStopping => "host_rule",
                Resolver::AnsweredElsewhere if hosted => "terminal",
                _ => "unknown",
            },
        ),
    };
    let _ = (&mut &p.wake).write_all(b"x");
    if let Outcome::NoDecision(r) = outcome {
        let bytes = frame_line(
            "decision.withdrawn",
            json!({"permissionId": id, "reason": r.reason(), "state": state.as_str_wire()}),
        );
        send_helper(st, &bytes);
    }
    st.order.retain(|x| x != id);
    // No hook thread waits for a question asked in the terminal: once settled, nothing will read it again.
    if st
        .pending
        .get(id)
        .is_some_and(|p| p.req.channel == PermissionRequestChannel::Terminal)
    {
        st.pending.remove(id);
    }
    (shared.cfg.on_notice)(Notice::Resolved {
        id: id.to_string(),
        state,
        resolved_by: by,
    });
    shared.cv.notify_all();
}

/// A rate log keeps only the times within its window.
fn trim_log(log: &mut VecDeque<Instant>, window: Duration) {
    while log.front().is_some_and(|t| t.elapsed() > window) {
        log.pop_front();
    }
}
