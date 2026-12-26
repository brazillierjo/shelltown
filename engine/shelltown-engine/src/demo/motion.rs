//! What happens as simulated time passes: states change, tools start and end, permissions are asked, assistants come and go,
//! and the `growth` and `permission-burst` scenarios unfold. The starting world is `world.rs`.
use super::{demo_text, reason_for, tour_script, DemoOp, DemoRun, SessionChange, Step};
use shelltown_core::protocol::*;

impl DemoRun {
    /// How long a session stays in each state, on average, in simulated milliseconds.
    pub(super) fn durations(state: SessionState) -> u64 {
        match state {
            SessionState::Working => 8_000,
            SessionState::Tool => 3_000,
            SessionState::WaitingPermission | SessionState::WaitingAnswer => 15_000,
            SessionState::Idle => 30_000,
            SessionState::Break => 60_000,
            SessionState::Done => 8_000,
            SessionState::Error => 20_000,
            SessionState::Unknown => 40_000,
            SessionState::Stopped => 5_000,
        }
    }

    pub(super) fn pick_tool(&mut self) -> String {
        // Common tools first: Bash, Read, Edit are the most frequent, as in a real day.
        let r = self.rng.below(100);
        let index = if r < 30 {
            0
        } else if r < 50 {
            1
        } else if r < 65 {
            2
        } else {
            self.rng.below(self.tools.len() as u64) as usize
        };
        self.tools[index].clone()
    }

    fn pick_next_state(&mut self) -> SessionState {
        // Independent choices, with weights proportional to occupancy / duration: occupancy tends toward the targeted mix.
        let r = self.rng.below(146);
        match r {
            0..=43 => SessionState::Working,
            44..=126 => SessionState::Tool,
            127..=128 => SessionState::WaitingPermission,
            129 => SessionState::WaitingAnswer,
            130..=131 => SessionState::Idle,
            132..=134 => SessionState::Break,
            135..=138 => SessionState::Done,
            139 => SessionState::Error,
            140..=141 => SessionState::Unknown,
            _ => SessionState::Working,
        }
    }

    pub(super) fn step_random(&mut self, ops: &mut Vec<DemoOp>) {
        let now = self.sim_ms;
        for i in 0..self.actors.len() {
            while self.actors[i].next_change <= now {
                let at = self.actors[i].next_change;
                let next = self.pick_next_state();
                let duration = self.rng.around(Self::durations(next));
                self.transition(i, next, ops);
                self.actors[i].next_change = at + duration.max(100);
            }
            while self.actors[i].next_ping <= now {
                let at = self.actors[i].next_ping;
                self.actors[i].next_ping = at + 2_000;
                if matches!(
                    self.actors[i].state,
                    SessionState::Working | SessionState::Tool
                ) {
                    let grow = self.rng.below(800);
                    self.actors[i].context += grow;
                    let id = self.actors[i].id.clone();
                    let context = self.actors[i].context;
                    ops.push(DemoOp::Change {
                        session: id,
                        change: SessionChange {
                            context_tokens: Some(context),
                            add_messages: u64::from(grow.is_multiple_of(3)),
                            ..SessionChange::default()
                        },
                    });
                }
            }
        }
        self.renew_subagents(ops);
    }

    /// 20 live subagents at all times: each lives about thirty seconds, then another takes its place.
    fn renew_subagents(&mut self, ops: &mut Vec<DemoOp>) {
        let now = self.sim_ms;
        if self.subagent_target == 0 {
            return;
        }
        for i in 0..self.actors.len() {
            let Some(pos) = self.actors[i].subagents.iter().position(|s| {
                !s.id.starts_with("demo-team-")
                    && s.started_at + 30_000 + (u64::from(s.appearance_seed as u32) % 15_000) <= now
            }) else {
                continue;
            };
            self.actors[i].subagents.remove(pos);
            let id = self.actors[i].id.clone();
            let list = self.actors[i].subagents.clone();
            ops.push(DemoOp::Change {
                session: id,
                change: SessionChange {
                    subagents: Some(list),
                    ..SessionChange::default()
                },
            });
            let target = self.rng.below(self.actors.len() as u64) as usize;
            let mut sub = self.new_subagent();
            sub.started_at = now;
            self.actors[target].subagents.push(sub);
            let target_id = self.actors[target].id.clone();
            let list = self.actors[target].subagents.clone();
            ops.push(DemoOp::Change {
                session: target_id,
                change: SessionChange {
                    subagents: Some(list),
                    ..SessionChange::default()
                },
            });
        }
    }

    fn transition(&mut self, i: usize, next: SessionState, ops: &mut Vec<DemoOp>) {
        let id = self.actors[i].id.clone();
        let previous_tool = self.actors[i].tool.take();
        if let Some(tool) = &previous_tool {
            let r = self.rng.below(100);
            ops.push(DemoOp::ToolEnd {
                session: id.clone(),
                tool: tool.clone(),
                failed: (90..97).contains(&r),
                denied: r >= 97,
            });
        }
        if let Some(permission) = self.actors[i].pending_permission.take() {
            ops.push(DemoOp::PermissionDenied {
                session: id.clone(),
                permission,
            });
        }
        let mut change = SessionChange {
            state: Some((next, reason_for(next))),
            current_tool: Some(None),
            waiting: Some(None),
            command_active: Some(false),
            ..SessionChange::default()
        };
        match next {
            SessionState::Tool => {
                let tool = self.pick_tool();
                change.current_tool =
                    Some(Some((tool.clone(), demo_text("demo.work", self.locale))));
                change.command_active = Some(tool == "Bash");
                ops.push(DemoOp::ToolBegin {
                    session: id.clone(),
                    tool: tool.clone(),
                });
                self.actors[i].tool = Some(tool);
            }
            SessionState::WaitingPermission => {
                let permission = self.permission_id();
                change.waiting = Some(Some((SessionWaitingKind::Permission, permission.clone())));
                ops.push(DemoOp::PermissionAsk {
                    session: id.clone(),
                    permission: permission.clone(),
                    tool: "Bash".into(),
                    summary: "npm run build".into(),
                });
                self.actors[i].pending_permission = Some(permission);
            }
            SessionState::WaitingAnswer => {
                change.waiting = Some(Some((
                    SessionWaitingKind::Question,
                    format!("qst_{}", id.trim_start_matches("ses_")),
                )));
            }
            _ => {}
        }
        self.actors[i].state = next;
        ops.push(DemoOp::Change {
            session: id,
            change,
        });
    }

    pub(super) fn step_script(&mut self, ops: &mut Vec<DemoOp>) {
        let script = tour_script();
        let now = self.sim_ms;
        for i in 0..self.actors.len() {
            while self.actors[i].next_change <= now {
                let at = self.actors[i].next_change;
                let step = (self.actors[i].step + 1) % script.len();
                self.actors[i].step = step;
                let Step(state, tool, duration) = script[step];
                let id = self.actors[i].id.clone();
                if let Some(previous) = self.actors[i].tool.take() {
                    ops.push(DemoOp::ToolEnd {
                        session: id.clone(),
                        tool: previous,
                        failed: false,
                        denied: false,
                    });
                }
                if let Some(permission) = self.actors[i].pending_permission.take() {
                    ops.push(DemoOp::PermissionDenied {
                        session: id.clone(),
                        permission,
                    });
                }
                let mut change = SessionChange {
                    state: Some((state, reason_for(state))),
                    current_tool: Some(None),
                    waiting: Some(None),
                    command_active: Some(false),
                    ..SessionChange::default()
                };
                if let Some(tool) = tool {
                    change.current_tool = Some(Some((
                        tool.to_string(),
                        demo_text("demo.work", self.locale),
                    )));
                    change.command_active = Some(tool == "Bash");
                    ops.push(DemoOp::ToolBegin {
                        session: id.clone(),
                        tool: tool.to_string(),
                    });
                    self.actors[i].tool = Some(tool.to_string());
                }
                if state == SessionState::WaitingPermission {
                    let permission = self.permission_id();
                    change.waiting =
                        Some(Some((SessionWaitingKind::Permission, permission.clone())));
                    ops.push(DemoOp::PermissionAsk {
                        session: id.clone(),
                        permission: permission.clone(),
                        tool: "Bash".into(),
                        summary: "npm test".into(),
                    });
                    self.actors[i].pending_permission = Some(permission);
                }
                if state == SessionState::WaitingAnswer {
                    change.waiting = Some(Some((
                        SessionWaitingKind::Question,
                        format!("qst_{}", id.trim_start_matches("ses_")),
                    )));
                }
                self.actors[i].state = state;
                ops.push(DemoOp::Change {
                    session: id,
                    change,
                });
                self.actors[i].next_change = at + duration;
            }
        }
    }

    pub(super) fn step_growth(&mut self, ops: &mut Vec<DemoOp>) {
        // One session every 3 simulated seconds, a new room every 6 sessions, up to 40 sessions.
        let wanted = (self.sim_ms / 3_000 + 1).min(40);
        while self.growth_sessions < wanted {
            let index = self.growth_sessions;
            let room_index = index / 6;
            if room_index >= self.growth_rooms {
                let (row, order) = self.room_place(room_index);
                Self::project_room(ops, room_index, row, order);
                self.growth_rooms = room_index + 1;
            }
            let project = format!("prj_demo{room_index:03}");
            let room = format!("rom_demo{room_index:03}");
            let id = format!("ses_demo{index:04}");
            let state = if index.is_multiple_of(2) {
                SessionState::Working
            } else {
                SessionState::Idle
            };
            let session = self.make_session(index, Some(&project), &room, index % 6, state, 8);
            ops.push(DemoOp::AddSession(Box::new(session)));
            self.add_actor(&id, state, u64::MAX);
            self.growth_sessions += 1;
        }
    }

    pub(super) fn step_burst(&mut self, ops: &mut Vec<DemoOp>) {
        let now = self.sim_ms;
        if !self.burst_done && now >= 5_000 {
            self.burst_done = true;
            for i in 0..20 {
                let settle = 25_000 + self.rng.below(20_000);
                self.transition(i, SessionState::WaitingPermission, ops);
                self.actors[i].next_change = settle;
            }
        }
        for i in 0..self.actors.len() {
            if self.actors[i].next_change <= now {
                self.transition(i, SessionState::Idle, ops);
                self.actors[i].next_change = u64::MAX;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelltown_core::label::Locale;
    use shelltown_core::tools::classify_tool;

    #[test]
    fn the_step_size_does_not_change_the_outcome_of_a_scripted_run() {
        // Same transitions, whether advancing by 10 ms or by 1 s.
        let collect = |step: u64| {
            let mut run = DemoRun::new("tour", 1, 1.0, 0, Locale::En).unwrap();
            let mut out = Vec::new();
            let mut elapsed = 0;
            while elapsed < 30_000 {
                out.extend(run.advance(step).into_iter().map(|o| format!("{o:?}")));
                elapsed += step;
            }
            out
        };
        assert_eq!(collect(10), collect(1_000));
    }

    #[test]
    fn load_produces_the_documented_event_rate() {
        let mut run = DemoRun::new("load-100-30", 42, 1.0, 0, Locale::En).unwrap();
        run.advance(1);
        let mut changes = 0u64;
        let seconds = 120;
        for _ in 0..seconds * 10 {
            changes += run
                .advance(100)
                .iter()
                .filter(|o| matches!(o, DemoOp::Change { .. }))
                .count() as u64;
        }
        let rate = changes as f64 / seconds as f64;
        assert!(
            (30.0..=70.0).contains(&rate),
            "{rate} changes per second, expected about 40 to 60"
        );
    }

    #[test]
    fn long_run_occupancy_tends_to_the_target_mix() {
        let mut run = DemoRun::new("load-100-30", 7, 1.0, 0, Locale::En).unwrap();
        run.advance(1);
        let mut occupancy: std::collections::HashMap<&'static str, u64> = Default::default();
        let mut samples = 0u64;
        for t in 0..20_000 {
            run.advance(100);
            if t > 2_000 && t % 50 == 0 {
                for a in run.actors.iter().take(100) {
                    *occupancy.entry(a.state.as_str()).or_default() += 1;
                }
                samples += 1;
            }
        }
        let share = |s: &str| *occupancy.get(s).unwrap_or(&0) as f64 / samples as f64;
        // Wide tolerance: it is a targeted mix, not a promise.
        assert!(
            (25.0..=50.0).contains(&share("working")),
            "working {}",
            share("working")
        );
        assert!(
            (15.0..=35.0).contains(&share("tool")),
            "tool {}",
            share("tool")
        );
        assert!(
            (10.0..=30.0).contains(&share("break")),
            "break {}",
            share("break")
        );
        assert!(share("waiting_permission") + share("waiting_answer") > 1.0);
    }

    #[test]
    fn tour_covers_every_state_and_every_icon() {
        let mut run = DemoRun::new("tour", 1, 1.0, 0, Locale::En).unwrap();
        let mut states = std::collections::BTreeSet::new();
        let mut icons = std::collections::BTreeSet::new();
        for _ in 0..1_000 {
            for op in run.advance(100) {
                if let DemoOp::Change { change, .. } = op {
                    if let Some((state, _)) = change.state {
                        states.insert(state.as_str());
                    }
                    if let Some(Some((tool, _))) = change.current_tool {
                        icons.insert(classify_tool(&tool).icon.as_str());
                    }
                }
            }
        }
        assert_eq!(states.len(), 10, "{states:?}");
        assert_eq!(icons.len(), 18, "{icons:?}");
    }

    #[test]
    fn subagents_stay_at_twenty() {
        let mut run = DemoRun::new("load-100-30", 3, 1.0, 0, Locale::En).unwrap();
        for _ in 0..3_000 {
            run.advance(100);
            let alive: usize = run
                .actors
                .iter()
                .flat_map(|a| &a.subagents)
                .filter(|s| s.state == SubagentState::Running)
                .count();
            assert_eq!(alive, 20);
        }
    }
}
