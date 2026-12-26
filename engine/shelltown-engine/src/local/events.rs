//! What moves the Claude-local adapter: a watch event, led to the part its token designates, and the clock (transcripts
//! read by slices, `claude agents`, the history, reads of `~/.claude` to retry), plus a full look after the Mac wakes.
use super::{Target, SLICE_BYTES};
use crate::engine::Engine;
use crate::util::now_ms;
use crate::watcher::WatchKind;
use std::time::{Duration, Instant};

impl Engine {
    /// A watch event, led to the part its token designates.
    pub fn on_watch(&mut self, token: u64, kind: WatchKind) {
        let Some(target) = self.local.targets.get(&token).cloned() else {
            return;
        };
        match target {
            Target::ParentDir => {
                self.watch_dirs();
                self.scan_sessions();
                self.check_pending();
                self.update_local_adapter();
            }
            Target::SessionsDir => {
                if matches!(kind, WatchKind::File { gone: true }) {
                    self.local.sessions_dir = None;
                    self.watch_dirs();
                }
                self.scan_sessions();
            }
            Target::ProjectsRoot => {
                if matches!(kind, WatchKind::File { gone: true }) {
                    self.local.projects_dir = None;
                    self.watch_dirs();
                }
                self.check_pending();
            }
            Target::ProjectDir => {
                self.check_pending();
                let awaited: Vec<String> = self.local.awaiting_subagents.iter().cloned().collect();
                for uuid in awaited {
                    if let Some(session) = self.local.by_provider.get(&uuid).cloned() {
                        self.scan_subagents(&session, &uuid);
                    }
                }
            }
            Target::SessionFile(pid) => {
                if matches!(kind, WatchKind::File { gone: true }) {
                    self.local.targets.remove(&token);
                    if let Some(p) = self.local.procs.get_mut(&pid) {
                        p.file = None;
                        p.token = None;
                    }
                }
                self.read_session_file(pid);
            }
            Target::ProcExit(pid) => {
                self.local.targets.remove(&token);
                self.on_process_exit(pid);
            }
            Target::Transcript(key) => {
                if matches!(kind, WatchKind::File { gone: true }) {
                    self.reopen_tail(&key);
                }
                self.pump_tail(&key, SLICE_BYTES);
            }
            Target::SubagentsDir(uuid) => {
                if let Some(session) = self.local.by_provider.get(&uuid).cloned() {
                    self.scan_subagents(&session, &uuid);
                }
            }
            Target::Desktop => self.desktop_event(),
            Target::Codex => self.codexw_event(),
            Target::MemoryDir => self.memory_touch(),
        }
    }

    /// When the adapter wants the clock next: the earliest of its parts' deadlines (`None`: none).
    pub fn local_next_wake(&self) -> Option<u64> {
        let l = &self.local;
        let mut best: Option<u64> = None;
        let mut consider = |t: u64| {
            if t != 0 {
                best = Some(best.map_or(t, |b: u64| b.min(t)));
            }
        };
        if !l.backlog.is_empty() {
            consider(l.next_backlog_at.max(1));
        }
        if self.o.agents_cli && !l.agents_running {
            consider(l.next_agents_at);
        }
        if l.history_job.is_some() || !l.history_queue.is_empty() {
            consider(l.next_history_at.max(1));
        }
        consider(l.next_history_scan);
        consider(l.retry_at);
        consider(l.desktop.scan_at);
        consider(self.codex_watch_next_wake());
        if let Some(t) = self.place_next_wake() {
            consider(t);
        }
        best
    }

    /// Not all of the first reads at startup have responded.
    pub fn local_startup_pending(&self) -> bool {
        self.local.scan_inflight || !self.local.place.parked.is_empty()
    }

    /// The clock: the work of each part that is due.
    pub fn local_tick(&mut self, now: u64) {
        self.place_tick(now);
        if !self.local.started {
            return;
        }
        self.desktop_tick(now);
        self.codex_watch_tick(now);
        if self.local.retry_at != 0 && now >= self.local.retry_at {
            // A read of `~/.claude` had not responded in time: we come back, through dedicated threads.
            self.local.retry_at = 0;
            self.watch_dirs();
            self.scan_sessions();
            self.check_pending();
        }
        if !self.local.backlog.is_empty() && now >= self.local.next_backlog_at {
            self.pump_backlog();
        }
        if self.o.agents_cli
            && !self.local.agents_running
            && self.local.next_agents_at != 0
            && now >= self.local.next_agents_at
        {
            self.start_agent_list(now);
        }
        if self.local.next_history_scan != 0 && now >= self.local.next_history_scan {
            self.history_scan();
        }
        if (self.local.history_job.is_some() || !self.local.history_queue.is_empty())
            && now >= self.local.next_history_at
        {
            self.history_step(now);
        }
    }

    /// Works through the backlog in slices, never taking more than half of the time.
    fn pump_backlog(&mut self) {
        let started = Instant::now();
        while let Some(key) = self.local.backlog.pop_front() {
            self.pump_tail(&key, SLICE_BYTES);
            if started.elapsed() > Duration::from_millis(8) {
                break;
            }
        }
        let spent = started.elapsed().as_millis() as u64;
        self.local.next_backlog_at = now_ms() + spent.max(1);
    }

    /// The Mac woke up: a process that ended during the sleep is seen as gone, and everything is looked at again (session
    /// files, Claude Desktop, Codex, `claude agents`, the history).
    pub(crate) fn local_wake(&mut self, now: u64) {
        if !self.local.started {
            return;
        }
        let gone: Vec<_> = self
            .local
            .procs
            .iter()
            .filter(|(pid, p)| p.alive && !crate::util::process_exists(**pid))
            .map(|(pid, _)| *pid)
            .collect();
        for pid in gone {
            self.on_process_exit(pid);
        }
        self.scan_sessions();
        self.desktop_scan();
        self.codex_scan();
        self.local.next_agents_at = now;
        self.local.next_history_scan = now;
    }
}
