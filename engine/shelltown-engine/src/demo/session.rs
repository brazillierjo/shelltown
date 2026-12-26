//! One simulated session as the demo shows it: its fields, where it runs (a drawn screen Shelltown hosts, or a conversation
//! another application holds), its assistants and the tool it uses. Shared by the starting world and the motion.
use super::messages::{scenario_title, DEMO_EPOCH_MS};
use super::{demo_text, demo_tool_id, reason_for, simulated_capabilities, DemoRun};
use shelltown_core::label::LocalText;
use shelltown_core::protocol::*;
use shelltown_core::tools::classify_tool;

/// Number of task titles: the catalog codes `demo.task.0` to `demo.task.15`.
const TASK_TITLES: usize = 16;

/// A few simulated sessions play a conversation started in Claude Desktop or a terminal, so that "Continue in Shelltown" and its
/// refusal can be seen without a second application: from the eighth session on, one in seven began in a terminal and the next
/// one in Desktop (the first seven, the ones a first look opens, stay ordinary). A session whose simulated process is gone (done,
/// stopped, error, unknown) can be taken over; one that is still working, idling or on a break still has its process and
/// refuses. Sessions waiting for the person are never among them.
fn observe_in_demo(session: &mut Session, index: u64) {
    let app = if index.is_multiple_of(7) {
        ProviderRefApp::Terminal
    } else {
        ProviderRefApp::ClaudeDesktop
    };
    let alive = match session.state {
        SessionState::Working | SessionState::Tool | SessionState::Idle | SessionState::Break => {
            true
        }
        SessionState::Done
        | SessionState::Error
        | SessionState::Stopped
        | SessionState::Unknown => false,
        SessionState::WaitingPermission | SessionState::WaitingAnswer => return,
    };
    session.provider.app = Some(app);
    session.provider.entry = ProviderRefEntry::Interactive;
    session.process_alive = Some(alive);
    // What the real engine says of such a session, word for word.
    session.capabilities = crate::local::local_capabilities(Some(alive), &session.provider, false);
}

/// A simulated session that plays one Shelltown hosts: the drawn screen of its CLI (`hosted.rs`), at a prompt or busy.
pub(crate) fn host_in_demo(session: &mut Session) {
    let t = &mut session.terminal;
    t.available = true;
    t.level = TerminalLevel::LiveScreen;
    t.hosted = Some(true);
    t.screen = Some(demo_screen_of(session.state));
    if session.state == SessionState::Stopped {
        // No process: it can be resumed, as the placard of a real stopped session offers.
        session.capabilities.can_resume = Capability {
            allowed: true,
            modes: vec!["in_place".to_string()],
            reason: None,
        };
    }
}

/// What the drawn screen of a simulated hosted session shows in this state. A stopped session has no process, so no screen: its
/// window is the placard that offers to resume it, as for a real one.
pub(crate) fn demo_screen_of(state: SessionState) -> Option<TerminalInfoScreen> {
    match state {
        SessionState::Stopped => None,
        SessionState::Working | SessionState::Tool => Some(TerminalInfoScreen::Busy),
        SessionState::WaitingPermission | SessionState::WaitingAnswer => {
            Some(TerminalInfoScreen::Dialog)
        }
        _ => Some(TerminalInfoScreen::Idle),
    }
}

/// Does the simulated session `index` play a conversation held by another application (`observe_in_demo`)?
fn plays_observed(index: u64, state: SessionState) -> bool {
    index >= 7
        && index % 7 <= 1
        && !matches!(
            state,
            SessionState::WaitingPermission | SessionState::WaitingAnswer
        )
}

/// What a simulated session that plays one started elsewhere offers, from the same facts the real capabilities come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DemoObserved {
    /// Its application is closed: it can be continued in Shelltown.
    Takeover,
    /// Its application still has a process: Shelltown does not write to it (no mailbox, decision 0030).
    Elsewhere,
}

pub(crate) fn demo_observed(session: &Session) -> Option<DemoObserved> {
    // Once continued (`process_alive` back to `None`) it is an ordinary simulated session.
    session.provider.app?;
    match session.process_alive {
        Some(true) => Some(DemoObserved::Elsewhere),
        Some(false) => Some(DemoObserved::Takeover),
        None => None,
    }
}

impl DemoRun {
    pub(super) fn make_session(
        &mut self,
        index: u64,
        project: Option<&str>,
        room: &str,
        seat: u64,
        state: SessionState,
        messages: u64,
    ) -> Session {
        let _ = self.rng.below(TASK_TITLES as u64);
        let id = format!("ses_demo{index:04}");
        let title = scenario_title(&id, self.seed, self.locale);
        // One session in seven simulates Codex, to show its brand: `experimental`, like the only experimental source. The
        // source stays `demo` and the provider `simulation` (protocol: a simulation never leaves demo mode).
        let codex = index % 7 == 3;
        // Every session Shelltown would host plays a hosted one, Codex included: a drawn screen of its CLI, a prompt state. Only
        // the ones that play a conversation held by another application are not (`observe_in_demo`).
        let hosted = !plays_observed(index, state);
        let (branch, worktree) = if project.is_some() {
            demo_branch(room, seat)
        } else {
            (None, None)
        };
        let mut session = Session {
            id,
            source: SessionSource::Demo,
            provider: ProviderRef {
                kind: ProviderRefKind::Simulation,
                session_id: None,
                version: None,
                entry: ProviderRefEntry::Unknown,
                app: None,
            },
            project_id: project.map(str::to_string),
            room_id: room.to_string(),
            seat,
            title: Some(title.clone()),
            appearance_seed: self.rng.next() & 0xffff_ffff,
            persona: None,
            state,
            state_since: 0,
            state_source: StateSource::Simulation,
            state_reason: reason_for(state),
            process_alive: None,
            last_signal_at: None,
            current_tool: None,
            activity: Some(LocalText::raw(title)),
            waiting: None,
            capabilities: simulated_capabilities(),
            branch: branch.map(str::to_string),
            worktree: worktree.map(str::to_string),
            workdir: None,
            started_at: 0,
            ended_at: None,
            duration_ms: None,
            context: None,
            cost: None,
            model: Some(ModelInfo {
                id: "demo-model".to_string(),
                label: Some(demo_text("demo.model", self.locale)),
            }),
            // A simulated Codex shows its preset, Default, as a real one Shelltown started would.
            permission_mode: (!codex).then_some(PermissionMode::Manual),
            codex_mode: codex.then_some(CodexMode::Workspace),
            mode_held: None,
            remote_control: None,
            subagents: Vec::new(),
            terminal: TerminalInfo {
                available: false,
                level: TerminalLevel::None,
                reason: None,
                command_active: false,
                hosted: None,
                screen: None,
            },
            outbox: None,
            stats: SessionStats {
                messages,
                turns: Some(messages / 4),
                files_touched: Some(self.rng.below(12)),
                lines_added: Some(self.rng.below(400)),
                lines_removed: Some(self.rng.below(200)),
            },
            warnings: Vec::new(),
            experimental: codex,
            archived: false,
            archived_at: None,
            resumed_from: None,
        };
        if hosted {
            host_in_demo(&mut session);
        } else {
            observe_in_demo(&mut session, index);
        }
        session
    }

    pub(super) fn permission_id(&mut self) -> String {
        self.next_permission_id += 1;
        format!("prm_demo{:016x}{:016x}", self.seed, self.next_permission_id)
    }

    /// A fixed team for `ses_demo0001` (issue #25): five running assistants, one of them in the foreground, plus a finished one.
    /// It does not renew itself (see `renew_subagents`), so that it can be looked at and clicked.
    pub(super) fn demo_team(&mut self) -> Vec<Subagent> {
        let rows: [(&str, &str, SubagentState, bool, Option<&str>); 6] = [
            (
                "general-purpose",
                "demo.sub.0",
                SubagentState::Running,
                false,
                Some("Edit"),
            ),
            (
                "Explore",
                "demo.sub.1",
                SubagentState::Running,
                true,
                Some("Grep"),
            ),
            ("Plan", "demo.sub.2", SubagentState::Running, true, None),
            (
                "general-purpose",
                "demo.sub.3",
                SubagentState::Running,
                true,
                Some("Write"),
            ),
            (
                "Explore",
                "demo.sub.4",
                SubagentState::Running,
                true,
                Some("Read"),
            ),
            (
                "general-purpose",
                "demo.sub.5",
                SubagentState::Done,
                true,
                None,
            ),
        ];
        let locale = self.locale;
        rows.iter()
            .enumerate()
            .map(|(i, (kind, what, state, background, tool))| Subagent {
                id: format!("demo-team-{}", i + 1),
                type_: Some((*kind).to_string()),
                description: Some(demo_text(what, locale)),
                state: *state,
                background: *background,
                started_at: DEMO_EPOCH_MS,
                ended_at: (*state == SubagentState::Done).then_some(DEMO_EPOCH_MS + 60_000),
                current_tool: tool.map(LocalText::tool),
                appearance_seed: self.rng.next() & 0xffff_ffff,
            })
            .collect()
    }

    pub(super) fn new_subagent(&mut self) -> Subagent {
        self.next_subagent_id += 1;
        Subagent {
            id: format!("demo-agent-{}", self.next_subagent_id),
            type_: Some("general-purpose".to_string()),
            description: Some(self.task_title(self.next_subagent_id)),
            state: SubagentState::Running,
            background: true,
            started_at: 0,
            ended_at: None,
            current_tool: None,
            appearance_seed: self.rng.next() & 0xffff_ffff,
        }
    }

    /// Title of the task or sub-agent job number `index`, in the language of the demo.
    fn task_title(&self, index: u64) -> String {
        demo_text(
            &format!("demo.task.{}", index as usize % TASK_TITLES),
            self.locale,
        )
    }

    pub(super) fn tool_activity(&self, name: &str) -> ToolActivity {
        let class = classify_tool(name);
        ToolActivity {
            tool_id: demo_tool_id(name),
            name: name.to_string(),
            label: LocalText::tool(name),
            icon: class.icon,
            mcp_server: class.mcp_server,
            started_at: 0,
            summary: Some(demo_text("demo.work", self.locale)),
            tool_use_id: None,
            subagent_id: None,
        }
    }
}

/// Demo branches, to show the office's flags: the first two desks of a room share `main` (so they
/// can write over each other), the third and fifth share a working branch, the fourth has its own worktree.
fn demo_branch(room: &str, seat: u64) -> (Option<&'static str>, Option<&'static str>) {
    const FEATURES: [&str; 4] = ["feat/search", "feat/export", "fix/session", "feat/tabs"];
    let n = room
        .bytes()
        .filter(u8::is_ascii_digit)
        .fold(0usize, |acc, d| acc * 10 + usize::from(d - b'0'));
    match seat {
        0 | 1 => (Some("main"), None),
        2 | 4 => (Some(FEATURES[n % FEATURES.len()]), None),
        _ => (Some(FEATURES[(n + 1) % FEATURES.len()]), Some("tree-b")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_subagent_messages;
    use shelltown_core::label::Locale;

    #[test]
    fn one_agent_leads_a_fixed_team_with_a_background_and_a_finished_assistant() {
        let mut run = DemoRun::new("load-100-30", 3, 1.0, 0, Locale::En).unwrap();
        for _ in 0..1_000 {
            run.advance(100);
        }
        let team: Vec<&Subagent> = run
            .actors
            .iter()
            .find(|a| a.id == "ses_demo0001")
            .unwrap()
            .subagents
            .iter()
            .filter(|s| s.id.starts_with("demo-team-"))
            .collect();
        assert_eq!(
            team.iter()
                .filter(|s| s.state == SubagentState::Running)
                .count(),
            5
        );
        assert_eq!(
            team.iter()
                .filter(|s| s.state == SubagentState::Done)
                .count(),
            1
        );
        assert!(team.iter().any(|s| s.background) && team.iter().any(|s| !s.background));
        let talk = demo_subagent_messages("ses_demo0001", "demo-team-2", 3, Locale::En);
        assert!(talk
            .iter()
            .all(|m| m.subagent_id.as_deref() == Some("demo-team-2")));
    }
}
