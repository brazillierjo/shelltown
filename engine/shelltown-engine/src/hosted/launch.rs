//! Launching a hosted CLI and stopping it: the command lines of `claude` and `codex`, every value checked here in one place,
//! the settings Shelltown gives Claude Code, `session.stop` and the end of the engine.
use crate::codex_cli::CodexPolicy;
use crate::engine::Engine;
use shelltown_core::protocol::*;
use shelltown_core::vtscreen::{Cli, Prompt};
use std::path::{Path, PathBuf};

/// The tip a hosted Claude Code shows among its own (`/focus`, Claude Code 2.1.292: just the prompt, a summary and the answer), as
/// it starts: in the focus view (`claude.focusView`, off by default), or in its own.
const FOCUS_TIP_ON: &str =
    "Focus view: just your prompt, a summary and the answer. Run /focus to see every step; /focus again folds them";
const FOCUS_TIP: &str =
    "Run /focus to keep just your prompt, a summary and the answer; /focus again shows the steps";

impl Engine {
    // --- Claude Code ----------------------------------------------------------------------------------------------

    /// `claude` interactive for session `sid` (new with `--session-id`, or `--resume`), on a pseudo-terminal.
    pub(crate) fn hosted_launch_claude(
        &mut self,
        sid: &str,
        cwd: &Path,
        launch: &crate::sessions::Launch,
    ) -> Result<(), String> {
        let path = self.resolve_claude().ok_or("claude not found")?;
        let settings = self.hosted_hook_settings(launch.remote_control);
        let attachments = self.hosted_attach_dir(sid);
        let mut args =
            Self::hosted_claude_args(launch, settings.as_deref(), attachments.as_deref())?;
        // Shelltown's MCP server, this copy's helper with its four tools allowed: for a setup session, and for any session while
        // the person's consent holds (`mcp_session_args`).
        args.extend(self.mcp_session_args(sid, crate::mcp::Cli::Claude));
        let env = self.session_env();
        // Checked before (`claude_usable`, off the engine loop), and its identity read again right before the spawn: a file
        // replaced or rewritten since its check is never launched (never checked here either).
        if !self.claude_cached(&path) {
            return Err("claude signature not verified".into());
        }
        // Remote Control is a setting of that file: without one (it could not be written), the CLI runs without it, and says so.
        let remote_control = launch.remote_control && settings.is_some();
        self.spawn_hosted(sid, Cli::Claude, &path, &args, env, cwd, remote_control)?;
        // The CLI shows its own permission dialog while Shelltown's request is open (nothing in the interactive CLI turns it off):
        // a request the CLI closes was answered there.
        if let Some(dec) = &self.decisions {
            dec.mark_hosted(&launch.uuid, true);
        }
        Ok(())
    }

    /// The settings Shelltown gives a hosted Claude Code: a private file of the engine's data folder passed with `--settings`,
    /// never an edit of `~/.claude/settings.json`. Its status line is Shelltown's hook (`shelltown-hook statusline`, which prints
    /// the person's own status line after it: `statusline.rs`), it carries the hook entries when the person's own settings
    /// do not carry them already, and it adds one tip to Claude Code's own (the person's tips and choices are kept).
    ///
    /// Remote Control on, it says `remoteControlAtStartup`, as Claude Code's own "Enable Remote Control for all sessions" does,
    /// never `--remote-control`: Claude Code 2.1.311 tells the server how the bridge started, and a start the person asked
    /// for there (the option, `/remote-control`) pushes a "new Remote Control session" notification to their phone at every
    /// conversation, where an automatic one is only listed in the Claude app. Off, the person's own setting applies. Each
    /// state has its own file, so one launch never reads the other's.
    fn hosted_hook_settings(&self, remote_control: bool) -> Option<PathBuf> {
        if self.o.count_only {
            return None;
        }
        let hook = std::env::current_exe()
            .ok()?
            .parent()?
            .join("shelltown-hook")
            .to_string_lossy()
            .into_owned();
        let sock = self
            .o
            .data_dir
            .join("run")
            .join("hook.sock")
            .to_string_lossy()
            .into_owned();
        let mut settings = serde_json::Map::new();
        if self.protection.state != ProtectionState::Active {
            let mut hooks = serde_json::Map::new();
            for (event, mut entry) in crate::hook_install::expected_entries(&hook) {
                if let Some(a) = entry.get_mut("args").and_then(|a| a.as_array_mut()) {
                    a.push("--socket".into());
                    a.push(sock.clone().into());
                }
                hooks.insert(event, serde_json::json!([{"hooks": [entry]}]));
            }
            settings.insert("hooks".into(), hooks.into());
        }
        // A shell command string (Claude Code runs it with `sh -c`): both paths quoted, the data folder has a space in it.
        let quote = crate::open_elsewhere::shell_quote;
        if let (Some(h), Some(s)) = (quote(&hook), quote(&sock)) {
            settings.insert(
                "statusLine".into(),
                serde_json::json!({"type": "command", "command": format!("{h} statusline --socket {s}"), "padding": 0}),
            );
        }
        // The focus view hides the steps. The setting on, the CLI starts in it (`viewMode`, Claude Code 2.1.292: a bench trial saw it
        // start there and `/focus` still turn it off and on); off, the default, the person's own view applies. Either way one tip says
        // how to switch, under the spinner among the CLI's own (no `excludeDefault`), never if the person turned tips off.
        let focus = self.settings.engine_bool("claude.focusView", false);
        if focus {
            settings.insert("viewMode".into(), serde_json::json!("focus"));
        }
        settings.insert(
            "spinnerTipsOverride".into(),
            serde_json::json!({"tips": [if focus { FOCUS_TIP_ON } else { FOCUS_TIP }]}),
        );
        if remote_control {
            settings.insert("remoteControlAtStartup".into(), true.into());
        }
        let dir = self.o.data_dir.join("hosted");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let path = dir.join(if remote_control {
            "settings-remote.json"
        } else {
            "settings.json"
        });
        let text = serde_json::to_vec(&serde_json::Value::Object(settings)).ok()?;
        crate::util::write_private(&path, &text).ok()?;
        Some(path)
    }

    /// Arguments of an interactive `claude` (never `-p`), each value validated: the mode and the setting sources always explicit.
    pub(crate) fn hosted_claude_args(
        l: &crate::sessions::Launch,
        settings: Option<&Path>,
        attachments: Option<&Path>,
    ) -> Result<Vec<String>, String> {
        if !crate::sessions::is_uuid(&l.uuid) {
            return Err("invalid session identifier".into());
        }
        // Remote Control is not an option here but a setting of `settings` (`hosted_hook_settings`).
        let mut a: Vec<String> = vec![
            "--permission-mode".into(),
            l.mode.to_string(),
            "--setting-sources".into(),
            l.sources.to_string(),
            if l.resume { "--resume" } else { "--session-id" }.into(),
            l.uuid.clone(),
        ];
        if l.allow_bypass {
            a.push("--allow-dangerously-skip-permissions".into());
        }
        if let Some(m) = &l.model {
            if !crate::sessions::valid_model(m) {
                return Err("invalid model".into());
            }
            a.extend(["--model".into(), m.clone()]);
        }
        if let Some(e) = &l.effort {
            if !crate::sessions::EFFORTS.contains(&e.as_str()) {
                return Err("invalid effort level".into());
            }
            a.extend(["--effort".into(), e.clone()]);
        }
        // `--tools`: the whole tool set of a discussion (the Web and tool search), a constant of the engine.
        if let Some(t) = &l.tools {
            a.extend(["--tools".into(), t.clone()]);
        }
        if let Some(f) = &l.append_prompt {
            let text = f.to_string_lossy();
            if !f.is_absolute() || text.chars().any(char::is_control) {
                return Err("invalid context file".into());
            }
            a.extend(["--append-system-prompt-file".into(), text.into_owned()]);
        }
        // The folder where the images attached from Shelltown are put: Claude Code reads them without asking. It only holds those.
        if let Some(dir) = attachments {
            let text = dir.to_string_lossy();
            if !dir.is_absolute() || text.chars().any(char::is_control) {
                return Err("invalid attachments folder".into());
            }
            a.extend(["--add-dir".into(), text.into_owned()]);
        }
        if let Some(f) = settings {
            a.extend(["--settings".into(), f.to_string_lossy().into_owned()]);
        }
        Ok(a)
    }

    // --- Codex ----------------------------------------------------------------------------------------------------

    /// `codex` interactive (new, or `codex resume <thread>`) for session `sid`, with the command line of `hosted_codex_args`.
    /// `approved`: the repository's configuration is approved for `cwd` (`trust_sources`); a discussion's folder has none.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hosted_launch_codex(
        &mut self,
        sid: &str,
        cwd: &Path,
        resume: Option<&str>,
        choice: (Option<&str>, Option<&str>),
        policy: &CodexPolicy,
        profile: Option<&str>,
        approved: bool,
    ) -> Result<(), String> {
        let bin = self.codex_ready().map_err(|_| "codex not found")?;
        let untrusted = (!approved && *policy != CodexPolicy::Discussion).then_some(cwd);
        let mut args = Self::hosted_codex_args(resume, profile, policy, choice, untrusted)?;
        args.extend(self.mcp_session_args(sid, crate::mcp::Cli::Codex));
        let env = self.codex_child_env();
        self.spawn_hosted(sid, Cli::Codex, &bin, &args, env, cwd, false)
    }

    /// The command line of a `codex` Shelltown launches, new or `resume <thread>`. Nothing but checked values reaches it. `profile`
    /// is the project's notes profile (`knowledge_deliver`): only its name, never the notes, and never for a discussion.
    /// `untrusted`: the folder of a repository whose configuration is not approved, whose own (`.codex/`) this run keeps out.
    fn hosted_codex_args(
        resume: Option<&str>,
        profile: Option<&str>,
        policy: &CodexPolicy,
        choice: (Option<&str>, Option<&str>),
        untrusted: Option<&Path>,
    ) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = Vec::new();
        if let Some(thread) = resume {
            if !crate::sessions::is_thread_id(thread) {
                return Err("invalid thread identifier".into());
            }
            args.extend(["resume".to_string(), thread.to_string()]);
        }
        if let Some(name) = profile {
            if !shelltown_core::knowledge::is_codex_profile_name(name)
                || *policy == CodexPolicy::Discussion
            {
                return Err("invalid profile".into());
            }
            args.extend(["-p".to_string(), name.to_string()]);
        }
        if *policy == CodexPolicy::Discussion {
            args.push("--search".into());
            for feature in crate::codex_cli::CODEX_DISCUSSION_DISABLED {
                args.extend(["--disable".to_string(), feature.to_string()]);
            }
        }
        let (approval, sandbox) = policy.pair();
        if !crate::codex_cli::CODEX_APPROVALS.contains(&approval)
            || !crate::codex_cli::CODEX_SANDBOXES.contains(&sandbox)
        {
            return Err("invalid policy".into());
        }
        args.extend([
            "--sandbox".to_string(),
            sandbox.to_string(),
            "-a".to_string(),
            approval.to_string(),
            "-c".to_string(),
            crate::codex_cli::CODEX_NO_UPDATE_CHECK.to_string(),
        ]);
        // A model and an effort were checked against what Codex lists (`codex_choice_checked`); the characters are checked again.
        let (model, effort) = choice;
        if let Some(m) = model {
            if m.is_empty()
                || m.starts_with('-')
                || !m.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/')
                })
            {
                return Err("invalid model".into());
            }
            args.extend(["-m".into(), m.to_string()]);
        }
        if let Some(e) = effort {
            if e.is_empty() || !e.bytes().all(|b| b.is_ascii_lowercase()) {
                return Err("invalid effort level".into());
            }
            args.extend(["-c".into(), format!("model_reasoning_effort=\"{e}\"")]);
        }
        // Codex 0.167 applies a project's `.codex/` (MCP servers, hooks, rules, sandbox, shell environment) only to a folder
        // trusted in its configuration, and reads that trust with the command line's `-c` on top: marked untrusted here, the
        // folder and those above it (Codex looks for `.codex/` up to the repository's root) keep their layer out for this run,
        // and nothing is written. An inline table, since a `-c` path splits at every dot. Codex then asks the person, before its
        // prompt, to open the folder restricted (issue 147): a dialog Shelltown never answers; without the mark, a repository
        // with no trust decision gets "Trust this folder?" instead, whose first choice would load that layer and be saved.
        if let Some(folder) = untrusted {
            let mut table = Vec::new();
            for dir in folder.ancestors() {
                let text = dir.to_str().ok_or("invalid folder")?;
                if !dir.is_absolute() || text.chars().any(char::is_control) {
                    return Err("invalid folder".into());
                }
                let key = text.replace('\\', "\\\\").replace('"', "\\\"");
                table.push(format!("\"{key}\"={{trust_level=\"untrusted\"}}"));
            }
            args.extend(["-c".into(), format!("projects={{{}}}", table.join(","))]);
        }
        Ok(args)
    }

    // --- Stopping -------------------------------------------------------------------------------------------------

    /// `session.stop`: `interrupt` is the Escape key of the CLI (only while a turn runs), `terminate` ends the process.
    pub(crate) fn hosted_stop(&mut self, sid: &str, terminate: bool) -> bool {
        // A turn is open according to the hooks, the transcript or the rollout, even when the screen does not say "esc to interrupt" (Codex
        // 0.167 shows no such footer while it streams its answer).
        let working = self
            .sessions
            .get(sid)
            .is_some_and(|e| matches!(e.session.state, SessionState::Working | SessionState::Tool));
        let Some(h) = self.hosted.procs.get_mut(sid) else {
            return false;
        };
        if terminate {
            h.stop_requested = true;
            h.handle.terminate();
            true
        } else if h.prompt == Prompt::Busy || (working && h.prompt != Prompt::Dialog) {
            h.handle.write(b"\x1b".to_vec());
            true
        } else {
            false
        }
    }

    /// End of the engine: no hosted CLI survives, like no driven `claude` does.
    pub(crate) fn shutdown_hosted(&mut self) {
        for h in self.hosted.procs.values_mut() {
            h.stop_requested = true;
            h.handle.terminate();
        }
        let end = std::time::Instant::now() + std::time::Duration::from_millis(1500);
        while std::time::Instant::now() < end
            && self
                .hosted
                .procs
                .values()
                .any(|h| crate::util::process_exists(h.handle.pid))
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for h in self.hosted.procs.values() {
            if crate::util::process_exists(h.handle.pid) {
                h.handle.kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_claude_arguments_never_use_print_mode_and_validate_their_values() {
        let l = crate::sessions::Launch {
            uuid: crate::sessions::new_uuid(),
            resume: true,
            model: Some("haiku".into()),
            mode: "manual",
            sources: "user",
            tools: None,
            effort: Some("low".into()),
            append_prompt: None,
            remote_control: false,
            allow_bypass: false,
        };
        let a = Engine::hosted_claude_args(&l, None, None).unwrap();
        assert!(!a.iter().any(|x| x.contains("skip-permissions")));
        assert!(!a.iter().any(|x| x == "-p" || x.contains("stream-json")));
        assert_eq!(
            a[..4],
            ["--permission-mode", "manual", "--setting-sources", "user"]
        );
        assert!(a.windows(2).any(|w| w[0] == "--resume" && w[1] == l.uuid));
        // Remote Control is a setting of the `--settings` file: never the option, which notifies the person's phone.
        let rc = Engine::hosted_claude_args(
            &crate::sessions::Launch {
                remote_control: true,
                ..l.clone()
            },
            None,
            None,
        )
        .unwrap();
        assert_eq!(rc, a);
        assert!(!rc.iter().any(|x| x.contains("remote-control")));
        // Under the switch, bypass is offered, never started in: the mode stays the one asked.
        let bypass = Engine::hosted_claude_args(
            &crate::sessions::Launch {
                allow_bypass: true,
                ..l.clone()
            },
            None,
            None,
        )
        .unwrap();
        assert_eq!(bypass[..2], ["--permission-mode", "manual"]);
        assert!(bypass.contains(&"--allow-dangerously-skip-permissions".to_string()));
        let bad = crate::sessions::Launch {
            effort: Some("x; rm".into()),
            ..l.clone()
        };
        assert!(Engine::hosted_claude_args(&bad, None, None).is_err());
        let bad = crate::sessions::Launch {
            uuid: "not-a-uuid".into(),
            ..l
        };
        assert!(Engine::hosted_claude_args(&bad, None, None).is_err());
    }

    #[test]
    fn a_codex_discussion_has_the_web_only_new_or_resumed_and_every_value_is_checked() {
        let thread = "0197e2a4-1111-7222-8333-444455556666";
        let web_only = [
            "--search",
            "--disable",
            "shell_tool",
            "--disable",
            "view_image",
            "--sandbox",
            "read-only",
            "-a",
            "on-request",
            "-c",
            "check_for_update_on_startup=false",
        ];
        let args = |resume, profile, policy: &CodexPolicy, choice| {
            Engine::hosted_codex_args(resume, profile, policy, choice, None)
        };
        let discussion = CodexPolicy::Discussion;
        assert_eq!(
            args(None, None, &discussion, (None, None)).unwrap(),
            web_only
        );
        let resumed = args(Some(thread), None, &discussion, (None, None)).unwrap();
        assert_eq!(resumed[..2], ["resume", thread]);
        assert_eq!(resumed[2..], web_only);
        assert_eq!(
            args(None, None, &discussion, (Some("gpt-fake"), Some("high"))).unwrap()[11..],
            ["-m", "gpt-fake", "-c", "model_reasoning_effort=\"high\""]
        );
        // A discussion has no project, hence no notes profile.
        assert!(args(None, Some("shelltown-notes"), &discussion, (None, None)).is_err());

        // A project's conversation: the policy it was given, and none of the discussion's flags.
        let workspace = |approval: &str, sandbox: &str| CodexPolicy::Workspace {
            approval: approval.into(),
            sandbox: sandbox.into(),
        };
        assert_eq!(
            args(
                None,
                None,
                &workspace("on-request", "workspace-write"),
                (None, None)
            )
            .unwrap(),
            [
                "--sandbox",
                "workspace-write",
                "-a",
                "on-request",
                "-c",
                "check_for_update_on_startup=false"
            ]
        );
        // The same notes profile a discussion refuses is a project conversation's.
        assert_eq!(
            args(
                None,
                Some("shelltown-notes"),
                &workspace("on-request", "workspace-write"),
                (None, None)
            )
            .unwrap()[..2],
            ["-p", "shelltown-notes"]
        );
        assert_eq!(
            args(
                Some(thread),
                None,
                &workspace("never", "danger-full-access"),
                (None, None)
            )
            .unwrap(),
            [
                "resume",
                thread,
                "--sandbox",
                "danger-full-access",
                "-a",
                "never",
                "-c",
                "check_for_update_on_startup=false"
            ]
        );
        for (resume, policy, choice) in [
            (Some("not-a-thread"), discussion.clone(), (None, None)),
            (None, workspace("untrusted", "read-only"), (None, None)),
            (None, workspace("on-request", "--yolo"), (None, None)),
            (None, discussion.clone(), (Some("-x"), None)),
            (
                None,
                discussion.clone(),
                (Some("gpt-fake"), Some("HIGH; rm")),
            ),
        ] {
            assert!(
                args(resume, None, &policy, choice).is_err(),
                "{resume:?} {policy:?} {choice:?}"
            );
        }
    }

    /// Issue #85: an unapproved repository's Codex conversation runs with the folder marked untrusted on the command line, so
    /// Codex 0.167 keeps its `.codex/` layer out whatever its own configuration says.
    #[test]
    fn an_unapproved_repository_keeps_its_codex_configuration_out() {
        let policy = CodexPolicy::Workspace {
            approval: "on-request".into(),
            sandbox: "workspace-write".into(),
        };
        let thread = "0197e2a4-1111-7222-8333-444455556666";
        let folder = Path::new("/Users/ada/my \"repo\"");
        let a = Engine::hosted_codex_args(Some(thread), None, &policy, (None, None), Some(folder))
            .unwrap();
        assert_eq!(
            a[a.len() - 2..],
            [
                "-c",
                concat!(
                    r#"projects={"/Users/ada/my \"repo\""={trust_level="untrusted"},"#,
                    r#""/Users/ada"={trust_level="untrusted"},"/Users"={trust_level="untrusted"},"#,
                    r#""/"={trust_level="untrusted"}}"#
                )
            ]
        );
        assert_eq!(a[..2], ["resume", thread]);
        // An approved repository, or none, has no such line.
        let approved = Engine::hosted_codex_args(None, None, &policy, (None, None), None).unwrap();
        assert!(!approved.iter().any(|x| x.starts_with("projects=")));
        for bad in ["relative/repo", "/Users/ada/a\nb"] {
            assert!(
                Engine::hosted_codex_args(None, None, &policy, (None, None), Some(Path::new(bad)))
                    .is_err(),
                "{bad:?}"
            );
        }
    }
}
