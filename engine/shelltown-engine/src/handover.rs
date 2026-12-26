//! Handover (issue #42, decision 0028): the person passes work from a conversation of one agent to a new conversation of the other.
//!
//! Three small pieces around `session.create`, which does the launching:
//!
//! * `handover.prepare` builds the note from what Shelltown already holds (`shelltown_core::handover`): nothing hostile is ever copied
//!   as an instruction, and nothing is sent. The person reads and edits the note.
//! * `session.create` with `handover` (here: `handover_admit`, `handover_before_launch`, `handover_finish`) checks that the source
//!   and the target make sense, never lets the new session be more permissive than the source, asks the person what to do when the
//!   source is still working in the same folder, and, once the session exists, stores the link both ways. The note is the new
//!   session's first message, sent as the person: it is their gesture and, after review, their words.
//! * `handover.links` gives the links back to whoever shows a conversation.
use crate::conn::ConnId;
use crate::engine::{Engine, SessionEntry};
use crate::requests::{bad_request, from_store, ReqError, Res};
use crate::util::now_ms;
use shelltown_core::handover::{agent_name, build_note, NoteInput, Sections, SECTION_IDS};
use shelltown_core::label::Label;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use shelltown_store::HandoverRow;
use shelltown_store::PageRequest;

/// Handovers kept in memory for the simulated sessions of the demo.
const DEMO_LINKS: usize = 50;

/// Handovers between simulated sessions: they never reach the database.
#[derive(Default)]
pub struct HandoverState {
    pub(crate) demo: Vec<HandoverRow>,
    /// States of the points of feedback of simulated reviewers (item id to `sent` or `resolved`).
    pub(crate) demo_feedback: std::collections::HashMap<String, String>,
    pub(crate) models: crate::handback::ModelsCache,
}

/// The agent a source belongs to, or `None` for a session that cannot be handed over (a discussion).
pub(crate) fn agent_of(s: &Session) -> Option<&'static str> {
    match s.source {
        SessionSource::ClaudeLocal | SessionSource::ClaudeSpawned => Some("claude"),
        SessionSource::Codex => Some("codex"),
        // A simulated session plays one or the other, the way the interface draws it.
        SessionSource::Demo => Some(if s.experimental { "codex" } else { "claude" }),
        _ => None,
    }
}

/// The agent a creation request starts, by its `source`.
fn target_of(source: SessionCreateParamsSource) -> Option<&'static str> {
    match source {
        SessionCreateParamsSource::ClaudeSpawned => Some("claude"),
        SessionCreateParamsSource::Codex => Some("codex"),
        _ => None,
    }
}

fn link_agent(agent: &str) -> HandoverLinkAgent {
    if agent == "codex" {
        HandoverLinkAgent::Codex
    } else {
        HandoverLinkAgent::Claude
    }
}

/// The source works in the very folder the new session will use: two writers. A source in a worktree has a folder of its own, and so
/// has a new session that starts in a worktree of its own.
fn shares_folder(s: &Session, new_worktree: bool) -> bool {
    s.worktree.is_none() && !new_worktree
}

/// The person has to say what to do with the source: it is working, in the folder the new session will write in.
fn must_choose(s: &Session, new_worktree: bool) -> bool {
    working(s.state) && shares_folder(s, new_worktree)
}

fn section_id(id: &str) -> HandoverSectionId {
    match id {
        "files" => HandoverSectionId::Files,
        "checks" => HandoverSectionId::Checks,
        "request" => HandoverSectionId::Request,
        "reply" => HandoverSectionId::Reply,
        "open" => HandoverSectionId::Open,
        _ => HandoverSectionId::Notes,
    }
}

impl From<crate::handback::Content> for HandoverPrepareResultContent {
    fn from(c: crate::handback::Content) -> Self {
        use crate::handback::Content;
        match c {
            Content::Conversation => HandoverPrepareResultContent::Conversation,
            Content::Rollout => HandoverPrepareResultContent::Rollout,
            Content::TitleOnly => HandoverPrepareResultContent::TitleOnly,
        }
    }
}

/// The request asks for a worktree of its own for the new session.
fn wants_worktree(p: &SessionCreateParams) -> bool {
    p.worktree == Some(true)
}

/// The mode of the new session: `plan` stays `plan`, every other mode (a source in `bypassPermissions` or `acceptEdits` included)
/// starts in `manual`. A more permissive mode is the person's own choice, in the CLI's terminal (Shift+Tab, `/permissions`).
fn mode_for(source: Option<PermissionMode>) -> RequestablePermissionMode {
    if source == Some(PermissionMode::Plan) {
        RequestablePermissionMode::Plan
    } else {
        RequestablePermissionMode::Manual
    }
}

pub(crate) fn working(state: SessionState) -> bool {
    matches!(
        state,
        SessionState::Working
            | SessionState::Tool
            | SessionState::WaitingPermission
            | SessionState::WaitingAnswer
    )
}

pub(crate) fn denied(code: &str) -> ReqError {
    ReqError::because(ErrorCode::CapabilityDenied, Some(Label::new(code)))
}

pub(crate) fn text_of(m: &Message) -> String {
    m.blocks
        .iter()
        .filter_map(|b| match b {
            Block::TextBlock(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Engine {
    /// The source and the target seen from the request: checks that hold before anything else happens.
    fn handover_source(&self, id: &str, target: &str) -> Res<(Session, &'static str)> {
        let source = self.known_session_pub(id)?;
        let Some(agent) = agent_of(&source) else {
            return Err(denied("handover.not_conversation"));
        };
        if source.project_id.is_none() {
            return Err(denied("handover.no_project"));
        }
        if agent == target {
            return Err(denied("handover.same_agent"));
        }
        Ok((source, agent))
    }

    /// The `count` most recent messages of a conversation, oldest first, from the store (or the simulated ones in demo mode).
    pub(crate) fn recent_messages(&self, id: &str, count: u64) -> Res<Vec<Message>> {
        if self.is_demo(id) {
            let Some(demo) = &self.demo else {
                return Err(crate::requests::not_found());
            };
            let total = self
                .sessions
                .get(id)
                .map_or(0, |e| e.session.stats.messages);
            let extra = demo.extra.get(id);
            return Ok((total.saturating_sub(count)..total)
                .map(|ordinal| {
                    extra
                        .and_then(|list| list.iter().find(|m| m.ordinal == ordinal))
                        .cloned()
                        .unwrap_or_else(|| {
                            crate::demo::demo_message(id, demo.run.seed, demo.run.locale, ordinal)
                        })
                })
                .collect());
        }
        self.known_session_pub(id)?;
        Ok(self
            .store
            .page(&PageRequest::last(id, count))
            .map_err(from_store)?
            .messages)
    }

    /// The project's folder can have a worktree: a git repository, and whether its configuration is approved (a worktree copies it).
    fn handover_worktree_support(&mut self, project_id: &str) -> (bool, bool) {
        let Some(entry) = self.projects.get(project_id) else {
            return (false, false);
        };
        let (git, demo) = (entry.project.kind == ProjectKind::Git, entry.demo);
        if !git {
            return (false, false);
        }
        let approved = demo || self.trust_approved(Some(project_id));
        (true, approved)
    }

    pub(crate) fn h_handover_prepare(
        &mut self,
        _conn: ConnId,
        p: HandoverPrepareParams,
    ) -> Res<HandoverPrepareResult> {
        let target = p.target.as_str();
        let (source, from) = self.handover_source(&p.session_id, target)?;
        // Handing over to a CLI this Mac does not have would end in a conversation that never starts: said now, before the note.
        if source.source != SessionSource::Demo {
            if target == "codex" {
                self.codex_ready()?;
            } else {
                self.claude_ready()?;
            }
        }
        let material = self.material(&source, false)?;
        let project = source
            .project_id
            .as_ref()
            .and_then(|id| self.projects.get(id))
            .map(|x| x.project.name.clone());
        let waiting = source.waiting.as_ref().map(|w| match w.kind {
            SessionWaitingKind::Question => "question",
            SessionWaitingKind::Permission => "permission",
        });
        let open_items: Vec<String> = self
            .sessions
            .get(&source.id)
            .map(|e| {
                e.todos
                    .iter()
                    .filter(|(_, status)| status != "completed")
                    .map(|(text, _)| text.clone())
                    .collect()
            })
            .unwrap_or_default();
        // The person's notes for the receiving agent. A Codex whose project profile is off (or changed) gets none when it starts,
        // so they are offered, and chosen by default, for that one only; the others receive them at launch.
        let agent = if target == "codex" {
            shelltown_core::knowledge::Agent::Codex
        } else {
            shelltown_core::knowledge::Agent::Claude
        };
        let notes = source
            .project_id
            .as_deref()
            .and_then(|id| self.knowledge_text_for(id, agent));
        let notes_by_default = target == "codex"
            && notes.is_some()
            && self
                .knowledge_deliver(source.project_id.as_deref(), agent)
                .is_none();
        let (request, reply) = (material.requests.last(), material.replies.last());
        let has = [
            !material.files.is_empty(),
            !material.checks.is_empty(),
            request.is_some(),
            reply.is_some(),
            waiting.is_some() || !open_items.is_empty(),
            notes.is_some(),
        ];
        let selected: Vec<&str> = match &p.sections {
            Some(list) => list.iter().map(|s| s.as_str()).collect(),
            // The four parts every note has say what Shelltown saw, and when it saw nothing (which proves nothing) they say that.
            None => SECTION_IDS
                .iter()
                .zip(has)
                .filter(|(id, has)| match **id {
                    "files" | "checks" | "request" | "reply" => true,
                    "notes" => *has && notes_by_default,
                    _ => *has,
                })
                .map(|(id, _)| *id)
                .collect(),
        };
        let sections = Sections::from_ids(&selected);
        let new_worktree = p.worktree == Some(true);
        let say = |code: &str, params: &[(&str, &str)]| crate::decisions::helper_text(code, params);
        let note = build_note(
            &NoteInput {
                from,
                to: target,
                title: source.title.as_deref(),
                project: project.as_deref(),
                branch: source.branch.as_deref(),
                worktree: source.worktree.as_deref(),
                objective: p.objective.as_deref(),
                files: &material.files,
                files_omitted: material.files_omitted,
                checks: &material.checks,
                checks_omitted: material.checks_omitted,
                partial: material.partial,
                last_request: request.map(String::as_str),
                last_reply: reply.map(String::as_str),
                waiting,
                open_items: &open_items,
                project_notes: notes.as_deref(),
                sections,
                new_worktree,
            },
            &say,
        );
        let (wt_git, wt_approved) = match source.project_id.clone() {
            Some(id) => self.handover_worktree_support(&id),
            None => (false, false),
        };
        Ok(HandoverPrepareResult {
            note,
            source_agent: if from == "codex" {
                HandoverPrepareResultSourceAgent::Codex
            } else {
                HandoverPrepareResultSourceAgent::Claude
            },
            source_running: must_choose(&source, new_worktree),
            source_can_stop: self.handover_can_stop(&source),
            starts_in_project_folder: source.worktree.is_some() && !new_worktree,
            files: (material.files.len() as u64) + material.files_omitted,
            checks: (material.checks.len() as u64) + material.checks_omitted,
            partial: material.partial,
            sections: SECTION_IDS
                .iter()
                .zip(has)
                .map(|(id, available)| HandoverSection {
                    id: section_id(id),
                    available,
                    selected: selected.contains(id),
                })
                .collect(),
            content: material.content.into(),
            worktree_available: wt_git,
            worktree_needs_approval: wt_git && !wt_approved,
        })
    }

    /// Shelltown hosts the source (or plays it), so it can interrupt it. A session another application runs is not Shelltown's to stop.
    fn handover_can_stop(&self, s: &Session) -> bool {
        s.source == SessionSource::Demo || self.hosted_has(&s.id)
    }

    pub(crate) fn h_handover_links(
        &mut self,
        _conn: ConnId,
        p: HandoverLinksParams,
    ) -> Res<HandoverLinksResult> {
        self.known_session_pub(&p.session_id)?;
        let mut rows = if self.is_demo(&p.session_id) {
            self.handover.demo.clone()
        } else {
            self.store.handovers_of(&p.session_id).map_err(from_store)?
        };
        rows.retain(|r| r.from_id == p.session_id || r.to_id == p.session_id);
        rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.to_id.cmp(&b.to_id)));
        let links = rows
            .into_iter()
            .take(50)
            .map(|r| {
                let outgoing = r.from_id == p.session_id;
                let (other, agent, title) = if outgoing {
                    (r.to_id, r.to_agent, r.to_title)
                } else {
                    (r.from_id, r.from_agent, r.from_title)
                };
                HandoverLink {
                    direction: if outgoing {
                        HandoverLinkDirection::To
                    } else {
                        HandoverLinkDirection::From
                    },
                    session_id: other,
                    agent: link_agent(&agent),
                    title,
                    at: r.at,
                }
            })
            .collect();
        Ok(HandoverLinksResult { links })
    }

    // --- Around `session.create` ----------------------------------------------------------------------------------

    /// Checks a creation that hands work over and settles its parameters: the source's project, the note as the prompt, and a
    /// permission mode that is never wider than the source's. Called before anything happens, so a refusal costs nothing.
    pub(crate) fn handover_admit(&self, p: &mut SessionCreateParams) -> Res<()> {
        let Some(h) = p.handover.clone() else {
            return Ok(());
        };
        let target = target_of(p.source).ok_or_else(bad_request)?;
        let (source, _) = self.handover_source(&h.from, target)?;
        // The note is the whole point: the person reviewed it, so it is there, and bounded like any message (the one limit
        // `hello` announces, `message_fits`; Shelltown composes it within `MAX_NOTE_BYTES`, the person may make it longer).
        let Some(note) = p.prompt.as_deref().filter(|n| !n.trim().is_empty()) else {
            return Err(bad_request());
        };
        crate::sessions::message_fits(note)?;
        if p.project_id.is_some() && p.project_id != source.project_id {
            return Err(bad_request());
        }
        p.project_id.clone_from(&source.project_id);
        // A worktree is made of a git repository only: refused cleanly before anything is made.
        let new_worktree = wants_worktree(p);
        if new_worktree {
            let git = p
                .project_id
                .as_ref()
                .and_then(|id| self.projects.get(id))
                .is_some_and(|x| x.project.kind == ProjectKind::Git);
            if !git {
                return Err(denied("handover.worktree_not_git"));
            }
        }
        // Never wider than the source: `plan` stays `plan`, every other mode (a source in `bypassPermissions` included) starts in
        // `manual`. Going back to a more permissive mode is the person's own choice, in the CLI's terminal.
        p.permission_mode = Some(mode_for(source.permission_mode));
        // Codex: the Settings policy, with the gesture a permissive one needs (`modes.rs`), never a preset of the request.
        p.codex_mode = None;
        // Two agents on one folder: the person decides, and the engine insists on an answer.
        if must_choose(&source, new_worktree) && h.while_source_runs.is_none() {
            return Err(ReqError::because(
                ErrorCode::TwoWriters,
                Some(Label::new("handover.source_running")),
            ));
        }
        if h.while_source_runs == Some(SessionCreateParamsHandoverWhileSourceRuns::Stop)
            && must_choose(&source, new_worktree)
            && !self.handover_can_stop(&source)
        {
            return Err(denied("handover.cannot_stop"));
        }
        if p.title.is_none() {
            p.title.clone_from(&source.title);
        }
        Ok(())
    }

    /// Just before the launch (after a native gesture too): the source may have started working since the person looked, and no
    /// choice was made for that. Then nothing starts: the dialog asks again.
    pub(crate) fn handover_before_launch(&self, p: &SessionCreateParams) -> Res<()> {
        let Some(h) = &p.handover else {
            return Ok(());
        };
        let source = self.known_session_pub(&h.from)?;
        if !must_choose(&source, wants_worktree(p)) {
            return Ok(());
        }
        match h.while_source_runs {
            None => Err(ReqError::because(
                ErrorCode::TwoWriters,
                Some(Label::new("handover.source_running")),
            )),
            Some(SessionCreateParamsHandoverWhileSourceRuns::Stop)
                if !self.handover_can_stop(&source) =>
            {
                Err(denied("handover.cannot_stop"))
            }
            Some(_) => Ok(()),
        }
    }

    /// The new session exists. If the person chose to stop the source, it is interrupted now (their queued messages stay), then the
    /// link is stored both ways (one row, read from either side).
    pub(crate) fn handover_finish(&mut self, p: &SessionCreateParams, created: &Session) {
        let Some(h) = &p.handover else {
            return;
        };
        let Ok(source) = self.known_session_pub(&h.from) else {
            return;
        };
        if h.while_source_runs == Some(SessionCreateParamsHandoverWhileSourceRuns::Stop)
            && working(source.state)
        {
            if source.source == SessionSource::Demo {
                self.demo_set_state(&source.id, SessionState::Idle, now_ms());
            } else if let Err(e) = self.stop_real(SessionStopParams {
                session_id: source.id.clone(),
                mode: SessionStopParamsMode::Interrupt,
                cancel_queued: None,
            }) {
                crate::util::log("handover.stop_failed", &format!("{:?}", e.code));
            }
        }
        self.store_link(&source, created);
        // One line in each conversation says what was handed over, to whom, and what for.
        let target = target_of(p.source).unwrap_or("claude");
        let to_name = agent_name(target);
        let from_name = agent_name(agent_of(&source).unwrap_or("claude"));
        let goal = h
            .goal
            .as_deref()
            .map(|g| neutralize_line(g, 200))
            .filter(|g| !g.is_empty());
        let to_label = match goal {
            Some(g) => Label::with_params(
                "notice.handover_to_goal",
                &[("agent", to_name.into()), ("goal", g.into())],
            ),
            None => Label::with_params("notice.handover_to", &[("agent", to_name.into())]),
        };
        self.add_notice(&source.id, to_label, Some(&created.id));
        let from_label = match source.title.as_deref().map(|t| neutralize_line(t, 200)) {
            Some(t) if !t.is_empty() => Label::with_params(
                "notice.handover_from_title",
                &[("agent", from_name.into()), ("title", t.into())],
            ),
            _ => Label::with_params("notice.handover_from", &[("agent", from_name.into())]),
        };
        self.add_notice(&created.id, from_label, Some(&source.id));
    }

    /// Stores a link, in memory for the simulated conversations of the demo.
    pub(crate) fn save_link(&mut self, row: HandoverRow, demo: bool) {
        if demo {
            self.handover.demo.push(row);
            let extra = self.handover.demo.len().saturating_sub(DEMO_LINKS);
            self.handover.demo.drain(..extra);
        } else if let Err(e) = self.store.add_handover(&row) {
            crate::util::log("store.add_handover", &e.to_string());
        }
    }

    // --- Demo ---------------------------------------------------------------------------------------------------------

    /// Hands over in demo mode: a new simulated session of the other agent, in the source's room, that receives the note as the
    /// person's first message and answers like any simulated one. Nothing is launched.
    pub(crate) fn demo_handover_create(
        &mut self,
        conn: ConnId,
        p: &SessionCreateParams,
    ) -> Res<Session> {
        let Some(h) = &p.handover else {
            return Err(bad_request());
        };
        let source = self.known_session_pub(&h.from)?;
        let session = self.demo_spawn(&source, p, None);
        self.handover_finish(p, &session);
        let created = self.demo_first_message(conn, &session, p, "handover")?;
        // The simulated agent answers with a short review (a list of points), so the feedback list and the hand back can be seen.
        let review = crate::demo::demo_text("demo.handover.review", self.demo_locale());
        if let Some(demo) = &mut self.demo {
            if let Some(r) = demo
                .replies
                .iter_mut()
                .rev()
                .find(|r| r.session == created.id)
            {
                if let Some(Block::TextBlock(text)) = r.message.blocks.first_mut() {
                    text.text = review;
                }
            }
        }
        Ok(created)
    }

    /// A new simulated session in the room of `template` (a simulated session of the same project), of the agent the request
    /// asks for. It has no message yet.
    pub(crate) fn demo_spawn(
        &mut self,
        template: &Session,
        p: &SessionCreateParams,
        codex: Option<CodexMode>,
    ) -> Session {
        let now = now_ms();
        let id = format!("ses_demo{}", shelltown_core::ids::random_hex(8));
        let seat = self.free_seat(&template.room_id);
        let mut session = self.base_session(
            &id,
            &id,
            shelltown_core::sessionfile::EntryKind::Sdk,
            None,
            p.title.as_deref(),
            now,
            now,
        );
        session.source = SessionSource::Demo;
        session.provider.kind = ProviderRefKind::Simulation;
        session.provider.session_id = None;
        session.provider.entry = ProviderRefEntry::Unknown;
        session.title.clone_from(&p.title);
        session.activity = p.title.clone().map(shelltown_core::label::LocalText::raw);
        session.project_id.clone_from(&template.project_id);
        session.room_id.clone_from(&template.room_id);
        session.seat = seat;
        session.branch.clone_from(&template.branch);
        session.appearance_seed = (now ^ 0x9e37_79b9) & 0xffff_ffff;
        session.experimental = p.source == SessionCreateParamsSource::Codex;
        session.state = SessionState::Idle;
        session.state_source = StateSource::Simulation;
        session.state_reason = None;
        session.capabilities = crate::demo::simulated_capabilities();
        session.model.clone_from(&template.model);
        session.terminal = template.terminal.clone();
        session.stats = SessionStats {
            messages: 0,
            turns: Some(0),
            files_touched: Some(0),
            lines_added: Some(0),
            lines_removed: Some(0),
        };
        // The mode the request settled (a handover's never wider than its source), as a real one would show it.
        session.permission_mode = p.permission_mode.map(crate::modes::observed);
        session.codex_mode = codex;
        self.add_session(SessionEntry {
            last_sent: serde_json::Map::new(),
            session: session.clone(),
            provider_id: None,
            title_is_custom: false,
            facts: shelltown_core::derive::Facts::new(),
            demo: true,
            dirty: false,
            cwd: None,
            todos: Vec::new(),
            listed_in_agents: false,
            stopped_at: None,
            lost_at: None,
            driver_alive: false,
            ended_with_app: false,
        });
        session
    }

    /// The prompt goes in as the person's own message, the way a send from the composer does.
    pub(crate) fn demo_first_message(
        &mut self,
        conn: ConnId,
        session: &Session,
        p: &SessionCreateParams,
        tag: &str,
    ) -> Res<Session> {
        self.h_session_send(
            conn,
            SessionSendParams {
                session_id: session.id.clone(),
                client_message_id: format!("{tag}-{}", shelltown_core::ids::random_hex(8)),
                text: p.prompt.clone().unwrap_or_default(),
                attachments: None,
            },
        )?;
        Ok(self
            .sessions
            .get(&session.id)
            .map_or_else(|| session.clone(), |e| e.session.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handover_never_starts_wider_than_the_source_and_never_in_a_mode_that_needs_a_gesture() {
        for source in [
            None,
            Some(PermissionMode::Manual),
            Some(PermissionMode::AcceptEdits),
            Some(PermissionMode::BypassPermissions),
            Some(PermissionMode::Auto),
            Some(PermissionMode::DontAsk),
        ] {
            assert_eq!(
                mode_for(source),
                RequestablePermissionMode::Manual,
                "{source:?}"
            );
        }
        assert_eq!(
            mode_for(Some(PermissionMode::Plan)),
            RequestablePermissionMode::Plan
        );
    }
}
