//! Resuming a session in a terminal of the engine (`session.resume`, or a message to a session with no process): the same
//! conversation relaunched with `--resume`, never while a process still writes it, never with more rights than it had.
use super::{
    claude_launched_here, discussion_cwd_key, is_uuid, mode_arg, Launch, APPROVED_SOURCES,
    DISCUSSION_TOOLS,
};
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{bad_request, from_store, not_found, ReqError, Res};
use crate::runs::Outcome;
use crate::spawn::run_capture;
use crate::util::{log, now_ms, process_exists};
use shelltown_core::derive::Signal;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::path::PathBuf;
use std::time::Duration;

/// The store key that keeps "the last resume found this conversation's transcript gone", for its capability.
pub(crate) fn transcript_gone_key(sid: &str) -> String {
    format!("transcript_gone:{sid}")
}

/// Where the transcript of a Claude Code conversation stands, for its resume (`claude_transcript`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TranscriptState {
    Present,
    /// No transcript, and no message of the conversation was ever read: it never got as far as its first message.
    NeverWritten,
    /// Messages were read from it, and the file is no longer there.
    Gone,
}

impl Engine {
    /// `session.resume`: the conversation relaunched in a terminal of the engine, once per idempotency key.
    pub(crate) fn h_session_resume(
        &mut self,
        _conn: ConnId,
        p: SessionResumeParams,
    ) -> Res<SessionResumeResult> {
        if p.idempotency_key.is_empty() || p.idempotency_key.len() > 128 {
            return Err(bad_request());
        }
        // The size of its message is checked before it may wait for anything (`runs.rs` keeps what waits).
        if let Some(text) = &p.prompt {
            super::message_fits(text)?;
        }
        // Behind a request on this session that waits for a run: handled after it, in order.
        self.wait_behind(&p.session_id)?;
        let cache_key = format!("{}:{}", p.session_id, p.idempotency_key);
        if self
            .store
            .idempotent_get("session.resume", &cache_key, now_ms())
            .map_err(from_store)?
            .is_some()
        {
            return Ok(SessionResumeResult {
                session_id: p.session_id,
                created_copy: false,
                copied_from: None,
            });
        }
        // Persist before a resume can submit its optional prompt; an ambiguous retry never launches again.
        self.store
            .idempotent_put("session.resume", &cache_key, &p.session_id, now_ms())
            .map_err(from_store)?;
        if self.is_demo_pub(&p.session_id) {
            // A simulation has no database.
            self.demo_take_over(&p.session_id)?;
        } else {
            if let Err(e) = self.resume_in_place(&p.session_id, p.prompt.as_deref(), None) {
                let _ = self.store.idempotent_delete("session.resume", &cache_key);
                return Err(e);
            }
        }
        Ok(SessionResumeResult {
            session_id: p.session_id,
            created_copy: false,
            copied_from: None,
        })
    }

    /// Relaunches the same conversation (`claude --resume <same id>`) in a terminal of the engine. `prompt` is its first
    /// message, queued under `key` (the idempotency key of a `session.send`) so that a retry of the same send finds it instead of
    /// writing it twice. Returns the message identifier, if there is a prompt.
    pub(crate) fn resume_in_place(
        &mut self,
        sid: &str,
        prompt: Option<&str>,
        key: Option<&str>,
    ) -> Res<Option<String>> {
        let session = self.known_session_pub(sid)?;
        if self.is_demo_pub(sid) {
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.resume.not_yet")),
            ));
        }
        // A prompt that would paste nothing is refused before anything is launched (a CLI started for nothing), and so is one over
        // the one size limit of a message (`message_fits`).
        if let Some(text) = prompt {
            if shelltown_core::termio::paste_message(text).is_none() {
                return Err(bad_request());
            }
            super::message_fits(text)?;
        }
        // Already running in a terminal of the engine: Shelltown's own process, not a second writer elsewhere.
        if let Some(done) = self.resume_of_hosted(sid, prompt) {
            return done.map(|()| None);
        }
        // A Codex thread comes back in a terminal of the engine too (`codex resume`, decision 0030).
        if session.source == SessionSource::Codex {
            return self.codex_resume(sid, prompt, key);
        }
        let uuid = session
            .provider
            .session_id
            .clone()
            .filter(|u| is_uuid(u))
            .ok_or_else(bad_request)?;
        // A `claude` it may run, its signature checked off the engine loop the first time (the request waits, not the interface).
        self.claude_usable()?;
        // A conversation started in Claude Desktop or a terminal is taken over (decision 0025); what a script or the daemon
        // runs is not a conversation to continue.
        let taking_over = session.source == SessionSource::ClaudeLocal;
        if taking_over && !crate::local::takeover_possible(&session.provider) {
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.resume.script")),
            ));
        }
        // Never resume a live session: two writers in the same file (fixture two-writers).
        let alive = self.hosted.procs.contains_key(sid) || self.alive_for_resume(sid, &session);
        if alive || self.agent_alive(sid, &uuid)? {
            return Err(ReqError::new(ErrorCode::TwoWriters));
        }
        // `claude --resume` of a conversation with no transcript ends at once ("No conversation found"). One that never got a
        // message (stopped before its first) starts again under its own identifier; one whose transcript is gone (Claude Code's
        // clean-up, removed by hand) has nothing left to continue, and says so before anything is launched.
        // The refusal is kept for the capability the page reads (`transcript_gone`), and forgotten once the file is back.
        let gone_key = transcript_gone_key(sid);
        let fresh = match self.claude_transcript(sid, &uuid) {
            TranscriptState::Present => false,
            TranscriptState::NeverWritten if claude_launched_here(session.source) => true,
            TranscriptState::NeverWritten | TranscriptState::Gone => {
                if self.store.meta(&gone_key).ok().flatten().is_none() {
                    let _ = self.store.set_meta(&gone_key, "1");
                    self.refresh_session(sid);
                    self.flush_all();
                }
                return Err(ReqError::because(
                    ErrorCode::CapabilityDenied,
                    Some(Label::new("cap.resume.transcript_gone")),
                ));
            }
        };
        if self.store.meta(&gone_key).ok().flatten().is_some() {
            let _ = self.store.delete_meta(&gone_key);
        }
        // An archived conversation comes back to the world first (decision 0032); a notice says so.
        let unarchived = self.unarchive_for_resume(sid)?;
        let discussion = session.source == SessionSource::Discussion;
        let (cwd, sources, at_root) = self.resume_cwd(sid, &uuid, discussion)?;
        // Never wider than what the conversation was started with, nor than the default where it resumes (`resume_mode`).
        let launched = self
            .store
            .meta(&crate::modes::launch_mode_key(sid))
            .ok()
            .flatten();
        let approved_root = sources == APPROVED_SOURCES;
        // The default of Settings is for a conversation of a project Shelltown launched, or takes over from another application
        // while "Allow skipping permissions" is on (issue #154); never a discussion, a meeting's participant or the
        // conversation a handover started (decision 0028).
        let apart = self.apart_at_resume(&session, discussion);
        let eligible = apart.is_none()
            && session.project_id.is_some()
            && (session.source == SessionSource::ClaudeSpawned
                || (taking_over && self.bypass_allowed()));
        // "Allow skipping permissions" (issue #143), for such a conversation at its approved root.
        let allow_bypass = eligible && approved_root && self.bypass_allowed();
        let mode = self.resume_mode(
            session.permission_mode == Some(PermissionMode::Plan),
            launched.as_deref(),
            session.source == SessionSource::ClaudeSpawned,
            eligible,
            approved_root,
            allow_bypass,
        );
        let held = self.claude_held(mode_arg(mode), apart, at_root, approved_root);
        let launch = Launch {
            uuid: uuid.clone(),
            resume: !fresh,
            // The model the conversation last ran on (its transcript says it): `--resume` alone would start the CLI's default one,
            // and a relaunch (Remote Control turned on or off) must not change it under the person.
            model: session
                .model
                .as_ref()
                .map(|m| m.id.clone())
                .filter(|m| super::valid_model(m)),
            mode: mode_arg(mode),
            sources,
            tools: if discussion {
                Some(DISCUSSION_TOOLS.into())
            } else {
                None
            },
            effort: None,
            append_prompt: None,
            // The choice made for this conversation, else the setting (`remote_control_for`).
            remote_control: self.remote_control_for(Some(sid)),
            allow_bypass,
        };
        // The person's own CLI in a terminal of the engine, however the session was first launched (a row from before the
        // terminal, a discussion, a meeting participant): a resume is always the interactive CLI.
        // A resumed session gets the notes as they are now: the system prompt is built again at every launch.
        let knowledge = if session.source == SessionSource::Discussion {
            None
        } else {
            self.knowledge_for_session(sid, shelltown_core::knowledge::Agent::Claude)
        };
        let launch = Launch {
            append_prompt: knowledge
                .as_ref()
                .and_then(|d| d.file.as_ref())
                .map(|f| f.0.clone()),
            ..launch
        };
        if let Err(e) = self.hosted_launch_claude(sid, &cwd, &launch) {
            log("sessions.resume_failed", &e);
            self.knowledge_discard(knowledge);
            return Err(ReqError::because(
                ErrorCode::ProviderError,
                Some(Label::new("error.provider_error")),
            ));
        }
        self.knowledge_delivered(sid, knowledge.as_ref());
        let _ = self
            .store
            .set_meta(&crate::modes::launch_mode_key(sid), launch.mode);
        let now = now_ms();
        if let Some(entry) = self.sessions.get_mut(sid) {
            entry.driver_alive = true;
            if session.source != SessionSource::Discussion {
                entry.session.source = SessionSource::ClaudeSpawned;
            }
            entry.session.provider.entry = ProviderRefEntry::Interactive;
            entry.session.terminal.hosted = Some(true);
            entry.session.terminal.available = true;
            entry.session.terminal.level = TerminalLevel::LiveScreen;
            entry.session.terminal.reason = None;
            entry.session.permission_mode = Some(crate::modes::observed(mode));
            entry.session.mode_held = held;
            entry.facts.apply(
                &Signal::SessionStarted {
                    source: StateSource::Adapter,
                },
                now,
            );
        }
        self.ensure_tail(sid, &uuid, cwd.to_str(), None);
        self.set_adapter_active(SessionSource::ClaudeSpawned);
        // In the Claude app's list, if the person consented and it is not there yet (`desktop_list.rs`).
        if let Some(listing) = self.desktop_listing_of(sid, &cwd) {
            self.desktop_list(vec![listing]);
        }
        // After the other application's last line (or the conversation's), before anything this process writes.
        if unarchived {
            self.note_in_transcript(sid, &uuid, "notice.unarchived", "unarchived");
        }
        if taking_over {
            self.note_in_transcript(sid, &uuid, "notice.continued_in_shelltown", "takeover");
        }
        let message_id = match prompt {
            Some(text) => {
                let key = key.map_or_else(|| format!("resume-{}", random_hex(6)), str::to_string);
                Some(self.hosted_send(sid, &key, text)?.message_id)
            }
            None => None,
        };
        self.refresh_session(sid);
        self.flush_all();
        Ok(message_id)
    }

    /// Where a resumed Claude Code conversation runs, checked, the setting sources it may use there, and whether that folder is
    /// its project's root. The folder is the session's, its transcript's, its project's root or, for a discussion, the one
    /// recorded at its creation (and only in Shelltown's discussions folder).
    fn resume_cwd(
        &mut self,
        sid: &str,
        uuid: &str,
        discussion: bool,
    ) -> Res<(PathBuf, &'static str, bool)> {
        let entry = self.sessions.get(sid).ok_or_else(not_found)?;
        let project_id = entry.session.project_id.clone();
        let project_root = project_id
            .as_ref()
            .and_then(|id| self.projects.get(id))
            .and_then(|x| x.root.clone());
        let root = entry
            .cwd
            .clone()
            .or_else(|| self.transcript_cwd(uuid))
            .or_else(|| project_root.clone())
            .or_else(|| {
                if discussion {
                    self.store.meta(&discussion_cwd_key(sid)).ok().flatten()
                } else {
                    None
                }
            })
            .ok_or_else(not_found)?;
        let cwd = self.folder_checked(&root)?;
        if discussion && !self.in_discussion_folder(&cwd.to_string_lossy()) {
            return Err(not_found());
        }
        // The approval of a repository covers its root. A session running elsewhere (a worktree the agent can write in)
        // resumes with the user's settings only: its folder's settings were never fingerprinted.
        let at_root = project_root.as_deref() == Some(root.as_str());
        let sources = if at_root {
            self.trust_sources(project_id.as_deref())
        } else {
            "user"
        };
        Ok((cwd, sources, at_root))
    }

    /// Whether the transcript of a Claude Code conversation is there to resume: found under Claude Code's projects folder (from
    /// its strict UUID, never a path read elsewhere), or never written (no message of it was ever read), or gone.
    pub(crate) fn claude_transcript(&self, sid: &str, uuid: &str) -> TranscriptState {
        let cwd = self.sessions.get(sid).and_then(|e| e.cwd.as_deref());
        if self.find_transcript(uuid, cwd).is_some() {
            return TranscriptState::Present;
        }
        // Shelltown's own notices (an early exit, a handover) are no message of the conversation.
        if self.store.conversation_message_count(sid).unwrap_or(1) == 0 {
            TranscriptState::NeverWritten
        } else {
            TranscriptState::Gone
        }
    }

    /// `claude agents --json --all`: is there a live process for this identifier? Impossible to know: we refuse.
    pub(crate) fn agent_alive_pub(&mut self, sid: &str, uuid: &str) -> Res<bool> {
        self.agent_alive(sid, uuid)
    }

    /// The list is read off the engine loop (`runs.rs`): the request that resumes `sid` waits for it, the interface does not.
    /// Only a list asked for after the request arrived answers "no process" (`run_for`).
    fn agent_alive(&mut self, sid: &str, uuid: &str) -> Res<bool> {
        if !self.o.agents_cli {
            return Ok(false);
        }
        // A fresh list that shows a process is enough to refuse; a list that does not show one is never trusted: ask now.
        if self.agent_listed_alive(uuid) {
            return Ok(true);
        }
        // Never a `claude` whose signature is not checked, not even to list.
        let path = self.claude_usable()?;
        let expected = self.claude_identity(&path);
        let env: Vec<(String, String)> = self.session_env();
        let timeout = Duration::from_millis(self.o.agents_timeout_ms.max(2000));
        // Only a list asked for after this request arrived counts (`runs.rs`, `FRESH_ONLY`).
        let outcome = self.run_for("agents", Some(sid), move || {
            // Still the very file that was verified, read again right before it runs; otherwise the list is "unreadable".
            if !crate::local::still_verified(&path, expected.as_ref()) {
                return Outcome::Agents(None);
            }
            let env_ref: Vec<(&str, &str)> =
                env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let listed = run_capture(
                &path,
                &["agents", "--json", "--all"],
                &env_ref,
                timeout,
                8 * 1024 * 1024,
            )
            .ok()
            .filter(|out| out.status == Some(0) && !out.timed_out)
            .map(|out| {
                shelltown_core::sessionfile::parse_agent_list(&out.stdout)
                    .into_iter()
                    .map(|a| (a.session_id, a.pid))
                    .collect()
            });
            Outcome::Agents(listed)
        })?;
        let Outcome::Agents(Some(listed)) = outcome else {
            return Err(ReqError::new(ErrorCode::AdapterUnavailable));
        };
        Ok(listed
            .iter()
            .any(|(id, pid)| id == uuid && pid.is_some_and(process_exists)))
    }
}
