//! Demo mode: replayable scenarios. This is the only place in the engine allowed to simulate activity, and everything
//! it produces carries `source: demo` and `stateSource: simulation`. Pure: no real clock, no I/O.
//! Same seed, same operations.
//!
//! Language: the demo speaks the language of the app when it starts (`DemoRun::locale`, the `locale` of the connection that
//! sent `demo.start`). Every text it writes comes from the catalogs (`locales/*.json`, codes `demo.*`). The texts are
//! rendered when the content is built, not per connection: a session title, a sub-agent task or a model name already
//! in the world stays in the language of the start, and a message is built in that same language every time it is read
//! (same seed and same language, same bytes). Changing the app language afterwards changes none of it until the demo is
//! restarted.
//!
//! Parts: `world` builds the starting world of each scenario and `motion` moves it as simulated time passes; `session` makes
//! one simulated session (where it runs, its assistants, its tool). `conversations` holds the hand-written runs as data,
//! `messages` builds the messages from them, and `media` draws the images they show.
mod conversations;
mod media;
mod messages;
mod motion;
mod session;
mod world;

pub(crate) use media::{demo_media, demo_media_bytes};
pub(crate) use messages::{demo_message, demo_pull_request, demo_subagent_messages};
pub(crate) use session::{demo_observed, demo_screen_of, host_in_demo, DemoObserved};
use shelltown_core::label::{text_for, Label, LocalText, Locale};
use shelltown_core::protocol::*;
use shelltown_core::tools::classify_tool;

/// Known scenarios.
pub const SCENARIOS: &[&str] = &[
    "load-100-30",
    "tour",
    "all-states",
    "frozen-break",
    "growth",
    "permission-burst",
    "meeting",
];

/// Deterministic generator (xorshift64*).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        // A zero state would stay zero: scramble first (splitmix64).
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Rng((z ^ (z >> 31)) | 1)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// Within `[0.5 d, 1.5 d]`.
    pub fn around(&mut self, d: u64) -> u64 {
        d / 2 + self.below(d.max(1))
    }
}

/// Catalog text, in the language of the demo. A code the catalog lacks stays visible as itself (a test checks them all).
pub fn demo_text(code: &str, locale: Locale) -> String {
    text_for(code, None, locale).unwrap_or_else(|| code.to_string())
}

/// A text of the scripted data: a catalog code (`demo.`) or, for code and command output, the literal text.
fn resolve(text: &str, locale: Locale) -> String {
    if text.starts_with("demo.") {
        demo_text(text, locale)
    } else {
        text.to_string()
    }
}

/// Tools of the bar, in order. 15 built-in tools and 25 MCP ones, 3 of them down.
fn tool_catalog() -> Vec<ToolStat> {
    let builtin = [
        "Bash",
        "Read",
        "Edit",
        "Write",
        "Grep",
        "Glob",
        "WebSearch",
        "WebFetch",
        "Agent",
        "TodoWrite",
        "ExitPlanMode",
        "AskUserQuestion",
        "NotebookEdit",
        "Skill",
        "SendMessage",
    ];
    let mut out = Vec::with_capacity(40);
    for name in builtin {
        out.push(demo_tool(name, None));
    }
    for s in 0..5 {
        for t in 0..5 {
            out.push(demo_tool(
                &format!("mcp__server{s}__tool{t}"),
                Some(format!("server{s}")),
            ));
        }
    }
    for tool in out.iter_mut().skip(15).step_by(9).take(3) {
        tool.outage = Some(ToolStatOutage {
            since: 0,
            reason: Label::new("tool.mcp.failed"),
        });
    }
    out
}

fn demo_tool(name: &str, server: Option<String>) -> ToolStat {
    let class = classify_tool(name);
    ToolStat {
        id: demo_tool_id(name),
        kind: class.kind,
        name: name.to_string(),
        label: LocalText::tool(name),
        icon: class.icon,
        mcp_server: server,
        count: 0,
        active_count: 0,
        failure_count: 0,
        denied_count: 0,
        last_used_at: None,
        since: 0,
        outage: None,
    }
}

/// Demo-specific identifier: its counters never mix with those of the real tools.
pub fn demo_tool_id(name: &str) -> String {
    let safe: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("tol_demo_{safe}")
}

/// Changes of a simulated session. The real time is set by the engine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionChange {
    pub state: Option<(SessionState, Option<Label>)>,
    pub current_tool: Option<Option<(String, String)>>,
    pub activity: Option<Option<String>>,
    pub waiting: Option<Option<(SessionWaitingKind, String)>>,
    pub subagents: Option<Vec<Subagent>>,
    pub context_tokens: Option<u64>,
    pub add_messages: u64,
    pub command_active: Option<bool>,
    pub model: Option<ModelInfo>,
}

/// Something the simulation has just done. Short-lived: applied at once, never kept.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum DemoOp {
    AddTool(Box<ToolStat>),
    AddProject(Box<Project>),
    AddRoom(Box<Room>),
    AddSession(Box<Session>),
    Change {
        session: String,
        change: SessionChange,
    },
    ToolBegin {
        session: String,
        tool: String,
    },
    ToolEnd {
        session: String,
        tool: String,
        failed: bool,
        denied: bool,
    },
    PermissionAsk {
        session: String,
        permission: String,
        tool: String,
        summary: String,
    },
    PermissionDenied {
        session: String,
        permission: String,
    },
    /// Starts the simulated meeting: `sessions` (id, role) in speaking order, already seated in `room`.
    StartMeeting {
        room: String,
        sessions: Vec<(String, String)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Random,
    Frozen,
    Script,
    Growth,
    Burst,
}

#[derive(Debug, Clone)]
struct Actor {
    id: String,
    state: SessionState,
    tool: Option<String>,
    next_change: u64,
    next_ping: u64,
    context: u64,
    subagents: Vec<Subagent>,
    /// Position in the script of the `tour` scenario.
    step: usize,
    pending_permission: Option<String>,
}

/// A scenario run.
#[derive(Debug, Clone)]
pub struct DemoRun {
    pub scenario: String,
    pub seed: u64,
    pub speed: f64,
    /// Language of the texts, fixed when the demo starts (see the module documentation).
    pub locale: Locale,
    rng: Rng,
    plan: Plan,
    sim_ms: u64,
    actors: Vec<Actor>,
    tools: Vec<String>,
    base_row: u64,
    built: bool,
    next_subagent_id: u64,
    next_permission_id: u64,
    subagent_target: usize,
    growth_rooms: u64,
    growth_sessions: u64,
    burst_done: bool,
}

/// A step of the `tour` scenario script.
#[derive(Clone, Copy)]
struct Step(SessionState, Option<&'static str>, u64);

const TOUR_TOOLS: [&str; 18] = [
    "Bash",
    "Read",
    "Edit",
    "Write",
    "Grep",
    "WebSearch",
    "WebFetch",
    "Agent",
    "TodoWrite",
    "ExitPlanMode",
    "AskUserQuestion",
    "NotebookEdit",
    "CronCreate",
    "EnterWorktree",
    "SendMessage",
    "Skill",
    "mcp__server0__tool0",
    "UnknownTool",
];

fn tour_script() -> Vec<Step> {
    let mut steps = Vec::new();
    for tool in TOUR_TOOLS {
        steps.push(Step(SessionState::Working, None, 2_000));
        steps.push(Step(SessionState::Tool, Some(tool), 2_000));
    }
    steps.push(Step(SessionState::WaitingPermission, None, 3_000));
    steps.push(Step(SessionState::Working, None, 2_000));
    steps.push(Step(SessionState::WaitingAnswer, None, 3_000));
    steps.push(Step(SessionState::Done, None, 2_000));
    steps.push(Step(SessionState::Idle, None, 2_000));
    steps.push(Step(SessionState::Break, None, 3_000));
    steps.push(Step(SessionState::Error, None, 2_000));
    steps.push(Step(SessionState::Unknown, None, 2_000));
    steps.push(Step(SessionState::Stopped, None, 2_000));
    steps
}

/// Simulated capabilities (PROTOCOL.md, capability matrix).
pub fn simulated_capabilities() -> Capabilities {
    let simulated = || Capability {
        allowed: true,
        modes: vec!["simulated".to_string()],
        reason: None,
    };
    Capabilities {
        can_read: simulated(),
        can_reply: simulated(),
        can_approve: simulated(),
        can_stop: simulated(),
        can_resume: Capability {
            allowed: false,
            modes: Vec::new(),
            reason: Some(Label::new("cap.resume.alive")),
        },
    }
}

/// The reason a simulated session gives for its state, when the state needs one (unknown, error).
fn reason_for(state: SessionState) -> Option<Label> {
    match state {
        SessionState::Unknown => Some(Label::new("state.simulated_unknown")),
        SessionState::Error => Some(Label::new("state.simulated_error")),
        _ => None,
    }
}

impl DemoRun {
    /// Prepares a scenario. `base_row`: first free row, so as not to collide with real rooms.
    pub fn new(
        scenario: &str,
        seed: u64,
        speed: f64,
        base_row: u64,
        locale: Locale,
    ) -> Option<DemoRun> {
        let plan = match scenario {
            "load-100-30" => Plan::Random,
            "tour" => Plan::Script,
            "all-states" | "frozen-break" => Plan::Frozen,
            "growth" => Plan::Growth,
            "permission-burst" => Plan::Burst,
            // The sessions are frozen; the meeting runs through the real state machine (`meeting/orch.rs`).
            "meeting" => Plan::Frozen,
            _ => return None,
        };
        Some(DemoRun {
            scenario: scenario.to_string(),
            seed,
            speed: if speed.is_finite() && speed >= 0.0 {
                speed
            } else {
                1.0
            },
            locale,
            rng: Rng::new(seed),
            plan,
            sim_ms: 0,
            actors: Vec::new(),
            tools: Vec::new(),
            base_row,
            built: false,
            next_subagent_id: 0,
            next_permission_id: 0,
            subagent_target: 0,
            growth_rooms: 0,
            growth_sessions: 0,
            burst_done: false,
        })
    }

    pub fn sim_ms(&self) -> u64 {
        self.sim_ms
    }

    /// The starting world, then everything that happens in the next simulated `elapsed_ms`.
    pub fn advance(&mut self, elapsed_ms: u64) -> Vec<DemoOp> {
        let mut ops = Vec::new();
        if !self.built {
            self.built = true;
            self.build(&mut ops);
        }
        if self.plan == Plan::Frozen {
            return ops;
        }
        self.sim_ms += elapsed_ms;
        match self.plan {
            Plan::Random => self.step_random(&mut ops),
            Plan::Script => self.step_script(&mut ops),
            Plan::Growth => self.step_growth(&mut ops),
            Plan::Burst => self.step_burst(&mut ops),
            Plan::Frozen => {}
        }
        ops
    }

    /// Next simulated instant at which something changes. `None`: nothing more.
    pub fn next_sim_change(&self) -> Option<u64> {
        match self.plan {
            Plan::Frozen => None,
            Plan::Growth => Some(self.sim_ms + 1_000),
            _ => {
                let mut best = self
                    .actors
                    .iter()
                    .map(|a| a.next_change.min(a.next_ping))
                    .min();
                if self.plan == Plan::Burst && !self.burst_done {
                    best = Some(best.map_or(5_000, |b| b.min(5_000)));
                }
                best
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::conversations::DEMO_SCENARIOS;
    use super::*;

    fn run_for(scenario: &str, seed: u64, millis: u64) -> Vec<String> {
        let mut run = DemoRun::new(scenario, seed, 1.0, 0, Locale::En).unwrap();
        let mut out = Vec::new();
        let mut elapsed = 0;
        while elapsed < millis {
            for op in run.advance(100) {
                out.push(format!("{op:?}"));
            }
            elapsed += 100;
        }
        out
    }

    #[test]
    fn same_seed_same_operations_different_seed_different_ones() {
        let a = run_for("load-100-30", 42, 60_000);
        assert_eq!(a, run_for("load-100-30", 42, 60_000));
        assert_ne!(a, run_for("load-100-30", 43, 60_000));
    }

    /// Every text of the scripted data resolves in the eight languages (none leaks as a bare `demo.` code), differs from
    /// the English one, and the same language gives the same bytes.
    #[test]
    fn the_demo_speaks_every_language() {
        let total: u64 = DEMO_SCENARIOS.iter().map(|s| s.steps.len() as u64).sum();
        let render = |locale: Locale| -> String {
            let mut out = String::new();
            for ordinal in 0..total {
                let m = demo_message("ses_demo0000", 5, locale, ordinal);
                out.push_str(&serde_json::to_string(&m).unwrap());
            }
            for scenario in &DEMO_SCENARIOS {
                out.push_str(&demo_text(scenario.title, locale));
            }
            let mut run = DemoRun::new("all-states", 5, 1.0, 0, locale).unwrap();
            out.push_str(&format!("{:?}", run.advance(0)));
            out
        };
        let english = render(Locale::En);
        for locale in Locale::ALL {
            let text = render(locale);
            assert!(
                !text.contains("\"demo."),
                "{}: a code leaks",
                locale.as_str()
            );
            assert_eq!(text, render(locale), "{}", locale.as_str());
            assert!(
                locale == Locale::En || text != english,
                "{}",
                locale.as_str()
            );
        }
        for code in ["demo.model", "demo.work", "demo.meeting.topic"] {
            assert!(!demo_text(code, Locale::Fr).is_empty());
            assert_ne!(demo_text(code, Locale::Ja), demo_text(code, Locale::En));
        }
    }

    #[test]
    fn unknown_scenario_is_refused() {
        assert!(DemoRun::new("unknown", 1, 1.0, 0, Locale::En).is_none());
        for s in SCENARIOS {
            assert!(DemoRun::new(s, 1, 1.0, 0, Locale::En).is_some(), "{s}");
        }
    }

    #[test]
    fn nothing_says_real_all_is_simulation() {
        for s in SCENARIOS {
            let mut run = DemoRun::new(s, 1, 1.0, 0, Locale::En).unwrap();
            for op in run.advance(100) {
                if let DemoOp::AddSession(session) = op {
                    assert_eq!(session.source, SessionSource::Demo);
                    assert_eq!(session.state_source, StateSource::Simulation);
                    assert_eq!(session.provider.kind, ProviderRefKind::Simulation);
                }
            }
        }
    }
}
