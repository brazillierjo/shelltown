//! `meeting.create` and `meeting.stop`: the participants' sessions are created in the meeting room (in `manual` mode), the
//! state machine starts with the subject, and stops on request.
use super::orch::Orch;
use super::validate::{validate, Limits, Refusal};
use super::ROOM_MEETING;
use crate::codex_cli::CodexPolicy;
use crate::conn::ConnId;
use crate::engine::{Engine, RoomEntry};
use crate::requests::{bad_request, not_found, ReqError, Res};
use crate::util::{log, now_ms};
use shelltown_core::ids::random_hex;
use shelltown_core::label::{Label, LocalText};
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;

impl Engine {
    /// The meeting room, made the first time it is needed.
    fn meeting_room(&mut self) -> String {
        if !self.rooms.contains_key(ROOM_MEETING) {
            let slot = self.free_slot();
            let room = Room {
                id: ROOM_MEETING.to_string(),
                project_id: None,
                kind: RoomKind::Meeting,
                name: LocalText::code("room.meeting"),
                name_is_custom: false,
                theme: "deco".to_string(),
                theme_is_custom: false,
                row: slot.row,
                order: slot.order,
                seats: 4,
                active_sessions: 0,
                created_at: now_ms(),
            };
            if let Err(e) = self.store.save_room(&room, false) {
                log("store.save_room", &e.to_string());
            }
            self.rooms.insert(
                ROOM_MEETING.to_string(),
                RoomEntry {
                    room,
                    visible: false,
                    demo: false,
                    empty_since: None,
                },
            );
        }
        ROOM_MEETING.to_string()
    }

    pub(crate) fn h_meeting_create(
        &mut self,
        conn: ConnId,
        p: MeetingCreateParams,
    ) -> Res<MeetingCreateResult> {
        let plan = validate(&p, &Limits::from_settings(&self.settings)).map_err(|r| match r {
            Refusal::TooLarge => ReqError::new(ErrorCode::TooLarge),
            Refusal::Bad => bad_request(),
        })?;
        if let Some(id) = self.meet.keys.get(&p.idempotency_key) {
            return match self.meet.run.as_ref().filter(|r| &r.id == id) {
                Some(run) => Ok(MeetingCreateResult {
                    meeting: run.meeting(),
                }),
                None => Err(not_found()),
            };
        }
        if self.meet.run.as_ref().is_some_and(Orch::running) {
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("meeting.busy")),
            ));
        }
        if let Some(project) = &p.project_id {
            if !self
                .projects
                .get(project)
                .is_some_and(|x| !x.demo && x.root.is_some())
            {
                return Err(not_found());
            }
        }
        // Its participants are Claude Code or Codex conversations (issue 116): nothing is created without a CLI it may run (Claude
        // Code's signature is checked off the engine loop the first time; the request is handled again, from here, once it is known).
        let agents: Vec<Agent> = p
            .agents
            .iter()
            .map(|a| a.agent.unwrap_or(Agent::Claude))
            .collect();
        if agents.contains(&Agent::Claude) {
            self.claude_usable()?;
        }
        if agents.contains(&Agent::Codex) {
            if !self.settings.engine_bool("adapters.codex.enabled", true) {
                return Err(ReqError::new(ErrorCode::AdapterUnavailable));
            }
            self.codex_ready()?;
        }
        let room = self.meeting_room();
        let mut made: Vec<(String, String)> = Vec::new();
        let mut failure = None;
        for (name, agent) in plan.names.iter().zip(&agents) {
            let codex = *agent == Agent::Codex;
            let params = SessionCreateParams {
                include_project_notes: None,
                source: match (p.project_id.is_some(), codex) {
                    (true, false) => SessionCreateParamsSource::ClaudeSpawned,
                    (true, true) => SessionCreateParamsSource::Codex,
                    (false, _) => SessionCreateParamsSource::Discussion,
                },
                agent: (p.project_id.is_none() && codex).then_some(Agent::Codex),
                idempotency_key: format!("meeting-{}", random_hex(12)),
                project_id: p.project_id.clone(),
                prompt: None,
                title: Some(format!("{name} · {}", neutralize_line(&plan.subject, 40))),
                // The model is Claude Code's: Codex runs its own default.
                model: if codex { None } else { p.model.clone() },
                effort: None,
                // Never more permissive without a gesture from the person: Claude Code asks for everything, Codex asks and stays
                // in a read-only sandbox (a discussion has its own, read-only, launch).
                permission_mode: (!codex).then_some(RequestablePermissionMode::Manual),
                codex_mode: (codex && p.project_id.is_some())
                    .then_some(SessionCreateParamsCodexMode::ReadOnly),
                worktree: None,
                handover: None,
            };
            let created = if !codex {
                self.create_in(&params, Some(&room))
            } else if p.project_id.is_some() {
                let (approval, sandbox) =
                    crate::modes::codex_preset(SessionCreateParamsCodexMode::ReadOnly);
                let policy = CodexPolicy::Workspace {
                    approval: approval.to_string(),
                    sandbox: sandbox.to_string(),
                };
                self.create_codex_hosted_in(&params, &policy, Some(&room))
            } else {
                self.create_codex_hosted_in(&params, &CodexPolicy::Discussion, Some(&room))
            };
            match created {
                Ok(s) => made.push((s.id, name.clone())),
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = failure {
            for (sid, _) in &made {
                self.meeting_terminate(sid);
            }
            return Err(e);
        }
        // The previous ended meeting makes room, once the new one is properly created.
        self.meeting_forget();
        let id = format!("mtg_{}", random_hex(12));
        let mut run = Orch::new(
            id.clone(),
            plan.subject,
            p.project_id.clone(),
            room,
            made,
            plan.max_turns,
            now_ms(),
        );
        let busy = vec![false; run.sessions().len()];
        let first = run.start(&busy);
        self.meet.keys.insert(p.idempotency_key, id);
        self.meet.run = Some(run);
        self.meeting_emit(true);
        self.meeting_apply(conn, first);
        let meeting = self
            .meet
            .run
            .as_ref()
            .map(Orch::meeting)
            .ok_or_else(not_found)?;
        Ok(MeetingCreateResult { meeting })
    }

    pub(crate) fn h_meeting_stop(
        &mut self,
        conn: ConnId,
        p: MeetingStopParams,
    ) -> Res<MeetingStopResult> {
        let now = now_ms();
        let step = match self.meet.run.as_mut().filter(|r| r.id == p.meeting_id) {
            Some(run) => run.stop(now),
            None => return Err(not_found()),
        };
        self.meeting_apply(conn, step);
        let meeting = self
            .meet
            .run
            .as_ref()
            .map(Orch::meeting)
            .ok_or_else(not_found)?;
        Ok(MeetingStopResult { meeting })
    }
}
