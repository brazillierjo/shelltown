//! Startup of the Claude-local adapter: `sessions/` and `projects/` opened and watched (while one is missing, its nearest
//! existing parent is), the sessions known from before that have no process any more, and the adapter's status.
use super::{Target, CLAUDE_RETRY_MS};
use crate::engine::{Audience, Engine};
use crate::util::now_ms;
use shelltown_core::derive::Signal;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::safeio::{open_dir, open_dir_follow};
use std::os::fd::AsRawFd;
use std::time::Duration;

const PROBE_WAIT: Duration = Duration::from_millis(100);

impl Engine {
    /// Starts the adapter: Claude Desktop's index, Codex's files and `~/.claude` read and watched, and the sessions known from
    /// before that have no process any more said so; `claude agents` and the history come a moment later.
    pub fn local_start(&mut self) {
        if !self.o.local {
            return;
        }
        self.local.started = true;
        self.desktop_scan();
        self.codex_scan();
        self.watch_dirs();
        self.scan_sessions();
        // What was known and no longer has a process: we say so, without deducing an end.
        let orphans: Vec<String> = self
            .sessions
            .iter()
            .filter(|(id, e)| !e.demo && !self.local.session_proc.contains_key(*id))
            .map(|(id, _)| id.clone())
            .collect();
        let now = now_ms();
        for id in orphans {
            if let Some(entry) = self.sessions.get_mut(&id) {
                // A session that Shelltown was driving and that was working when the app closed (or the engine crashed): its
                // process went down with it. Said as such, with the next step, instead of "process lost".
                let driven = crate::sessions::driven_here(&entry.session);
                // Whatever the state, it stays in the list until the person files it: a relaunch is not their gesture.
                entry.ended_with_app = driven;
                if driven && entry.facts.restored_as_active() {
                    let resumable = crate::sessions::resumes_on_send(&entry.session, false)
                        || (entry.session.source == SessionSource::Codex
                            && crate::sessions::is_thread_id(
                                entry.session.provider.session_id.as_deref().unwrap_or(""),
                            ));
                    entry
                        .facts
                        .apply(&Signal::StoppedWithApp { resumable }, now);
                } else {
                    // One that was at rest ended quietly with the app (nothing was interrupted): plainly stopped instead of
                    // "at rest" with no terminal. A message resumes it.
                    let at_rest = driven
                        && matches!(
                            entry.session.state,
                            SessionState::Idle | SessionState::Break | SessionState::Done
                        );
                    entry.facts.apply(
                        &Signal::ProcessGone {
                            clean_exit: at_rest,
                        },
                        now,
                    );
                }
            }
            self.refresh_session(&id);
        }
        if self.o.agents_cli {
            self.local.next_agents_at = now + 200;
        }
        if self.o.history && !self.o.count_only {
            self.local.next_history_scan = now + 1_000;
        }
        self.update_local_adapter();
    }

    /// The adapter's status, published when it changes: not started yet, active, or `~/.claude` missing.
    pub(super) fn update_local_adapter(&mut self) {
        let exists = self.local.home_exists.unwrap_or(true);
        let version = self
            .sessions
            .values()
            .find_map(|e| e.session.provider.version.clone());
        let Some(adapter) = self
            .adapters
            .iter_mut()
            .find(|a| a.id == SessionSource::ClaudeLocal)
        else {
            return;
        };
        let (state, reason) = if !self.local.started {
            (AdapterState::Inactive, Some(Label::new("adapter.not_yet")))
        } else if exists {
            (AdapterState::Active, Some(Label::new("adapter.not_tested")))
        } else {
            (
                AdapterState::Unavailable,
                Some(Label::new("adapter.claude_home_missing")),
            )
        };
        if adapter.state != state || adapter.version != version || adapter.reason != reason {
            adapter.state = state;
            adapter.reason = reason;
            adapter.version = version;
            let snapshot = adapter.clone();
            self.emit(
                "adapter.updated",
                Audience::All,
                None,
                &AdapterUpdatedEvent { adapter: snapshot },
            );
        }
    }

    /// Does the `.claude` folder respond? A `stat` on a dedicated thread, for at most `PROBE_WAIT`.
    fn probe_claude_home(&mut self) -> bool {
        let home = self.o.claude_home.clone();
        let probed = home.clone();
        match self
            .guard
            .call("probe:claude-home".into(), &home, PROBE_WAIT, move || {
                std::fs::metadata(&probed).is_ok_and(|m| m.is_dir())
            }) {
            Ok(exists) => {
                if self.local.home_exists != Some(exists) {
                    self.local.home_exists = Some(exists);
                    self.update_local_adapter();
                }
                true
            }
            Err(_) => {
                self.local.retry_at = now_ms() + CLAUDE_RETRY_MS;
                false
            }
        }
    }

    fn open_dirs(&mut self) {
        if self.local.sessions_dir.is_none() {
            if let Ok(dir) = open_dir(&self.local.sessions_path) {
                let token = self.local.new_token(Target::SessionsDir);
                let _ = self.watcher.watch_file(dir.as_raw_fd(), token);
                self.local.sessions_dir = Some(dir);
            }
        }
        if self.local.projects_dir.is_none() {
            if let Ok(dir) = open_dir(&self.local.projects_path) {
                let token = self.local.new_token(Target::ProjectsRoot);
                let _ = self.watcher.watch_file(dir.as_raw_fd(), token);
                self.local.projects_dir = Some(dir);
            }
        }
    }

    /// Opens `sessions/` and `projects/`. As long as one is missing, we watch the nearest existing parent: Claude Code
    /// creates these folders on its first launch, and a short session would be over before any timer.
    pub(super) fn watch_dirs(&mut self) {
        // `~/.claude` may be on a volume that no longer responds: a bounded probe first, otherwise we do not touch it.
        if !self.probe_claude_home() {
            return;
        }
        self.open_dirs();
        if self.local.sessions_dir.is_some() && self.local.projects_dir.is_some() {
            self.local.parent_watch = None;
            return;
        }
        let mut at = self.o.claude_home.clone();
        loop {
            if let Ok(dir) = open_dir_follow(&at) {
                if self
                    .local
                    .parent_watch
                    .as_ref()
                    .is_none_or(|(path, _)| *path != at)
                {
                    let token = self.local.new_token(Target::ParentDir);
                    if self.watcher.watch_file(dir.as_raw_fd(), token).is_ok() {
                        self.local.parent_watch = Some((at, dir));
                    } else {
                        self.local.targets.remove(&token);
                    }
                }
                break;
            }
            if !at.pop() {
                break;
            }
        }
        // Created in the meantime: the watch set up afterwards would not say so.
        self.open_dirs();
        if self.local.sessions_dir.is_some() && self.local.projects_dir.is_some() {
            self.local.parent_watch = None;
        }
    }
}
