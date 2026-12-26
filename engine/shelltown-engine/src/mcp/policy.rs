//! What an agent may do through Shelltown's MCP server, decided here and nowhere else: the comfort settings it may change (an
//! explicit allow-list), what the person keeps for themselves, how a value it gives is read, how often it may write, how its
//! refusals are journaled, and the texts it reads back. Pure: no engine, no clock of its own, no I/O.
use serde_json::Value;
use shelltown_core::neutralize::neutralize_line;
use std::time::{Duration, Instant};

/// How a comfort setting's value is given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// One of these values, each with what it means.
    Choice(&'static [(&'static str, &'static str)]),
    Switch,
}

/// A setting an agent may change: comfort only, never what decides how much an agent may do, whether a request is seen or heard,
/// or what the notch says.
pub struct Comfort {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
}

/// The allow-list. Every key is a principal setting of `settings.rs`, written through its validator. Left out on purpose: the
/// language (`ui.lang`, `locale`: the notch's decision screen speaks it), the sounds' switch, volume and "needs you" cue (whether a
/// waiting request is heard), the mode new conversations start in and every permission, approval or sandbox default (`defaults.*`,
/// `adapters.codex.*`), `setup.*`, `open.*`, `visibility.*` (which sessions are shown), `notify.*` and `notch.*` (whether a
/// permission request is seen), `launchAtLogin`, the environment variables, `ui.onboarded`/`ui.toured`/`ui.seenVersion` (what the
/// app has shown the person), and `ui.seasonalOff` (its event names live in the page only).
pub const COMFORT: &[Comfort] = &[
    Comfort {
        key: "ui.ambiance",
        label: "Ambience (the light and the sky of the office)",
        kind: Kind::Choice(&[
            ("auto", "follows the time of day"),
            ("1b", "morning"),
            ("1a", "afternoon"),
            ("1c", "golden hour"),
            ("nuit", "night"),
        ]),
    },
    Comfort {
        key: "motion.mode",
        label: "Animations",
        kind: Kind::Choice(&[
            ("system", "like the system"),
            ("reduced", "reduced: the camera cuts instead of gliding"),
            ("full", "full"),
        ]),
    },
    Comfort {
        key: "ui.seasonal",
        label: "Seasonal decorations of the office",
        kind: Kind::Switch,
    },
    Comfort {
        key: "ui.assistants",
        label: "Assistants (sub-agents at work) drawn at desks beside their agent",
        kind: Kind::Switch,
    },
    Comfort {
        key: "ui.avatar",
        label: "The person's character walks to the agent they click (off: a click opens the conversation at once)",
        kind: Kind::Switch,
    },
    Comfort {
        key: "ui.toolbarFolded",
        label: "Tools bar at the bottom folded into a tab",
        kind: Kind::Switch,
    },
    Comfort {
        key: "sound.finished",
        label: "Sound when an agent finishes",
        kind: Kind::Switch,
    },
    Comfort {
        key: "sound.interface",
        label: "Sounds of the interface (clicks, panels)",
        kind: Kind::Switch,
    },
];

/// What the person keeps for themselves, named to the agent without its value: what it is, and where the person changes it.
pub const THE_PERSONS: &[(&str, &str)] = &[
    (
        "the language of Shelltown and of its notch",
        "Settings › General",
    ),
    (
        "the sounds' switch, their volume and the sound when an agent needs the person",
        "Settings › Alerts",
    ),
    (
        "what new Claude Code and Codex conversations may do on their own (their starting mode, Codex's approval and sandbox)",
        "Settings › Claude Code and Settings › Codex",
    ),
    (
        "whether the Claude Code conversations Shelltown starts can be followed and continued from claude.ai and the Claude app (Remote Control)",
        "Settings › Claude Code",
    ),
];

/// The comfort setting of this key, if an agent may change it.
pub fn comfort(key: &str) -> Option<&'static Comfort> {
    COMFORT.iter().find(|c| c.key == key)
}

/// A text, a number, a boolean or null: the only values a call may carry.
pub fn is_scalar(value: &Value) -> bool {
    !matches!(value, Value::Array(_) | Value::Object(_))
}

/// The value an agent gave, read for this setting: a switch also takes `"true"`/`"false"`. Anything else is passed as is to the
/// setting's validator, which decides.
pub fn read_value(kind: Kind, value: &Value) -> Value {
    match (kind, value) {
        (Kind::Switch, Value::String(s)) => match s.trim() {
            "true" | "on" => Value::Bool(true),
            "false" | "off" => Value::Bool(false),
            _ => value.clone(),
        },
        _ => value.clone(),
    }
}

/// A value as the agent reads it: a text in quotes, the rest as JSON.
pub fn shown(value: &Value) -> String {
    match value {
        Value::String(s) => format!("\"{}\"", neutralize_line(s, 64)),
        other => neutralize_line(&other.to_string(), 64),
    }
}

/// What a value of a choice means (`" (night)"`), or nothing.
pub fn meaning(kind: Kind, value: &Value) -> String {
    match (kind, value.as_str()) {
        (Kind::Choice(list), Some(v)) => list
            .iter()
            .find(|(x, _)| *x == v)
            .map(|(_, m)| format!(" ({m})"))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// The values a setting takes, as one line.
pub fn values_line(kind: Kind) -> String {
    match kind {
        Kind::Choice(list) => format!(
            "Values: {}.",
            list.iter()
                .map(|(v, m)| format!("\"{v}\" ({m})"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Kind::Switch => "Values: true, false.".into(),
    }
}

/// A key as the agent gave it, bounded and made visible, to quote it back.
pub fn quoted_key(key: &str) -> String {
    format!("\"{}\"", neutralize_line(key, 64))
}

/// A token bucket: `burst` at once, then one every `every`.
#[derive(Debug, Clone)]
pub struct Bucket {
    burst: f64,
    every: Duration,
    tokens: f64,
    last: Option<Instant>,
}

impl Bucket {
    pub const fn new(burst: u32, every: Duration) -> Bucket {
        Bucket {
            burst: burst as f64,
            every,
            tokens: burst as f64,
            last: None,
        }
    }

    /// Takes a token at `now`, or says how long to wait for the next one.
    pub fn take(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(last) = self.last {
            let gained =
                now.saturating_duration_since(last).as_secs_f64() / self.every.as_secs_f64();
            self.tokens = (self.tokens + gained).min(self.burst);
        }
        self.last = Some(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            return Ok(());
        }
        Err(self.every.mul_f64(1.0 - self.tokens))
    }
}

/// How long the change budget takes to give one change back: twelve seconds (five a minute).
pub const WRITE_EVERY: Duration = Duration::from_secs(12);

/// Changes and suggestions: five at once, then one every `every` (`WRITE_EVERY`; a test may set it longer).
pub fn write_bucket(every: Duration) -> Bucket {
    Bucket::new(5, every)
}

/// Reads and refusals: thirty at once, then two a second. Enough for any agent, not enough to flood the engine's thread.
pub fn read_bucket() -> Bucket {
    Bucket::new(30, Duration::from_millis(500))
}

/// How often a kind of refusal may reach the security journal: one summary row per window, never one row per call (any process can
/// start the helper and call it, and the journal is not pruned).
pub const JOURNAL_WINDOW: Duration = Duration::from_secs(60);

/// Counts the refusals of one kind, and says when a summary row is due and how many it covers.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    count: u32,
    written: Option<Instant>,
}

impl Tally {
    /// One more refusal at `now`. `Some(n)`: write one row for `n` refusals (this one included), then count again.
    pub fn hit(&mut self, now: Instant) -> Option<u32> {
        self.count = self.count.saturating_add(1);
        if self
            .written
            .is_some_and(|t| now.saturating_duration_since(t) < JOURNAL_WINDOW)
        {
            return None;
        }
        self.written = Some(now);
        Some(std::mem::take(&mut self.count))
    }
}

/// Agent changes of one setting no more than this far apart are one burst: Undo goes back to the value before the first of them.
pub const BURST: Duration = Duration::from_secs(120);
/// A setting the person changed themselves is not an agent's to change for this long.
pub const PERSON_HOLD: Duration = Duration::from_secs(600);

/// How many agents work, wait for the person, or rest, as the agent reads it. No name, no project, no content.
pub fn status_text(working: usize, waiting: usize, resting: usize, demo: bool) -> String {
    let n = |count: usize, one: &str, many: &str| {
        if count == 1 {
            format!("1 {one}")
        } else {
            format!("{count} {many}")
        }
    };
    let mut text = format!(
        "Shelltown's office: {} working, {} waiting for the person, {} resting.",
        n(working, "agent", "agents"),
        n(waiting, "agent", "agents"),
        n(resting, "agent", "agents"),
    );
    if demo {
        text.push_str(" The demo is running: these agents are simulated.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every key of the allow-list is a principal setting, and none of the keys that decide what an agent may do, whether a request
    /// is seen or heard, or what the notch says, is in it.
    #[test]
    fn the_allow_list_holds_comfort_only() {
        for c in COMFORT {
            assert!(
                crate::settings::SettingsState::defaults()
                    .principal
                    .contains_key(c.key),
                "{} is not a principal setting",
                c.key
            );
        }
        for forbidden in [
            "ui.lang",
            "locale",
            "sound.enabled",
            "sound.volume",
            "sound.needsYou",
            "defaults.permissionMode",
            "defaults.allowBypass",
            "defaults.worktree",
            "adapters.codex.approval",
            "adapters.codex.sandbox",
            "adapters.codex.enabled",
            "setup.claudePath",
            "setup.env",
            "open.terminal",
            "visibility.terminal",
            "notify.notch",
            "notify.system",
            "notch.screen",
            "launchAtLogin",
            "ui.onboarded",
            "ui.toured",
            "claude.focusView",
            "claude.remoteControl",
            "claude.listInDesktop",
        ] {
            assert!(comfort(forbidden).is_none(), "{forbidden}");
        }
        assert_eq!(
            COMFORT.iter().map(|c| c.key).collect::<Vec<_>>(),
            [
                "ui.ambiance",
                "motion.mode",
                "ui.seasonal",
                "ui.assistants",
                "ui.avatar",
                "ui.toolbarFolded",
                "sound.finished",
                "sound.interface"
            ]
        );
    }

    #[test]
    fn values_are_read_leniently_then_left_to_the_validator() {
        assert_eq!(read_value(Kind::Switch, &json!("true")), json!(true));
        assert_eq!(read_value(Kind::Switch, &json!("off")), json!(false));
        assert_eq!(read_value(Kind::Switch, &json!("maybe")), json!("maybe"));
        let ambience = comfort("ui.ambiance").unwrap().kind;
        assert_eq!(read_value(ambience, &json!(3)), json!(3));
        assert_eq!(meaning(ambience, &json!("nuit")), " (night)");
        assert_eq!(meaning(ambience, &json!("x")), "");
        assert!(is_scalar(&json!("a")) && is_scalar(&json!(1)) && is_scalar(&json!(null)));
        assert!(!is_scalar(&json!([1])) && !is_scalar(&json!({"a": 1})));
    }

    #[test]
    fn a_quoted_key_is_bounded_and_visible() {
        let long = "k".repeat(500);
        assert!(quoted_key(&long).chars().count() < 80);
        assert!(!quoted_key("a\nb\u{1b}[31m").contains('\n'));
        assert!(!shown(&json!("a\u{202e}b")).contains('\u{202e}'));
    }

    #[test]
    fn the_bucket_lets_a_burst_through_then_one_per_period() {
        let mut b = write_bucket(WRITE_EVERY);
        let t0 = Instant::now();
        for _ in 0..5 {
            assert!(b.take(t0).is_ok());
        }
        let wait = b.take(t0).unwrap_err();
        assert!(wait <= Duration::from_secs(12) && wait > Duration::from_secs(11));
        assert!(b.take(t0 + Duration::from_secs(6)).is_err());
        assert!(b.take(t0 + Duration::from_secs(13)).is_ok());
        assert!(b.take(t0 + Duration::from_secs(14)).is_err());
        // Waiting long fills the bucket back to its burst, never beyond.
        let later = t0 + Duration::from_secs(3600);
        for _ in 0..5 {
            assert!(b.take(later).is_ok());
        }
        assert!(b.take(later).is_err());
    }

    /// A flood of refusals writes one journal row a minute, each counting what it covers.
    #[test]
    fn refusals_reach_the_journal_as_one_row_per_window() {
        let mut t = Tally::default();
        let t0 = Instant::now();
        assert_eq!(t.hit(t0), Some(1));
        let rows = (1..10_000)
            .filter_map(|i| t.hit(t0 + Duration::from_millis(i)))
            .count();
        assert_eq!(rows, 0, "no row within the window");
        assert_eq!(t.hit(t0 + JOURNAL_WINDOW), Some(10_000));
        assert_eq!(t.hit(t0 + JOURNAL_WINDOW + Duration::from_secs(1)), None);
        assert_eq!(t.hit(t0 + JOURNAL_WINDOW * 2), Some(2));
    }

    #[test]
    fn the_status_names_nobody() {
        assert_eq!(
            status_text(1, 0, 3, false),
            "Shelltown's office: 1 agent working, 0 agents waiting for the person, 3 agents resting."
        );
        assert!(status_text(0, 0, 0, true).ends_with("simulated."));
    }
}
