//! Shelltown observes Codex threads (issue #30, decision 0017), whatever their origin: ChatGPT app, interactive CLI,
//! `codex exec`, editor extension. Read-only: nothing is ever written to `~/.codex`, no credentials are ever read
//! (`auth.json` is not opened), no link is followed, no path is taken from a file.
//!
//! * Sources: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (one file per thread), `~/.codex/archived_sessions/` (archiving
//!   moves the file there; deleting it makes it disappear), `~/.codex/session_index.jsonl` (thread names).
//! * Codex lists only its interactive threads (`thread/list`, hence its app's sidebar and `codex resume`): a `codex exec` run
//!   is never there, so once its run is over it is filed into Shelltown's archives like any ended session (`exec_run_over`).
//! * Watching by kqueue (recent folders, recent files, index); nothing is polled in a loop. An event
//!   triggers, 400 ms later, a pass on a dedicated thread that only re-reads what changed (by offset).
//! * The visibility rule is the one from decision 0016 (`shelltown_core::visibility::decide_codex`).
//!
//! Its parts: `scan` is one pass over `~/.codex`, on a dedicated thread; `threads` applies each thread read to its Shelltown
//! session. This root holds the watch's state and its passes: when one runs, the daemon's answer, a pass applied.
mod scan;
mod threads;
use super::{codexdaemon, Target};
use crate::engine::Engine;
use crate::guard::Submit;
use crate::util::{log, now_ms};
use scan::{scan_codex, Cached, CodexScan};
use shelltown_core::codexlog::RolloutState;
use shelltown_core::protocol::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use threads::is_exec;

/// Wait after an event before passing again: Codex writes several files in a row.
const SETTLE_MS: u64 = 400;
/// Two passes never follow each other more closely.
const MIN_GAP_MS: u64 = 1_000;
/// Re-check of "in progress" turns (a turn that goes quiet produces no event).
const TICK_WORKING_MS: u64 = 30_000;
/// Interval between two questions to the daemon, while an observed thread is working.
const DAEMON_POLL_MS: u64 = 2_000;
/// While an observed thread is working, a pass follows the previous one: a write that lands between reading a file and
/// setting up its watch produces no event (the end of a turn would go unnoticed).
const WORKING_RESCAN_MS: u64 = 5_000;

/// What the watch keeps from one pass to the next.
#[derive(Default)]
pub struct CodexWatchState {
    /// When the observer first saw each new thread it leaves to a hosted Codex (`hosted_codex_awaits`), in ms: the wait is counted
    /// from there, not from the thread's start (issue 123).
    pub awaiting: HashMap<String, u64>,
    inflight: bool,
    again: bool,
    /// Time of the next requested pass (0: none).
    pub scan_at: u64,
    last_scan: u64,
    cache: HashMap<String, Cached>,
    watches: Vec<(u64, File)>,
    names: BTreeMap<String, String>,
    /// Last "filed" state applied to each thread (archived in Codex, or a `codex exec` run that is over): an archive done by
    /// hand in Shelltown holds until that changes.
    applied_archived: HashMap<String, bool>,
    signatures: HashMap<String, String>,
    /// States of the working threads, re-checked against the clock.
    working: HashMap<String, RolloutState>,
    /// Threads that Codex lists as not archived (interactive ones): Shelltown does not file them into the archives by itself.
    pub live: HashSet<String>,
    next_working_check: u64,
    warned: bool,
    /// Threads that the daemon says are waiting for the person: for an approval (false) or for the answer to a question (true).
    waiting: HashMap<String, bool>,
    daemon_inflight: bool,
    next_daemon_at: u64,
    /// Complete list from the previous pass: with no change, no need to re-read the database to look for vanished threads.
    last_listed: HashMap<String, bool>,
}

/// A Codex thread started in the ChatGPT app or the `codex` command. Shelltown reads its state; the person continues it in
/// Shelltown's own terminal (`codex resume`, decision 0030), which the engine refuses while the thread looks open elsewhere.
pub fn codex_observed_capabilities(archived: bool) -> Capabilities {
    let deny = |code: &str| Capability {
        allowed: false,
        modes: Vec::new(),
        reason: Some(shelltown_core::label::Label::new(code)),
    };
    // Archived or not, the thread can be continued; the resume brings it back (decision 0032), and unarchives it in Codex when
    // Codex archived it.
    Capabilities {
        can_read: Capability {
            allowed: true,
            modes: vec!["state".into()],
            reason: Some(shelltown_core::label::Label::new("cap.read.codex_state")),
        },
        can_reply: Capability {
            allowed: true,
            modes: vec!["takeover".into()],
            reason: Some(shelltown_core::label::Label::new("cap.reply.takeover")),
        },
        can_approve: deny("cap.approve.codex_observed"),
        can_stop: deny("cap.stop.codex_observed"),
        can_resume: Capability {
            allowed: true,
            modes: vec!["takeover".into()],
            reason: archived.then(|| shelltown_core::label::Label::new("cap.resume.unarchive")),
        },
    }
}

impl Engine {
    fn codex_root(&self) -> PathBuf {
        Path::new(&self.o.home).join(".codex")
    }

    /// A thread that Codex lists as not archived is not filed into the archives by Shelltown by itself.
    pub(crate) fn codex_keeps_active(&self, provider: Option<&str>) -> bool {
        provider.is_some_and(|p| self.local.codexw.live.contains(p))
    }

    /// Codex is observed with the local adapter, unless the settings turn it off (and never when only counting).
    pub(super) fn codex_enabled(&self) -> bool {
        self.o.local
            && !self.o.count_only
            && self.settings.engine_bool("adapters.codex.enabled", true)
    }

    /// An event on Codex's files: a pass is asked for, `SETTLE_MS` later and at least `MIN_GAP_MS` after the last one.
    pub(super) fn codexw_event(&mut self) {
        if self.local.codexw.scan_at == 0 {
            let at = (now_ms() + SETTLE_MS).max(self.local.codexw.last_scan + MIN_GAP_MS);
            self.local.codexw.scan_at = at;
        }
    }

    /// When the watch wants the clock next (0: not at all).
    pub(super) fn codex_watch_next_wake(&self) -> u64 {
        let w = &self.local.codexw;
        let mut best = w.scan_at;
        if !w.working.is_empty() {
            for t in [w.next_working_check, w.next_daemon_at] {
                if t != 0 && (best == 0 || t < best) {
                    best = t;
                }
            }
        }
        best
    }

    /// The clock: a pass that is due, the working threads checked again, the daemon asked.
    pub(super) fn codex_watch_tick(&mut self, now: u64) {
        let at = self.local.codexw.scan_at;
        if at != 0 && now >= at {
            self.local.codexw.scan_at = 0;
            self.codex_scan();
        }
        let w = &self.local.codexw;
        if !w.working.is_empty() && now >= w.next_working_check {
            self.local.codexw.next_working_check = now + TICK_WORKING_MS;
            self.codex_recheck_working(now);
        }
        if !self.local.codexw.working.is_empty() && now >= self.local.codexw.next_daemon_at {
            self.codex_daemon_poll(now);
        }
    }

    /// While an observed thread is working, we ask the Codex daemon whether it is waiting for an approval (the files never
    /// say). Nothing is launched without the daemon's handle: Shelltown never starts Codex in order to observe.
    fn codex_daemon_poll(&mut self, now: u64) {
        self.local.codexw.next_daemon_at = now + DAEMON_POLL_MS;
        let (Some(bin), false) = (self.codex.bin.clone(), self.local.codexw.daemon_inflight) else {
            return;
        };
        let root = self.codex_root();
        if codexdaemon::control_socket(&root).is_none() {
            return;
        }
        let wanted: HashSet<String> = self.local.codexw.working.keys().cloned().collect();
        if wanted.is_empty() {
            return;
        }
        let env = self.codex_child_env();
        let asked = wanted.clone();
        let sent = self.guard.submit(
            "codex:daemon".into(),
            &root,
            move || codexdaemon::read_daemon(&bin, &env, &asked),
            move |e: &mut Engine, found| e.on_codex_daemon(wanted, found.flatten()),
        );
        if matches!(sent, Submit::Accepted | Submit::Joined) {
            self.local.codexw.daemon_inflight = true;
        }
    }

    /// The daemon's answer: a working thread that starts or stops waiting for an approval is shown so.
    fn on_codex_daemon(
        &mut self,
        wanted: HashSet<String>,
        found: Option<HashMap<String, codexdaemon::DaemonStatus>>,
    ) {
        self.local.codexw.daemon_inflight = false;
        let Some(found) = found else {
            return;
        };
        let now = now_ms();
        for thread in wanted {
            // A thread that the daemon does not load (`exec` process, app) is not "waiting": we do not know.
            let waiting = found
                .get(&thread)
                .filter(|s| s.waiting_on_approval || s.waiting_on_input)
                .map(|s| !s.waiting_on_approval);
            // The thread finished in the meantime: the answer is stale.
            let Some(st) = self.local.codexw.working.get(&thread).cloned() else {
                continue;
            };
            let changed = match waiting {
                Some(question) => {
                    self.local.codexw.waiting.insert(thread.clone(), question) != Some(question)
                }
                None => self.local.codexw.waiting.remove(&thread).is_some(),
            };
            if !changed {
                continue;
            }
            if let Some(sid) = self.codex_session_of(&thread) {
                self.codex_apply_state(&sid, &thread, &st, now);
            }
        }
        self.flush_all();
    }

    /// Starts a pass on a dedicated thread; one asked for during another follows it.
    pub(super) fn codex_scan(&mut self) {
        if !self.codex_enabled() {
            return;
        }
        if self.local.codexw.inflight {
            self.local.codexw.again = true;
            return;
        }
        let root = self.codex_root();
        let listed = root.clone();
        let cache = std::mem::take(&mut self.local.codexw.cache);
        let now = now_ms();
        let sent = self.guard.submit(
            "scan:codex".into(),
            &root,
            move || scan_codex(listed, cache, now),
            move |e: &mut Engine, found| e.on_codex_scanned(found),
        );
        match sent {
            Submit::Accepted | Submit::Joined => self.local.codexw.inflight = true,
            Submit::Rejected => self.local.codexw.scan_at = now_ms() + 5_000,
        }
    }

    fn on_codex_scanned(&mut self, found: Option<CodexScan>) {
        self.local.codexw.inflight = false;
        let again = std::mem::take(&mut self.local.codexw.again);
        self.local.codexw.last_scan = now_ms();
        match found {
            None => self.local.codexw.scan_at = now_ms() + 5_000,
            Some(scan) => self.apply_codex_scan(scan),
        }
        if again {
            self.codexw_event();
        }
    }

    /// A pass applied: its watches replace the previous ones, each changed thread applied (the most recent first), titles
    /// taken from Codex's index, and the threads gone from its folders hidden.
    fn apply_codex_scan(&mut self, scan: CodexScan) {
        for (token, _) in std::mem::take(&mut self.local.codexw.watches) {
            self.local.targets.remove(&token);
        }
        for handle in scan.handles {
            let token = self.local.new_token(Target::Codex);
            if self.watcher.watch_file(handle.as_raw_fd(), token).is_ok() {
                self.local.codexw.watches.push((token, handle));
            } else {
                self.local.targets.remove(&token);
            }
        }
        self.local.codexw.cache = scan.cache;
        self.local.codexw.names = scan.names;
        if scan.more {
            self.local.codexw.scan_at = now_ms() + MIN_GAP_MS;
        }
        if !scan.present {
            if !self.local.codexw.warned {
                self.local.codexw.warned = true;
                log("codex.watch", "~/.codex is absent: no thread to observe");
            }
            return;
        }
        let now = now_ms();
        let mut fresh = self.codex_scene_count();
        let mut changed = scan.changed;
        // Most recent first: if the ceiling of new threads is reached, it is the oldest that wait.
        changed.sort_by_key(|s| std::cmp::Reverse(s.state.last_event_ms.unwrap_or(0)));
        for seen in changed {
            self.apply_codex_thread(seen, now, &mut fresh);
        }
        let cache = &self.local.codexw.cache;
        self.local.codexw.live = scan
            .all
            .iter()
            .filter(|(id, archived)| {
                !**archived
                    && !cache
                        .get(*id)
                        .and_then(|c| c.state.meta.as_ref())
                        .is_some_and(is_exec)
            })
            .map(|(id, _)| id.clone())
            .collect();
        let titles: Vec<(String, String)> = self
            .local
            .codexw
            .names
            .iter()
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect();
        for (id, name) in titles {
            self.codex_retitle(&id, &name);
        }
        if scan.complete && scan.all != self.local.codexw.last_listed {
            self.codex_hide_vanished(&scan.all);
            self.local.codexw.last_listed = scan.all;
        }
        if !self.local.codexw.working.is_empty() && self.local.codexw.scan_at == 0 {
            self.local.codexw.scan_at = now_ms() + WORKING_RESCAN_MS;
        }
        self.codex_set_adapter_active();
        self.flush_all();
    }

    /// The Codex adapter is active: published when that changes.
    fn codex_set_adapter_active(&mut self) {
        let Some(a) = self
            .adapters
            .iter_mut()
            .find(|a| a.id == SessionSource::Codex)
        else {
            return;
        };
        if a.state != AdapterState::Active || a.reason.is_some() {
            a.state = AdapterState::Active;
            a.reason = None;
            let adapter = a.clone();
            self.emit(
                "adapter.updated",
                crate::engine::Audience::All,
                None,
                &AdapterUpdatedEvent { adapter },
            );
        }
    }

    /// Number of observed (not driven) Codex threads that are on stage.
    fn codex_scene_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|e| e.session.source == SessionSource::Codex && !e.demo)
            .count()
    }
}

/// Lines of a fake `~/.codex`, shared by the tests of `scan` and `threads`.
#[cfg(test)]
mod fixtures {
    use shelltown_core::ids::random_hex;
    use std::path::{Path, PathBuf};

    pub(super) const ID_A: &str = "01a1bb1f-0131-7971-8321-b23de074d5dc";
    pub(super) const ID_B: &str = "01a1bb2d-4a14-71e2-9193-3c78e7d56e2b";

    pub(super) fn line(ts: &str, kind: &str, payload: &str) -> String {
        format!("{{\"timestamp\":\"{ts}\",\"type\":\"{kind}\",\"payload\":{payload}}}\n")
    }

    pub(super) fn meta(id: &str, cwd: &str, originator: &str) -> String {
        line(
            "2026-11-08T12:00:00.000Z",
            "session_meta",
            &format!("{{\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"originator\":\"{originator}\",\"source\":\"exec\"}}"),
        )
    }

    pub(super) fn started() -> String {
        line(
            "2026-11-08T12:00:01.000Z",
            "event_msg",
            "{\"type\":\"task_started\"}",
        )
    }

    pub(super) fn done() -> String {
        line(
            "2026-11-08T12:00:09.000Z",
            "event_msg",
            "{\"type\":\"task_complete\"}",
        )
    }

    pub(super) fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub(super) fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mt-codexwatch-{tag}-{}", random_hex(6)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
