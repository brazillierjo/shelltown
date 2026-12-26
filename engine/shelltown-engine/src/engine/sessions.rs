//! A session in the world: what its facts make of it (state, tool, waiting, capabilities), its arrival, its refresh and
//! its leaving for the archives.
use super::{session_map, Audience, Emptied, Engine, SessionEntry};
use crate::util::{log, now_ms};
use shelltown_core::derive::Timing;
use shelltown_core::label::{Label, LocalText, Locale};
use shelltown_core::protocol::*;

/// What `SessionEntry::sync_with_facts` found.
pub struct Synced {
    pub state_changed: bool,
    /// The facts alone show a turn under way, or a question it asks: a dialog on the screen then belongs to that turn, not to
    /// the CLI's start-up (a folder's trust) or to a picker the person opened.
    pub in_turn: bool,
}

impl SessionEntry {
    /// Applies to the session what its facts say.
    pub fn sync_with_facts(&mut self, now: u64, timing: &Timing) -> Synced {
        let mut derived = self.facts.derive(now, timing);
        let in_turn = matches!(
            derived.state,
            SessionState::Working
                | SessionState::Tool
                | SessionState::WaitingPermission
                | SessionState::WaitingAnswer
        );
        // The CLI Shelltown hosts is showing a question the person must answer (a trust question, a Codex approval): the session
        // waits for the person, whatever the transcript or the rollout says (they say "at rest"). Hook permission requests of
        // Claude Code already say so; this covers what no hook announces. Its question tool open (Codex's `request_user_input`,
        // read as Claude Code's `AskUserQuestion`): a question, not a permission (issue 151).
        let at_dialog = self.driver_alive
            && self.session.terminal.hosted == Some(true)
            && self.session.terminal.screen == Some(Some(TerminalInfoScreen::Dialog));
        let dialog = at_dialog.then(|| {
            let question = self.facts.current_tool().is_some_and(|t| {
                shelltown_core::tools::classify_tool(&t.name).icon == ToolIcon::Question
            });
            if question {
                (
                    SessionState::WaitingAnswer,
                    shelltown_core::derive::WaitKind::Question,
                )
            } else {
                (
                    SessionState::WaitingPermission,
                    shelltown_core::derive::WaitKind::Permission,
                )
            }
        });
        if let Some((state, _)) = dialog {
            if !matches!(
                derived.state,
                SessionState::WaitingPermission
                    | SessionState::WaitingAnswer
                    | SessionState::Stopped
            ) {
                derived = shelltown_core::derive::Derived {
                    state,
                    source: StateSource::Adapter,
                    reason: Some(Label::new("state.terminal_dialog")),
                };
            }
        }
        let s = &mut self.session;
        let state_changed = s.state != derived.state;
        if state_changed {
            s.state = derived.state;
            s.state_since = now;
        }
        s.state_source = derived.source;
        s.state_reason = derived.reason;
        s.process_alive = self.facts.process_alive();
        // A subagent runs inside its agent's process: once that process is gone, or the session stopped, none of them works any more.
        if s.state == SessionState::Stopped || s.process_alive == Some(false) {
            for row in &mut s.subagents {
                crate::local::end_if_at_work(row, SubagentState::Stopped, now);
            }
        }
        s.last_signal_at = self.facts.last_signal_at();
        let tool = self.facts.current_tool().cloned();
        match (&tool, &mut s.current_tool) {
            (Some(t), Some(current))
                if current.tool_use_id == t.tool_use_id && current.name == t.name => {}
            (Some(t), slot) => {
                let class = shelltown_core::tools::classify_tool(&t.name);
                *slot = Some(ToolActivity {
                    tool_id: shelltown_core::tools::tool_id(&t.name),
                    name: t.name.clone(),
                    label: LocalText::tool(&t.name),
                    icon: class.icon,
                    mcp_server: class.mcp_server,
                    started_at: t.started_at,
                    summary: t.summary.as_deref().map(|text| {
                        shelltown_core::neutralize::mask_secrets(
                            shelltown_core::neutralize::clip_chars(text, 160),
                        )
                        .text
                    }),
                    tool_use_id: t.tool_use_id.clone(),
                    subagent_id: None,
                });
            }
            (None, slot) => *slot = None,
        }
        s.terminal.command_active = self.facts.bash_active();
        let wait = self.facts.wait_kind().or(dialog.map(|(_, kind)| kind));
        let wants_wait = match wait {
            Some(shelltown_core::derive::WaitKind::Permission) => {
                Some(SessionWaitingKind::Permission)
            }
            Some(shelltown_core::derive::WaitKind::Question) => Some(SessionWaitingKind::Question),
            None => None,
        };
        match (wants_wait, &s.waiting) {
            (None, Some(_)) => s.waiting = None,
            (Some(kind), Some(current)) if current.kind == kind => {}
            (Some(kind), _) => {
                // A session observed without a hook: the status says it is waiting, without a request identifier.
                let (permission_id, question_id) = match kind {
                    SessionWaitingKind::Permission => (None, None),
                    SessionWaitingKind::Question => (
                        None,
                        Some(format!("qst_{}", s.id.trim_start_matches("ses_"))),
                    ),
                };
                s.waiting = Some(SessionWaiting {
                    kind,
                    permission_id,
                    question_id,
                    since: now,
                    queued: 0,
                });
            }
            (None, None) => {}
        }
        if derived.state == SessionState::Stopped {
            if s.ended_at.is_none() {
                s.ended_at = Some(now);
            }
            if self.stopped_at.is_none() {
                self.stopped_at = Some(now);
            }
        } else {
            self.stopped_at = None;
            s.ended_at = None;
        }
        if derived.state == SessionState::Unknown && s.process_alive == Some(false) {
            if self.lost_at.is_none() {
                self.lost_at = Some(now);
            }
        } else {
            self.lost_at = None;
        }
        // It runs again: once it ends, it is filed like any other.
        if self.stopped_at.is_none() && self.lost_at.is_none() {
            self.ended_with_app = false;
        }
        // The process of a session Shelltown drives is the driver; an observed Codex thread has none we know of.
        if crate::sessions::driven_here(s) {
            s.process_alive = Some(self.driver_alive);
        } else if s.source == SessionSource::Codex {
            s.process_alive = None;
        }
        s.capabilities = capabilities_for(s, self.driver_alive);
        Synced {
            state_changed,
            in_turn,
        }
    }
}

/// What a session offers, from where it comes from and whether the CLI process Shelltown hosts for it is alive. One function for
/// the session in the world and the one in the archives, so that the capability and `session.resume` always agree (decision
/// 0032): an archived conversation can be continued, and the resume brings it back.
pub fn capabilities_for(s: &Session, driver_alive: bool) -> Capabilities {
    // A session Shelltown drives is the CLI in a pseudo-terminal of the engine (decision 0030), whatever launched the row first
    // (`terminal.hosted` is absent on rows from before the terminal): stopped, it says "resume" like any other.
    if crate::sessions::driven_here(s) {
        return hosted_session_capabilities(s, driver_alive);
    }
    match s.source {
        // A thread observed in `~/.codex`: no known process.
        SessionSource::Codex => crate::local::codexwatch::codex_observed_capabilities(s.archived),
        _ => crate::local::local_capabilities(s.process_alive, &s.provider, s.archived),
    }
}

fn hosted_session_capabilities(s: &Session, driver_alive: bool) -> Capabilities {
    let codex = s.source == SessionSource::Codex;
    let mut caps = crate::hosted::hosted_capabilities(
        driver_alive,
        s.archived,
        if codex {
            shelltown_core::vtscreen::Cli::Codex
        } else {
            shelltown_core::vtscreen::Cli::Claude
        },
    );
    // A Codex session that never got its thread (the process ended first) has nothing to resume.
    if codex
        && !driver_alive
        && !crate::sessions::is_thread_id(s.provider.session_id.as_deref().unwrap_or(""))
    {
        for (cap, code) in [
            (&mut caps.can_reply, "cap.reply.ended"),
            (&mut caps.can_resume, "cap.resume.no_thread"),
        ] {
            cap.allowed = false;
            cap.modes = Vec::new();
            cap.reason = Some(Label::new(code));
        }
    }
    caps
}

impl Engine {
    /// A Claude Code conversation launched here, stopped, whose resume was refused because its transcript is gone. Only what the
    /// last resume found (`resume_in_place` keeps it in the store): nothing is looked for on disk here, at every refresh.
    fn transcript_gone(&self, id: &str) -> bool {
        let Some(entry) = self.sessions.get(id).filter(|e| !e.demo) else {
            return false;
        };
        crate::sessions::resumes_on_send(&entry.session, entry.driver_alive)
            && !self.hosted_has(id)
            && self
                .store
                .meta(&crate::sessions::transcript_gone_key(id))
                .ok()
                .flatten()
                .is_some()
    }

    pub(crate) fn is_demo_pub(&self, id: &str) -> bool {
        self.sessions.get(id).is_some_and(|e| e.demo)
    }

    /// Adds a session to the world and announces it. Its room already exists.
    pub fn add_session(&mut self, mut entry: SessionEntry) {
        self.show_room(&entry.session.room_id.clone());
        entry.last_sent = session_map(&entry.session, Some(Locale::Fr));
        let session = entry.session.clone();
        let room = session.room_id.clone();
        let id = session.id.clone();
        self.outbox.touch(&id);
        self.sessions.insert(id, entry);
        self.emit(
            "session.added",
            Audience::All,
            None,
            &SessionAddedEvent { session },
        );
        self.recount_room(&room);
        self.usage_changed();
        self.projects_changed();
    }

    /// Recomputes the state of a real session from its facts.
    pub fn refresh_session(&mut self, id: &str) {
        let timing = self.timing();
        let now = now_ms();
        let elsewhere = self.external_claude_pid(id).is_some();
        let transcript_gone = self.transcript_gone(id);
        let remote_control = self.hosted_remote_control(id);
        let Some(entry) = self.sessions.get_mut(id) else {
            return;
        };
        if entry.demo {
            return;
        }
        let Synced {
            state_changed,
            in_turn,
        } = entry.sync_with_facts(now, &timing);
        // How its CLI runs now: only a Claude Code in Shelltown's terminal says it (`Session.remoteControl`).
        entry.session.remote_control = remote_control;
        // A conversation Shelltown drives that another application holds now (Shelltown stepped aside for it): neither resumed nor
        // written to here until that application ends it, like a conversation started there (two writers).
        if elsewhere && crate::sessions::resumes_on_send(&entry.session, entry.driver_alive) {
            let caps = &mut entry.session.capabilities;
            for (cap, code) in [
                (&mut caps.can_reply, "cap.reply.elsewhere"),
                (&mut caps.can_resume, "cap.resume.elsewhere"),
            ] {
                cap.allowed = false;
                cap.modes = Vec::new();
                cap.reason = Some(Label::new(code));
            }
        }
        // A stopped conversation whose transcript is gone: its resume would refuse (`resume_in_place`), and the page says so.
        if transcript_gone && !elsewhere {
            let caps = &mut entry.session.capabilities;
            for (cap, code) in [
                (&mut caps.can_reply, "cap.resume.transcript_gone"),
                (&mut caps.can_resume, "cap.resume.transcript_gone"),
            ] {
                cap.allowed = false;
                cap.modes = Vec::new();
                cap.reason = Some(Label::new(code));
            }
        }
        if let Some(w) = entry
            .session
            .waiting
            .as_mut()
            .filter(|w| w.kind == SessionWaitingKind::Permission)
        {
            // The request of this session open on the notch: the page names it without looking it up.
            w.permission_id = self
                .permissions
                .values()
                .filter(|p| p.session_id == id)
                .max_by_key(|p| p.requested_at)
                .map(|p| p.id.clone());
        }
        if let (Some(decisions), Some(uuid)) = (&self.decisions, entry.provider_id.as_deref()) {
            // The notch closes when `status` leaves `waiting`; it names the session by its protocol identifier,
            // with its project and its branch (without them, it displayed "Unknown project" for a driven session).
            let project_name = entry
                .session
                .project_id
                .as_ref()
                .and_then(|p| self.projects.get(p))
                .map(|p| p.project.name.clone());
            decisions.note_session(
                uuid,
                crate::decisions::SessionInfo {
                    id: entry.session.id.clone(),
                    title: entry.session.title.clone(),
                    source: entry.session.source,
                    project_name,
                    branch: entry.session.branch.clone(),
                },
            );
            let waiting = matches!(
                entry.session.state,
                SessionState::WaitingPermission | SessionState::WaitingAnswer
            );
            // Codex has no hook: a question it asks during a turn (an approval, its question tool) goes to the notch to be seen,
            // answered in its terminal (issue 151). Not one of its start-up screens (a folder's trust), met before any turn.
            if waiting && in_turn && entry.session.source == SessionSource::Codex {
                let tool = entry
                    .facts
                    .current_tool()
                    .map_or("Codex", |t| t.name.as_str());
                decisions.terminal_request(
                    uuid,
                    entry.cwd.as_deref().unwrap_or_default(),
                    tool,
                    entry.session.terminal.hosted == Some(true),
                );
            }
            decisions.session_status(uuid, waiting);
        }
        let urgent = state_changed
            && matches!(
                entry.session.state,
                SessionState::WaitingPermission | SessionState::WaitingAnswer
            );
        self.session_changed(id, urgent);
        if state_changed {
            self.usage_changed();
            // A turn ended: the agent may have written a memory.
            if self.sessions.get(id).is_some_and(|e| {
                !matches!(e.session.state, SessionState::Working | SessionState::Tool)
            }) {
                self.memory_touch();
            }
        }
    }

    /// Sends to the archives: the character leaves the stage, the history stays.
    pub fn archive_session(&mut self, id: &str, now: u64) {
        let Some(entry) = self.sessions.get_mut(id) else {
            return;
        };
        entry.session.archived = true;
        entry.session.archived_at = Some(now);
        entry.session.remote_control = None;
        // Stored with the session so that its `session.archived` payload is right; later reads compute them again (`archived_view`).
        entry.session.capabilities = capabilities_for(&entry.session, false);
        entry.stopped_at = None;
        entry.lost_at = None;
        let room = entry.session.room_id.clone();
        let row = (
            entry.session.clone(),
            entry.provider_id.clone(),
            entry.title_is_custom,
        );
        self.flush_session(id);
        self.forget_windows(id);
        if let Err(e) = self.store.save_session(&row.0, row.1.as_deref(), row.2) {
            log("store.save_session", &e.to_string());
        }
        self.sessions.remove(id);
        self.rawlog.forget(id);
        self.local_session_archived(id);
        // Archived, it does not come back by itself: its room, left empty, goes now rather than after the linger.
        self.recount_room_inner(&room, Emptied::Close);
        self.usage_changed();
        self.projects_changed();
    }
}
