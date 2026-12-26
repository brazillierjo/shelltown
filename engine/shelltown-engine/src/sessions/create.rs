//! Creating a session (`session.create`): every check first, then a Claude Code conversation (in a project or a discussion)
//! launched in a terminal of the engine, or a demo project's simulated one. A Codex one goes to `codex_cli.rs`.
use super::{
    create_agent, discussion_cwd_key, mode_arg, new_uuid, valid_model, Launch, APPROVED_SOURCES,
    DISCUSSION_TOOLS,
};
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::{Engine, SessionEntry};
use crate::gestures::GestureCtx;
use crate::requests::{bad_request, from_store, not_found, ReqError, Res};
use crate::util::{log, now_ms};
use serde_json::{Map, Value};
use shelltown_core::derive::{Facts, Signal};
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use shelltown_core::sessionfile::EntryKind;
use std::path::{Path, PathBuf};

/// Where a new Claude Code conversation runs (`claude_create_cwd`): the folder, its project, the setting sources and tools
/// of its command line, and whether a worktree of its own is to be made from that folder.
struct ClaudePlace {
    folder: PathBuf,
    project_id: Option<String>,
    sources: &'static str,
    tools: Option<String>,
    worktree: bool,
}

impl Engine {
    /// `session.create`: once per idempotency key, and after the native gesture its mode needs, if any.
    pub(crate) fn h_session_create(
        &mut self,
        conn: ConnId,
        mut p: SessionCreateParams,
    ) -> Res<SessionCreateResult> {
        if p.idempotency_key.is_empty() || p.idempotency_key.len() > 128 {
            return Err(bad_request());
        }
        // `agent` chooses the CLI of a discussion only: every other source names its agent itself. A Codex preset is for a
        // Codex conversation of a project only.
        if (p.agent.is_some() && p.source != SessionCreateParamsSource::Discussion)
            || (p.codex_mode.is_some() && p.source != SessionCreateParamsSource::Codex)
        {
            return Err(bad_request());
        }
        if let Some(done) = self
            .store
            .idempotent_get("session.create", &p.idempotency_key, now_ms())
            .map_err(from_store)?
        {
            if let Ok(session) = self.known_session_pub(done.trim_matches('"')) {
                return Ok(SessionCreateResult::Created(SessionCreateResultCreated {
                    status: Default::default(),
                    session,
                }));
            }
        }
        if let Some(text) = &p.prompt {
            super::message_fits(text)?;
        }
        if let Some(pending) = self.pending_create_gesture(&p.idempotency_key) {
            return Ok(SessionCreateResult::NeedsGesture(pending));
        }
        // Work handed over from another conversation (decision 0028): checked and settled before anything starts.
        self.handover_admit(&mut p)?;
        if let Some(from) = p.handover.as_ref().map(|h| h.from.clone()) {
            if self.is_demo(&from) {
                let session = self.demo_handover_create(conn, &p)?;
                let _ = self.store.idempotent_put(
                    "session.create",
                    &p.idempotency_key,
                    &session.id,
                    now_ms(),
                );
                return Ok(SessionCreateResult::Created(SessionCreateResultCreated {
                    status: Default::default(),
                    session,
                }));
            }
        }
        // A conversation of a demo project: a simulated agent, under the same mode rules, gestures included (issue #73).
        if self.demo_project(p.project_id.as_deref())
            && matches!(
                p.source,
                SessionCreateParamsSource::ClaudeSpawned | SessionCreateParamsSource::Codex
            )
        {
            return self.demo_create(conn, &p);
        }
        // A Claude Code conversation needs its CLI, one it may run: refused before any gesture, session or worktree when it cannot
        // be found or fails the signature check (checked off the engine loop the first time).
        if create_agent(&p) == Agent::Claude {
            self.claude_usable()?;
        }
        // A Codex conversation, in a project or a discussion (`codex_cli.rs`), when Codex is enabled in the settings.
        if create_agent(&p) == Agent::Codex {
            if !self.settings.engine_bool("adapters.codex.enabled", true) {
                return Err(ReqError::new(ErrorCode::AdapterUnavailable));
            }
            return self.create_codex(conn, &p);
        }
        if let Some(m) = &p.model {
            if !valid_model(m) {
                return Err(bad_request());
            }
        }
        if p.source == SessionCreateParamsSource::ClaudeSpawned && p.project_id.is_none() {
            return Err(bad_request());
        }
        if let Some(status) = self.claude_create_gesture(conn, &p)? {
            return Ok(SessionCreateResult::NeedsGesture(status));
        }
        let session = self.create_now(&p)?;
        let _ =
            self.store
                .idempotent_put("session.create", &p.idempotency_key, &session.id, now_ms());
        Ok(SessionCreateResult::Created(SessionCreateResultCreated {
            status: Default::default(),
            session,
        }))
    }

    /// The native gesture a new Claude Code conversation waits for: a mode more permissive than `manual` or `plan`, showing what
    /// will be launched, unless the default of Settings covers it in this project (issue #73; `claude_default_covers`).
    fn claude_create_gesture(
        &mut self,
        conn: ConnId,
        p: &SessionCreateParams,
    ) -> Res<Option<NeedsGesture>> {
        let wanted = mode_arg(
            p.permission_mode
                .unwrap_or(RequestablePermissionMode::Manual),
        );
        if !crate::modes::claude_is_permissive(wanted) || self.claude_default_covers(p, wanted) {
            return Ok(None);
        }
        let name = p
            .project_id
            .as_ref()
            .and_then(|id| self.projects.get(id))
            .map_or_else(|| gt("gx.mode.no_project", &[]), |x| x.project.name.clone());
        let fields = vec![
            DisplayField {
                path: gt("gx.path.mode", &[]),
                type_: DisplayFieldType::String,
                value: wanted.into(),
                flagged: Some(Label::new("gesture.permission_mode")),
            },
            DisplayField {
                path: gt("gx.path.project", &[]),
                type_: DisplayFieldType::String,
                value: name,
                flagged: None,
            },
        ];
        self.start_gesture(
            conn,
            GestureKind::PermissionMode,
            &gt("gx.mode.title", &[]),
            &crate::modes::claude_sentence(wanted),
            fields,
            false,
            GestureCtx::CreateSession(Box::new(p.clone())),
            p.project_id.clone(),
        )
        .map(Some)
    }

    /// A project of the demo: what is created there is simulated.
    pub(crate) fn demo_project(&self, project_id: Option<&str>) -> bool {
        project_id
            .and_then(|id| self.projects.get(id))
            .is_some_and(|x| x.demo)
    }

    /// A new conversation in a demo project: the gesture its mode needs, as for a real one, then a simulated agent.
    fn demo_create(&mut self, conn: ConnId, p: &SessionCreateParams) -> Res<SessionCreateResult> {
        let codex = p.source == SessionCreateParamsSource::Codex;
        let gesture = if codex {
            self.codex_create_gesture(conn, p)?
        } else {
            self.claude_create_gesture(conn, p)?
        };
        if let Some(status) = gesture {
            return Ok(SessionCreateResult::NeedsGesture(status));
        }
        let mode = codex.then(|| {
            let (approval, sandbox) = self.codex_create_policy(p);
            crate::modes::codex_mode_of(&approval, &sandbox)
        });
        let session = self.demo_conversation(Some(conn), p, mode)?;
        let _ =
            self.store
                .idempotent_put("session.create", &p.idempotency_key, &session.id, now_ms());
        Ok(SessionCreateResult::Created(SessionCreateResultCreated {
            status: Default::default(),
            session,
        }))
    }

    /// The simulated agent of a new demo conversation, in the room of the project's first simulated session, in the mode it was
    /// asked for. Its first message goes in as the person's own when there is a connection to send it from (not after a gesture).
    pub(crate) fn demo_conversation(
        &mut self,
        conn: Option<ConnId>,
        p: &SessionCreateParams,
        codex: Option<CodexMode>,
    ) -> Res<Session> {
        let template = self.demo_template(p)?;
        let session = self.demo_spawn(&template, p, codex);
        match (conn, p.prompt.is_some()) {
            (Some(conn), true) => self.demo_first_message(conn, &session, p, "new"),
            _ => Ok(session),
        }
    }

    /// The project's first simulated session: where a new demo conversation of that project sits, and what it looks like.
    fn demo_template(&self, p: &SessionCreateParams) -> Res<Session> {
        let project_id = p.project_id.as_deref().ok_or_else(bad_request)?;
        self.sessions
            .iter()
            .filter(|(_, e)| e.demo && e.session.project_id.as_deref() == Some(project_id))
            .min_by(|a, b| a.0.cmp(b.0))
            .map(|(_, e)| e.session.clone())
            .ok_or_else(bad_request)
    }

    /// Creates the session and launches `claude`. Everything is validated before the launch.
    /// A demo project's conversation is simulated (after its gesture, if it needed one).
    pub(crate) fn create_now(&mut self, p: &SessionCreateParams) -> Res<Session> {
        if self.demo_project(p.project_id.as_deref()) {
            return self.demo_conversation(None, p, None);
        }
        self.create_in(p, None)
    }

    /// Like `create_now`, seating the session in `seat_room` (the meeting room) rather than in its usage room.
    pub(crate) fn create_in(
        &mut self,
        p: &SessionCreateParams,
        seat_room: Option<&str>,
    ) -> Res<Session> {
        let mode = mode_arg(
            p.permission_mode
                .unwrap_or(RequestablePermissionMode::Manual),
        );
        // Claude Code's launch: another agent's discussion never comes this way (`create_agent`).
        if create_agent(p) != Agent::Claude {
            return Err(bad_request());
        }
        // Every check that can refuse comes before anything is made (a worktree and its branch): the command line's values,
        // the CLI itself, the folder and its approval, the source of a handover.
        let mut launch = Launch {
            uuid: new_uuid(),
            resume: false,
            model: p.model.clone(),
            mode,
            sources: "user",
            tools: None,
            effort: p.effort.clone(),
            append_prompt: None,
            remote_control: self.remote_control_for(None),
            allow_bypass: false,
        };
        Self::hosted_claude_args(&launch, None, None).map_err(|_| bad_request())?;
        self.claude_usable()?;
        let ClaudePlace {
            folder: root,
            project_id,
            sources,
            tools,
            worktree,
        } = self.claude_create_cwd(p)?;
        (launch.sources, launch.tools) = (sources, tools);
        // "Allow skipping permissions" (issue #143): bypass one Shift+Tab away, never for a meeting's participant.
        launch.allow_bypass = seat_room.is_none()
            && crate::modes::default_kind(p)
            && launch.sources == APPROVED_SOURCES
            && self.bypass_allowed();
        // The provider's own CLI in a terminal of the engine (decision 0030): conversations, discussions and meeting
        // participants alike. The worktree comes first, so that a git failure leaves a handover's source running; one made
        // for it is taken back if what follows fails: nothing is left behind.
        let cwd = match (worktree, project_id.as_deref()) {
            (true, Some(pid)) => self.make_worktree(&root, pid)?,
            (true, None) => return Err(bad_request()),
            (false, _) => root.clone(),
        };
        // The person chose to stop the source before the new session writes in the same folder (handover).
        let created = self
            .handover_before_launch(p)
            .and_then(|()| self.create_launched(p, seat_room, &cwd, project_id, launch));
        if created.is_err() && worktree {
            self.discard_worktree(&root, &cwd);
        }
        created
    }

    /// The rest of `create_in`, once every check passed and the folder is there: the session, the launch, its first message.
    fn create_launched(
        &mut self,
        p: &SessionCreateParams,
        seat_room: Option<&str>,
        cwd: &Path,
        project_id: Option<String>,
        launch: Launch,
    ) -> Res<Session> {
        let discussion = p.source == SessionCreateParamsSource::Discussion;
        let mode = launch.mode;
        // Why it starts in the cautious mode rather than the default (issue #152). A worktree runs under its root's approval.
        let held = self.claude_held(
            mode,
            crate::modes::apart_at_create(p, seat_room.is_some()),
            true,
            launch.sources == APPROVED_SOURCES,
        );
        let uuid = launch.uuid.clone();
        let now = now_ms();
        let id = format!("ses_{}", random_hex(12));
        let title = p
            .title
            .as_deref()
            .map(|t| neutralize_line(t, 200))
            .filter(|t| !t.is_empty());
        let cwd_text = cwd.to_string_lossy().into_owned();
        let source = if discussion {
            SessionSource::Discussion
        } else {
            SessionSource::ClaudeSpawned
        };
        let (room, project, branch, worktree, workdir) = if discussion {
            let room = self.hotdesks_room();
            (room, None, None, None, None)
        } else {
            self.detect_bounded(&cwd_text);
            let (project, room, branch, worktree, workdir) =
                self.place_for_cwd(Some(&cwd_text), now);
            (
                room,
                project.or_else(|| project_id.clone()),
                branch,
                worktree,
                workdir,
            )
        };
        let room = seat_room.map_or(room, str::to_string);
        let mut session = self.base_session(
            &id,
            &uuid,
            EntryKind::Interactive,
            None,
            title.as_deref(),
            now,
            now,
        );
        session.source = source;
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
        session.capabilities =
            crate::hosted::hosted_capabilities(true, false, shelltown_core::vtscreen::Cli::Claude);
        session.permission_mode = serde_json::from_value(Value::String(mode.into())).ok();
        session.mode_held = held;
        session.remote_control = Some(launch.remote_control);
        // The notes the person chose for this project (never for a discussion, which belongs to no project).
        let knowledge = if discussion || p.include_project_notes == Some(false) {
            None
        } else {
            self.knowledge_deliver(
                project_id.as_deref(),
                shelltown_core::knowledge::Agent::Claude,
            )
        };
        let launch = Launch {
            append_prompt: knowledge
                .as_ref()
                .and_then(|d| d.file.as_ref())
                .map(|f| f.0.clone()),
            ..launch
        };
        if discussion {
            self.store
                .set_meta(&discussion_cwd_key(&id), &cwd_text)
                .map_err(from_store)?;
        }
        if let Err(e) = self.hosted_launch_claude(&id, cwd, &launch) {
            log("sessions.launch_failed", &e);
            self.knowledge_discard(knowledge);
            return Err(ReqError::because(
                ErrorCode::ProviderError,
                Some(Label::new("error.provider_error")),
            ));
        }
        self.local.by_provider.insert(uuid.clone(), id.clone());
        self.desktop_list(vec![crate::desktop_list::Listing::new(
            &uuid,
            &cwd_text,
            title.as_deref(),
            launch.model.as_deref(),
            launch.mode,
        )]);
        if let Err(e) = self
            .store
            .save_session(&session, Some(&uuid), title.is_some())
        {
            log("store.save_session", &e.to_string());
        }
        // What a resume goes by: the mode Shelltown launched it in, not what its transcript says later.
        let _ = self
            .store
            .set_meta(&crate::modes::launch_mode_key(&id), launch.mode);
        self.knowledge_choice(&id, p.include_project_notes);
        self.knowledge_delivered(&id, knowledge.as_ref());
        let copy = session.clone();
        self.enter_scene(
            SessionEntry {
                last_sent: Map::new(),
                session,
                provider_id: Some(uuid.clone()),
                title_is_custom: title.is_some(),
                facts: Facts::new(),
                demo: false,
                dirty: true,
                cwd: Some(cwd_text.clone()),
                todos: Vec::new(),
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: true,
                ended_with_app: false,
            },
            &[Signal::SessionStarted {
                source: StateSource::Adapter,
            }],
            now,
        );
        self.ensure_tail(&id, &uuid, Some(&cwd_text), None);
        self.set_adapter_active(source);
        if let Some(text) = p.prompt.as_deref() {
            if let Err(e) = self.hosted_send(&id, &format!("first-{id}"), text) {
                log("hosted.first_prompt", e.code.as_str());
            }
        }
        self.flush_all();
        let created = self.sessions.get(&id).map_or(copy, |e| e.session.clone());
        self.handover_finish(p, &created);
        Ok(created)
    }

    /// Where a new Claude Code conversation runs, and with what: the folder, the project, the setting sources, the tools, and
    /// whether a worktree of its own is to be made from that folder (`create_in` makes it, after every check). A discussion
    /// runs in Shelltown's own folder with the user's settings and its own tools; a project's conversation at its root, or in a
    /// worktree of its own (only for an approved repository), with the sources its approval allows.
    fn claude_create_cwd(&mut self, p: &SessionCreateParams) -> Res<ClaudePlace> {
        if p.source == SessionCreateParamsSource::Discussion {
            return Ok(ClaudePlace {
                folder: self.discussion_folder()?,
                project_id: None,
                sources: "user",
                tools: Some(DISCUSSION_TOOLS.to_string()),
                worktree: false,
            });
        }
        let project_id = p.project_id.clone().ok_or_else(bad_request)?;
        let root = self
            .projects
            .get(&project_id)
            .and_then(|x| x.root.clone())
            .ok_or_else(not_found)?;
        let root = self.folder_checked(&root)?;
        let sources = self.trust_sources(Some(&project_id));
        let worktree = p.worktree == Some(true);
        if worktree && sources != APPROVED_SOURCES {
            // A worktree copies the repository: only for a repository whose configuration has been approved.
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("gesture.repo_trust")),
            ));
        }
        Ok(ClaudePlace {
            folder: root,
            project_id: Some(project_id),
            sources,
            tools: None,
            worktree,
        })
    }
}
