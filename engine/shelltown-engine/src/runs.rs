//! Process runs a request waits for (issue #92): `claude agents`, the signature check of `claude` (`codesign`), `git worktree
//! add`, the `codex app-server` that unarchives a thread, `codex debug models`, `open` and `claude --desktop` of "Open
//! elsewhere". The engine has one thread: none of them is ever waited for on it. A run goes to a guard thread (`guard.rs`, ahead of
//! the background reads) and what waits for it (a request, or the creation a confirmed native gesture carries out) is parked.
//! When the run is back, that request is handled again from the start: every check is made again then, on what is true at that
//! moment. So a second resume of the same session finds the CLI the first one launched (never two CLIs), and a session stopped
//! or archived in the meantime is not resumed (`drop_session`). What a run found is kept for that second pass
//! (`RunState::done`).
//!
//! Bounds: a request waits at most `PARK_MAX_MS` (`codex.models` `MODELS_PARK_MS`, within the page's limit), then it is answered
//! "try again"; a run that does not come back within `RUN_DEAD_MS` is given up, so a new one can start; a connection parks at most
//! `PARKED_PER_CONN` requests and the engine `PARKED_MAX`; a closed connection's parked requests are dropped (`drop_conn`).
//! Order: a later request on a session waits behind one parked for it (`wait_behind`).
//!
//! Every run is launched by its own module with the hardened helpers of `spawn.rs` (no shell, a closed environment, a timeout,
//! a bounded output); this module only decides when it runs and who waits for it.
use crate::conn::ConnId;
use crate::engine::{Audience, Engine};
use crate::guard::Submit;
use crate::local::FileId;
use crate::requests::{ReqError, Res};
use crate::util::now_ms;
use shelltown_core::label::Label;
use shelltown_core::protocol::{
    CodexModel, ErrorCode, GestureStatus, GestureStatusState, GestureUpdatedEvent,
    SessionCreateParams,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// How long what a run found is kept for the requests that come back for it.
const KEEP_MS: u64 = 120_000;
/// The longest a request waits for the runs it needs (the longest run, `git worktree add`, has 30 s): then it is answered.
const PARK_MAX_MS: u64 = 60_000;
/// `codex.models` is answered within the page's 10 s.
const MODELS_PARK_MS: u64 = 9_000;
/// A run not back after this is given up (every run has a timeout of its own, 30 s at most): a new one may start.
const RUN_DEAD_MS: u64 = 45_000;
/// Requests parked at once, per connection and in all. Past that: "try again".
const PARKED_PER_CONN: usize = 8;
const PARKED_MAX: usize = 32;
/// The parameters parked requests keep, in all (their typed form: an unknown field is not kept): the largest message
/// (`MAX_SEND_BYTES`) and some room. Past it: "try again".
const PARKED_BYTES_MAX: usize = 4 * 1024 * 1024;
/// Runs whose answer counts only if they were asked for after the request arrived: an older `claude agents` list that shows no
/// process proves nothing. Joining any other run in flight is enough (a signature is tied to the file's identity, models are
/// the same for everyone).
const FRESH_ONLY: [&str; 1] = ["agents"];

/// The requests whose handler may wait for a run. Each can be handled again from the start: every step before a run is a check,
/// or is undone when the request fails.
pub(crate) const MAY_WAIT: [&str; 13] = [
    "session.create",
    "session.resume",
    "session.send",
    "session.retrySend",
    "session.openIn",
    "session.remoteControl",
    "codex.models",
    "handover.handBack",
    "meeting.create",
    "mcp.connect",
    "mcp.setup",
    "deliverable.open",
    "pullRequest.open",
];

/// The requests that name the session they resume, send to or open (`sessionId`): a stop or an archive of it drops them
/// whatever run they wait for, and they keep their order on it.
const ON_A_SESSION: [&str; 5] = [
    "session.resume",
    "session.send",
    "session.retrySend",
    "session.openIn",
    "session.remoteControl",
];

/// What a run found.
#[derive(Clone, Debug)]
pub(crate) enum Outcome {
    /// `claude agents --json --all`: the conversations it lists and their process, `None` when it could not be read.
    Agents(Option<Vec<(String, Option<i32>)>>),
    /// The signature of a `claude`: the file checked (its identity the same before and after the check, `None` otherwise) and the
    /// verdict (`None`: no verdict, `codesign` did not run to its end).
    Signature {
        id: Option<FileId>,
        verdict: Option<bool>,
    },
    /// `git worktree add`: the folder made from `root`, `None` when git failed or did not run; `changed`: the repository's
    /// configuration was no longer the approved one when git was about to run.
    Worktree {
        root: PathBuf,
        dir: Option<PathBuf>,
        changed: bool,
    },
    /// `codex app-server` asked to unarchive a thread: whether Codex said it was done, and when the answer came.
    Unarchived { ok: bool, at: u64 },
    /// `codex debug models`: the models, `None` when Codex did not answer or listed none.
    Models(Option<Vec<CodexModel>>),
    /// `open` or `claude --desktop` ("Open elsewhere"): whether it ended well.
    Opened(bool),
    /// The person's login-shell environment (`login_env.rs`), `None` when the read failed. Its `Debug` shows no value.
    LoginEnv(Option<crate::login_env::LoginEnv>),
    /// The wait for a hosted CLI ended for its relaunch is over (`hosted/remote.rs`, which looks at the process again).
    Ended,
    /// The guard refused it, or its work panicked: nothing came back.
    NotRun,
}

/// The creation a confirmed native gesture carries out.
#[derive(Clone)]
pub(crate) enum GestureCreate {
    Claude(Box<SessionCreateParams>),
    Codex {
        params: Box<SessionCreateParams>,
        approval: String,
        sandbox: String,
    },
}

impl GestureCreate {
    pub(crate) fn params(&self) -> &SessionCreateParams {
        match self {
            GestureCreate::Claude(p) | GestureCreate::Codex { params: p, .. } => p,
        }
    }
}

/// What waits for a run.
pub(crate) enum Waiter {
    Request {
        conn: ConnId,
        id: String,
        method: String,
        /// What the handler reads, as JSON: the typed parameters written again, so a field it does not read is not kept.
        params: Vec<u8>,
    },
    Gesture {
        create: GestureCreate,
        status: Box<GestureStatus>,
    },
}

/// A request (or a gesture's creation) that waits for a run.
pub(crate) struct Parked {
    waiter: Waiter,
    /// When it first arrived: what a run found counts for it only if the run was asked for after that (or if it joined that very
    /// run, `joined`, for a run where that is enough).
    since: u64,
    /// Its own number, for what a run makes for it alone (a worktree, an open).
    ticket: u64,
    /// The session it would resume, send to or open: a stop or an archive of that session drops it.
    session: Option<String>,
    /// When it is answered "try again" if no run has let it through.
    deadline: u64,
    /// The runs in flight it joined (key, asked at): what they find counts for it.
    joined: Vec<(String, u64)>,
    /// The outbox record of a send that waits (session, key): kept while it waits, settled when it is dropped.
    outbox: Option<(String, String)>,
    /// The run it waits for launches something (an open): `launch_state` says whether it may still be called off.
    launch: Option<Arc<AtomicU8>>,
}

/// A launching run (an open) and what waits for it: `PENDING` until the guard thread starts it, which takes it to `LAUNCHING`
/// unless a stop or a closed connection took it to `CALLED_OFF` first; then nothing is launched.
pub(crate) const PENDING: u8 = 0;
const CALLED_OFF: u8 = 1;
const LAUNCHING: u8 = 2;

/// On the guard thread, right before a launching run launches anything: false when it was called off (it then does nothing).
pub(crate) fn may_launch(state: &AtomicU8) -> bool {
    state
        .compare_exchange(PENDING, LAUNCHING, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

/// On the engine thread: calls a launching run off if it has not started. False when it already launches (the request it serves
/// then answers when it ends, truthfully).
fn call_off(state: &AtomicU8) -> bool {
    state
        .compare_exchange(PENDING, CALLED_OFF, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
        || state.load(Ordering::SeqCst) == CALLED_OFF
}

/// The session a request names in its parameters, if any.
#[derive(serde::Deserialize)]
struct NamesSession {
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
}

impl Parked {
    fn conn(&self) -> Option<ConnId> {
        match &self.waiter {
            Waiter::Request { conn, .. } => Some(*conn),
            Waiter::Gesture { .. } => None,
        }
    }

    fn bytes(&self) -> usize {
        match &self.waiter {
            Waiter::Request { params, .. } => params.len(),
            Waiter::Gesture { .. } => 0,
        }
    }

    /// May it be dropped now? Not when the run it waits for already launches: it answers when that ends.
    fn droppable(&self) -> bool {
        self.launch.as_deref().is_none_or(call_off)
    }
}

#[derive(Default)]
pub struct RunState {
    /// What is being handled now, if it may wait for a run.
    current: Option<Parked>,
    /// It was parked while handled: its answer comes when the run is back.
    parked: bool,
    /// The run key the last parked request waits on (`park_outbox`).
    last: Option<String>,
    /// Runs in flight, by key, with what waits for each.
    waiting: HashMap<String, Vec<Parked>>,
    /// When each run in flight was asked for.
    asked: HashMap<String, u64>,
    /// What came back, by key, with when it was asked for.
    done: HashMap<String, (u64, Outcome)>,
    next_ticket: u64,
    next_run: u64,
}

impl RunState {
    /// A request, or a gesture's creation, is handled from the start: it may wait for a run.
    pub(crate) fn begin(&mut self, waiter: Waiter) {
        let session = match &waiter {
            Waiter::Request { method, params, .. } if ON_A_SESSION.contains(&method.as_str()) => {
                serde_json::from_slice::<NamesSession>(params)
                    .ok()
                    .and_then(|n| n.session_id)
            }
            _ => None,
        };
        self.next_ticket += 1;
        let since = now_ms();
        let limit = match &waiter {
            Waiter::Request { method, .. } if method == "codex.models" => MODELS_PARK_MS,
            _ => PARK_MAX_MS,
        };
        self.current = Some(Parked {
            waiter,
            since,
            ticket: self.next_ticket,
            session,
            deadline: since + limit,
            joined: Vec::new(),
            outbox: None,
            launch: None,
        });
        self.parked = false;
    }

    /// The handling is over: true when it was parked (its answer comes later).
    pub(crate) fn finish(&mut self) -> bool {
        self.current = None;
        std::mem::take(&mut self.parked)
    }

    /// The parameters of the request being handled again (kept with it, `begin`).
    pub(crate) fn params(&self) -> Option<&[u8]> {
        match &self.current.as_ref()?.waiter {
            Waiter::Request { params, .. } => Some(params),
            Waiter::Gesture { .. } => None,
        }
    }

    /// A request is being handled again (its parameters come from `params`).
    pub(crate) fn handling_again(&self) -> bool {
        self.current.is_some()
    }

    /// What is being handled was parked in this pass.
    pub(crate) fn is_parked(&self) -> bool {
        self.parked
    }

    /// A creation still waiting for a run after its gesture was confirmed, for this idempotency key: a new attempt finds it.
    pub(crate) fn parked_create(&self, key: &str) -> Option<GestureStatus> {
        self.waiting
            .values()
            .flatten()
            .find_map(|p| match &p.waiter {
                Waiter::Gesture { create, status, .. }
                    if create.params().idempotency_key == key =>
                {
                    Some(status.as_ref().clone())
                }
                _ => None,
            })
    }

    /// Room for one more parked request of `conn` (`None`: a gesture's creation, counted in all only) keeping `bytes` of
    /// parameters. The scans are bounded by `PARKED_MAX`.
    fn room_for(&self, conn: Option<ConnId>, bytes: usize) -> Res<()> {
        let all = self.waiting.values().map(Vec::len).sum::<usize>();
        let kept = self
            .waiting
            .values()
            .flatten()
            .map(Parked::bytes)
            .sum::<usize>();
        if kept + bytes > PARKED_BYTES_MAX {
            return Err(busy());
        }
        let mine = conn.map_or(0, |c| {
            self.waiting
                .values()
                .flatten()
                .filter(|p| p.conn() == Some(c))
                .count()
        });
        if all >= PARKED_MAX || mine >= PARKED_PER_CONN {
            return Err(busy());
        }
        Ok(())
    }

    /// Parks what is being handled on run `key`.
    fn park(&mut self, key: &str) -> ReqError {
        if let Some(me) = self.current.take() {
            self.waiting.entry(key.to_string()).or_default().push(me);
            self.last = Some(key.to_string());
            self.parked = true;
        }
        parked()
    }
}

/// The error that carries a parked request out of its handler: nothing is answered now (`RunState::finish`).
fn parked() -> ReqError {
    ReqError::new(ErrorCode::Timeout)
}

/// No thread left for the run, too many requests waiting, or nothing to answer later: try again.
pub(crate) fn busy() -> ReqError {
    ReqError {
        code: ErrorCode::NotAvailable,
        reason: None,
        retry_after_ms: Some(1_000),
    }
}

/// A request that waited too long for its run: try again.
fn too_late() -> ReqError {
    ReqError {
        code: ErrorCode::NotAvailable,
        reason: Some(Label::new("error.timeout")),
        retry_after_ms: Some(1_000),
    }
}

impl Engine {
    /// What run `key` found for what is being handled, or the run is asked for (or joined) and what is being handled is parked:
    /// the error carries it out of its handler, and it is handled again when the run is back. `session`: the session it would
    /// resume, when the request did not name one. `work` runs on a guard thread.
    pub(crate) fn run_for(
        &mut self,
        key: &str,
        session: Option<&str>,
        work: impl FnOnce() -> Outcome + Send + 'static,
    ) -> Res<Outcome> {
        let Some(current) = self.runs.current.as_ref() else {
            // Nothing could be answered later (a step of the engine's own): never waited for here.
            return Err(busy());
        };
        if self.runs.parked {
            // Already parked in this pass (an error a caller did not pass on): it is handled again once, not twice.
            return Err(parked());
        }
        if let Some((at, outcome)) = self.runs.done.get(key) {
            let joined = current.joined.iter().any(|(k, a)| k == key && a == at);
            if *at >= current.since || joined {
                return Ok(outcome.clone());
            }
        }
        self.runs.room_for(current.conn(), current.bytes())?;
        if !self.runs.waiting.contains_key(key) && !self.start_run(key, work) {
            return Err(busy());
        }
        let asked = self.runs.asked.get(key).copied().unwrap_or(u64::MAX);
        if let Some(me) = self.runs.current.as_mut() {
            if asked < me.since && !FRESH_ONLY.contains(&key) {
                me.joined.push((key.to_string(), asked));
            }
            if me.session.is_none() {
                me.session = session.map(str::to_string);
            }
        }
        Err(self.runs.park(key))
    }

    /// Another request on `sid` waits for a run: this one waits behind it, and is handled again after it, so the requests on a
    /// session keep their order (a send never overtakes the resume or the send before it).
    pub(crate) fn wait_behind(&mut self, sid: &str) -> Res<()> {
        let Some(current) = self.runs.current.as_ref() else {
            return Ok(());
        };
        if self.runs.parked {
            return Err(parked());
        }
        let Some(key) = self
            .runs
            .waiting
            .iter()
            .find(|(_, list)| list.iter().any(|p| p.session.as_deref() == Some(sid)))
            .map(|(k, _)| k.clone())
        else {
            return Ok(());
        };
        self.runs.room_for(current.conn(), current.bytes())?;
        Err(self.runs.park(&key))
    }

    /// The send that was just parked keeps its outbox record while it waits (`session`, `key`): durable, counted by a quit.
    pub(crate) fn park_outbox(&mut self, session: &str, key: &str) {
        let Some(last) = self.runs.last.clone() else {
            return;
        };
        if let Some(p) = self
            .runs
            .waiting
            .get_mut(&last)
            .and_then(|list| list.last_mut())
        {
            p.outbox = Some((session.to_string(), key.to_string()));
        }
    }

    /// The run the request just parked on launches something (an open): it may be called off until it starts (`may_launch`).
    pub(crate) fn park_launch(&mut self, state: Arc<AtomicU8>) {
        let Some(last) = self.runs.last.clone() else {
            return;
        };
        if let Some(p) = self
            .runs
            .waiting
            .get_mut(&last)
            .and_then(|list| list.last_mut())
        {
            p.launch = Some(state);
        }
    }

    /// Asks for run `key` on a guard thread, with nobody waiting yet (the first of `run_for`, or a check started ahead of need).
    /// False when the guard has no thread for it. A run already asked for is not asked again.
    pub(crate) fn start_run(
        &mut self,
        key: &str,
        work: impl FnOnce() -> Outcome + Send + 'static,
    ) -> bool {
        if self.runs.waiting.contains_key(key) {
            return true;
        }
        let asked = now_ms();
        let k = key.to_string();
        // A guard key of its own per run (this module keeps one run per `key`): a run given up never blocks the next one. A
        // domain of its own: a slow run never holds another back.
        self.runs.next_run += 1;
        let domain = PathBuf::from(format!("/run/{}/x", key.replace('/', "_")));
        let sent = self.guard.submit_waited(
            format!("run:{key}#{}", self.runs.next_run),
            &domain,
            work,
            move |e: &mut Engine, out| e.on_run_done(&k, asked, out.unwrap_or(Outcome::NotRun)),
        );
        if sent != Submit::Accepted {
            return false;
        }
        self.runs.waiting.insert(key.to_string(), Vec::new());
        self.runs.asked.insert(key.to_string(), asked);
        true
    }

    /// A run is back: what it found is kept, the caches it feeds are updated, and what waited for it is handled again, in the
    /// order it arrived. A run that was given up (`runs_tick`) only feeds the caches.
    fn on_run_done(&mut self, key: &str, asked: u64, outcome: Outcome) {
        match &outcome {
            Outcome::Signature { id, verdict } => {
                self.claude_signature_known(id.clone(), *verdict);
            }
            Outcome::Models(list) => self.codex_models_known(list.clone()),
            Outcome::LoginEnv(found) => self.login_env_known(found.clone()),
            Outcome::NotRun if key == crate::login_env::RUN_KEY => self.login_env_known(None),
            _ => {}
        }
        let current = self.runs.asked.get(key) == Some(&asked);
        let now = now_ms();
        self.runs
            .done
            .retain(|_, (at, _)| now.saturating_sub(*at) <= KEEP_MS);
        if current {
            self.runs.asked.remove(key);
        }
        if current || self.runs.done.get(key).is_none_or(|(at, _)| *at < asked) {
            self.runs.done.insert(key.to_string(), (asked, outcome));
        }
        if current {
            for p in self.runs.waiting.remove(key).unwrap_or_default() {
                self.run_parked(p);
            }
        }
        // What was made for one request and that it did not take (it was dropped, or failed before it) is taken back.
        if key.starts_with("worktree:") {
            if let Some(Outcome::Worktree {
                root,
                dir: Some(dir),
                ..
            }) = self.take_done(key)
            {
                self.discard_worktree(&root, &dir);
            }
        }
    }

    /// Handles a parked request (or gesture's creation) again, from the start.
    fn run_parked(&mut self, p: Parked) {
        let again = match &p.waiter {
            Waiter::Request {
                conn, id, method, ..
            } => Err((*conn, id.clone(), method.clone())),
            Waiter::Gesture { create, status } => Ok((create.clone(), status.as_ref().clone())),
        };
        self.runs.current = Some(p);
        self.runs.parked = false;
        match again {
            Err((conn, id, method)) => self.handle_request(conn, &id, &method, None),
            Ok((create, status)) => self.gesture_create_again(&create, status),
        }
    }

    /// A stop or an archive of `sid`: a request waiting to resume, send to or open it never goes through. It is answered
    /// `cancelled`, and a send's outbox record is removed (the page keeps its text).
    pub(crate) fn drop_session(&mut self, sid: &str) {
        // An open already launching is not called off: it answers when it ends, truthfully.
        for p in self.take_parked(|p| p.session.as_deref() == Some(sid) && p.droppable()) {
            if let Some((session, key)) = &p.outbox {
                self.pending_delete(session, key);
            }
            if let Waiter::Request { conn, id, .. } = p.waiter {
                self.respond_error(conn, &id, ReqError::new(ErrorCode::Cancelled));
            }
        }
    }

    /// A connection closed: its waiting requests are dropped (nobody reads their answer). A send stays in the outbox, failed: the
    /// person sends it again from there.
    pub(crate) fn drop_conn(&mut self, conn: ConnId) {
        for p in self.take_parked(|p| p.conn() == Some(conn) && p.droppable()) {
            if let Some((session, key)) = &p.outbox {
                self.pending_finish(session, key, shelltown_core::protocol::Delivery::Failed);
            }
        }
    }

    /// Removes the parked requests `which` selects, from every run.
    fn take_parked(&mut self, which: impl Fn(&Parked) -> bool) -> Vec<Parked> {
        let mut out = Vec::new();
        for list in self.runs.waiting.values_mut() {
            let (gone, kept): (Vec<Parked>, Vec<Parked>) = list.drain(..).partition(|p| which(p));
            *list = kept;
            out.extend(gone);
        }
        out
    }

    /// The clock: a request past its deadline is answered "try again" (a send's record removed, the page keeps its text); a run
    /// that never came back is given up, its waiters answered, so a new run can start.
    pub(crate) fn runs_tick(&mut self, now: u64) {
        let dead: Vec<String> = self
            .runs
            .asked
            .iter()
            .filter(|(_, at)| now.saturating_sub(**at) >= RUN_DEAD_MS)
            .map(|(k, _)| k.clone())
            .collect();
        let mut late = Vec::new();
        for key in dead {
            self.runs.asked.remove(&key);
            late.extend(self.runs.waiting.remove(&key).unwrap_or_default());
        }
        late.extend(self.take_parked(|p| p.deadline <= now && p.droppable()));
        for p in late {
            self.give_up(p);
        }
    }

    /// When the clock must come back for `runs_tick`.
    pub(crate) fn runs_next_wake(&self) -> Option<u64> {
        let deadlines = self.runs.waiting.values().flatten().map(|p| p.deadline);
        let dead = self.runs.asked.values().map(|at| at + RUN_DEAD_MS);
        deadlines.chain(dead).min()
    }

    fn give_up(&mut self, p: Parked) {
        if let Some((session, key)) = &p.outbox {
            self.pending_delete(session, key);
        }
        match p.waiter {
            Waiter::Request { conn, id, .. } => self.respond_error(conn, &id, too_late()),
            Waiter::Gesture { mut status, .. } => {
                status.state = GestureStatusState::Failed;
                status.reason = Some(Label::new("error.timeout"));
                self.emit(
                    "gesture.updated",
                    Audience::All,
                    None,
                    &GestureUpdatedEvent { gesture: *status },
                );
                self.flush_all();
            }
        }
    }

    /// The number of what is being handled, kept when it is handled again: what a run makes for it alone (a worktree, an open) is
    /// keyed by it, so the same request handled again never makes a second one.
    pub(crate) fn run_ticket(&self) -> Option<u64> {
        self.runs.current.as_ref().map(|p| p.ticket)
    }

    /// Takes what a run found for `key`, once (a worktree belongs to one request).
    pub(crate) fn take_done(&mut self, key: &str) -> Option<Outcome> {
        self.runs.done.remove(key).map(|(_, o)| o)
    }

    /// What run `key` found last, if it is still kept.
    pub(crate) fn last_done(&self, key: &str) -> Option<&Outcome> {
        self.runs.done.get(key).map(|(_, o)| o)
    }

    /// Is run `key` still on its way (asked for, not back, not given up)?
    pub(crate) fn run_in_flight(&self, key: &str) -> bool {
        self.runs.waiting.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use shelltown_core::protocol::{Actor, ActorKind, GestureKind};

    fn status() -> GestureStatus {
        GestureStatus {
            id: "ges_1".into(),
            kind: GestureKind::PermissionMode,
            state: GestureStatusState::Confirmed,
            label: Label::new("gesture.permission_mode"),
            session_id: None,
            project_id: None,
            requested_by: Actor {
                kind: ActorKind::Principal,
                principal_id: None,
                connection_id: None,
            },
            created_at: 0,
            expires_at: None,
            resolved_at: None,
            reason: None,
        }
    }

    fn request(conn: ConnId, method: &str, params: Value) -> Waiter {
        Waiter::Request {
            conn,
            id: "r".into(),
            method: method.into(),
            params: serde_json::to_vec(&params).unwrap(),
        }
    }

    #[test]
    fn a_handling_that_parks_says_so_once_and_a_parked_creation_is_found_by_its_key() {
        let mut r = RunState::default();
        assert!(!r.finish(), "nothing handled, nothing parked");
        let params: SessionCreateParams = serde_json::from_value(
            serde_json::json!({"source": "claude-spawned", "projectId": "prj_a", "idempotencyKey": "k-1"}),
        )
        .unwrap();
        r.begin(Waiter::Gesture {
            create: GestureCreate::Claude(Box::new(params)),
            status: Box::new(status()),
        });
        let _ = r.park("worktree:1");
        assert!(r.finish());
        assert!(!r.finish(), "said once");
        assert!(r.current.is_none());
        assert_eq!(r.parked_create("k-1").map(|s| s.id), Some("ges_1".into()));
        assert!(r.parked_create("k-2").is_none());
    }

    #[test]
    fn a_request_on_a_session_carries_it_from_the_start_and_every_handling_gets_its_own_ticket() {
        let mut r = RunState::default();
        r.begin(request(
            1,
            "session.resume",
            serde_json::json!({"sessionId": "ses_a"}),
        ));
        let first = r.current.as_ref().unwrap().ticket;
        assert_eq!(
            r.current.as_ref().unwrap().session.as_deref(),
            Some("ses_a")
        );
        assert!(r.params().is_some());
        r.finish();
        r.begin(request(1, "codex.models", serde_json::json!({})));
        let me = r.current.as_ref().unwrap();
        assert_ne!(me.ticket, first);
        assert!(me.session.is_none());
        assert!(me.deadline - me.since < 10_000, "within the page's 10 s");
    }

    #[test]
    fn parked_requests_are_bounded_per_connection_and_in_all() {
        let mut r = RunState::default();
        for i in 0..PARKED_PER_CONN {
            r.begin(request(
                1,
                "session.send",
                serde_json::json!({"sessionId": format!("ses_{i}")}),
            ));
            assert!(r.room_for(Some(1), 0).is_ok());
            let _ = r.park("agents");
            r.finish();
        }
        assert_eq!(
            r.room_for(Some(1), 0).unwrap_err().code,
            ErrorCode::NotAvailable
        );
        assert!(
            r.room_for(Some(2), 0).is_ok(),
            "another connection still has room"
        );
        for conn in 2..20 {
            for _ in 0..PARKED_PER_CONN {
                if r.room_for(Some(conn), 0).is_err() {
                    break;
                }
                r.begin(request(conn, "session.send", serde_json::json!({})));
                let _ = r.park("agents");
                r.finish();
            }
        }
        assert_eq!(r.waiting.values().map(Vec::len).sum::<usize>(), PARKED_MAX);
        assert!(r.room_for(None, 0).is_err(), "full in all");
    }

    /// Round three, item C: what parked requests keep is bounded in bytes too.
    #[test]
    fn the_parameters_parked_requests_keep_are_bounded_in_bytes() {
        let mut r = RunState::default();
        let text = "x".repeat(1024 * 1024);
        let mut parked = 0;
        for conn in 1..10 {
            r.begin(request(
                conn,
                "session.send",
                serde_json::json!({"sessionId": "ses_a", "clientMessageId": "k-12345678", "text": text}),
            ));
            let bytes = r.current.as_ref().unwrap().bytes();
            if r.room_for(Some(conn), bytes).is_err() {
                break;
            }
            let _ = r.park("agents");
            r.finish();
            parked += 1;
        }
        assert_eq!(parked, 3, "three messages of 1 MiB, not more");
        assert!(r.room_for(Some(99), 1024).is_ok(), "a small one still fits");
        assert!(r.room_for(Some(99), 1024 * 1024).is_err());
    }

    /// Round three, item C: a request padded with a field its handler does not read parks without it (what is kept is the typed
    /// parameters written again, `requests.rs`).
    #[test]
    fn a_padded_request_parks_without_its_padding() {
        let padding: Vec<u32> = (0..200_000).collect();
        let raw = serde_json::json!({"sessionId": "ses_a", "clientMessageId": "k-12345678", "text": "hello",
                                     "padding": padding});
        let typed: shelltown_core::protocol::SessionSendParams =
            serde_json::from_value(raw).unwrap();
        let kept = serde_json::to_vec(&typed).unwrap();
        assert!(kept.len() < 200, "{}", kept.len());
        assert!(!String::from_utf8_lossy(&kept).contains("padding"));
        let mut r = RunState::default();
        r.begin(Waiter::Request {
            conn: 1,
            id: "r".into(),
            method: "session.send".into(),
            params: kept,
        });
        assert_eq!(
            r.current.as_ref().unwrap().session.as_deref(),
            Some("ses_a")
        );
        assert!(r.current.as_ref().unwrap().bytes() < 200);
    }

    /// Round three, item B: a launching run is called off until it starts, never after.
    #[test]
    fn a_launch_is_called_off_only_before_it_starts() {
        let state = AtomicU8::new(PENDING);
        assert!(call_off(&state));
        assert!(!may_launch(&state), "called off: nothing launches");
        let state = AtomicU8::new(PENDING);
        assert!(may_launch(&state));
        assert!(
            !call_off(&state),
            "it launches: the request answers when it ends"
        );
    }
}
