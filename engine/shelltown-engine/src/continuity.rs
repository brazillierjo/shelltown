//! Continuity (issue #39): what closing the app would stop, asked by the native host before it quits.
//!
//! Nothing here acts: the counts are read from the world the engine already holds. The confirmation itself lives in the host
//! (`AppDelegate.applicationShouldTerminate`); the engine only answers `host.quitImpact`.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::Res;
use crate::util::log;
use shelltown_core::protocol::*;
use std::collections::HashSet;

impl Engine {
    /// `(sessions, meetings)` that a quit would stop right now. The counts do not overlap: a meeting counts for one whatever the
    /// number of its agents. The demo's simulated sessions, and a meeting of them, stop nothing real: never counted, so quitting
    /// in the demo asks nothing.
    pub(crate) fn quit_impact(&self) -> (u64, u64) {
        let members: HashSet<&str> = match &self.meet.run {
            Some(run) if run.running() => run.sessions().iter().map(String::as_str).collect(),
            _ => HashSet::new(),
        };
        let meetings = u64::from(members.iter().any(|id| !self.is_simulated(id)));
        let mut sessions = 0;
        let unsent = self.unsent_sessions();
        for (id, entry) in &self.sessions {
            if members.contains(id.as_str()) || entry.demo || !self.hosted_has(id) {
                continue;
            }
            // A CLI hosted in Shelltown's own terminal ends with the app (decision 0030).
            sessions += u64::from(
                entry.session.state.is_busy()
                    || self.hosted_queue_len(id) > 0
                    || unsent.contains(id),
            );
        }
        (sessions, meetings)
    }

    /// The host says which screen holds Shelltown's main window: the notch opens there (decision 0031).
    pub(crate) fn h_host_window_screen(
        &mut self,
        _conn: ConnId,
        p: HostWindowScreenParams,
    ) -> Res<HostWindowScreenResult> {
        let display = p
            .display
            .map(u32::try_from)
            .transpose()
            .map_err(|_| crate::requests::bad_request())?;
        let applied = self
            .decisions
            .as_ref()
            .map(|d| d.set_shelltown_display(display))
            .is_some();
        Ok(HostWindowScreenResult { applied })
    }

    pub(crate) fn h_host_quit_impact(
        &mut self,
        _conn: ConnId,
        _p: HostQuitImpactParams,
    ) -> Res<HostQuitImpactResult> {
        let (sessions, meetings) = self.quit_impact();
        Ok(HostQuitImpactResult {
            sessions,
            meetings,
            queued_messages: self.unsent_sends().count() as u64,
        })
    }
}

impl Engine {
    /// A session of the demo: simulated, nothing real runs behind it.
    fn is_simulated(&self, id: &str) -> bool {
        self.sessions.get(id).is_some_and(|e| e.demo)
    }

    /// The durable sends not delivered yet, of real sessions only.
    fn unsent_sends(&self) -> impl Iterator<Item = super::pending::PendingSend> + '_ {
        self.pending_all()
            .into_iter()
            .filter(|r| r.is_unsent() && !self.is_simulated(&r.session))
    }

    fn unsent_sessions(&self) -> HashSet<String> {
        self.unsent_sends().map(|r| r.session).collect()
    }

    pub(crate) fn h_host_power(
        &mut self,
        conn: ConnId,
        p: HostPowerParams,
    ) -> Res<HostPowerResult> {
        self.require_host(conn)?;
        let now = crate::util::now_ms();
        if p.event == HostPowerParamsEvent::Sleep {
            self.sleep_at.get_or_insert(now);
            self.persist_dirty(true);
            return Ok(HostPowerResult { refreshed: false });
        }
        self.power_wake(now);
        Ok(HostPowerResult { refreshed: true })
    }

    pub(crate) fn power_wake(&mut self, now: u64) {
        let gap = self.sleep_at.take().map_or(0, |at| now.saturating_sub(at));
        for e in self.sessions.values_mut() {
            e.facts.pause_elapsed(gap);
            if let Some(at) = &mut e.stopped_at {
                *at = at.saturating_add(gap);
            }
            if let Some(at) = &mut e.lost_at {
                *at = at.saturating_add(gap);
            }
        }
        if let Some(decisions) = &self.decisions {
            decisions.wake_at(now);
        }
        self.hosted_wake(gap, now);
        self.local_wake(now);
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        for id in ids {
            self.refresh_session(&id);
        }
        let pages: Vec<_> = self
            .conns
            .iter()
            .filter(|(_, c)| c.ready && c.transport != crate::engine::Transport::Notch)
            .map(|(id, _)| *id)
            .collect();
        for id in pages {
            self.send_reset(id, "sync.wake");
        }
        self.flush_all();
    }

    /// Only process groups born in our pty may be stopped (see `group_is_ours`). Only the engine that holds the data folder's
    /// instance lock cleans: a second engine on the same folder must never kill the live engine's CLIs.
    pub(crate) fn cleanup_hosted_children(&mut self) {
        if !self.instance_owner {
            log(
                "continuity",
                "another engine holds the data folder: no cleanup",
            );
            return;
        }
        let boundary = crate::util::process_started_at(std::process::id() as i32)
            .unwrap_or_else(crate::util::now_ms);
        for (pid, started) in self.store.children().unwrap_or_default() {
            if pid > 1 && group_is_ours(pid, started, boundary) {
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
            }
            let _ = self.store.child_delete(pid);
        }
    }
}

/// Exclusive lock on `<data>/engine.lock`, held for the life of the process (the kernel drops it with the process).
/// `(file, owner)`: `owner` is false when another engine holds it, or when the answer is unknown.
pub(crate) fn take_instance_lock(dir: &std::path::Path) -> (Option<std::fs::File>, bool) {
    use std::os::fd::AsRawFd;
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("engine.lock"))
    else {
        return (None, false);
    };
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        (Some(file), true)
    } else {
        (None, false)
    }
}

/// Is the recorded process group one Shelltown's pty made, and not something else now carrying that number?
/// Either the leader is alive with exactly the recorded start time; or the leader is gone (a crash: it dies on SIGHUP while
/// its children, same group, survive) and every member of the group started between the recorded start and `boundary`
/// (this engine's own start). A group with any other member, or whose number belongs to a live unrelated process, is left alone.
fn group_is_ours(pid: i32, started: u64, boundary: u64) -> bool {
    if crate::util::process_started_at(pid) == Some(started) {
        return unsafe { libc::getpgid(pid) } == pid;
    }
    if crate::util::process_exists(pid) {
        return false;
    }
    let mut buf = [0 as libc::pid_t; 512];
    let n = unsafe {
        libc::proc_listpgrppids(
            pid,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as libc::c_int,
        )
    };
    if n <= 0 {
        return false;
    }
    // The count the call returns is not trusted (bytes or entries, depending on the release): the filled prefix is read.
    let members: Vec<libc::pid_t> = buf.iter().copied().take_while(|&m| m != 0).collect();
    !members.is_empty()
        && members.iter().all(|&m| {
            m > 1
                && unsafe { libc::getpgid(m) } == pid
                && crate::util::process_started_at(m).is_some_and(|t| t >= started && t < boundary)
        })
}

#[cfg(all(test, feature = "test-tools"))]
mod tests {
    use super::*;
    use crate::args::Options;
    use serde_json::Map;
    use shelltown_core::derive::{Facts, Signal};
    use shelltown_core::sessionfile::EntryKind;

    #[test]
    fn simulated_wake_excludes_sleep_from_live_session_timers() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let options = Options::parse(
            ["--client-fd", "3", "--count-only", "--no-local"]
                .into_iter()
                .map(str::to_string),
        )
        .unwrap();
        let mut e = Engine::new(options).unwrap();
        let now = crate::util::now_ms();
        let session = e.base_session(
            "ses_wake",
            "06e96aee-9c02-4528-8ad5-f8fea6e1f6ff",
            EntryKind::Unknown,
            None,
            None,
            now,
            now,
        );
        let mut facts = Facts::new();
        facts.apply(
            &Signal::TurnStarted {
                source: StateSource::Hook,
            },
            now,
        );
        e.sessions.insert(
            "ses_wake".into(),
            crate::engine::SessionEntry {
                session,
                facts,
                last_sent: Map::new(),
                provider_id: None,
                title_is_custom: false,
                demo: false,
                dirty: false,
                cwd: None,
                todos: vec![],
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: true,
                ended_with_app: false,
            },
        );
        e.sleep_at = Some(now);
        let gap = 28_800_000;
        e.power_wake(now + gap);
        assert_eq!(e.sleep_at, None);
        assert_eq!(
            e.sessions["ses_wake"]
                .facts
                .derive(now + gap, &e.current_timing())
                .state,
            SessionState::Working
        );
    }

    #[test]
    fn orphaned_group_of_a_dead_leader_is_cleaned_but_a_stranger_is_not() {
        // A forked leader of its own group (the engine's sources never spawn through `Command` outside `spawn.rs`).
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            unsafe {
                libc::setpgid(0, 0);
                if libc::fork() == 0 {
                    libc::execl(
                        c"/bin/sleep".as_ptr(),
                        c"sleep".as_ptr(),
                        c"30".as_ptr(),
                        std::ptr::null::<libc::c_char>(),
                    );
                    libc::_exit(127);
                }
                libc::sleep(1);
                libc::_exit(0);
            }
        }
        assert!(pid > 0);
        let started = crate::util::process_started_at(pid).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(group_is_ours(pid, started, started + 60_000), "live leader");
        assert!(
            !group_is_ours(pid, started + 1, started + 60_000),
            "wrong identity"
        );
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
        let boundary = crate::util::now_ms() + 1;
        assert!(
            !group_is_ours(pid, started + 60_000, boundary),
            "member older than the record"
        );
        assert!(
            !group_is_ours(pid, started, started),
            "member newer than the boundary"
        );
        assert!(
            group_is_ours(pid, started, boundary),
            "survivor of a dead leader"
        );
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }

    #[test]
    fn second_engine_does_not_take_the_instance_lock() {
        let dir = std::env::temp_dir().join(format!("shelltown-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (first, owner) = take_instance_lock(&dir);
        assert!(owner && first.is_some());
        let (second, owner2) = take_instance_lock(&dir);
        assert!(!owner2 && second.is_none());
        drop(first);
        assert!(take_instance_lock(&dir).1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
