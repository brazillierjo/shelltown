//! The mode new conversations start in, one default per CLI (Settings › Claude Code and Settings › Codex, issue #73).
//!
//! A cautious default (Claude Code `manual` or `plan`; Codex with approval asked and a sandbox) is a plain setting the page writes.
//! A permissive one (Claude Code `acceptEdits`, `auto` or `bypassPermissions`; Codex without approval or outside its sandbox) is
//! never written by `settings.set`: the request opens a native gesture that says in one sentence what it lets the agent do, and
//! only the confirmed gesture writes it, sealed with the engine's signing key like a repository approval. A permissive value read
//! back without its seal (a row another process wrote in the database) counts as the cautious one. So the page alone can never
//! set or widen a default; it can always narrow one, and going back asks nothing.
//!
//! Out of the box, Claude Code conversations start in `auto` (`CLAUDE_FACTORY`): Claude Code's classifier lets
//! through what it judges safe and asks for the rest, on the notch. It needs no seal, since anyone who could remove the setting
//! gets it anyway; a person who narrows it widens it again with the gesture, like any other permissive default. The Auto default
//! holds in a repository not approved yet too; every other permissive default waits for its approval (`claude_default_holds`).
//!
//! "Allow skipping permissions" (`ALLOW_BYPASS`, issue #143) is sealed the same way, as the `bypass` default. While it is on,
//! Claude Code is launched with `--allow-dangerously-skip-permissions`, so the person can enter and leave bypass in the
//! conversation itself (the mode button, Shift+Tab) with no new gesture, and a new conversation may start in bypass or in Codex's
//! Full Access without one. Only where the repository's configuration is approved, and never for a handover, a discussion or a
//! meeting (`default_kind`, and the launch for a meeting). Turning it off narrows the next launches; a CLI already running keeps what it was launched with.
//!
//! A conversation launched in its CLI's cautious mode while the default is permissive says why (`Session.modeHeld`, issue
//! #152): its repository not approved yet, a folder outside the approved root, a discussion, a handover, a meeting. While "Allow
//! skipping permissions" is on, a conversation taken over from another application resumes like one Shelltown launched (issue
//! #154): in the default, at an approved root only, bypass one Shift+Tab away; the mode read in its transcript never counts.
use crate::codex_cli::{codex_policy_is_permissive, CODEX_APPROVALS, CODEX_SANDBOXES};
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::{Audience, Engine, PRINCIPAL};
use crate::gestures::GestureCtx;
use crate::seal::SealKey;
use crate::settings::Scope;
use crate::util::log;
use serde_json::{json, Value};
use shelltown_core::label::Label;
use shelltown_core::protocol::*;

pub(crate) const CLAUDE_DEFAULT: &str = "defaults.permissionMode";
/// The mode of new Claude Code conversations when the person chose none.
pub(crate) const CLAUDE_FACTORY: &str = "auto";
pub(crate) const CODEX_APPROVAL: &str = "adapters.codex.approval";
pub(crate) const CODEX_SANDBOX: &str = "adapters.codex.sandbox";
/// The Claude Code modes a default can be (`claude --permission-mode`, CLI 2.1.292), `dontAsk` excepted: Shelltown never launches it.
pub(crate) const CLAUDE_MODES: [&str; 5] =
    ["manual", "acceptEdits", "plan", "auto", "bypassPermissions"];
/// "Allow skipping permissions" (issue #143): `true` only through its native gesture, sealed as the `bypass` default.
pub(crate) const ALLOW_BYPASS: &str = "defaults.allowBypass";
const FULL_ACCESS: (&str, &str) = ("never", "danger-full-access");
const SEAL_DOMAIN: &str = "default_mode";

/// Wider than `manual` or `plan`: a conversation starts in it only after a native gesture, or under a default chosen with one.
pub(crate) fn claude_is_permissive(mode: &str) -> bool {
    !matches!(mode, "manual" | "plan")
}

/// Can a conversation start in `wanted` without a gesture of its own under this default? Bypass covers every mode; any other
/// permissive mode only itself (Auto may refuse an edit that Accept edits takes: neither covers the other).
pub(crate) fn claude_covers(default: &str, wanted: &str) -> bool {
    !claude_is_permissive(wanted) || wanted == default || default == "bypassPermissions"
}

/// The same for Codex: Full Access covers every preset, any other permissive pair only itself.
pub(crate) fn codex_covers(default: (&str, &str), wanted: (&str, &str)) -> bool {
    !codex_policy_is_permissive(wanted.0, wanted.1) || wanted == default || default == FULL_ACCESS
}

/// What the Claude Code default covers for a conversation it is for: `claude_covers` once the repository's configuration is
/// approved (`approved`, asked only when the answer depends on it). Before that, or outside the approved root, the Auto default
/// covers Auto and no other permissive default covers anything: such a conversation runs with the person's own settings only
/// (`--setting-sources user`), so the repository widens nothing, and Claude Code's classifier still sends what it judges risky to
/// the notch.
fn claude_default_holds(default: &str, wanted: &str, approved: impl FnOnce() -> bool) -> bool {
    holds_before_approval(default, wanted) || (claude_covers(default, wanted) && approved())
}

/// What the default covers before the repository's approval: a cautious mode, and Auto under the Auto default.
fn holds_before_approval(default: &str, wanted: &str) -> bool {
    !claude_is_permissive(wanted) || (default == "auto" && wanted == "auto")
}

/// Is this new conversation one the default of Settings is for? A conversation of a project; never a handover (decision 0028)
/// or a discussion.
pub(crate) fn default_kind(p: &SessionCreateParams) -> bool {
    p.handover.is_none()
        && p.source != SessionCreateParamsSource::Discussion
        && p.project_id.is_some()
}

/// What a new conversation is that the default of Settings is never for: a meeting's participant (`meeting`), a handover, a
/// discussion (`default_kind`). `None` for a conversation of a project.
pub(crate) fn apart_at_create(p: &SessionCreateParams, meeting: bool) -> Option<ModeHeld> {
    if meeting {
        Some(ModeHeld::Meeting)
    } else if p.handover.is_some() {
        Some(ModeHeld::Handover)
    } else if !default_kind(p) {
        Some(ModeHeld::Discussion)
    } else {
        None
    }
}

/// Why a launch in its CLI's cautious mode is not in the permissive default of Settings (issue #152): what the conversation is
/// (`apart`, never the default's), else where it runs (`at_root`: the root of a project's repository). `None` when the default
/// holds there (`holds`): the cautious mode is then the person's own choice, or the record of one.
fn held_reason(apart: Option<ModeHeld>, at_root: bool, holds: bool) -> Option<ModeHeld> {
    apart.or(match (holds, at_root) {
        (true, _) => None,
        (false, true) => Some(ModeHeld::Repo),
        (false, false) => Some(ModeHeld::Elsewhere),
    })
}

/// The store key of the approval and sandbox Shelltown last launched a Codex conversation of a project with,
/// `"<approval> <sandbox>"`: the engine's own record, which a resume reads (`codex_resume_pair`). Never the preset read in the
/// rollout, a file the agent can write.
pub(crate) fn codex_launch_key(sid: &str) -> String {
    format!("launch.codex.{sid}")
}

/// A Codex launch record read back: both values among the ones Shelltown launches, or nothing.
pub(crate) fn codex_record(text: &str) -> Option<(String, String)> {
    let (approval, sandbox) = text.split_once(' ')?;
    (CODEX_APPROVALS.contains(&approval) && CODEX_SANDBOXES.contains(&sandbox))
        .then(|| (approval.to_string(), sandbox.to_string()))
}

/// The cautious pair a permissive Codex policy falls back to: approval asked, the sandbox kept unless there is none.
pub(crate) fn codex_cautious(sandbox: &str) -> (&'static str, &'static str) {
    (
        "on-request",
        if sandbox == "read-only" {
            "read-only"
        } else {
            "workspace-write"
        },
    )
}

/// Codex's presets, as codex-cli 0.167 names them in its permissions picker: Read Only, Default, Full Access.
pub(crate) fn codex_preset(mode: SessionCreateParamsCodexMode) -> (&'static str, &'static str) {
    match mode {
        SessionCreateParamsCodexMode::ReadOnly => ("on-request", "read-only"),
        SessionCreateParamsCodexMode::Workspace => ("on-request", "workspace-write"),
        SessionCreateParamsCodexMode::FullAccess => FULL_ACCESS,
    }
}

/// A requested Claude Code mode as a session shows it.
pub(crate) fn observed(mode: RequestablePermissionMode) -> PermissionMode {
    match mode {
        RequestablePermissionMode::Manual => PermissionMode::Manual,
        RequestablePermissionMode::AcceptEdits => PermissionMode::AcceptEdits,
        RequestablePermissionMode::Plan => PermissionMode::Plan,
        RequestablePermissionMode::Auto => PermissionMode::Auto,
        RequestablePermissionMode::BypassPermissions => PermissionMode::BypassPermissions,
    }
}

/// The store key of the mode Shelltown last launched a conversation in (`claude --permission-mode`): the engine's own record,
/// which a resume reads. Never the mode observed in the transcript, a file the agent can write.
pub(crate) fn launch_mode_key(sid: &str) -> String {
    format!("launch.mode.{sid}")
}

/// A mode by its name, when it is one a conversation can be asked to start in (`CLAUDE_MODES`).
fn requestable(name: &str) -> Option<RequestablePermissionMode> {
    serde_json::from_value(Value::String(name.to_string())).ok()
}

/// The preset a pair is, for the conversation's status bar. Any other pair is `custom`.
pub(crate) fn codex_mode_of(approval: &str, sandbox: &str) -> CodexMode {
    match (approval, sandbox) {
        ("on-request", "read-only") => CodexMode::ReadOnly,
        ("on-request", "workspace-write") => CodexMode::Workspace,
        FULL_ACCESS => CodexMode::FullAccess,
        _ => CodexMode::Custom,
    }
}

/// One sentence on what a permissive Claude Code mode lets the agent do: the native gestures say it before anything changes.
pub(crate) fn claude_sentence(mode: &str) -> String {
    gt(
        match mode {
            "acceptEdits" => "gx.mode.say.acceptEdits",
            "auto" => "gx.mode.say.auto",
            _ => "gx.mode.say.bypassPermissions",
        },
        &[],
    )
}

fn claude_name(mode: &str) -> String {
    gt(
        match mode {
            "acceptEdits" => "gx.mode.name.acceptEdits",
            "auto" => "gx.mode.name.auto",
            _ => "gx.mode.name.bypassPermissions",
        },
        &[],
    )
}

/// The same for a permissive Codex pair: Full Access in its own words, any other pair with the general sentence.
pub(crate) fn codex_sentence(approval: &str, sandbox: &str) -> String {
    gt(
        if (approval, sandbox) == FULL_ACCESS {
            "gx.codex.say.full"
        } else {
            "gx.codex.body"
        },
        &[],
    )
}

/// The approval and the sandbox as a native gesture shows them, each flagged when it asks nothing (`flag`: the label of the flag).
pub(crate) fn codex_fields(approval: &str, sandbox: &str, flag: &str) -> Vec<DisplayField> {
    let field = |path: &str, value: &str, risky: bool| DisplayField {
        path: gt(path, &[]),
        type_: DisplayFieldType::String,
        value: value.to_string(),
        flagged: risky.then(|| Label::new(flag)),
    };
    vec![
        field("gx.codex.path_approval", approval, approval == "never"),
        field(
            "gx.codex.path_sandbox",
            sandbox,
            sandbox == "danger-full-access",
        ),
    ]
}

/// The settings that hold each CLI's default, as `ModeWrites::cautious` names the CLI.
fn keys_of(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => &[CLAUDE_DEFAULT],
        "bypass" => &[ALLOW_BYPASS],
        _ => &[CODEX_APPROVAL, CODEX_SANDBOX],
    }
}

/// A permissive default waiting for its native gesture: shown as it is, written as it is once confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefaultChange {
    Claude(String),
    Codex {
        approval: String,
        sandbox: String,
    },
    /// "Allow skipping permissions" turned on.
    Bypass,
}

impl DefaultChange {
    fn agent(&self) -> &'static str {
        match self {
            DefaultChange::Claude(_) => "claude",
            DefaultChange::Codex { .. } => "codex",
            DefaultChange::Bypass => "bypass",
        }
    }

    /// The settings it writes, in order.
    fn values(&self) -> Vec<(&'static str, &str)> {
        match self {
            DefaultChange::Claude(mode) => vec![(CLAUDE_DEFAULT, mode.as_str())],
            DefaultChange::Codex { approval, sandbox } => {
                vec![
                    (CODEX_APPROVAL, approval.as_str()),
                    (CODEX_SANDBOX, sandbox.as_str()),
                ]
            }
            DefaultChange::Bypass => vec![(ALLOW_BYPASS, "true")],
        }
    }
}

fn seal_key(agent: &str) -> String {
    format!("default_mode:{agent}")
}

/// What `settings.set` leaves to its caller once the defaults are sorted out.
#[derive(Default)]
pub(crate) struct ModeWrites {
    /// Gestures opened for permissive defaults (their keys are no longer in `values`).
    pub gestures: Vec<GestureStatus>,
    pub rejected: Vec<SettingsSetResultRejected>,
    /// Values already in place, taken out of `values`: answered as applied, nothing written.
    pub kept: Settings,
    /// Agents whose cautious default the caller writes: their seal goes once it is written.
    pub cautious: Vec<&'static str>,
}

impl Engine {
    /// Is the permissive default of `agent` the one the person confirmed? Its seal binds the CLI and the exact value. The signing
    /// key is only asked for when there is a seal to check.
    fn default_sealed(&mut self, agent: &str, values: &[&str]) -> bool {
        let Some(stored) = self
            .store
            .meta(&seal_key(agent))
            .ok()
            .flatten()
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        let parts: Vec<&str> = std::iter::once(agent)
            .chain(values.iter().copied())
            .collect();
        self.sealing_key()
            .is_some_and(|key| key.unseal(SEAL_DOMAIN, &parts, &stored))
    }

    /// The default-mode seals still live under `now`, made again under `next` (#84): the values they bind are the settings in
    /// place.
    pub(crate) fn default_seals_again(
        &mut self,
        now: &SealKey,
        next: &SealKey,
    ) -> Vec<(String, String)> {
        let claude = self
            .settings
            .engine_str(CLAUDE_DEFAULT)
            .unwrap_or("")
            .to_string();
        let (approval, sandbox) = self.codex_policy();
        [
            ("claude", vec![claude]),
            ("codex", vec![approval, sandbox]),
            ("bypass", vec!["true".to_string()]),
        ]
        .into_iter()
        .filter_map(|(agent, values)| {
            let record = seal_key(agent);
            let stored = self.store.meta(&record).ok().flatten()?;
            let parts: Vec<&str> = std::iter::once(agent)
                .chain(values.iter().map(String::as_str))
                .collect();
            now.unseal(SEAL_DOMAIN, &parts, &stored)
                .then(|| (record, next.seal(SEAL_DOMAIN, &parts)))
        })
        .collect()
    }

    /// The default of new Claude Code conversations: the setting when it is cautious, the factory one, or carries its seal,
    /// `manual` otherwise.
    pub(crate) fn claude_default(&mut self) -> String {
        let mode = self
            .settings
            .engine_str(CLAUDE_DEFAULT)
            .filter(|m| CLAUDE_MODES.contains(m))
            .unwrap_or(CLAUDE_FACTORY)
            .to_string();
        if !claude_is_permissive(&mode)
            || mode == CLAUDE_FACTORY
            || self.default_sealed("claude", &[&mode])
        {
            mode
        } else {
            "manual".to_string()
        }
    }

    /// The default policy of new Codex conversations: the settings' pair when it is cautious or carries its seal, the cautious pair
    /// otherwise.
    pub(crate) fn codex_default(&mut self) -> (String, String) {
        let (approval, sandbox) = self.codex_policy();
        if !codex_policy_is_permissive(&approval, &sandbox)
            || self.default_sealed("codex", &[&approval, &sandbox])
        {
            return (approval, sandbox);
        }
        let (a, s) = codex_cautious(&sandbox);
        (a.to_string(), s.to_string())
    }

    /// Is "Allow skipping permissions" on, as the person confirmed it on the notch?
    pub(crate) fn bypass_allowed(&mut self) -> bool {
        self.settings.engine_bool(ALLOW_BYPASS, false) && self.default_sealed("bypass", &["true"])
    }

    /// At start: a permissive default without its seal reads as the cautious one everywhere, `settings.get` included.
    pub(crate) fn defaults_verify(&mut self) {
        if self.settings.engine_bool(ALLOW_BYPASS, false)
            && !self.default_sealed("bypass", &["true"])
        {
            log("settings.default_unsealed", ALLOW_BYPASS);
            self.settings
                .engine
                .insert(ALLOW_BYPASS.to_string(), json!(false));
        }
        let claude = self.claude_default();
        let (approval, sandbox) = self.codex_default();
        for (key, value) in [
            (CLAUDE_DEFAULT, claude),
            (CODEX_APPROVAL, approval),
            (CODEX_SANDBOX, sandbox),
        ] {
            if self.settings.engine_str(key) != Some(value.as_str()) {
                log("settings.default_unsealed", key);
                self.settings.engine.insert(key.to_string(), json!(value));
            }
        }
    }

    /// The mode a conversation resumes in. `plan` if it was read-only. Otherwise the mode Shelltown last launched it in
    /// (`launched`, the engine's own record): as it is when that is `manual`, and a wider one only for a conversation Shelltown
    /// launched (`launched_here`, a handover's included) or one the default of Settings is for (`eligible`: of a project Shelltown
    /// launched, or taken over from another application while "Allow skipping permissions" is on; never a discussion, a handover
    /// or a meeting's participant) when that default covers it there (`claude_default_holds`; the repository counts as approved
    /// only at its approved root, `approved_root`).
    /// With no record (a conversation taken over, issue #154, or one Shelltown launched before it kept the record) it takes the
    /// default, at an approved root only, if it is `eligible`.
    /// A conversation launched in bypass resumes in it while "Allow skipping permissions" applies to it (`bypass`).
    /// `manual` in every other case. So a resume never widens what the conversation was started with, nor goes beyond the
    /// default without the notch, and nothing the agent can write (the mode read in its transcript) widens it.
    pub(crate) fn resume_mode(
        &mut self,
        read_only: bool,
        launched: Option<&str>,
        launched_here: bool,
        eligible: bool,
        approved_root: bool,
        bypass: bool,
    ) -> RequestablePermissionMode {
        if read_only {
            return RequestablePermissionMode::Plan;
        }
        let default = self.claude_default();
        let wanted = match launched {
            Some(mode) => mode,
            None if eligible => default.as_str(),
            None => "manual",
        };
        let covered = !claude_is_permissive(wanted)
            || (bypass && launched == Some("bypassPermissions"))
            || match launched {
                // Its own launch mode, for any conversation Shelltown launched (a handover's or a meeting's included: they keep
                // the mode they were started in, they only never take the default).
                Some(_) => {
                    (launched_here || eligible)
                        && claude_default_holds(&default, wanted, || approved_root)
                }
                None => eligible && approved_root && claude_covers(&default, wanted),
            };
        requestable(wanted)
            .filter(|_| covered)
            .unwrap_or(RequestablePermissionMode::Manual)
    }

    /// Does the default of Settings apply in full to this new conversation? To a conversation it is for (`default_kind`) whose
    /// repository configuration is approved (or has none).
    pub(crate) fn default_applies(&mut self, p: &SessionCreateParams) -> bool {
        default_kind(p) && self.trust_approved(p.project_id.as_deref())
    }

    /// Can this new Claude Code conversation start in `wanted` without a gesture of its own (`claude_default_holds`)? "Allow
    /// skipping permissions" adds bypass, and so every mode, like Full Access for Codex, where bypass holds (an approved
    /// repository). It never takes away what the default holds on its own: Auto before the approval (issue #158).
    pub(crate) fn claude_default_covers(&mut self, p: &SessionCreateParams, wanted: &str) -> bool {
        if !default_kind(p) {
            return false;
        }
        // `claude_default_holds`, with bypass (which covers every mode) added once the repository is approved, read once.
        let default = self.claude_default();
        holds_before_approval(&default, wanted)
            || ((self.bypass_allowed() || claude_covers(&default, wanted))
                && self.trust_approved(p.project_id.as_deref()))
    }

    /// Why a Claude Code launch in `mode` is not in the default of Settings (`held_reason`): `None` when `mode` is permissive, the
    /// default is cautious, or the default holds there (`claude_default_holds`; `approved`: the repository's configuration at
    /// `at_root`).
    pub(crate) fn claude_held(
        &mut self,
        mode: &str,
        apart: Option<ModeHeld>,
        at_root: bool,
        approved: bool,
    ) -> Option<ModeHeld> {
        let default = self.claude_default();
        if claude_is_permissive(mode) || !claude_is_permissive(&default) {
            return None;
        }
        // `claude_default_holds` with the default itself wanted: Auto holds anywhere, any other permissive default at an
        // approved root only.
        held_reason(apart, at_root, default == "auto" || (at_root && approved))
    }

    /// The same for a Codex launch with `policy`: a permissive default holds only at an approved root.
    pub(crate) fn codex_held(
        &mut self,
        policy: (&str, &str),
        apart: Option<ModeHeld>,
        at_root: bool,
        approved: bool,
    ) -> Option<ModeHeld> {
        let (approval, sandbox) = self.codex_default();
        if codex_policy_is_permissive(policy.0, policy.1)
            || !codex_policy_is_permissive(&approval, &sandbox)
        {
            return None;
        }
        held_reason(apart, at_root, at_root && approved)
    }

    /// What a conversation is on a resume that the default of Settings is never for: a discussion, a meeting's participant, the
    /// conversation a handover started (decision 0028; a store that cannot say counts as one). `None` for any other.
    pub(crate) fn apart_at_resume(&self, session: &Session, discussion: bool) -> Option<ModeHeld> {
        let sid = session.id.as_str();
        if discussion {
            Some(ModeHeld::Discussion)
        } else if session.room_id.as_str() == crate::meeting::ROOM_MEETING {
            Some(ModeHeld::Meeting)
        } else if self
            .store
            .handovers_of(sid)
            .map_or(true, |rows| rows.iter().any(|r| r.to_id == sid))
        {
            Some(ModeHeld::Handover)
        } else {
            None
        }
    }

    /// The approval and sandbox a Codex conversation of a project resumes with (`codex resume`). A permissive pair only for a
    /// conversation the default of Settings is for (`eligible`: never a handover or a meeting's participant) at its approved root
    /// (`approved_root`) while "Allow skipping permissions" is on: then the pair of its last launch by Shelltown (`launched`, the
    /// engine's own record, `codex_launch_key`), or with none (a thread taken over from another application, issue #154; one
    /// launched before the record) the default of Settings, as a new conversation there would start. Otherwise the cautious pair
    /// of that launch (`codex_cautious`: approval asked, Read only kept), or of the settings without a record. So a resume never
    /// goes beyond what the settings sealed on the notch allow there, and nothing the agent writes (the rollout) widens it.
    pub(crate) fn codex_resume_pair(
        &mut self,
        launched: Option<(String, String)>,
        eligible: bool,
        approved_root: bool,
    ) -> (String, String) {
        let wide = eligible && approved_root && self.bypass_allowed();
        let (approval, sandbox) = match launched {
            Some(pair) => pair,
            None if wide => self.codex_default(),
            None => self.codex_policy(),
        };
        if wide || !codex_policy_is_permissive(&approval, &sandbox) {
            return (approval, sandbox);
        }
        let (a, s) = codex_cautious(&sandbox);
        (a.to_string(), s.to_string())
    }

    /// `settings.set` of the engine: takes out of `values` the permissive defaults and opens their native gesture; a value already
    /// in place is taken out too and answered as applied. An invalid value stays for the caller's check, which refuses it. The two
    /// Codex keys are read together: the one left out keeps its value, and the pair decides.
    pub(crate) fn mode_writes(&mut self, conn: ConnId, values: &mut Settings) -> ModeWrites {
        let mut out = ModeWrites::default();
        if let Some(on) = values.get(ALLOW_BYPASS).and_then(Value::as_bool) {
            self.mode_gestures_withdraw("bypass");
            if on {
                let value = values.remove(ALLOW_BYPASS).unwrap_or_default();
                if self.bypass_allowed() {
                    out.kept.insert(ALLOW_BYPASS.to_string(), value);
                } else {
                    self.mode_gesture(conn, DefaultChange::Bypass, &mut out);
                }
            } else {
                out.cautious.push("bypass");
            }
        }
        if let Some(mode) = values
            .get(CLAUDE_DEFAULT)
            .and_then(Value::as_str)
            .filter(|m| CLAUDE_MODES.contains(m))
            .map(str::to_string)
        {
            self.mode_gestures_withdraw("claude");
            if claude_is_permissive(&mode) {
                let value = values.remove(CLAUDE_DEFAULT).unwrap_or_default();
                if self.claude_default() == mode {
                    out.kept.insert(CLAUDE_DEFAULT.to_string(), value);
                } else {
                    self.mode_gesture(conn, DefaultChange::Claude(mode), &mut out);
                }
            } else {
                out.cautious.push("claude");
            }
        }
        let given = |key: &str, allowed: &[&str]| {
            values
                .get(key)
                .and_then(Value::as_str)
                .filter(|v| allowed.contains(v))
                .map(str::to_string)
        };
        let approval = given(CODEX_APPROVAL, &CODEX_APPROVALS);
        let sandbox = given(CODEX_SANDBOX, &CODEX_SANDBOXES);
        if approval.is_some() || sandbox.is_some() {
            self.mode_gestures_withdraw("codex");
            let current = self.codex_default();
            let pair = (
                approval.clone().unwrap_or_else(|| current.0.clone()),
                sandbox.clone().unwrap_or_else(|| current.1.clone()),
            );
            if codex_policy_is_permissive(&pair.0, &pair.1) {
                let given = [(CODEX_APPROVAL, approval), (CODEX_SANDBOX, sandbox)];
                let taken: Vec<(&str, Value)> = given
                    .iter()
                    .filter(|(_, v)| v.is_some())
                    .map(|(key, _)| (*key, values.remove(*key).unwrap_or_default()))
                    .collect();
                if pair == current {
                    out.kept
                        .extend(taken.into_iter().map(|(k, v)| (k.to_string(), v)));
                } else {
                    let (approval, sandbox) = pair;
                    self.mode_gesture(conn, DefaultChange::Codex { approval, sandbox }, &mut out);
                }
            } else {
                out.cautious.push("codex");
            }
        }
        out
    }

    /// A new choice for this CLI's default withdraws the gesture still open for an earlier one: only the last choice can be
    /// confirmed (a late click on the notch never brings back a mode the person moved away from).
    fn mode_gestures_withdraw(&mut self, agent: &str) {
        let stale: Vec<String> = self
            .gest
            .gestures
            .iter()
            .filter(|(_, (ctx, status))| {
                status.state == GestureStatusState::Pending
                    && matches!(ctx, GestureCtx::DefaultMode(c) if c.agent() == agent)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            let _ = self.h_gesture_cancel(GestureCancelParams { gesture_id: id });
        }
    }

    /// The native gesture of a permissive default: one sentence on what it lets the agent do, the exact value, and that it holds for
    /// every new conversation of that CLI. A gesture still open for the same CLI is withdrawn: only the last choice can be confirmed.
    fn mode_gesture(&mut self, conn: ConnId, change: DefaultChange, out: &mut ModeWrites) {
        let flag = || Some(Label::new("gesture.default_mode"));
        let titled = |cli: &str, name: String| {
            (
                gt("gx.default.title", &[("mode", &name)]),
                gt("gx.default.scope", &[("cli", cli)]),
            )
        };
        let ((title, scope), body, mut fields) = match &change {
            DefaultChange::Claude(mode) => (
                titled("Claude Code", claude_name(mode)),
                claude_sentence(mode),
                vec![DisplayField {
                    path: gt("gx.path.mode", &[]),
                    type_: DisplayFieldType::String,
                    value: mode.clone(),
                    flagged: flag(),
                }],
            ),
            DefaultChange::Codex { approval, sandbox } => (
                titled(
                    "Codex",
                    gt(
                        if (approval.as_str(), sandbox.as_str()) == FULL_ACCESS {
                            "gx.codex.name.full"
                        } else {
                            "gx.codex.name.custom"
                        },
                        &[],
                    ),
                ),
                codex_sentence(approval, sandbox),
                codex_fields(approval, sandbox, "gesture.default_mode"),
            ),
            // What the switch lets each CLI do, by the exact option and preset.
            DefaultChange::Bypass => (
                (gt("gx.bypass.title", &[]), gt("gx.bypass.scope", &[])),
                gt("gx.bypass.say", &[]),
                vec![
                    DisplayField {
                        path: gt("gx.bypass.path_claude", &[]),
                        type_: DisplayFieldType::String,
                        value: "--allow-dangerously-skip-permissions".into(),
                        flagged: flag(),
                    },
                    DisplayField {
                        path: gt("gx.bypass.path_codex", &[]),
                        type_: DisplayFieldType::String,
                        value: gt("gx.codex.name.full", &[]),
                        flagged: flag(),
                    },
                ],
            ),
        };
        fields.push(DisplayField {
            path: gt("gx.default.path_scope", &[]),
            type_: DisplayFieldType::String,
            value: scope,
            flagged: None,
        });
        let keys: Vec<&str> = change.values().iter().map(|(k, _)| *k).collect();
        match self.start_gesture(
            conn,
            GestureKind::DefaultMode,
            &title,
            &body,
            fields,
            false,
            GestureCtx::DefaultMode(change),
            None,
        ) {
            Ok(needs) => out.gestures.push(needs.gesture),
            Err(e) => {
                let reason = e
                    .reason
                    .unwrap_or_else(|| Label::new("settings.needs_surface"));
                out.rejected
                    .extend(keys.iter().map(|key| SettingsSetResultRejected {
                        key: (*key).to_string(),
                        reason: reason.clone(),
                    }));
            }
        }
    }

    /// After `settings.set`: a CLI whose cautious default was written loses the seal of its permissive one.
    pub(crate) fn mode_seals_drop(&mut self, cautious: &[&str], applied: &Settings) {
        let records: Vec<String> = cautious
            .iter()
            .filter(|agent| keys_of(agent).iter().any(|k| applied.contains_key(*k)))
            .map(|agent| seal_key(agent))
            .collect();
        self.drop_seals(&records);
    }

    /// The person confirmed a permissive default on the notch: the seal, then the values, then `settings.updated`. Without the
    /// signing key nothing is written (the default stays what it was).
    pub(crate) fn finish_default_mode(&mut self, change: DefaultChange) -> bool {
        let agent = change.agent();
        let values = change.values();
        let parts: Vec<&str> = std::iter::once(agent)
            .chain(values.iter().map(|(_, v)| *v))
            .collect();
        // The seal first: a permissive value is never in place without it.
        if !self.put_seal(&seal_key(agent), |key| key.seal(SEAL_DOMAIN, &parts)) {
            return false;
        }
        let mut applied = Settings::new();
        for (k, v) in values {
            // The switch is a boolean; the seal binds its text.
            let value = if k == ALLOW_BYPASS {
                json!(true)
            } else {
                json!(v)
            };
            if let Err(e) = self.store.setting_put("engine", PRINCIPAL, k, &value) {
                log("store.setting_put", &e.to_string());
                return false;
            }
            self.settings.load(Scope::Engine, k, value.clone());
            applied.insert(k.to_string(), value);
        }
        self.emit(
            "settings.updated",
            Audience::All,
            None,
            &SettingsUpdatedEvent {
                scope: SettingsUpdatedEventScope::Engine,
                values: applied,
            },
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_covers_every_mode_and_any_other_permissive_default_only_itself() {
        for wanted in CLAUDE_MODES {
            assert!(claude_covers("bypassPermissions", wanted), "{wanted}");
        }
        assert!(claude_covers("manual", "plan") && claude_covers("plan", "manual"));
        assert!(claude_covers("auto", "auto") && claude_covers("acceptEdits", "acceptEdits"));
        assert!(!claude_covers("auto", "acceptEdits") && !claude_covers("acceptEdits", "auto"));
        assert!(!claude_covers("manual", "acceptEdits"));
        assert!(!claude_covers("auto", "bypassPermissions"));
    }

    #[test]
    fn before_its_approval_a_repository_takes_the_auto_default_for_auto_only() {
        let unapproved =
            |default: &str, wanted: &str| claude_default_holds(default, wanted, || false);
        assert!(
            unapproved("auto", "auto")
                && unapproved("acceptEdits", "plan")
                && unapproved("bypassPermissions", "manual")
        );
        assert!(!unapproved("auto", "acceptEdits") && !unapproved("auto", "bypassPermissions"));
        assert!(
            !unapproved("bypassPermissions", "auto")
                && !unapproved("bypassPermissions", "bypassPermissions")
        );
        assert!(!unapproved("acceptEdits", "acceptEdits") && !unapproved("manual", "auto"));
        // Once approved, `claude_covers` decides; the repository is not asked about when the answer does not depend on it.
        assert!(claude_default_holds("bypassPermissions", "auto", || true));
        assert!(!claude_default_holds("auto", "acceptEdits", || true));
        assert!(claude_default_holds("auto", "auto", || unreachable!()));
        assert!(!claude_default_holds("manual", "auto", || unreachable!()));
    }

    #[test]
    fn full_access_covers_every_codex_preset_and_a_cautious_default_none_of_the_permissive_ones() {
        for preset in [
            SessionCreateParamsCodexMode::ReadOnly,
            SessionCreateParamsCodexMode::Workspace,
            SessionCreateParamsCodexMode::FullAccess,
        ] {
            assert!(codex_covers(FULL_ACCESS, codex_preset(preset)));
            assert!(
                codex_covers(("on-request", "read-only"), codex_preset(preset))
                    == (preset != SessionCreateParamsCodexMode::FullAccess)
            );
        }
        assert!(!codex_covers(("never", "workspace-write"), FULL_ACCESS));
        assert!(codex_covers(
            ("never", "workspace-write"),
            ("never", "workspace-write")
        ));
    }

    #[test]
    fn a_cautious_launch_says_why_the_default_was_not_applied_and_nothing_where_it_held() {
        for apart in [ModeHeld::Discussion, ModeHeld::Handover, ModeHeld::Meeting] {
            assert_eq!(held_reason(Some(apart), true, true), Some(apart));
        }
        assert_eq!(held_reason(None, true, true), None);
        assert_eq!(held_reason(None, true, false), Some(ModeHeld::Repo));
        assert_eq!(held_reason(None, false, false), Some(ModeHeld::Elsewhere));
    }

    #[test]
    fn a_codex_launch_record_reads_back_only_the_values_shelltown_launches() {
        assert_eq!(
            codex_record("never danger-full-access"),
            Some(("never".to_string(), "danger-full-access".to_string()))
        );
        for forged in [
            "untrusted workspace-write",
            "on-request",
            "on-request read-only extra",
            "",
        ] {
            assert_eq!(codex_record(forged), None, "{forged}");
        }
    }

    #[test]
    fn a_permissive_codex_pair_falls_back_to_approval_asked_and_a_sandbox() {
        assert_eq!(
            codex_cautious("danger-full-access"),
            ("on-request", "workspace-write")
        );
        assert_eq!(codex_cautious("read-only"), ("on-request", "read-only"));
        assert_eq!(
            codex_mode_of("never", "danger-full-access"),
            CodexMode::FullAccess
        );
        assert_eq!(
            codex_mode_of("on-request", "workspace-write"),
            CodexMode::Workspace
        );
        assert_eq!(codex_mode_of("never", "workspace-write"), CodexMode::Custom);
    }
}
