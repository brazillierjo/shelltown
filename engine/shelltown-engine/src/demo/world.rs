//! The starting world of each scenario: projects and their rooms, the tool bar, and the sessions seated at their desks, with
//! what each one waits for. Built once, when the run starts; `motion.rs` moves it afterwards.
use super::{demo_text, tool_catalog, tour_script, Actor, DemoOp, DemoRun, Step};
use shelltown_core::label::LocalText;
use shelltown_core::protocol::*;
use shelltown_core::theme::PROJECT_THEMES;

const PROJECT_NAMES: [&str; 30] = [
    "atlas",
    "boreal",
    "cobalt",
    "delta",
    "epsilon",
    "faubourg",
    "garance",
    "horizon",
    "isba",
    "jasmin",
    "kiosque",
    "lagune",
    "meridien",
    "nacre",
    "orage",
    "pivoine",
    "quartz",
    "rivage",
    "safran",
    "tamaris",
    "ultramarine",
    "verseau",
    "wagon",
    "xenon",
    "yuzu",
    "zephyr",
    "agate",
    "basalte",
    "cedre",
    "dune",
];

impl DemoRun {
    pub(super) fn project_room(
        ops: &mut Vec<DemoOp>,
        index: u64,
        row: u64,
        order: u64,
    ) -> (String, String) {
        let project_id = format!("prj_demo{index:03}");
        let room_id = format!("rom_demo{index:03}");
        let name = PROJECT_NAMES[(index % PROJECT_NAMES.len() as u64) as usize];
        ops.push(DemoOp::AddProject(Box::new(Project {
            id: project_id.clone(),
            name: name.to_string(),
            hint: None,
            kind: ProjectKind::Virtual,
            room_id: Some(room_id.clone()),
            worktrees: 1,
            repo_config: RepoConfig {
                state: RepoConfigState::NotApplicable,
                hooks: 0,
                mcp_servers: 0,
                env_keys: 0,
                permission_rules: 0,
                reviewed_at: None,
            },
            gh_read: None,
            archived: None,
            archived_at: None,
            listed: None,
            last_active_at: None,
            created_at: 0,
        })));
        ops.push(DemoOp::AddRoom(Box::new(Room {
            id: room_id.clone(),
            project_id: Some(project_id.clone()),
            kind: RoomKind::Project,
            name: LocalText::raw(name),
            name_is_custom: false,
            theme: PROJECT_THEMES[(index % PROJECT_THEMES.len() as u64) as usize].to_string(),
            theme_is_custom: false,
            row,
            order,
            seats: 4,
            active_sessions: 0,
            created_at: 0,
        })));
        (project_id, room_id)
    }

    pub(super) fn add_actor(&mut self, id: &str, state: SessionState, next_change: u64) {
        let ping = self.rng.below(2_000);
        self.actors.push(Actor {
            id: id.to_string(),
            state,
            tool: None,
            next_change,
            next_ping: ping,
            context: 5_000 + self.rng.below(40_000),
            subagents: Vec::new(),
            step: 0,
            pending_permission: None,
        });
    }

    /// An actor that never changes state and never pings: it stays as the scenario set it.
    fn add_still_actor(&mut self, id: &str, state: SessionState) {
        self.add_actor(id, state, u64::MAX);
        self.actors.last_mut().expect("actor added").next_ping = u64::MAX;
    }

    pub(super) fn build(&mut self, ops: &mut Vec<DemoOp>) {
        for tool in tool_catalog() {
            self.tools.push(tool.name.clone());
            ops.push(DemoOp::AddTool(Box::new(tool)));
        }
        match self.scenario.as_str() {
            "load-100-30" => self.build_load(ops, false),
            "frozen-break" => self.build_load(ops, true),
            "tour" => self.build_tour(ops),
            "all-states" => self.build_all_states(ops),
            "growth" => {
                self.growth_rooms = 0;
                self.growth_sessions = 0;
            }
            "permission-burst" => self.build_burst(ops),
            "meeting" => self.build_meeting(ops),
            _ => {}
        }
    }

    pub(super) fn room_place(&self, index: u64) -> (u64, u64) {
        // Ten rooms per row. The break room takes order 0 of row 0.
        let row = index / 10;
        let order = index % 10 + u64::from(row == 0 && self.base_row == 0);
        (self.base_row + row, order)
    }

    fn build_load(&mut self, ops: &mut Vec<DemoOp>, frozen: bool) {
        // The targeted mix.
        let mut states = Vec::with_capacity(100);
        for (state, n) in [
            (SessionState::Working, 35),
            (SessionState::Tool, 25),
            (SessionState::WaitingPermission, 3),
            (SessionState::WaitingAnswer, 2),
            (SessionState::Idle, 5),
            (SessionState::Break, 20),
            (SessionState::Done, 3),
            (SessionState::Error, 2),
            (SessionState::Unknown, 5),
        ] {
            for _ in 0..n {
                states.push(if frozen { SessionState::Break } else { state });
            }
        }
        for i in (1..states.len()).rev() {
            let j = self.rng.below(i as u64 + 1) as usize;
            states.swap(i, j);
        }
        let mut index = 0u64;
        let mut live_subagents = 0;
        for room_index in 0..30u64 {
            let (row, order) = self.room_place(room_index);
            let (project, room) = Self::project_room(ops, room_index, row, order);
            let size = match room_index {
                0..=9 => 5,
                10..=19 => 3,
                _ => 2,
            };
            for seat in 0..size {
                let state = states[index as usize];
                // The heavy conversation: a single session, with 10,000 deterministic messages.
                let messages = if index == 0 && !frozen {
                    10_000
                } else {
                    12 + self.rng.below(40)
                };
                let id = format!("ses_demo{index:04}");
                let mut session =
                    self.make_session(index, Some(&project), &room, seat, state, messages);
                if !frozen && state == SessionState::Tool {
                    let tool = self.pick_tool();
                    session.current_tool = Some(self.tool_activity(&tool));
                    session.terminal.command_active = tool == "Bash";
                }
                if state == SessionState::WaitingAnswer {
                    session.waiting = Some(SessionWaiting {
                        kind: SessionWaitingKind::Question,
                        permission_id: None,
                        question_id: Some(format!("qst_demo{index:04}")),
                        since: 0,
                        queued: 0,
                    });
                }
                let mut pending = None;
                if state == SessionState::WaitingPermission {
                    let permission = self.permission_id();
                    session.waiting = Some(SessionWaiting {
                        kind: SessionWaitingKind::Permission,
                        permission_id: Some(permission.clone()),
                        question_id: None,
                        since: 0,
                        queued: 0,
                    });
                    pending = Some(permission);
                }
                if !frozen && index == 1 {
                    // The team counts toward the demo's 20 running assistants: 5 of its own, 15 from the others.
                    session.subagents.extend(self.demo_team());
                    live_subagents += 5;
                }
                if !frozen
                    && index != 1
                    && live_subagents < 20
                    && matches!(state, SessionState::Working | SessionState::Tool)
                {
                    let sub = self.new_subagent();
                    session.subagents.push(sub);
                    live_subagents += 1;
                }
                let next = self.rng.around(Self::durations(state));
                let subagents = session.subagents.clone();
                let current = session.current_tool.as_ref().map(|t| t.name.clone());
                ops.push(DemoOp::AddSession(Box::new(session)));
                if let Some(permission) = &pending {
                    ops.push(DemoOp::PermissionAsk {
                        session: id.clone(),
                        permission: permission.clone(),
                        tool: "Bash".into(),
                        summary: "npm run build".into(),
                    });
                }
                if let Some(tool) = &current {
                    ops.push(DemoOp::ToolBegin {
                        session: id.clone(),
                        tool: tool.clone(),
                    });
                }
                self.add_actor(&id, state, next);
                let actor = self.actors.last_mut().expect("actor added");
                actor.subagents = subagents;
                actor.tool = current;
                actor.pending_permission = pending;
                index += 1;
            }
        }
        self.subagent_target = if frozen { 0 } else { live_subagents };
        if frozen {
            return;
        }
        // Hot desks: an open space in the office, on the row after the last room.
        ops.push(DemoOp::AddRoom(Box::new(side_room(
            "rom_demodesks",
            RoomKind::Hotdesks,
            "room.hotdesks",
            self.room_place(30),
        ))));
        for d in 0..4 {
            let id = format!("ses_demo{:04}", 100 + d);
            let state = if d % 2 == 0 {
                SessionState::Working
            } else {
                SessionState::Idle
            };
            let session = self.make_session(100 + d, None, "rom_demodesks", d, state, 10);
            ops.push(DemoOp::AddSession(Box::new(session)));
            let next = self.rng.around(Self::durations(state));
            self.add_actor(&id, state, next);
        }
        // A meeting room beside it, so the default demo shows every special room: three agents seated at its table,
        // still (the `meeting` scenario is the one that makes a meeting talk).
        ops.push(DemoOp::AddRoom(Box::new(side_room(
            "rom_demomeeting",
            RoomKind::Meeting,
            "room.meeting",
            self.room_place(31),
        ))));
        for m in 0..3 {
            let id = format!("ses_demo{:04}", 104 + m);
            let session =
                self.make_session(104 + m, None, "rom_demomeeting", m, SessionState::Idle, 10);
            ops.push(DemoOp::AddSession(Box::new(session)));
            self.add_still_actor(&id, SessionState::Idle);
        }
    }

    fn build_tour(&mut self, ops: &mut Vec<DemoOp>) {
        let script = tour_script();
        let (project, room) =
            Self::project_room(ops, 0, self.base_row, u64::from(self.base_row == 0));
        for i in 0..6u64 {
            let step = (i as usize * script.len()) / 6;
            let Step(state, tool, duration) = script[step];
            let id = format!("ses_demo{i:04}");
            let mut session = self.make_session(i, Some(&project), &room, i, state, 20);
            if let Some(tool) = tool {
                session.current_tool = Some(self.tool_activity(tool));
                session.terminal.command_active = tool == "Bash";
            }
            // One assistant at work beside the last agent, for the guided tour to show (issue #69). Drawn last, so the
            // others keep the looks they had.
            if i == 5 {
                session.subagents.push(self.new_subagent());
            }
            ops.push(DemoOp::AddSession(Box::new(session)));
            self.add_actor(&id, state, duration);
            let actor = self.actors.last_mut().expect("actor added");
            actor.step = step;
            actor.tool = tool.map(str::to_string);
            actor.next_ping = u64::MAX;
        }
    }

    fn build_all_states(&mut self, ops: &mut Vec<DemoOp>) {
        let (project, room) =
            Self::project_room(ops, 0, self.base_row, u64::from(self.base_row == 0));
        let cases: [(SessionState, Option<&str>); 12] = [
            (SessionState::Working, None),
            (SessionState::Tool, Some("Bash")),
            (SessionState::Tool, Some("Edit")),
            (SessionState::Tool, Some("mcp__server0__tool1")),
            (SessionState::WaitingPermission, None),
            (SessionState::WaitingAnswer, None),
            (SessionState::Idle, None),
            (SessionState::Break, None),
            (SessionState::Done, None),
            (SessionState::Error, None),
            (SessionState::Stopped, None),
            (SessionState::Unknown, None),
        ];
        for (i, (state, tool)) in cases.iter().enumerate() {
            let i = i as u64;
            let id = format!("ses_demo{i:04}");
            let mut session = self.make_session(i, Some(&project), &room, i, *state, 24);
            if let Some(tool) = tool {
                session.current_tool = Some(self.tool_activity(tool));
                session.terminal.command_active = *tool == "Bash";
            }
            if *state == SessionState::WaitingAnswer {
                session.waiting = Some(SessionWaiting {
                    kind: SessionWaitingKind::Question,
                    permission_id: None,
                    question_id: Some(format!("qst_demo{i:04}")),
                    since: 0,
                    queued: 0,
                });
            }
            let mut pending = None;
            if *state == SessionState::WaitingPermission {
                let permission = self.permission_id();
                session.waiting = Some(SessionWaiting {
                    kind: SessionWaitingKind::Permission,
                    permission_id: Some(permission.clone()),
                    question_id: None,
                    since: 0,
                    queued: 0,
                });
                pending = Some(permission);
            }
            if i == 0 {
                session.subagents.push(self.new_subagent());
            }
            ops.push(DemoOp::AddSession(Box::new(session)));
            if let Some(permission) = pending {
                ops.push(DemoOp::PermissionAsk {
                    session: id.clone(),
                    permission,
                    tool: "Bash".into(),
                    summary: "npm run deploy".into(),
                });
            }
            if let Some(tool) = tool {
                ops.push(DemoOp::ToolBegin {
                    session: id.clone(),
                    tool: (*tool).to_string(),
                });
            }
            self.add_actor(&id, *state, u64::MAX);
        }
    }

    /// Three agents seated at the meeting room table; the engine then makes the meeting talk.
    fn build_meeting(&mut self, ops: &mut Vec<DemoOp>) {
        let room = "rom_demoreunion";
        ops.push(DemoOp::AddRoom(Box::new(side_room(
            room,
            RoomKind::Meeting,
            "room.meeting",
            self.room_place(0),
        ))));
        let mut who = Vec::new();
        let locale = self.locale;
        let roles =
            ["demo.role.0", "demo.role.1", "demo.role.2"].map(|code| demo_text(code, locale));
        for (seat, role) in roles.into_iter().enumerate() {
            let id = format!("ses_demo{seat:04}");
            let mut session =
                self.make_session(seat as u64, None, room, seat as u64, SessionState::Idle, 12);
            session.title = Some(role.clone());
            session.activity = Some(LocalText::raw(role.clone()));
            ops.push(DemoOp::AddSession(Box::new(session)));
            self.add_actor(&id, SessionState::Idle, u64::MAX);
            who.push((id, role));
        }
        ops.push(DemoOp::StartMeeting {
            room: room.to_string(),
            sessions: who,
        });
    }

    fn build_burst(&mut self, ops: &mut Vec<DemoOp>) {
        let mut index = 0;
        for room_index in 0..5u64 {
            let (row, order) = self.room_place(room_index);
            let (project, room) = Self::project_room(ops, room_index, row, order);
            for seat in 0..6 {
                let id = format!("ses_demo{index:04}");
                let session =
                    self.make_session(index, Some(&project), &room, seat, SessionState::Idle, 12);
                ops.push(DemoOp::AddSession(Box::new(session)));
                self.add_still_actor(&id, SessionState::Idle);
                index += 1;
            }
        }
    }
}

/// A room of no project (the Hot desks, a meeting), in the plain "deco" theme.
fn side_room(id: &str, kind: RoomKind, code: &str, (row, order): (u64, u64)) -> Room {
    Room {
        id: id.to_string(),
        project_id: None,
        kind,
        name: LocalText::code(code),
        name_is_custom: false,
        theme: "deco".to_string(),
        theme_is_custom: false,
        row,
        order,
        seats: 4,
        active_sessions: 0,
        created_at: 0,
    }
}
