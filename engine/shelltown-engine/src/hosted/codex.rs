//! A Codex conversation in a terminal of the engine: a new one, in a project or a discussion, and "Continue in Shelltown" for a
//! thread (`codex resume`), with what is read of the thread first (its folder, its archive, whether something still writes it).
//! Claude Code's counterparts are in `sessions`.
use super::rollout::{find_rollout_any, find_rollout_in_archive, find_rollout_of};
use super::{hosted_capabilities, CODEX_QUIET_MS};
use crate::codex_cli::CodexPolicy;
use crate::engine::Engine;
use crate::requests::{bad_request, not_found, ReqError, Res};
use crate::util::{log, mtime_ms, now_ms};
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::vtscreen::Cli;
use std::path::{Path, PathBuf};

/// A rollout written this long after Shelltown's own Codex ended (or its own unarchive answered) was written by something else.
const OWN_LAST_WRITE_MS: u64 = 1_000;

/// The run that unarchives a thread in Codex (`runs.rs`).
fn unarchive_key(thread: &str) -> String {
    format!("unarchive:{thread}")
}

impl Engine {
    /// A new Codex session, as `codex` in a terminal of the engine: in the person's project, or, for a discussion, in Shelltown's
    /// own discussions folder with no project (`CodexPolicy::Discussion`). `policy` is what it may do: for a project, the settings'
    /// approval and sandbox, a permissive one only after its native gesture (`create_codex`).
    pub(crate) fn create_codex_hosted(
        &mut self,
        p: &SessionCreateParams,
        policy: &CodexPolicy,
    ) -> Res<Session> {
        self.create_codex_hosted_in(p, policy, None)
    }

    /// Like `create_codex_hosted`, seating the session in `seat_room` (the meeting room) rather than in its usage room.
    pub(crate) fn create_codex_hosted_in(
        &mut self,
        p: &SessionCreateParams,
        policy: &CodexPolicy,
        seat_room: Option<&str>,
    ) -> Res<Session> {
        let discussion = p.source == SessionCreateParamsSource::Discussion;
        // The policy goes with the request: a discussion is never launched as a project's conversation, nor the reverse.
        if discussion != (*policy == CodexPolicy::Discussion) {
            return Err(bad_request());
        }
        // A demo project's conversation is simulated (after its gesture, if it needed one).
        if self.demo_project(p.project_id.as_deref()) {
            let session = self.demo_conversation(None, p, Some(policy.mode()))?;
            let _ = self.store.idempotent_put(
                "session.create",
                &p.idempotency_key,
                &session.id,
                now_ms(),
            );
            return Ok(session);
        }
        // Its CLI is still there (a gesture may have taken a while): checked before the folder (and a worktree) is made, and the
        // person's login-shell environment it gets is read (`login_env.rs`).
        self.codex_ready()?;
        self.login_env_ready()?;
        let (cwd, project_id) = self.codex_create_cwd(p)?;
        let cwd_text = cwd.to_string_lossy().into_owned();
        let now = now_ms();
        let sid = format!("ses_{}", random_hex(12));
        let uuid = format!("codex-{sid}");
        let title = p
            .title
            .as_deref()
            .map(|t| shelltown_core::neutralize::neutralize_line(t, 200))
            .filter(|t| !t.is_empty())
            .or_else(|| {
                p.prompt
                    .as_deref()
                    .and_then(shelltown_core::desktop::clean_title)
            });
        let (project, room, branch, worktree, workdir) = match &project_id {
            Some(id) => {
                self.detect_bounded(&cwd_text);
                let (project, room, branch, worktree, workdir) =
                    self.place_for_cwd(Some(&cwd_text), now);
                (
                    project.or_else(|| Some(id.clone())),
                    room,
                    branch,
                    worktree,
                    workdir,
                )
            }
            None => self.hotdesks_placement(),
        };
        let room = seat_room.map_or(room, str::to_string);
        let mut session = self.base_session(
            &sid,
            &uuid,
            shelltown_core::sessionfile::EntryKind::Sdk,
            None,
            title.as_deref(),
            now,
            now,
        );
        session.source = SessionSource::Codex;
        session.provider.kind = ProviderRefKind::Codex;
        session.provider.session_id = None;
        session.experimental = false;
        session.seat = self.free_seat(&room);
        session.room_id = room;
        session.project_id = project;
        session.branch = branch;
        session.worktree = worktree;
        session.workdir = workdir;
        session.terminal.hosted = Some(true);
        session.terminal.available = true;
        session.terminal.level = TerminalLevel::LiveScreen;
        session.terminal.reason = None;
        session.capabilities = hosted_capabilities(true, false, Cli::Codex);
        session.codex_mode = Some(policy.mode());
        // A worktree is only made for an approved repository (`worktree_for`): the approval covers it, as for Claude Code.
        let approved = self.trust_approved(project_id.as_deref());
        // Why it starts cautious rather than in the default of Settings (issue #152).
        session.mode_held = self.codex_held(
            policy.pair(),
            crate::modes::apart_at_create(p, seat_room.is_some()),
            true,
            approved,
        );
        // The project's notes, through the profile the person turned on (never on the command line), unless this conversation
        // starts without them. A discussion belongs to no project: none.
        let knowledge = if p.include_project_notes == Some(false) {
            None
        } else {
            self.knowledge_deliver(
                project_id.as_deref(),
                shelltown_core::knowledge::Agent::Codex,
            )
        };
        if discussion {
            // Its folder, for a resume after a restart (the terminal's folder is not kept).
            self.store
                .set_meta(&crate::sessions::discussion_cwd_key(&sid), &cwd_text)
                .map_err(crate::requests::from_store)?;
        }
        if let Err(e) = self.hosted_launch_codex(
            &sid,
            &cwd,
            None,
            (p.model.as_deref(), p.effort.as_deref()),
            policy,
            knowledge.as_ref().and_then(|d| d.profile.as_deref()),
            approved,
        ) {
            log("hosted.codex_spawn_failed", &e);
            // The worktree made for it is taken back: a failed launch leaves nothing behind.
            if p.worktree == Some(true) && !discussion {
                let root = project_id
                    .as_ref()
                    .and_then(|id| self.projects.get(id))
                    .and_then(|x| x.root.clone())
                    .and_then(|root| self.folder_checked(&root).ok());
                if let Some(root) = root {
                    self.discard_worktree(&root, &cwd);
                }
            }
            return Err(ReqError::because(
                ErrorCode::ProviderError,
                Some(Label::new("error.provider_error")),
            ));
        }
        let _ = self
            .store
            .save_session(&session, Some(&uuid), title.is_some());
        self.codex_launch_record(&sid, policy);
        let copy = session.clone();
        self.knowledge_choice(&sid, p.include_project_notes);
        self.knowledge_delivered(&sid, knowledge.as_ref());
        self.local.by_provider.insert(uuid.clone(), sid.clone());
        self.enter_scene(
            crate::engine::SessionEntry {
                last_sent: serde_json::Map::new(),
                session,
                provider_id: Some(uuid),
                title_is_custom: title.is_some(),
                facts: shelltown_core::derive::Facts::new(),
                demo: false,
                dirty: true,
                cwd: Some(cwd_text),
                todos: Vec::new(),
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: true,
                ended_with_app: false,
            },
            &[shelltown_core::derive::Signal::SessionStarted {
                source: StateSource::Adapter,
            }],
            now,
        );
        self.set_adapter_active(SessionSource::Codex);
        if let Some(text) = p.prompt.as_deref() {
            if let Err(e) = self.hosted_send(&sid, &format!("first-{sid}"), text) {
                log("hosted.first_prompt", e.code.as_str());
            }
        }
        self.flush_all();
        let _ = self
            .store
            .idempotent_put("session.create", &p.idempotency_key, &sid, now);
        let created = self.sessions.get(&sid).map_or(copy, |e| e.session.clone());
        self.handover_finish(p, &created);
        Ok(created)
    }

    /// Where a new Codex conversation runs, and its project: a discussion in Shelltown's own folder, a project's conversation at
    /// its root or in a worktree of its own.
    fn codex_create_cwd(&mut self, p: &SessionCreateParams) -> Res<(PathBuf, Option<String>)> {
        if p.source == SessionCreateParamsSource::Discussion {
            return Ok((self.discussion_folder()?, None));
        }
        let project_id = p.project_id.clone().ok_or_else(bad_request)?;
        let root = self
            .projects
            .get(&project_id)
            .and_then(|x| x.root.clone())
            .ok_or_else(not_found)?;
        let cwd = self.folder_checked(&root)?;
        self.handover_before_launch(p)?;
        // A worktree of its own, when asked: made after the checks that can still refuse, so a refusal leaves nothing behind.
        let cwd = if p.worktree == Some(true) {
            self.worktree_for(&project_id, &cwd)?
        } else {
            cwd
        };
        Ok((cwd, Some(project_id)))
    }

    /// "Continue in Shelltown" for a Codex thread: `codex resume <thread>` in a terminal of the engine (decision 0030). A thread in
    /// the archives comes back first, and a thread archived in Codex itself is unarchived there (decision 0032). Refused while the
    /// thread looks open elsewhere (its rollout moved in the last 30 seconds).
    pub(crate) fn codex_resume(
        &mut self,
        sid: &str,
        prompt: Option<&str>,
        key: Option<&str>,
    ) -> Res<Option<String>> {
        let session = self.known_session_pub(sid)?;
        // A prompt that would paste nothing is refused before anything is launched (a CLI started for nothing).
        if prompt.is_some_and(|t| shelltown_core::termio::paste_message(t).is_none()) {
            return Err(bad_request());
        }
        // The one size limit of a message, on every path (`message_fits`).
        if let Some(text) = prompt {
            crate::sessions::message_fits(text)?;
        }
        // Already running in a terminal of the engine: Shelltown's own process, not a second writer elsewhere.
        if let Some(done) = self.resume_of_hosted(sid, prompt) {
            return done.map(|()| None);
        }
        let thread = session
            .provider
            .session_id
            .clone()
            .filter(|t| crate::sessions::is_thread_id(t))
            .ok_or_else(bad_request)?;
        self.codex_ready()?;
        self.login_env_ready()?;
        if self.codex_thread_recently_written(&thread) {
            // Written by another Codex (its app or a terminal): its own words, not Claude Desktop's.
            return Err(ReqError::because(
                ErrorCode::TwoWriters,
                Some(Label::new("cap.resume.codex_elsewhere")),
            ));
        }
        // Every check that can fail comes before anything is changed (in Codex, then in Shelltown).
        // A discussion keeps its folder in the store: after a restart, the session no longer knows it.
        let discussion_cwd = self
            .store
            .meta(&crate::sessions::discussion_cwd_key(sid))
            .ok()
            .flatten();
        let cwd = self
            .sessions
            .get(sid)
            .and_then(|e| e.cwd.clone())
            .or_else(|| discussion_cwd.clone())
            .or_else(|| self.codex_thread_cwd(&thread))
            .ok_or_else(not_found)?;
        let cwd = self.folder_checked(&cwd)?;
        // A discussion resumes in Shelltown's discussions folder only, and whatever runs there resumes as a discussion.
        let discussion = self.in_discussion_folder(&cwd.to_string_lossy());
        if discussion_cwd.is_some() && !discussion {
            return Err(not_found());
        }
        // Archived in Codex itself: Codex cannot resume what it archived until it is unarchived there.
        self.codex_unarchive_in_codex(sid, &thread)?;
        let unarchived = self.unarchive_for_resume(sid)?;
        // The approval covers the repository's root: a thread resumed elsewhere (a worktree) keeps the folder's configuration
        // out, as Claude Code's resume keeps its settings (`resume_in_place`).
        let at_root = session
            .project_id
            .as_ref()
            .and_then(|id| self.projects.get(id))
            .and_then(|x| x.root.clone())
            .and_then(|root| self.folder_checked(&root).ok())
            .is_some_and(|root| root == cwd);
        let approved = at_root && self.trust_approved(session.project_id.as_deref());
        // Approval asked, or under "Allow skipping permissions" at an approved root the policy of its last launch here or, for a
        // thread taken over, the default (issue #154; `codex_resume_pair`), and the notes as the profile gives them now. A
        // discussion keeps its own launch (the Web only, no notes): never a wider one.
        let apart = self.apart_at_resume(&session, discussion);
        let launched = self
            .store
            .meta(&crate::modes::codex_launch_key(sid))
            .ok()
            .flatten()
            .and_then(|text| crate::modes::codex_record(&text));
        let (policy, knowledge) = if discussion {
            (CodexPolicy::Discussion, None)
        } else {
            let eligible = apart.is_none() && session.project_id.is_some();
            let (approval, sandbox) = self.codex_resume_pair(launched, eligible, approved);
            (
                CodexPolicy::Workspace { approval, sandbox },
                self.knowledge_for_session(sid, shelltown_core::knowledge::Agent::Codex),
            )
        };
        let held = self.codex_held(policy.pair(), apart, at_root, approved);
        if let Err(e) = self.hosted_launch_codex(
            sid,
            &cwd,
            Some(&thread),
            (None, None),
            &policy,
            knowledge.as_ref().and_then(|d| d.profile.as_deref()),
            approved,
        ) {
            log("hosted.codex_resume_failed", &e);
            return Err(ReqError::because(
                ErrorCode::ProviderError,
                Some(Label::new("error.provider_error")),
            ));
        }
        self.knowledge_delivered(sid, knowledge.as_ref());
        self.codex_launch_record(sid, &policy);
        let now = now_ms();
        if let Some(entry) = self.sessions.get_mut(sid) {
            entry.session.source = SessionSource::Codex;
            entry.session.provider.entry = ProviderRefEntry::Sdk;
            entry.session.terminal.hosted = Some(true);
            entry.session.codex_mode = Some(policy.mode());
            entry.session.mode_held = held;
            entry.driver_alive = true;
            entry.facts.apply(
                &shelltown_core::derive::Signal::SessionStarted {
                    source: StateSource::Adapter,
                },
                now,
            );
        }
        if unarchived {
            self.add_notice(sid, Label::new("notice.unarchived"), None);
        }
        // The rollout of this thread is known: no search needed.
        if let Some(path) = find_rollout_of(
            &Path::new(&self.o.home).join(".codex").join("sessions"),
            &thread,
        ) {
            if let Some(h) = self.hosted.procs.get_mut(sid) {
                h.rollout = Some(path);
            }
        }
        self.set_adapter_active(SessionSource::Codex);
        let id = match (prompt, key) {
            (Some(text), Some(key)) => Some(self.hosted_send(sid, key, text)?.message_id),
            (Some(text), None) => Some(
                self.hosted_send(sid, &format!("resume-{}", random_hex(6)), text)?
                    .message_id,
            ),
            _ => None,
        };
        self.refresh_session(sid);
        self.flush_all();
        Ok(id)
    }

    /// What a resume goes by (`codex_resume_pair`): the policy Shelltown launched a conversation of a project with, never the
    /// preset its rollout says later.
    fn codex_launch_record(&mut self, sid: &str, policy: &CodexPolicy) {
        if let CodexPolicy::Workspace { approval, sandbox } = policy {
            let _ = self.store.set_meta(
                &crate::modes::codex_launch_key(sid),
                &format!("{approval} {sandbox}"),
            );
        }
    }

    /// The folder of a Codex thread, from the first line of its rollout (in `sessions/` or in `archived_sessions/`).
    pub(crate) fn codex_thread_cwd(&self, thread: &str) -> Option<String> {
        use std::io::Read;
        let path = find_rollout_any(Path::new(&self.o.home), thread)?;
        let mut head = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(256 * 1024)
            .read_to_end(&mut head)
            .ok()?;
        let line = head.split(|b| *b == b'\n').next()?;
        let mut state = shelltown_core::codexlog::RolloutState::default();
        state.feed(line);
        state
            .meta
            .filter(|m| m.id == thread)?
            .cwd
            .filter(|c| c.starts_with('/'))
            .map(|c| shelltown_core::codexlog::canonical_cwd(&c))
    }

    /// Codex archived the thread itself (its rollout is in `archived_sessions/`): ask a `codex app-server` to unarchive it, as
    /// Codex's own app does, off the engine loop (`runs.rs`): the resume waits for it, the interface does not. Nothing happens for
    /// a thread that Codex still shows.
    fn codex_unarchive_in_codex(&mut self, sid: &str, thread: &str) -> Res<()> {
        let home = PathBuf::from(&self.o.home);
        if find_rollout_of(&home.join(".codex").join("sessions"), thread).is_some()
            || find_rollout_in_archive(&home, thread).is_none()
        {
            return Ok(());
        }
        let bin = self.codex_ready()?;
        let env = self.codex_child_env();
        let asked = thread.to_string();
        let outcome = self.run_for(&unarchive_key(thread), Some(sid), move || {
            let ok = crate::codex_cli::codex_unarchive(&bin, &env, &home, &asked);
            crate::runs::Outcome::Unarchived { ok, at: now_ms() }
        })?;
        if matches!(outcome, crate::runs::Outcome::Unarchived { ok: true, .. }) {
            return Ok(());
        }
        Err(ReqError::because(
            ErrorCode::CapabilityDenied,
            Some(Label::new("cap.resume.codex_archived")),
        ))
    }

    /// The rollout of a thread was written to in the last 30 seconds: something may still be using it. Not when those writes
    /// were the last ones of Shelltown's own CLI for that thread, which has ended since: Resume right after Stop is not two
    /// writers (seen refused with codex-cli 0.167, the placard offering Resume all along).
    fn codex_thread_recently_written(&self, thread: &str) -> bool {
        let root = Path::new(&self.o.home).join(".codex").join("sessions");
        let Some(written) = find_rollout_of(&root, thread)
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| mtime_ms(&m))
        else {
            return false;
        };
        let ours = self
            .hosted
            .codex_ended
            .get(thread)
            .is_some_and(|ended| written <= ended + OWN_LAST_WRITE_MS)
            // Our own `thread/unarchive` moved (and may have touched) the rollout: not another writer either.
            || matches!(
                self.last_done(&unarchive_key(thread)),
                Some(crate::runs::Outcome::Unarchived { ok: true, at }) if written <= at + OWN_LAST_WRITE_MS
            );
        now_ms().saturating_sub(written) < CODEX_QUIET_MS && !ours
    }
}
