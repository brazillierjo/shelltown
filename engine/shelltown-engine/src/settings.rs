//! Shelltown settings (PROTOCOL.md, "Settings" section). Only known keys pass, every value is validated.
//! Never an API key, never a `~/.claude` setting.
use crate::decisions::NotchScreen;
use serde_json::{json, Value};
use shelltown_core::label::{Label, Locale};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Engine,
    Principal,
}

struct Key {
    name: &'static str,
    scope: Scope,
    default: fn(&str) -> Value,
    valid: fn(&Value) -> bool,
}

fn is_bool(v: &Value) -> bool {
    v.is_boolean()
}

fn duration_ms(v: &Value) -> bool {
    v.as_u64().is_some_and(|n| n <= 86_400_000)
}

/// Key of the environment variables: read-only for `settings.set`, absent from anything sent to a client.
pub const SECRET_ENV: &str = "setup.env";

const LOCALES: [&str; 8] = ["en", "fr", "it", "es", "de", "ja", "zh", "ko"];

/// A window's place kept by the page: "x,y,w,h", four whole numbers of at most five digits, or empty.
fn rect_text(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.is_empty()
            || (s.split(',').count() == 4
                && s.split(',').all(|n| {
                    !n.is_empty() && n.len() <= 5 && n.bytes().all(|b| b.is_ascii_digit())
                }))
    })
}

fn one_of(v: &Value, allowed: &[&str]) -> bool {
    v.as_str().is_some_and(|s| allowed.contains(&s))
}

/// A BCP-47 tag as the system's locales write it ("fr-FR", "zh-Hans-CN"): a first subtag of two or three letters, then subtags of one
/// to eight letters or digits, at most 35 characters in all.
fn is_language_tag(s: &str) -> bool {
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or("");
    s.len() <= 35
        && (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

const KEYS: &[Key] = &[
    Key {
        name: "breakAfterMs",
        scope: Scope::Engine,
        default: |_| json!(90_000),
        valid: duration_ms,
    },
    Key {
        name: "doneHoldMs",
        scope: Scope::Engine,
        default: |_| json!(8_000),
        valid: duration_ms,
    },
    Key {
        name: "adapters.codex.enabled",
        scope: Scope::Engine,
        default: |_| json!(true),
        valid: is_bool,
    },
    // On, a hosted Claude Code starts in its focus view (`viewMode: "focus"` in the settings Shelltown passes it): the person's
    // message, one line for the steps, the answer. Off by default (issue #108: a long task then seemed to show nothing): the
    // person's own view applies. `/focus` in its terminal switches either way. Codex has no such view.
    Key {
        name: "claude.focusView",
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: is_bool,
    },
    // On (the default), every Claude Code conversation Shelltown launches or resumes in its
    // terminal starts with Remote Control: it can be followed and continued from claude.ai/code and the Claude app. A choice
    // made for one conversation (`session.remoteControl`) wins over it. Never in the demo; Codex has no Remote Control.
    Key {
        name: "claude.remoteControl",
        scope: Scope::Engine,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "adapters.codex.approval",
        scope: Scope::Engine,
        default: |_| json!("on-request"),
        valid: |v| one_of(v, &crate::codex_cli::CODEX_APPROVALS),
    },
    Key {
        name: "adapters.codex.sandbox",
        scope: Scope::Engine,
        default: |_| json!("workspace-write"),
        valid: |v| one_of(v, &["read-only", "workspace-write", "danger-full-access"]),
    },
    Key {
        name: "setup.claudePath",
        scope: Scope::Engine,
        default: |_| json!(""),
        valid: |v| v.as_str().is_some_and(|s| s.len() <= 1024),
    },
    Key {
        name: "setup.codexPath",
        scope: Scope::Engine,
        default: |_| json!(""),
        valid: |v| v.as_str().is_some_and(|s| s.len() <= 1024),
    },
    Key {
        name: "setup.extraPath",
        scope: Scope::Engine,
        default: |_| json!([]),
        valid: |v| {
            v.as_array().is_some_and(|a| {
                a.len() <= crate::setup::EXTRA_MAX
                    && a.iter().all(|x| {
                        x.as_str()
                            .is_some_and(|s| s.starts_with('/') && !s.contains(':'))
                    })
            })
        },
    },
    // Environment variables of sessions (decision 0019): the values never live in `engine`, hence neither in
    // `settings.get`, nor in the snapshot, nor in an event. See `SettingsState::env`.
    Key {
        name: SECRET_ENV,
        scope: Scope::Engine,
        default: |_| json!([]),
        valid: |v| crate::envvars::parse(v).is_some(),
    },
    // "Open elsewhere": the terminal and the editor, among known applications (never a path or a command).
    Key {
        name: "open.terminal",
        scope: Scope::Engine,
        default: |_| json!("terminal"),
        valid: |v| one_of(v, crate::open_elsewhere::TERMINAL_IDS),
    },
    Key {
        name: "open.editor",
        scope: Scope::Engine,
        default: |_| json!(""),
        valid: |v| v.as_str() == Some("") || one_of(v, crate::open_elsewhere::EDITOR_IDS),
    },
    // The mode new Claude Code conversations start in (issue #73), `auto` out of the box. Another permissive one is written by
    // its native gesture only (`modes.rs`): `check` refuses it, `load` keeps it, and the engine reads it only with its seal.
    Key {
        name: "defaults.permissionMode",
        scope: Scope::Engine,
        default: |_| json!(crate::modes::CLAUDE_FACTORY),
        valid: |v| one_of(v, &crate::modes::CLAUDE_MODES),
    },
    // "Allow skipping permissions" (issue #143): `true` is written by its native gesture only, and read only with its seal.
    Key {
        name: crate::modes::ALLOW_BYPASS,
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: is_bool,
    },
    Key {
        name: "defaults.worktree",
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: is_bool,
    },
    Key {
        name: "defaults.discussionModel",
        scope: Scope::Engine,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|m| m.is_empty() || crate::sessions::valid_model(m))
        },
    },
    Key {
        name: "defaults.meetingModel",
        scope: Scope::Engine,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|m| m.is_empty() || crate::sessions::valid_model(m))
        },
    },
    // Meeting caps: they can be lowered, but not exceed the fixed limits (`meeting::MAX_AGENTS`, `MAX_TURNS`).
    Key {
        name: "meetings.maxAgents",
        scope: Scope::Engine,
        default: |_| json!(crate::meeting::MAX_AGENTS),
        valid: |v| {
            v.as_u64().is_some_and(|n| {
                (crate::meeting::MIN_AGENTS as u64..=crate::meeting::MAX_AGENTS as u64).contains(&n)
            })
        },
    },
    Key {
        name: "meetings.maxTurns",
        scope: Scope::Engine,
        default: |_| json!(crate::meeting::MAX_TURNS),
        valid: |v| {
            v.as_u64()
                .is_some_and(|n| (1..=crate::meeting::MAX_TURNS).contains(&n))
        },
    },
    Key {
        name: "meetings.defaultTurns",
        scope: Scope::Engine,
        default: |_| json!(crate::meeting::DEFAULT_TURNS),
        valid: |v| {
            v.as_u64()
                .is_some_and(|n| (1..=crate::meeting::MAX_TURNS).contains(&n))
        },
    },
    // Displayed sessions (#26, decision 0016). The defaults keep the previous rule.
    Key {
        name: "visibility.followDesktop",
        scope: Scope::Engine,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "visibility.terminal",
        scope: Scope::Engine,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "visibility.otherInstance",
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: is_bool,
    },
    Key {
        name: "visibility.tempScripts",
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: is_bool,
    },
    Key {
        name: "launchAtLogin",
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: |_| false,
    },
    Key {
        name: "locale",
        scope: Scope::Principal,
        default: |lang| json!(Locale::negotiate(lang).as_str()),
        valid: |v| one_of(v, &LOCALES),
    },
    Key {
        name: "sound.enabled",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    Key {
        name: "sound.volume",
        scope: Scope::Principal,
        default: |_| json!(0.4),
        valid: |v| v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
    },
    Key {
        name: "sound.needsYou",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "sound.finished",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "sound.interface",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "motion.mode",
        scope: Scope::Principal,
        default: |_| json!("system"),
        valid: |v| one_of(v, &["system", "reduced", "full"]),
    },
    Key {
        name: "render.maxFps",
        scope: Scope::Principal,
        default: |_| json!(60),
        valid: |v| v.as_u64().is_some_and(|n| n == 60 || n == 120),
    },
    Key {
        name: "notify.notch",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "notch.screen",
        scope: Scope::Principal,
        default: |_| json!("all"),
        valid: |v| v.as_str().and_then(NotchScreen::parse).is_some(),
    },
    Key {
        name: "notify.system",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    // Interface preferences: the web view has no persistent storage (a security choice), so they live here.
    Key {
        name: "ui.onboarded",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // The guided tour of the demo was seen or left: "Try the demo" no longer starts it; the help replays it.
    Key {
        name: "ui.toured",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // The tools bar at the bottom folded into a tab: kept across launches.
    Key {
        name: "ui.toolbarFolded",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // The sidebar on the left shown (true) or folded away: kept across launches.
    Key {
        name: "ui.sidebar",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    Key {
        name: "ui.seenVersion",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|s| s.len() <= 20 && s.chars().all(|c| c.is_ascii_digit() || c == '.'))
        },
    },
    Key {
        name: "ui.lang",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| one_of(v, &["", "en", "fr", "it", "es", "de", "ja", "zh", "ko"]),
    },
    Key {
        name: "ui.ambiance",
        scope: Scope::Principal,
        default: |_| json!("auto"),
        valid: |v| one_of(v, &["auto", "1b", "1a", "1c", "nuit"]),
    },
    Key {
        name: "ui.defaultModel",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|m| m.is_empty() || crate::sessions::valid_model(m))
        },
    },
    Key {
        name: "ui.defaultEffort",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| one_of(v, &["", "low", "medium", "high", "xhigh", "max"]),
    },
    // The last choices of the New session dialog (issue 132): written once a session was created, offered first the next time. Never
    // the permission mode, the worktree or the project notes. `ui.newProject` is a project id, or "none" for no folder.
    Key {
        name: "ui.newAgent",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| one_of(v, &["", "claude", "codex"]),
    },
    Key {
        name: "ui.newProject",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str().is_some_and(|s| {
                s.len() <= 120
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
            })
        },
    },
    Key {
        name: "ui.newClaudeModel",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|m| m.is_empty() || crate::sessions::valid_model(m))
        },
    },
    Key {
        name: "ui.newClaudeEffort",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| one_of(v, &["", "low", "medium", "high", "xhigh", "max"]),
    },
    Key {
        name: "ui.newCodexModel",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|m| m.is_empty() || crate::sessions::valid_model(m))
        },
    },
    Key {
        name: "ui.newCodexEffort",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|s| s.len() <= 16 && s.chars().all(|c| c.is_ascii_lowercase()))
        },
    },
    // Avatar that walks to the clicked agent. Off (by default): a click opens the conversation directly.
    Key {
        name: "ui.avatar",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // Assistants (subagents at work) drawn at their desks beside their agent. On (by default); off, the agent keeps their count.
    Key {
        name: "ui.assistants",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    // The interface's text size ("Aa" in the top bar), in percent: the host zooms the whole page. 80 to 150, by tens.
    Key {
        name: "ui.textSize",
        scope: Scope::Principal,
        default: |_| json!(100),
        valid: |v| {
            v.as_u64()
                .is_some_and(|n| (80..=150).contains(&n) && n % 10 == 0)
        },
    },
    // How many terminals a page of the terminals' wall shows: 1 to 8 (two rows from four on).
    Key {
        name: "ui.wallPerPage",
        scope: Scope::Principal,
        default: |_| json!(4),
        valid: |v| v.as_u64().is_some_and(|n| (1..=8).contains(&n)),
    },
    // Width the person gave the conversation panel by dragging its edge, in CSS px. 0: never chose (the page's default).
    Key {
        name: "ui.dockWidth",
        scope: Scope::Principal,
        default: |_| json!(0),
        valid: |v| v.as_u64().is_some_and(|n| n <= 8192),
    },
    // Width the person gave the tools' dock (the terminal, the browser…) by dragging its edge, in CSS px. 0: never chose.
    Key {
        name: "ui.toolDockWidth",
        scope: Scope::Principal,
        default: |_| json!(0),
        valid: |v| v.as_u64().is_some_and(|n| n <= 8192),
    },
    // Shelltown's Claude Code sessions listed in the Claude app (issue 103): on only after the native gesture of
    // `claude.desktopListing`, never through `settings.set` (`READ_ONLY`).
    Key {
        name: "claude.listInDesktop",
        scope: Scope::Engine,
        default: |_| json!(false),
        valid: is_bool,
    },
    // The tools' terminal floats over the office at the top right (true, the default) or docks as a panel.
    Key {
        name: "ui.terminalFloat",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    // The screen kept awake while the app is open (the top bar's cup: the host holds a display-sleep assertion, as `caffeinate -d`).
    Key {
        name: "ui.keepAwake",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // Where the person placed the tools' floating terminal and a popped-out conversation ("x,y,w,h" in CSS px; empty: the default).
    Key {
        name: "ui.termRect",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: rect_text,
    },
    Key {
        name: "ui.convRect",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: rect_text,
    },
    // Listing Shelltown's conversations in the Claude app was offered once in a conversation's strip, and answered.
    Key {
        name: "ui.desktopOffered",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // A conversation opens popped out, floating over the office, rather than docked beside it.
    Key {
        name: "ui.convFloat",
        scope: Scope::Principal,
        default: |_| json!(false),
        valid: is_bool,
    },
    // The terminals' font: an id of the page's list (empty: the default), and its size in px (0: the default).
    Key {
        name: "ui.termFont",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str().is_some_and(|s| {
                s.len() <= 32
                    && s.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            })
        },
    },
    Key {
        name: "ui.termFontSize",
        scope: Scope::Principal,
        default: |_| json!(0),
        valid: |v| v.as_u64().is_some_and(|n| n == 0 || (10..=20).contains(&n)),
    },
    // The language the person dictates in: "" (the Mac's own language) or a BCP-47 tag of the system's transcriber ("fr-FR").
    // One setting of the person, for every conversation.
    Key {
        name: "ui.dictationLocale",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str()
                .is_some_and(|s| s.is_empty() || is_language_tag(s))
        },
    },
    // Seasonal decorations of the office (Settings › Office). On by default.
    Key {
        name: "ui.seasonal",
        scope: Scope::Principal,
        default: |_| json!(true),
        valid: is_bool,
    },
    // The seasonal events the person unticked: their ids, comma-separated ("halloween,snow"). Empty: every event.
    Key {
        name: "ui.seasonalOff",
        scope: Scope::Principal,
        default: |_| json!(""),
        valid: |v| {
            v.as_str().is_some_and(|s| {
                s.len() <= 256
                    && s.chars()
                        .all(|c| c.is_ascii_lowercase() || c == '-' || c == ',')
            })
        },
    },
];

/// Keys that cannot be written over the client channel.
/// Changed by a native gesture only: `launchAtLogin` by the host, the installation by `setup.propose` (issue #29).
pub const READ_ONLY: &[&str] = &[
    "launchAtLogin",
    "claude.listInDesktop",
    "setup.claudePath",
    "setup.codexPath",
    "setup.extraPath",
    SECRET_ENV,
];

/// A key the settings know, whatever its scope: what an agent asking for one outside its allow-list is told apart by (`mcp.rs`).
pub fn is_known(key: &str) -> bool {
    KEYS.iter().any(|k| k.name == key)
}

/// A value only a native gesture writes: a permissive default for new conversations (issue #73).
fn gesture_only(key: &str, value: &Value) -> bool {
    let v = value.as_str().unwrap_or("");
    match key {
        crate::modes::CLAUDE_DEFAULT => crate::modes::claude_is_permissive(v),
        crate::modes::CODEX_APPROVAL => crate::codex_cli::codex_policy_is_permissive(v, ""),
        crate::modes::CODEX_SANDBOX => crate::codex_cli::codex_policy_is_permissive("", v),
        crate::modes::ALLOW_BYPASS => value.as_bool() == Some(true),
        _ => false,
    }
}

/// Settings in memory. The database keeps what differs from the default values.
#[derive(Debug, Clone)]
pub struct SettingsState {
    pub engine: BTreeMap<String, Value>,
    pub principal: BTreeMap<String, Value>,
    /// Environment variables of sessions: outside `engine`, hence never sent, never logged.
    pub env: crate::envvars::EnvVars,
}

/// Outcome of a write.
pub enum Check {
    Ok,
    Rejected(Label),
}

impl SettingsState {
    pub fn defaults() -> SettingsState {
        let lang = std::env::var("LANG").unwrap_or_default();
        let mut s = SettingsState {
            engine: BTreeMap::new(),
            principal: BTreeMap::new(),
            env: crate::envvars::EnvVars::default(),
        };
        for key in KEYS.iter().filter(|k| k.name != SECRET_ENV) {
            let value = (key.default)(&lang);
            match key.scope {
                Scope::Engine => s.engine.insert(key.name.to_string(), value),
                Scope::Principal => s.principal.insert(key.name.to_string(), value),
            };
        }
        s
    }

    /// Language of the notch help texts: the `locale` setting.
    pub fn locale(&self) -> Locale {
        self.principal
            .get("locale")
            .and_then(Value::as_str)
            .map_or(Locale::En, Locale::negotiate)
    }

    /// Which screens the notch opens on (decision 0031).
    pub fn notch_screen(&self) -> NotchScreen {
        self.principal
            .get("notch.screen")
            .and_then(Value::as_str)
            .and_then(NotchScreen::parse)
            .unwrap_or_default()
    }

    /// Shared native sound settings. Off by default.
    pub fn sound(&self) -> shelltown_core::protocol::DecisionSettingsFrameSound {
        let on = self
            .principal
            .get("sound.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let vol = self
            .principal
            .get("sound.volume")
            .and_then(Value::as_f64)
            .unwrap_or(0.4)
            .clamp(0.0, 1.0);
        shelltown_core::protocol::DecisionSettingsFrameSound {
            enabled: on,
            volume: vol,
            needs_you: Some(self.principal_bool("sound.needsYou", true)),
            finished: Some(self.principal_bool("sound.finished", true)),
            interface: Some(self.principal_bool("sound.interface", true)),
        }
    }

    /// A value read from the database is taken back only if it remains valid: a tampered row grants no power.
    pub fn load(&mut self, scope: Scope, key: &str, value: Value) {
        if let Some(k) = KEYS.iter().find(|k| k.name == key && k.scope == scope) {
            if (k.valid)(&value) {
                if key == SECRET_ENV {
                    self.env = crate::envvars::parse(&value).unwrap_or_default();
                    return;
                }
                match scope {
                    Scope::Engine => self.engine.insert(key.to_string(), value),
                    Scope::Principal => self.principal.insert(key.to_string(), value),
                };
            }
        }
    }

    pub fn check(scope: Scope, key: &str, value: &Value) -> Check {
        let Some(k) = KEYS.iter().find(|k| k.name == key) else {
            return Check::Rejected(Label::new("settings.unknown_key"));
        };
        if k.scope != scope {
            return Check::Rejected(Label::new(if k.scope == Scope::Engine {
                "settings.wrong_scope"
            } else {
                "settings.other_scope"
            }));
        }
        if READ_ONLY.contains(&key) {
            return Check::Rejected(Label::new("settings.needs_surface"));
        }
        if !(k.valid)(value) {
            return Check::Rejected(Label::new("settings.invalid_value"));
        }
        // A permissive default is the native gesture's to write (`Engine::mode_writes` takes it out before this check).
        if gesture_only(key, value) {
            return Check::Rejected(Label::new("settings.needs_surface"));
        }
        Check::Ok
    }

    /// Boolean of the engine or of the principal, with its default value if the key is missing.
    pub fn engine_bool(&self, key: &str, default: bool) -> bool {
        self.engine
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }
    pub fn principal_bool(&self, key: &str, default: bool) -> bool {
        self.principal
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }
    pub fn engine_str(&self, key: &str) -> Option<&str> {
        self.engine.get(key).and_then(Value::as_str)
    }
    pub fn engine_u64(&self, key: &str) -> Option<u64> {
        self.engine.get(key).and_then(Value::as_u64)
    }

    pub fn engine_ms(&self, key: &str) -> u64 {
        self.engine.get(key).and_then(Value::as_u64).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::is_language_tag;

    #[test]
    fn dictation_language_tags() {
        for ok in ["fr", "fr-FR", "zh-Hans-CN", "en-US", "yue-HK"] {
            assert!(is_language_tag(ok), "{ok}");
        }
        for bad in [
            "",
            "f",
            "fr-",
            "-FR",
            "fr--FR",
            "fr_FR",
            "français",
            "fr FR",
            "frfr-FR",
            "fr-123456789",
            "fr-FR;x",
            &"a".repeat(40),
        ] {
            assert!(!is_language_tag(bad), "{bad}");
        }
    }
}
