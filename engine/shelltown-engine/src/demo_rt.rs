//! Demo mode in the engine: applies the operations of the pure script to the world, through the same path as real
//! sessions. Nothing is written to the database, and everything leaves the world on stop.
use crate::demo::{demo_tool_id, DemoOp, DemoRun, SessionChange, SCENARIOS};
use crate::engine::{
    Audience, DemoRuntime, Engine, ProjectEntry, RoomEntry, SessionEntry, ToolEntry,
};
use crate::requests::{not_found, ReqError, Res};
use crate::util::now_ms;
use serde_json::Map;
use shelltown_core::derive::Facts;
use shelltown_core::label::{Label, LocalText, Locale};
use shelltown_core::protocol::*;
use std::collections::HashMap;

impl Engine {
    pub fn start_demo(
        &mut self,
        scenario: &str,
        seed: u64,
        speed: f64,
        locale: Locale,
    ) -> Result<DemoStatus, ReqError> {
        if !SCENARIOS.contains(&scenario) {
            return Err(ReqError::new(ErrorCode::NotFound));
        }
        self.stop_demo();
        // Placed after the real rooms: no collision of positions.
        let base_row = self
            .rooms
            .values()
            .filter(|r| r.room.kind != RoomKind::Break && r.visible)
            .map(|r| r.room.row + 1)
            .max()
            .unwrap_or(0);
        let run = DemoRun::new(scenario, seed, speed, base_row, locale)
            .ok_or_else(|| ReqError::new(ErrorCode::NotFound))?;
        let now = now_ms();
        let status = DemoStatus {
            active: true,
            scenario: Some(scenario.to_string()),
            seed: Some(seed),
            speed: Some(run.speed),
            started_at: Some(now),
        };
        self.demo = Some(DemoRuntime {
            run,
            last_real: now,
            extra: HashMap::new(),
            replies: Vec::new(),
            sent: HashMap::new(),
            scheduled: Vec::new(),
        });
        self.demo_status = status.clone();
        self.set_demo_adapter(true);
        self.emit(
            "demo.updated",
            Audience::All,
            None,
            &DemoUpdatedEvent {
                demo: status.clone(),
            },
        );
        self.advance_demo(0, now);
        if scenario == "all-states" {
            self.demo_samples(now, locale);
        }
        self.flush_all();
        Ok(status)
    }

    /// What the conversation window shows around the terminal, so that the demo (`all-states`, the scenario of the
    /// screenshots) shows it for real: an outbox with a message waiting for an empty prompt and one that may already have been
    /// delivered, and two of Shelltown's notices (a handover with its link, a conversation back from the archives).
    fn demo_samples(&mut self, now: u64, locale: Locale) {
        let item =
            |id: &str, code: &str, ago: u64, state: OutboxItemState, attachments: u64| OutboxItem {
                message_id: id.to_string(),
                text: crate::demo::demo_text(code, locale),
                truncated: false,
                attachments,
                at: now.saturating_sub(ago),
                state,
                maybe_delivered: state == OutboxItemState::Failed,
            };
        let outboxes = [
            (
                "ses_demo0000",
                item(
                    "msg_demoout0001",
                    "demo.outbox.queued",
                    20_000,
                    OutboxItemState::Queued,
                    0,
                ),
            ),
            (
                "ses_demo0002",
                item(
                    "msg_demoout0002",
                    "demo.outbox.failed",
                    600_000,
                    OutboxItemState::Failed,
                    1,
                ),
            ),
        ];
        for (sid, it) in outboxes {
            if self.sessions.contains_key(sid) {
                self.outbox.demo.insert(sid.to_string(), vec![it]);
                // Published at once, with the start: nothing trickles in after it.
                self.outbox_publish(sid);
            }
        }
        if self.sessions.contains_key("ses_demo0001") && self.sessions.contains_key("ses_demo0003")
        {
            let codex = shelltown_core::handover::agent_name("codex");
            self.add_notice(
                "ses_demo0001",
                Label::with_params("notice.handover_to", &[("agent", codex.into())]),
                Some("ses_demo0003"),
            );
        }
        if self.sessions.contains_key("ses_demo0000") {
            self.add_notice("ses_demo0000", Label::new("notice.unarchived"), None);
        }
    }

    pub fn stop_demo(&mut self) {
        if self.demo.is_none() {
            return;
        }
        self.demo = None;
        self.notices.demo.clear();
        self.outbox.demo.clear();
        self.hosted.demo_lines.clear();
        self.hosted.demo_cols.clear();
        self.knowledge.forget_demo();
        // The handovers between simulated sessions and their reviewers' points go with them: a later demo, whose sessions have
        // the same ids, starts without them.
        self.handover.demo.clear();
        self.handover.demo_feedback.clear();
        if self.meet.demo.is_some() {
            self.meeting_forget();
        }
        let sessions: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, e)| e.demo)
            .map(|(id, _)| id.clone())
            .collect();
        for id in sessions {
            self.forget_windows(&id);
            self.sessions.remove(&id);
            self.terminal_session_gone(&id);
            self.emit(
                "session.removed",
                Audience::All,
                None,
                &SessionRemovedEvent {
                    session_id: id,
                    reason: Label::new("session.removed.demo"),
                },
            );
        }
        let permissions: Vec<String> = self
            .permissions
            .keys()
            .filter(|k| k.starts_with("prm_demo"))
            .cloned()
            .collect();
        for id in permissions {
            self.settle_demo_permission(&id, now_ms());
        }
        let rooms: Vec<(String, bool)> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.demo)
            .map(|(id, r)| (id.clone(), r.visible))
            .collect();
        for (id, visible) in rooms {
            self.rooms.remove(&id);
            if visible {
                self.emit(
                    "room.removed",
                    Audience::All,
                    None,
                    &RoomRemovedEvent { room_id: id },
                );
            }
        }
        let projects: Vec<String> = self
            .projects
            .iter()
            .filter(|(_, p)| p.demo)
            .map(|(id, _)| id.clone())
            .collect();
        for id in projects {
            self.projects.remove(&id);
            self.emit(
                "project.removed",
                Audience::All,
                None,
                &ProjectRemovedEvent { project_id: id },
            );
        }
        // There is no tool-removal event: the counters fall back to zero, and the next snapshot forgets them.
        let tools: Vec<String> = self
            .tools
            .iter()
            .filter(|(_, t)| t.demo)
            .map(|(id, _)| id.clone())
            .collect();
        for id in tools {
            if let Some(mut tool) = self.tools.remove(&id) {
                tool.stat.count = 0;
                tool.stat.active_count = 0;
                tool.stat.failure_count = 0;
                tool.stat.denied_count = 0;
                tool.stat.outage = None;
                self.emit(
                    "toolstat.updated",
                    Audience::All,
                    None,
                    &ToolstatUpdatedEvent { tool: tool.stat },
                );
            }
        }
        self.demo_status = DemoStatus {
            active: false,
            scenario: None,
            seed: None,
            speed: None,
            started_at: None,
        };
        self.set_demo_adapter(false);
        let status = self.demo_status.clone();
        self.emit(
            "demo.updated",
            Audience::All,
            None,
            &DemoUpdatedEvent { demo: status },
        );
        self.usage_changed();
        self.flush_all();
    }

    fn set_demo_adapter(&mut self, active: bool) {
        let Some(adapter) = self
            .adapters
            .iter_mut()
            .find(|a| a.id == SessionSource::Demo)
        else {
            return;
        };
        adapter.state = if active {
            AdapterState::Active
        } else {
            AdapterState::Inactive
        };
        adapter.reason = Some(Label::new(if active {
            "adapter.demo_active"
        } else {
            "adapter.demo_inactive"
        }));
        let snapshot = adapter.clone();
        self.emit(
            "adapter.updated",
            Audience::All,
            None,
            &AdapterUpdatedEvent { adapter: snapshot },
        );
    }

    pub fn demo_next_wake(&self) -> Option<u64> {
        let demo = self.demo.as_ref()?;
        let mut wake: Option<u64> = None;
        if demo.run.speed > 0.0 {
            if let Some(next) = demo.run.next_sim_change() {
                let delta = next.saturating_sub(demo.run.sim_ms()) as f64 / demo.run.speed;
                wake = Some(demo.last_real + (delta.ceil() as u64).max(16));
            }
        }
        if let Some(reply) = demo.replies.iter().map(|r| r.due).min() {
            wake = Some(wake.map_or(reply, |w| w.min(reply)));
        }
        if let Some(at) = demo.scheduled.iter().map(|s| s.0).min() {
            wake = Some(wake.map_or(at, |w| w.min(at)));
        }
        if let Some(at) = self.meeting_demo_wake() {
            wake = Some(wake.map_or(at, |w| w.min(at)));
        }
        wake
    }

    pub fn demo_tick(&mut self, now: u64) {
        let Some(demo) = &self.demo else { return };
        let real = now.saturating_sub(demo.last_real);
        if demo.run.speed > 0.0 && real >= 16 {
            // Less than one simulated millisecond: keep it for next time, otherwise a low speed never advances.
            let sim = (real as f64 * demo.run.speed) as u64;
            if sim > 0 {
                self.advance_demo(sim, now);
            }
        }
        let due: Vec<(String, SessionState)> = match &mut self.demo {
            Some(d) => {
                let (ready, later): (Vec<_>, Vec<_>) = std::mem::take(&mut d.scheduled)
                    .into_iter()
                    .partition(|s| s.0 <= now);
                d.scheduled = later;
                ready.into_iter().map(|s| (s.1, s.2)).collect()
            }
            None => Vec::new(),
        };
        for (session, state) in due {
            self.demo_set_state(&session, state, now);
        }
        self.demo_replies_tick(now);
        self.meeting_demo_tick(now);
    }

    fn advance_demo(&mut self, sim: u64, now: u64) {
        let Some(demo) = &mut self.demo else { return };
        demo.last_real = now;
        let ops = demo.run.advance(sim);
        for op in ops {
            self.apply_demo_op(op, now);
        }
    }

    fn apply_demo_op(&mut self, op: DemoOp, now: u64) {
        match op {
            DemoOp::AddTool(mut stat) => {
                stat.since = self.today.1;
                if let Some(outage) = &mut stat.outage {
                    outage.since = now;
                }
                let id = stat.id.clone();
                let tool = (*stat).clone();
                self.tools.insert(
                    id,
                    ToolEntry {
                        stat: *stat,
                        demo: true,
                        active: Default::default(),
                        recent: Default::default(),
                    },
                );
                self.emit(
                    "toolstat.updated",
                    Audience::All,
                    None,
                    &ToolstatUpdatedEvent { tool },
                );
            }
            DemoOp::AddProject(mut project) => {
                project.created_at = now;
                project.last_active_at = Some(now);
                let copy = (*project).clone();
                let mut entry = ProjectEntry::new(*project, None);
                entry.demo = true;
                self.projects.insert(entry.project.id.clone(), entry);
                self.emit(
                    "project.added",
                    Audience::All,
                    None,
                    &ProjectAddedEvent { project: copy },
                );
            }
            DemoOp::AddRoom(mut room) => {
                room.created_at = now;
                self.rooms.insert(
                    room.id.clone(),
                    RoomEntry {
                        room: *room,
                        visible: false,
                        demo: true,
                        empty_since: None,
                    },
                );
            }
            DemoOp::AddSession(mut session) => {
                session.state_since = now;
                session.started_at = now;
                session.last_signal_at = Some(now);
                if let Some(tool) = &mut session.current_tool {
                    tool.started_at = now;
                }
                if let Some(waiting) = &mut session.waiting {
                    waiting.since = now;
                }
                for sub in &mut session.subagents {
                    sub.started_at = now;
                }
                self.add_session(SessionEntry {
                    last_sent: Map::new(),
                    session: *session,
                    provider_id: None,
                    title_is_custom: false,
                    facts: Facts::new(),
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
            }
            DemoOp::Change { session, change } => self.apply_demo_change(&session, change, now),
            DemoOp::ToolBegin { session, tool } => {
                let id = demo_tool_id(&tool);
                if let Some(entry) = self.tools.get_mut(&id) {
                    entry.stat.count += 1;
                    entry.stat.active_count += 1;
                    entry.stat.last_used_at = Some(now);
                    *entry.active.entry(session.clone()).or_default() += 1;
                    entry.recent.insert(session);
                    self.tool_changed(&id);
                }
            }
            DemoOp::ToolEnd {
                session,
                tool,
                failed,
                denied,
            } => {
                let id = demo_tool_id(&tool);
                if let Some(entry) = self.tools.get_mut(&id) {
                    entry.stat.active_count = entry.stat.active_count.saturating_sub(1);
                    if let Some(n) = entry.active.get_mut(&session) {
                        *n = n.saturating_sub(1);
                        if *n == 0 {
                            entry.active.remove(&session);
                        }
                    }
                    entry.stat.failure_count += u64::from(failed);
                    entry.stat.denied_count += u64::from(denied);
                    self.tool_changed(&id);
                }
            }
            DemoOp::PermissionAsk {
                session,
                permission,
                tool,
                summary,
            } => {
                let class = shelltown_core::tools::classify_tool(&tool);
                let row = PermissionSummary {
                    id: permission.clone(),
                    // The demonstration team's session: its request comes from one of its assistants.
                    subagent_id: (session == "ses_demo0001").then(|| "demo-team-2".to_string()),
                    session_id: session,
                    state: PermissionState::Pending,
                    tool_name: tool.clone(),
                    tool_label: shelltown_core::label::LocalText::tool(&tool),
                    icon: class.icon,
                    mcp_server: class.mcp_server,
                    summary,
                    risk: PermissionSummaryRisk::Risky,
                    requested_at: now,
                    expires_at: None,
                    resolved_at: None,
                    resolved_by: None,
                    decidable: Capability {
                        allowed: true,
                        modes: vec!["simulated".to_string()],
                        reason: None,
                    },
                };
                self.permissions.insert(permission, row.clone());
                self.emit(
                    "permission.requested",
                    Audience::All,
                    None,
                    &PermissionRequestedEvent { permission: row },
                );
            }
            DemoOp::PermissionDenied { permission, .. } => {
                self.settle_demo_permission(&permission, now);
            }
            DemoOp::StartMeeting { room, sessions } => {
                self.meeting_demo_start(&room, sessions, now);
            }
        }
    }

    /// "Continue in Shelltown" on a simulated session that plays one started in Claude Desktop or a terminal. The refusal while
    /// its simulated process is there is the real one (`two_writers`, `cap.resume.elsewhere`).
    pub(crate) fn demo_take_over(&mut self, sid: &str) -> Res<()> {
        let Some(entry) = self.sessions.get(sid) else {
            return Err(not_found());
        };
        match crate::demo::demo_observed(&entry.session) {
            Some(crate::demo::DemoObserved::Takeover) => {}
            Some(crate::demo::DemoObserved::Elsewhere) => {
                return Err(ReqError::new(ErrorCode::TwoWriters))
            }
            // Already continued: asking again changes nothing.
            None if entry.session.provider.app.is_some() => return Ok(()),
            // A stopped simulated session resumes at an idle prompt in its drawn terminal.
            None if entry.session.state == SessionState::Stopped
                && entry.session.terminal.hosted == Some(true) =>
            {
                if let Some(entry) = self.sessions.get_mut(sid) {
                    entry.session.capabilities = crate::demo::simulated_capabilities();
                }
                // The state change redraws the screen of its terminal (`apply_demo_change`).
                self.demo_set_state(sid, SessionState::Idle, now_ms());
                self.flush_all();
                return Ok(());
            }
            // Any other simulated session cannot be resumed.
            None => {
                return Err(ReqError::because(
                    ErrorCode::CapabilityDenied,
                    Some(Label::new("cap.resume.not_yet")),
                ))
            }
        }
        self.add_notice(sid, Label::new("notice.continued_in_shelltown"), None);
        // Continued in Shelltown: from now on it plays a session Shelltown hosts, in its drawn terminal.
        if let Some(entry) = self.sessions.get_mut(sid) {
            entry.session.capabilities = crate::demo::simulated_capabilities();
            entry.session.process_alive = None;
            crate::demo::host_in_demo(&mut entry.session);
        }
        self.session_changed(sid, false);
        self.flush_all();
        Ok(())
    }

    pub fn settle_demo_permission(&mut self, permission: &str, now: u64) {
        let Some(mut row) = self.permissions.remove(permission) else {
            return;
        };
        row.state = PermissionState::Denied;
        row.resolved_at = Some(now);
        row.resolved_by = Some(PermissionSummaryResolvedBy::Timeout);
        self.emit(
            "permission.resolved",
            Audience::All,
            None,
            &PermissionResolvedEvent { permission: row },
        );
    }

    fn apply_demo_change(&mut self, id: &str, change: SessionChange, now: u64) {
        let Some(entry) = self.sessions.get_mut(id) else {
            return;
        };
        let s = &mut entry.session;
        let mut urgent = false;
        let mut state_changed = false;
        if let Some((state, reason)) = change.state {
            if s.state != state {
                state_changed = true;
                s.state = state;
                s.state_since = now;
                urgent = matches!(
                    state,
                    SessionState::WaitingPermission | SessionState::WaitingAnswer
                );
            }
            s.state_reason = reason;
            if s.terminal.hosted == Some(true) {
                s.terminal.screen = Some(crate::demo::demo_screen_of(s.state));
            }
        }
        if let Some(tool) = change.current_tool {
            s.current_tool = tool.map(|(name, summary)| {
                let class = shelltown_core::tools::classify_tool(&name);
                ToolActivity {
                    tool_id: demo_tool_id(&name),
                    label: shelltown_core::label::LocalText::tool(&name),
                    icon: class.icon,
                    mcp_server: class.mcp_server,
                    started_at: now,
                    summary: Some(summary),
                    tool_use_id: None,
                    subagent_id: None,
                    name,
                }
            });
        }
        if let Some(activity) = change.activity {
            s.activity = activity.map(LocalText::raw);
        }
        if let Some(waiting) = change.waiting {
            s.waiting = waiting.map(|(kind, reference)| SessionWaiting {
                kind,
                permission_id: (kind == SessionWaitingKind::Permission).then(|| reference.clone()),
                question_id: (kind == SessionWaitingKind::Question).then_some(reference),
                since: now,
                queued: 0,
            });
        }
        if let Some(subagents) = change.subagents {
            s.subagents = subagents;
        }
        if let Some(tokens) = change.context_tokens {
            s.context = Some(ContextUsage {
                used_tokens: tokens,
                max_tokens: Some(200_000),
                percent: Some((tokens as f64 / 2_000.0).min(100.0)),
                exact: false,
                source: ContextUsageSource::Simulation,
                as_of: now,
            });
        }
        s.stats.messages += change.add_messages;
        if let Some(active) = change.command_active {
            s.terminal.command_active = active;
        }
        if let Some(model) = change.model {
            s.model = Some(model);
        }
        s.last_signal_at = Some(now);
        self.session_changed(id, urgent);
        if state_changed {
            self.usage_changed();
        }
    }

    /// Applies a change coming from a request to a simulated session.
    pub fn demo_set_state(&mut self, id: &str, state: SessionState, now: u64) {
        let change = SessionChange {
            state: Some((state, None)),
            current_tool: Some(None),
            waiting: Some(None),
            command_active: Some(false),
            ..SessionChange::default()
        };
        self.apply_demo_change(id, change, now);
    }
}
