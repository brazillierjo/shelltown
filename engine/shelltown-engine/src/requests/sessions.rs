//! Requests on sessions: list, details, send, stop, archive and bring back, rename, customize; in demo mode, the
//! simulated replies a message brings.
use super::{bad_request, from_store, not_found, Reply, ReqError, Res};
use crate::conn::ConnId;
use crate::demo::{DemoRun, Rng};
use crate::engine::{Audience, Engine, SessionEntry, PRINCIPAL};
use crate::util::{log, now_ms};
use serde_json::Map;
use shelltown_core::derive::Facts;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::neutralize::{mask_secrets, neutralize_line, neutralize_text};
use shelltown_core::protocol::*;

impl Engine {
    pub(super) fn h_session_list(
        &mut self,
        _conn: ConnId,
        p: SessionListParams,
    ) -> Res<SessionListResult> {
        let limit = p.limit.unwrap_or(50).clamp(1, 200);
        if p.archived == Some(true) {
            let page = self
                .store
                .list_sessions(true, p.project_id.as_deref(), p.cursor.as_deref(), limit)
                .map_err(from_store)?;
            return Ok(SessionListResult {
                sessions: page.sessions.into_iter().map(Self::archived_view).collect(),
                next_cursor: page.next_cursor,
                total: page.total,
            });
        }
        let offset = match &p.cursor {
            Some(c) => c
                .strip_prefix("l:")
                .and_then(|d| d.parse::<usize>().ok())
                .ok_or_else(bad_request)?,
            None => 0,
        };
        let mut all: Vec<&Session> = self
            .sessions
            .values()
            .map(|e| &e.session)
            .filter(|s| !s.archived)
            .filter(|s| {
                p.project_id
                    .as_ref()
                    .is_none_or(|x| s.project_id.as_ref() == Some(x))
            })
            .collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        let total = all.len();
        let page: Vec<Session> = all
            .iter()
            .skip(offset)
            .take(limit as usize)
            .map(|s| (*s).clone())
            .collect();
        let next = offset + page.len();
        Ok(SessionListResult {
            sessions: page,
            next_cursor: (next < total).then(|| format!("l:{next}")),
            total: Some(total as u64),
        })
    }

    pub(super) fn h_session_details(
        &mut self,
        _conn: ConnId,
        p: SessionDetailsParams,
    ) -> Res<SessionDetailsResult> {
        let session = self.known_session(&p.session_id)?;
        let files = self
            .store
            .files_touched(&p.session_id, 200)
            .map_err(from_store)?;
        let todos = self
            .sessions
            .get(&p.session_id)
            .map(|e| e.todos.clone())
            .unwrap_or_default();
        Ok(SessionDetailsResult {
            session,
            details: SessionDetails {
                files_touched: files
                    .into_iter()
                    .map(|display| PathRef {
                        display,
                        scope: PathRefScope::Project,
                        ref_: None,
                    })
                    .collect(),
                todos: todos
                    .into_iter()
                    .map(|(text, state)| SessionDetailsTodos {
                        text,
                        state: match state.as_str() {
                            "in_progress" => SessionDetailsTodosState::InProgress,
                            "completed" | "done" => SessionDetailsTodosState::Done,
                            _ => SessionDetailsTodosState::Pending,
                        },
                    })
                    .collect(),
                notices: self.session_notices(&p.session_id),
            },
        })
    }

    pub(crate) fn h_session_send(
        &mut self,
        conn: ConnId,
        p: SessionSendParams,
    ) -> Res<SessionSendResult> {
        crate::sessions::message_fits(&p.text)?;
        self.known_session(&p.session_id)?;
        if !self.is_demo(&p.session_id) {
            return self.send_real(conn, p);
        }
        if p.client_message_id.is_empty() || p.client_message_id.len() > 128 {
            return Err(bad_request());
        }
        let key = (p.session_id.clone(), p.client_message_id.clone());
        if let Some(done) = self.demo.as_ref().and_then(|d| d.sent.get(&key)) {
            return Ok(SessionSendResult {
                message_id: done.clone(),
                delivery: Delivery::Started,
                warnings: Vec::new(),
            });
        }
        // A simulated conversation started in Claude Desktop or a terminal: the same two answers as the real engine.
        let observed = self
            .sessions
            .get(&p.session_id)
            .and_then(|e| crate::demo::demo_observed(&e.session));
        match observed {
            Some(crate::demo::DemoObserved::Takeover) => self.demo_take_over(&p.session_id)?,
            Some(crate::demo::DemoObserved::Elsewhere) => {
                return Err(ReqError::because(
                    ErrorCode::CapabilityDenied,
                    Some(Label::new("cap.reply.elsewhere")),
                ));
            }
            None => {}
        }
        let now = now_ms();
        let masked = mask_secrets(&neutralize_text(&p.text));
        let ordinal = self
            .sessions
            .get(&p.session_id)
            .map_or(0, |e| e.session.stats.messages);
        let mut human = Message {
            id: format!("msg_{}", random_hex(12)),
            session_id: p.session_id.clone(),
            rev: 0,
            ordinal,
            role: MessageRole::Human,
            origin: MessageOrigin::Shelltown,
            author: MessageAuthor {
                kind: MessageAuthorKind::Human,
                principal_id: Some(PRINCIPAL.to_string()),
                label: None,
            },
            subagent_id: None,
            created_at: now,
            completed_at: Some(now),
            status: MessageStatus::Complete,
            delivery: Some(Delivery::Started),
            model: None,
            usage: None,
            redactions: masked.count,
            blocks: vec![Block::TextBlock(TextBlock {
                kind: LitText,
                format: TextBlockFormat::Plain,
                text: masked.text,
                truncated: false,
                full_media: None,
            })],
        };
        let message_id = human.id.clone();
        self.emit_demo_message(&mut human);
        self.demo_screen_line(&p.session_id, &p.text, true);
        let reply = self.new_reply(&p.session_id, ordinal + 1, now + 150, 400);
        if let Some(demo) = &mut self.demo {
            demo.sent.insert(key, message_id.clone());
            demo.extra
                .entry(p.session_id.clone())
                .or_default()
                .push(human);
            demo.replies.push(reply);
        }
        if let Some(entry) = self.sessions.get_mut(&p.session_id) {
            entry.session.stats.messages = ordinal + 1;
        }
        self.demo_set_state(&p.session_id, SessionState::Working, now);
        self.flush_all();
        Ok(SessionSendResult {
            message_id,
            delivery: Delivery::Started,
            warnings: Vec::new(),
        })
    }

    /// The text comes from a seeded generator: no real content, ever. It takes as long as about 60 tokens per second would.
    fn new_reply(&self, session: &str, ordinal: u64, at: u64, chars: usize) -> Reply {
        const MS_PER_CHAR: u64 = 4;
        let seed = self.demo.as_ref().map_or(0, |d| d.run.seed) ^ ordinal;
        let mut rng = Rng::new(seed);
        let locale = self.demo_locale();
        let text = DemoRun::words(&mut rng, chars, locale);
        let due = at + MS_PER_CHAR * text.chars().count() as u64;
        let message = Message {
            id: format!("msg_{}", random_hex(12)),
            session_id: session.to_string(),
            rev: 0,
            ordinal,
            role: MessageRole::Assistant,
            origin: MessageOrigin::Simulation,
            author: MessageAuthor {
                kind: MessageAuthorKind::Agent,
                principal_id: None,
                label: None,
            },
            subagent_id: None,
            created_at: at,
            completed_at: Some(due),
            status: MessageStatus::Complete,
            delivery: None,
            model: Some("demo-model".to_string()),
            usage: None,
            redactions: 0,
            blocks: vec![Block::TextBlock(TextBlock {
                kind: LitText,
                format: TextBlockFormat::Markdown,
                text,
                truncated: false,
                full_media: None,
            })],
        };
        Reply {
            session: session.to_string(),
            message,
            due,
        }
    }

    pub(crate) fn emit_demo_message(&mut self, message: &mut Message) {
        let seq = self.next_seq();
        message.rev = seq;
        let session = message.session_id.clone();
        self.rawlog_message(&session, message);
        let data = MessageUpsertedEvent {
            session_id: session.clone(),
            message: message.clone(),
        };
        // A simulation has no database: the message stays in the resume stream.
        self.emit_seq(
            seq,
            "message.upserted",
            Audience::Subscribers(session),
            None,
            &data,
            true,
        );
    }

    /// Delivers the simulated replies that are due: drawn in the terminal, then in the transcript feed, and the session is idle.
    pub fn demo_replies_tick(&mut self, now: u64) {
        let Some(demo) = &mut self.demo else { return };
        let (due, waiting): (Vec<Reply>, Vec<Reply>) = std::mem::take(&mut demo.replies)
            .into_iter()
            .partition(|r| r.due <= now);
        demo.replies = waiting;
        for mut reply in due {
            // Stopped or gone in the meantime: nothing more comes from it.
            let Some(entry) = self.sessions.get_mut(&reply.session) else {
                continue;
            };
            if !matches!(
                entry.session.state,
                SessionState::Working | SessionState::Tool
            ) {
                continue;
            }
            entry.session.stats.messages += 1;
            self.emit_demo_message(&mut reply.message);
            self.demo_screen_line(
                &reply.session,
                &crate::handover::text_of(&reply.message),
                false,
            );
            let session = reply.session.clone();
            if let Some(demo) = &mut self.demo {
                demo.extra
                    .entry(session.clone())
                    .or_default()
                    .push(reply.message);
            }
            self.demo_set_state(&session, SessionState::Idle, now);
        }
    }

    pub(super) fn h_session_stop(
        &mut self,
        _conn: ConnId,
        p: SessionStopParams,
    ) -> Res<SessionStopResult> {
        let session = self.known_session(&p.session_id)?;
        if !self.is_demo(&p.session_id) {
            return self.stop_real(p);
        }
        if session.state == SessionState::Stopped {
            return Ok(SessionStopResult {
                status: SessionStopResultStatus::AlreadyStopped,
                still_queued: Vec::new(),
            });
        }
        let target = match p.mode {
            SessionStopParamsMode::Interrupt => SessionState::Idle,
            SessionStopParamsMode::Terminate => SessionState::Stopped,
        };
        // The real end arrives after the response, as with a real session.
        if let Some(demo) = &mut self.demo {
            demo.scheduled
                .push((now_ms() + 50, p.session_id.clone(), target));
        }
        Ok(SessionStopResult {
            status: SessionStopResultStatus::Requested,
            still_queued: Vec::new(),
        })
    }

    pub(super) fn h_session_archive(
        &mut self,
        _conn: ConnId,
        p: SessionArchiveParams,
    ) -> Res<SessionArchiveResult> {
        let now = now_ms();
        if p.archived {
            // A resume of it still waiting for a process run (`runs.rs`) never brings it back now.
            self.drop_session(&p.session_id);
            let Some(entry) = self.sessions.get(&p.session_id) else {
                return Ok(SessionArchiveResult {
                    session: self.known_session(&p.session_id)?,
                });
            };
            if entry.demo || entry.session.process_alive == Some(true) {
                return Err(ReqError::new(ErrorCode::SessionActive));
            }
            self.archive_session(&p.session_id, now);
            self.flush_all();
            return Ok(SessionArchiveResult {
                session: self.known_session(&p.session_id)?,
            });
        }
        if let Some(entry) = self.sessions.get(&p.session_id) {
            return Ok(SessionArchiveResult {
                session: entry.session.clone(),
            });
        }
        Ok(SessionArchiveResult {
            session: self.unarchive(&p.session_id)?,
        })
    }

    /// Archives a whole project, or brings it back (issue #129). The conversations archived with it share its `archivedAt`:
    /// that is how bringing it back finds them again, without touching those the person archived on their own. A conversation
    /// with a process is left where it is and counted; no CLI is stopped or launched here.
    pub(super) fn h_project_archive(
        &mut self,
        _conn: ConnId,
        p: ProjectArchiveParams,
    ) -> Res<ProjectArchiveResult> {
        let Some(entry) = self.projects.get(&p.project_id) else {
            return Err(not_found());
        };
        if entry.demo {
            return Err(bad_request());
        }
        if entry.project.kind == ProjectKind::Virtual {
            return Err(bad_request());
        }
        let was = entry.project.archived == Some(true);
        let at = entry.project.archived_at;
        let now = now_ms();
        let (mut moved, mut skipped) = (0u64, 0u64);
        if p.archived {
            // Archived again (a conversation was still running): the first stamp stays, so bringing the project back finds
            // everything it filed.
            let stamp = if was { at.unwrap_or(now) } else { now };
            self.set_project_archived(&p.project_id, Some(stamp));
            let ids: Vec<String> = self
                .sessions
                .values()
                .filter(|e| {
                    !e.session.archived && e.session.project_id.as_deref() == Some(&p.project_id)
                })
                .map(|e| e.session.id.clone())
                .collect();
            for id in ids {
                let Some(e) = self.sessions.get(&id) else {
                    continue;
                };
                if e.demo || e.session.process_alive == Some(true) {
                    skipped += 1;
                } else {
                    self.drop_session(&id);
                    self.archive_session(&id, stamp);
                    moved += 1;
                }
            }
        } else if was {
            // The flag first: a conversation coming back must not see an archived project and clear it itself.
            self.set_project_archived(&p.project_id, None);
            for id in self.sessions_archived_at(&p.project_id, at) {
                if self.unarchive(&id).is_ok() {
                    moved += 1;
                }
            }
        }
        self.flush_all();
        let project = self
            .projects
            .get(&p.project_id)
            .map(|e| e.project.clone())
            .ok_or_else(not_found)?;
        Ok(ProjectArchiveResult {
            project,
            moved,
            skipped,
        })
    }

    /// Sets or clears the archived mark of a project, stores it and tells the clients.
    pub(crate) fn set_project_archived(&mut self, id: &str, at: Option<u64>) {
        let Some(entry) = self.projects.get_mut(id) else {
            return;
        };
        entry.project.archived = at.map(|_| true);
        entry.project.archived_at = at;
        if at.is_some() {
            entry.project.listed = None;
        }
        let (project, root) = (entry.project.clone(), entry.root.clone());
        if let Err(e) = self.store.save_project(&project, root.as_deref()) {
            log("store.save_project", &e.to_string());
        }
        self.emit(
            "project.updated",
            Audience::All,
            None,
            &ProjectUpdatedEvent { project },
        );
        self.projects_changed();
    }

    /// Ids of the archived conversations of a project that were archived with it (same `archivedAt`).
    fn sessions_archived_at(&self, project_id: &str, at: Option<u64>) -> Vec<String> {
        let Some(at) = at else {
            return Vec::new();
        };
        let mut ids = Vec::new();
        let mut cursor: Option<String> = None;
        while let Ok(page) =
            self.store
                .list_sessions(true, Some(project_id), cursor.as_deref(), 200)
        {
            ids.extend(
                page.sessions
                    .iter()
                    .filter(|s| s.archived_at == Some(at))
                    .map(|s| s.id.clone()),
            );
            match page.next_cursor {
                Some(c) => cursor = Some(c),
                None => break,
            }
        }
        ids
    }

    /// A resume, or a message to a session in the archives, brings it back first (decision 0032). Returns whether it was archived.
    pub(crate) fn unarchive_for_resume(&mut self, id: &str) -> Res<bool> {
        if self.sessions.contains_key(id) {
            return Ok(false);
        }
        self.unarchive(id)?;
        Ok(true)
    }

    /// The folder a conversation in the archives ran in, as its provider recorded it (Claude: the transcript's read state;
    /// Codex: the thread's first line). Never shown to a client.
    fn archived_cwd(&self, id: &str, session: &Session) -> Option<String> {
        if session.source == SessionSource::Codex {
            return session
                .provider
                .session_id
                .as_deref()
                .and_then(|t| self.codex_thread_cwd(t));
        }
        self.store
            .visibility_rows(Some(id))
            .ok()
            .and_then(|rows| rows.into_iter().next())
            .and_then(|r| r.cwd)
            .filter(|c| c.starts_with('/'))
    }

    /// A session of the archives as a client sees it: its capabilities are today's, not the ones saved when it left the world.
    pub(crate) fn archived_view(mut session: Session) -> Session {
        session.capabilities = crate::engine::capabilities_for(&session, false);
        // No process in the archives.
        session.remote_control = None;
        session
    }

    /// Brings a session back from the archives into the world, to its place.
    pub(crate) fn unarchive(&mut self, id: &str) -> Res<Session> {
        let Some(row) = self.store.session(id).map_err(from_store)? else {
            return Err(not_found());
        };
        let mut session = row.session;
        session.archived = false;
        session.archived_at = None;
        if !self.rooms.contains_key(&session.room_id) {
            session.room_id = self.hotdesks_room();
        }
        session.seat = self.free_seat(&session.room_id);
        let facts = Facts::history_only(session.last_signal_at);
        let cwd = self.archived_cwd(id, &session);
        let copy = session.clone();
        if let Err(e) =
            self.store
                .save_session(&session, row.provider_id.as_deref(), row.title_is_custom)
        {
            log("store.save_session", &e.to_string());
        }
        if let Some(provider) = &row.provider_id {
            self.local
                .by_provider
                .insert(provider.clone(), session.id.clone());
        }
        self.add_session(SessionEntry {
            last_sent: Map::new(),
            session,
            provider_id: row.provider_id,
            title_is_custom: row.title_is_custom,
            facts,
            demo: false,
            dirty: false,
            cwd,
            todos: Vec::new(),
            listed_in_agents: false,
            stopped_at: None,
            lost_at: None,
            driver_alive: false,
            ended_with_app: false,
        });
        self.flush_all();
        Ok(copy)
    }

    pub(super) fn h_session_rename(
        &mut self,
        _conn: ConnId,
        p: SessionRenameParams,
    ) -> Res<SessionRenameResult> {
        let title = neutralize_line(&p.title, 200);
        if title.is_empty() {
            return Err(bad_request());
        }
        if let Some(entry) = self.sessions.get_mut(&p.session_id) {
            entry.session.title = Some(title);
            entry.title_is_custom = true;
            let session = entry.session.clone();
            self.session_changed(&p.session_id, false);
            self.flush_all();
            return Ok(SessionRenameResult { session });
        }
        let Some(row) = self.store.session(&p.session_id).map_err(from_store)? else {
            return Err(not_found());
        };
        let mut session = row.session;
        session.title = Some(title);
        self.store
            .save_session(&session, row.provider_id.as_deref(), true)
            .map_err(from_store)?;
        Ok(SessionRenameResult { session })
    }

    pub(super) fn h_session_customize(
        &mut self,
        _conn: ConnId,
        p: SessionCustomizeParams,
    ) -> Res<SessionCustomizeResult> {
        if let Some(entry) = self.sessions.get_mut(&p.session_id) {
            let next = crate::persona::apply(entry.session.persona.as_ref(), &p)
                .map_err(|()| bad_request())?;
            entry.session.persona = next;
            let session = entry.session.clone();
            self.session_changed(&p.session_id, false);
            self.flush_all();
            return Ok(SessionCustomizeResult { session });
        }
        let Some(row) = self.store.session(&p.session_id).map_err(from_store)? else {
            return Err(not_found());
        };
        let mut session = row.session;
        session.persona =
            crate::persona::apply(session.persona.as_ref(), &p).map_err(|()| bad_request())?;
        self.store
            .save_session(&session, row.provider_id.as_deref(), row.title_is_custom)
            .map_err(from_store)?;
        Ok(SessionCustomizeResult { session })
    }
}
