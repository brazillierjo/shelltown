//! Remote Control: a Claude Code conversation Shelltown runs can be followed and continued
//! from claude.ai/code and the Claude app. The CLI takes it only when it starts (`remoteControlAtStartup`, `launch.rs`), and Shelltown
//! never types `/remote-control` (a text it composes never begins with `/`), so changing it for a running conversation relaunches
//! its CLI in place (`session.remoteControl`):
//! - only at rest: an empty prompt, no dialog, nothing queued or being written, not in a running meeting; never during a turn;
//! - the choice is kept in the store first, then the CLI is ended (SIGTERM) and the request waits, off the engine loop
//!   (`runs.rs`), for its process to be gone; handled again, it applies that end if its event is not read yet and resumes the same
//!   conversation with `resume_in_place`, every check of a resume made again (never two writers);
//! - a stop or an archive of the session meanwhile drops the request (`drop_session`): the CLI stays ended.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{ReqError, Res};
use crate::runs::Outcome;
use crate::util::now_ms;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::vtscreen::Cli;
use std::time::{Duration, Instant};

/// How long the request waits for the CLI it ended to be gone (Claude Code ends within a second on SIGTERM).
const END_WAIT: Duration = Duration::from_secs(10);
/// After the process is gone, a moment for its end to reach the engine (its pseudo-terminal, the process watch) first.
const END_SETTLE: Duration = Duration::from_millis(300);

/// The store key of the choice made for one conversation: "1" or "0".
fn choice_key(sid: &str) -> String {
    format!("remote_control:{sid}")
}

fn refused(code: &str) -> ReqError {
    ReqError::because(ErrorCode::CapabilityDenied, Some(Label::new(code)))
}

impl Engine {
    /// Whether a Claude Code launch of this conversation (`None`: a new one) starts Remote Control: the choice made for it, else
    /// the setting `claude.remoteControl` (on by default). Never in the demo.
    pub(crate) fn remote_control_for(&self, sid: Option<&str>) -> bool {
        if self.demo_status.active {
            return false;
        }
        sid.and_then(|s| self.store.meta(&choice_key(s)).ok().flatten())
            .map_or_else(
                || self.settings.engine_bool("claude.remoteControl", true),
                |v| v == "1",
            )
    }

    /// `session.remoteControl`: the choice for one conversation, and its CLI relaunched with it when it runs.
    pub(crate) fn h_session_remote_control(
        &mut self,
        _conn: ConnId,
        p: SessionRemoteControlParams,
    ) -> Res<SessionRemoteControlResult> {
        let sid = p.session_id.as_str();
        self.wait_behind(sid)?;
        let session = self.known_session_pub(sid)?;
        if self.is_demo_pub(sid) || self.demo_status.active {
            return Err(refused("cap.remote_control.demo"));
        }
        if session.source == SessionSource::Codex {
            return Err(refused("cap.remote_control.codex"));
        }
        if !crate::sessions::claude_launched_here(session.source) {
            return Err(refused("cap.remote_control.observed"));
        }
        let ticket = self.run_ticket();
        // Handled again: the CLI this request ended is gone (or going), and the conversation resumes with the choice.
        if ticket.is_some() && self.hosted.relaunch.get(sid).copied() == ticket {
            return self.remote_control_resume(sid);
        }
        // What an earlier request left (it was dropped while it waited) does not count.
        self.hosted.relaunch.remove(sid);
        let Some(h) = self.hosted.procs.get(sid).filter(|h| h.cli == Cli::Claude) else {
            // No process: the choice is for its next launch.
            self.remote_control_record(sid, p.on)?;
            return self.remote_control_result(sid, false);
        };
        if h.remote_control == p.on && !h.stop_requested && !h.yield_requested {
            self.remote_control_record(sid, p.on)?;
            return self.remote_control_result(sid, false);
        }
        if self
            .meet
            .run
            .as_ref()
            .is_some_and(|r| r.running() && r.sessions().iter().any(|s| s == sid))
        {
            return Err(refused("cap.remote_control.meeting"));
        }
        if !self.hosted_at_rest(sid) {
            return Err(refused("cap.remote_control.busy"));
        }
        let Some(ticket) = ticket else {
            // Nothing could wait for the relaunch (never the case for this request, `runs::MAY_WAIT`).
            return Err(crate::runs::busy());
        };
        let pid = h.handle.pid;
        let before = self.store.meta(&choice_key(sid)).ok().flatten();
        self.remote_control_record(sid, p.on)?;
        // The wait for its end is asked for first (off the engine loop; the guard thread sees it run until it is ended below):
        // without room for it, nothing is ended and nothing changes.
        let waited = self.run_for(&format!("relaunch:{ticket}"), Some(sid), move || {
            let end = Instant::now() + END_WAIT;
            while super::still_running(pid) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !super::still_running(pid) {
                std::thread::sleep(END_SETTLE);
            }
            Outcome::Ended
        });
        if !self.runs.is_parked() {
            let _ = match &before {
                Some(v) => self.store.set_meta(&choice_key(sid), v),
                None => self.store.delete_meta(&choice_key(sid)),
            };
            return Err(waited.err().unwrap_or_else(crate::runs::busy));
        }
        if let Some(h) = self.hosted.procs.get_mut(sid) {
            h.stop_requested = true;
            h.handle.terminate();
        }
        self.hosted.relaunch.insert(sid.to_string(), ticket);
        crate::util::log("hosted.remote_control_relaunch", sid);
        // Parked: this request is handled again from the start once the CLI is gone, and answered when the resume is done.
        Err(waited.err().unwrap_or_else(crate::runs::busy))
    }

    /// The second pass of a relaunch: the end of the CLI applied if its event is not read yet, then the conversation resumed.
    fn remote_control_resume(&mut self, sid: &str) -> Res<SessionRemoteControlResult> {
        if let Some(h) = self.hosted.procs.get(sid) {
            let (pid, generation) = (h.handle.pid, h.generation);
            if !h.stop_requested {
                // Something else brought it back meanwhile, with the choice already recorded: nothing more to do.
                self.hosted.relaunch.remove(sid);
                return self.remote_control_result(sid, true);
            }
            if super::still_running(pid) {
                // It did not end within `END_WAIT`: the choice stays for its next launch.
                self.hosted.relaunch.remove(sid);
                return Err(ReqError::because(
                    ErrorCode::ProviderError,
                    Some(Label::new("error.provider_error")),
                ));
            }
            self.hosted_exit(sid, generation, None, None);
            // Its session file may still name it as alive: that process is gone, it holds the conversation no more.
            self.local_process_gone(pid);
        }
        let resumed = self.resume_in_place(sid, None, None);
        if self.runs.is_parked() {
            // Waiting for another run (the agent list, the signature, the login environment): handled again after it.
            return Err(resumed.err().unwrap_or_else(crate::runs::busy));
        }
        self.hosted.relaunch.remove(sid);
        resumed?;
        self.remote_control_result(sid, true)
    }

    fn remote_control_record(&mut self, sid: &str, on: bool) -> Res<()> {
        self.store
            .set_meta(&choice_key(sid), if on { "1" } else { "0" })
            .map_err(crate::requests::from_store)
    }

    fn remote_control_result(
        &mut self,
        sid: &str,
        relaunched: bool,
    ) -> Res<SessionRemoteControlResult> {
        self.refresh_session(sid);
        self.flush_all();
        Ok(SessionRemoteControlResult {
            session: self.known_session_pub(sid)?,
            relaunched,
        })
    }

    /// A hosted CLI that may be ended and resumed without losing anything: at an empty prompt (`hosted_idle`), nothing in its queue
    /// or being written, nothing of its outbox still to deliver, not already ending.
    fn hosted_at_rest(&self, sid: &str) -> bool {
        let Some(h) = self.hosted.procs.get(sid) else {
            return false;
        };
        !h.stop_requested
            && !h.yield_requested
            && h.queue.is_empty()
            && h.inflight.is_none()
            && self.hosted_idle(sid, now_ms())
            && !self
                .pending_for(sid)
                .iter()
                .any(crate::pending::PendingSend::is_unsent)
    }
}
