//! Sessions that Shelltown starts and resumes: the provider's interactive CLI in a pseudo-terminal of the engine (`hosted.rs`).
//! This file holds the rules its parts share (identifiers, the values of a command line, which sessions a message resumes) and
//! the one place that runs `git`: a session's worktree. The parts: `create` (a new conversation), `discussions` (their room and
//! folder), `resume` (the same conversation relaunched, "Continue in Shelltown") and `routing` (where a message and a stop go).
//!
//! Security rules:
//! - arguments as an array, never a shell; session identifiers as strict UUIDs; `--permission-mode` always explicit;
//! - `--setting-sources user` as long as the repository is not approved (otherwise the repository's hooks, `env` and MCP apply);
//! - never resume a live session (two writers);
//! - a resume never widens what a session may do: the mode Shelltown last launched it in when the default of Settings covers
//!   it there, `manual` otherwise, `plan` if it was read-only (`modes.rs`, `resume_mode`).
mod create;
mod discussions;
mod resume;
mod routing;

pub(crate) use discussions::discussion_cwd_key;
pub(crate) use resume::transcript_gone_key;

use crate::engine::{Audience, Engine};
use crate::requests::{ReqError, Res};
use crate::runs::Outcome;
use crate::spawn::run_capture;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The CLI a creation request starts: the one its source names, or for a discussion its `agent` (Claude Code by default).
pub(crate) fn create_agent(p: &SessionCreateParams) -> Agent {
    match p.source {
        SessionCreateParamsSource::Discussion => p.agent.unwrap_or(Agent::Claude),
        SessionCreateParamsSource::Codex => Agent::Codex,
        SessionCreateParamsSource::ClaudeSpawned => Agent::Claude,
    }
}

// --- Pure functions ---------------------------------------------------------------------------------------------

/// Strict lowercase UUID, version 1 to 5. The only session identifier format passed to `claude`.
pub fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, c) in b.iter().enumerate() {
        let ok = match i {
            8 | 13 | 18 | 23 => *c == b'-',
            14 => (b'1'..=b'5').contains(c),
            19 => matches!(c, b'8' | b'9' | b'a' | b'b'),
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
        };
        if !ok {
            return false;
        }
    }
    true
}

/// The shape of a UUID of any version (Codex thread identifiers are version 7), lowercase.
pub fn is_thread_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
        })
}

pub fn new_uuid() -> String {
    let h = random_hex(32);
    let variant = ['8', '9', 'a', 'b'][usize::from(h.as_bytes()[16] % 4)];
    format!(
        "{}-{}-4{}-{}{}-{}",
        &h[0..8],
        &h[8..12],
        &h[13..16],
        variant,
        &h[17..20],
        &h[20..32]
    )
}

/// Model name: alias or identifier, never an option (`-…`) nor a control character.
pub fn valid_model(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 120
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/[]-".contains(c))
}

pub fn mode_arg(mode: RequestablePermissionMode) -> &'static str {
    match mode {
        RequestablePermissionMode::Manual => "manual",
        RequestablePermissionMode::AcceptEdits => "acceptEdits",
        RequestablePermissionMode::Plan => "plan",
        RequestablePermissionMode::Auto => "auto",
        RequestablePermissionMode::BypassPermissions => "bypassPermissions",
    }
}

/// What it takes to build the command line of a `claude` launched by Shelltown.
#[derive(Debug, Clone)]
pub struct Launch {
    pub uuid: String,
    pub resume: bool,
    pub model: Option<String>,
    pub mode: &'static str,
    /// `user` as long as the repository is not approved.
    pub sources: &'static str,
    /// `--tools` (discussion: `DISCUSSION_TOOLS`).
    pub tools: Option<String>,
    /// `--effort`: one of the values of `EFFORTS`, otherwise refused.
    pub effort: Option<String>,
    /// `--append-system-prompt-file`: the project notes the person chose (knowledge.rs), a file Shelltown wrote in its own data folder.
    pub append_prompt: Option<PathBuf>,
    /// Remote Control (`remoteControlAtStartup` in the settings it is given): the conversation can be followed and continued
    /// from claude.ai and the Claude app (`remote_control_for`).
    pub remote_control: bool,
    /// `--allow-dangerously-skip-permissions`: bypass is one more mode the person can switch to in the conversation (the mode
    /// button, Shift+Tab), under Settings' "Allow skipping permissions" (issue #143; `Engine::bypass_allowed`).
    pub allow_bypass: bool,
}

/// Tools of a discussion: the Web, and tool search. Without `ToolSearch`, the user's connectors are no longer
/// loaded on demand: all their definitions go out in every request (~720 k tokens observed for real, "Prompt
/// is too long", even with a one-word message).
pub const DISCUSSION_TOOLS: &str = "WebSearch,WebFetch,ToolSearch";

/// Effort levels accepted by `claude --effort` (CLI help 2.1.292).
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// At most 8 attachments and 20 MB in total per message.
pub const MAX_ATTACHMENTS: usize = 8;
pub const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;

/// A Claude session Shelltown started whose process is gone and that a message brings back: `session.send` resumes the same
/// conversation (`resume_in_place`). The single rule behind the open composer (`capabilities_for`), the label of a session cut by a
/// closing (`local_start`) and the send itself (`send_real`). An archived conversation resumes too: the resume brings it back
/// (decision 0032).
pub fn resumes_on_send(session: &Session, driver_alive: bool) -> bool {
    claude_launched_here(session.source) && !driver_alive
}

/// A Claude Code conversation Shelltown launches in a terminal of the engine: a project conversation or a discussion.
pub fn claude_launched_here(source: SessionSource) -> bool {
    matches!(
        source,
        SessionSource::ClaudeSpawned | SessionSource::Discussion
    )
}

/// A session whose process is Shelltown's own: a Claude Code conversation it launches, or a Codex thread it runs (in a terminal
/// of the engine, or through the SDK). The others are observed: their process, if any, belongs to another application.
pub fn driven_here(s: &Session) -> bool {
    claude_launched_here(s.source)
        || (s.source == SessionSource::Codex
            && (s.terminal.hosted == Some(true) || s.provider.entry == ProviderRefEntry::Sdk))
}

/// A session started in Claude Desktop or a terminal that has no process: a message continues it in Shelltown ("Continue in
/// Shelltown and send", decision 0025). The same code as the resume of a session Shelltown started, with the same refusals.
pub fn takes_over_on_send(session: &Session) -> bool {
    session.source == SessionSource::ClaudeLocal
        && crate::local::takeover_possible(&session.provider)
}

/// Environment of a `claude` launched by Shelltown. `extra`: folders added to the `PATH` by a gesture (issue #29). `login`: the
/// person's login-shell environment (`login_env.rs`), `None` for the closed environment of before (a command that needs none).
/// Neither the auto-updater nor the "non-essential" traffic is turned off: that switch also turns off the feature flags Remote
/// Control, the fast mode's check, the release notes and the pull request badges depend on, and a CLI used only through Shelltown
/// would never update.
pub(crate) fn proc_env(
    o: &crate::args::Options,
    extra: &[String],
    login: Option<&crate::login_env::LoginEnv>,
) -> Vec<(String, String)> {
    let mut env = crate::login_env::base(login, &o.home, extra);
    let set = crate::login_env::set;
    set(&mut env, "DISABLE_TELEMETRY", "1".into());
    set(&mut env, "DISABLE_ERROR_REPORTING", "1".into());
    if o.set_config_dir {
        set(
            &mut env,
            "CLAUDE_CONFIG_DIR",
            o.claude_home.to_string_lossy().into_owned(),
        );
    }
    // Never an API key from the engine's environment nor the shell's (`login_env::kept`): the subscription is what counts, and a
    // key would cut the connectors. The bench's own variables (test only) come last.
    for (k, v) in &o.claude_env {
        set(&mut env, k, v.clone());
    }
    env
}

/// The setting sources of a launch in a repository whose configuration is approved (`trust_sources`).
pub(crate) const APPROVED_SOURCES: &str = "user,project,local";

impl Engine {
    /// The setting sources of a launch: the repository's own settings only if its configuration, read now, is the approved one
    /// (or there is none); the user's alone otherwise, and when the read does not answer in time.
    pub(crate) fn trust_sources(&mut self, project_id: Option<&str>) -> &'static str {
        let Some(pid) = project_id else { return "user" };
        match self.repo_config_now(pid) {
            Some(RepoConfigState::Approved | RepoConfigState::NotApplicable) => APPROVED_SOURCES,
            _ => "user",
        }
    }

    /// The repository's configuration, read now, is the approved one (or there is none): `trust_sources` lets it in.
    pub(crate) fn trust_approved(&mut self, project_id: Option<&str>) -> bool {
        self.trust_sources(project_id) == APPROVED_SOURCES
    }

    /// The session, in the world or in the archives (kept under this name for the callers of this module).
    pub(crate) fn known_session_pub(&self, id: &str) -> Res<Session> {
        self.known_session(id)
    }

    /// Marks the adapter of `source` active, once, and tells every client.
    pub(crate) fn set_adapter_active(&mut self, source: SessionSource) {
        let Some(a) = self.adapters.iter_mut().find(|a| a.id == source) else {
            return;
        };
        if a.state != AdapterState::Active {
            a.state = AdapterState::Active;
            a.reason = Some(Label::new("adapter.not_tested"));
            let adapter = a.clone();
            self.emit(
                "adapter.updated",
                Audience::All,
                None,
                &AdapterUpdatedEvent { adapter },
            );
        }
    }

    /// One worktree per session, hardened git configuration: no hook, no configuration program, nothing global. `git worktree
    /// add` runs off the engine loop (`runs.rs`): the request waits for it, the interface does not, and the request handled
    /// again takes the worktree made for it, once. Right before git runs, the repository's configuration is read again on that
    /// thread: if it is no longer the approved one (a filter added to `.git/config` since the approval was checked), git does not
    /// run and the request is refused.
    pub(crate) fn make_worktree(&mut self, root: &Path, project_id: &str) -> Res<PathBuf> {
        let ticket = self.run_ticket().ok_or_else(crate::runs::busy)?;
        let key = format!("worktree:{ticket}");
        let base = self.o.data_dir.join("worktrees");
        std::fs::create_dir_all(&base).map_err(|_| ReqError::new(ErrorCode::Internal))?;
        let tag = random_hex(6);
        let dir = base.join(format!(
            "{}-{tag}",
            root.file_name()
                .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned())
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect::<String>()
        ));
        let wanted = root.to_path_buf();
        let expected = self.approved_config(project_id);
        let outcome = self.run_for(&key, None, move || {
            if !config_holds(&wanted, &expected) {
                return Outcome::Worktree {
                    root: wanted,
                    dir: None,
                    changed: true,
                };
            }
            let branch = format!("shelltown/{tag}");
            let dir_text = dir.to_string_lossy().into_owned();
            let made = hardened_git(
                &wanted,
                &[
                    "worktree",
                    "add",
                    "-b",
                    branch.as_str(),
                    dir_text.as_str(),
                    "HEAD",
                ],
            );
            Outcome::Worktree {
                root: wanted,
                dir: made.then_some(dir),
                changed: false,
            }
        })?;
        // Taken once: whatever happens next, it is this request's (and taken back if its launch fails).
        self.take_done(&key);
        match outcome {
            Outcome::Worktree {
                root: made_in,
                dir: Some(dir),
                ..
            } if made_in == root => Ok(dir),
            Outcome::Worktree {
                root: made_in,
                dir: Some(dir),
                ..
            } => {
                // Made for another folder (the project moved meanwhile): taken back, and the request fails.
                self.discard_worktree(&made_in, &dir);
                Err(worktree_failed())
            }
            Outcome::Worktree { changed: true, .. } => {
                // The approval no longer holds: the project says so (`changed`), and a worktree waits for a new approval.
                self.refresh_repo_config(project_id);
                Err(ReqError::because(
                    ErrorCode::CapabilityDenied,
                    Some(Label::new("gesture.repo_trust")),
                ))
            }
            _ => Err(worktree_failed()),
        }
    }

    /// What the repository's configuration must still be when `git worktree add` runs: the fingerprint the person approved, or
    /// nothing to approve (an empty configuration, as when it was checked).
    fn approved_config(&mut self, project_id: &str) -> ApprovedConfig {
        let stored = self
            .store
            .meta(&crate::repo_trust::trust_record(project_id))
            .ok()
            .flatten()
            .filter(|v| !v.is_empty());
        let key = if stored.is_some() {
            self.sealing_key()
        } else {
            None
        };
        match stored.and_then(|v| crate::repo_trust::trust_unseal(key.as_ref(), project_id, &v)) {
            Some(fingerprint) => ApprovedConfig::Fingerprint(fingerprint),
            None => ApprovedConfig::Empty,
        }
    }

    /// Takes back a worktree `make_worktree` made for a launch that then failed: the folder and its `shelltown/<tag>` branch,
    /// with the same hardened git, in the same approved repository (`root`), off the engine loop. Only a folder of Shelltown's
    /// own worktrees whose name carries the tag; nothing else is ever removed.
    pub(crate) fn discard_worktree(&mut self, root: &Path, dir: &Path) {
        let base = self.o.data_dir.join("worktrees");
        let Some(tag) = worktree_tag(dir).filter(|_| dir.parent() == Some(base.as_path())) else {
            return;
        };
        let (root, dir_text) = (root.to_path_buf(), dir.to_string_lossy().into_owned());
        let failed = tag.clone();
        let sent = self.guard.submit(
            format!("worktree-discard:{tag}"),
            Path::new(&format!("/run/worktree-discard-{tag}/x")),
            move || {
                let branch = format!("shelltown/{tag}");
                let removed =
                    hardened_git(&root, &["worktree", "remove", "--force", dir_text.as_str()]);
                let deleted = hardened_git(&root, &["branch", "-D", branch.as_str()]);
                removed && deleted
            },
            move |_: &mut Engine, done| {
                if done != Some(true) {
                    crate::util::log("sessions.worktree_discard_failed", &failed);
                }
            },
        );
        if sent != crate::guard::Submit::Accepted {
            crate::util::log("sessions.worktree_discard_failed", "no thread");
        }
    }
}

/// The repository configuration a worktree is made under (`make_worktree`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum ApprovedConfig {
    Fingerprint(String),
    Empty,
}

/// Is the repository's configuration still what was approved? Read on the guard thread right before git runs (never git itself:
/// `repo_scan` reads the files as text, `.git/config` included).
fn config_holds(root: &Path, expected: &ApprovedConfig) -> bool {
    let Some(real) = root.to_str().and_then(crate::repo_scan::validate_folder) else {
        return false;
    };
    let report = crate::repo_scan::scan(&real);
    match expected {
        ApprovedConfig::Fingerprint(fp) => &report.fingerprint == fp,
        ApprovedConfig::Empty => report.empty,
    }
}

/// A worktree that could not be made.
fn worktree_failed() -> ReqError {
    ReqError::because(
        ErrorCode::ProviderError,
        Some(Label::new("error.provider_error")),
    )
}

/// The one size limit of a message, whatever its path (a send to a running CLI, the message that resumes a conversation, the
/// first message of a new one, a hand-back): the limit `hello` announces (`maxSendBytes`). A longer one is refused with that
/// limit in its reason. Raw terminal input (keystrokes) has its own, smaller bound (`termio::MAX_INPUT_BYTES`).
pub(crate) fn message_fits(text: &str) -> Res<()> {
    if text.len() as u64 <= crate::engine::MAX_SEND_BYTES {
        return Ok(());
    }
    Err(ReqError::because(
        ErrorCode::TooLarge,
        Some(Label::with_params(
            "error.message_too_large",
            &[(
                "limit",
                format!("{} MB", crate::engine::MAX_SEND_BYTES / (1024 * 1024)).into(),
            )],
        )),
    ))
}

/// The tag `make_worktree` put at the end of a worktree's folder name (`<name>-<12 hex>`), which names its branch.
fn worktree_tag(dir: &Path) -> Option<String> {
    let name = dir.file_name()?.to_str()?;
    let tag = name.rsplit_once('-')?.1;
    (tag.len() == 12
        && tag
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)))
    .then(|| tag.to_string())
}

/// `git -C <root> <args>` with a hardened configuration: no hook, no fsmonitor, no configuration program, nothing global or
/// from the system, no prompt. Only on an approved repository's root (`make_worktree`, `discard_worktree`). True on success.
/// Blocking: on a guard thread only.
fn hardened_git(root: &Path, args: &[&str]) -> bool {
    let root_text = root.to_string_lossy().into_owned();
    let env = [
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/nonexistent"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_SYSTEM", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_ASKPASS", "/usr/bin/true"),
    ];
    let mut all = vec![
        "-C",
        root_text.as_str(),
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.sshCommand=false",
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "protocol.file.allow=user",
    ];
    all.extend_from_slice(args);
    matches!(
        run_capture(
            Path::new("/usr/bin/git"),
            &all,
            &env,
            Duration::from_secs(30),
            64 * 1024,
        ),
        Ok(out) if out.status == Some(0) && !out.timed_out
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Security review, finding 5: right before `git worktree add`, a configuration changed since its approval (a filter added
    /// to `.git/config`) stops git.
    #[test]
    fn a_configuration_changed_after_its_approval_stops_the_worktree() {
        let repo = std::env::temp_dir().join(format!("mt-wt-{}", random_hex(6)));
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/config"), "[core]\n\tbare = false\n").unwrap();
        let real = crate::repo_scan::validate_folder(repo.to_str().unwrap()).unwrap();
        let approved = ApprovedConfig::Fingerprint(crate::repo_scan::scan(&real).fingerprint);
        assert!(config_holds(&repo, &approved));
        std::fs::write(
            repo.join(".git/config"),
            "[core]\n\tbare = false\n[filter \"x\"]\n\tsmudge = /tmp/run-me\n",
        )
        .unwrap();
        assert!(!config_holds(&repo, &approved), "a filter added since");
        assert!(
            !config_holds(&repo, &ApprovedConfig::Empty),
            "no longer empty either"
        );
        std::fs::remove_dir_all(&repo).unwrap();
        assert!(!config_holds(&repo, &approved), "gone");
    }

    #[test]
    fn only_a_folder_named_by_make_worktree_gives_a_branch_to_discard() {
        assert_eq!(
            worktree_tag(Path::new("/d/worktrees/shop-0a1b2c3d4e5f")).as_deref(),
            Some("0a1b2c3d4e5f")
        );
        for bad in [
            "/d/worktrees/shop",
            "/d/worktrees/shop-0a1b2c3d4e5",
            "/d/worktrees/shop-0A1B2C3D4E5F",
            "/d/worktrees/shop-main",
            "/",
        ] {
            assert_eq!(worktree_tag(Path::new(bad)), None, "{bad}");
        }
    }

    #[test]
    fn uuids_are_strict() {
        assert!(is_uuid(&new_uuid()));
        for bad in [
            "",
            "x",
            "../../etc/passwd",
            "11111111-1111-1111-1111-111111111111",
            "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA",
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa; ls",
            "--help",
        ] {
            assert!(!is_uuid(bad), "{bad}");
        }
        assert!(is_uuid("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"));
    }

    #[test]
    fn a_discussion_runs_claude_code_unless_it_asks_for_another_agent() {
        let agent = |params: Value| {
            create_agent(&serde_json::from_value::<SessionCreateParams>(params).unwrap())
        };
        let key = "create-agent-1";
        assert_eq!(
            agent(serde_json::json!({"source": "discussion", "idempotencyKey": key})),
            Agent::Claude
        );
        for (name, expected) in [("claude", Agent::Claude), ("codex", Agent::Codex)] {
            assert_eq!(
                agent(
                    serde_json::json!({"source": "discussion", "agent": name, "idempotencyKey": key})
                ),
                expected
            );
        }
        assert_eq!(
            agent(serde_json::json!({"source": "codex", "idempotencyKey": key})),
            Agent::Codex
        );
        assert_eq!(
            agent(serde_json::json!({"source": "claude-spawned", "idempotencyKey": key})),
            Agent::Claude
        );
        // Only the agents of the protocol: anything else is refused when the request is read (`bad_request`).
        assert!(serde_json::from_value::<SessionCreateParams>(
            serde_json::json!({"source": "discussion", "agent": "gpt", "idempotencyKey": key})
        )
        .is_err());
    }
}
