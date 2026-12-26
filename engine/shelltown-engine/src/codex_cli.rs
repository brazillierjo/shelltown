//! The `codex` binary: where it is, the environment of its processes, the policy (approval and sandbox) of the threads Shelltown
//! launches, the creation of a Codex session (in a terminal of the engine, `hosted.rs`) and the short-lived `codex app-server`
//! that unarchives a thread. Verified for real with `codex-cli 0.167.0` and a ChatGPT subscription. Without `codex`, creation is
//! unavailable; the observation of threads (`local/codexwatch.rs`) does not depend on the binary.
//!
//! Security: neither `OPENAI_API_KEY` nor `CODEX_API_KEY` passed on, never `account/login/start`; a permissive policy (no
//! approval, or outside the sandbox) starts only after a native gesture that shows it.
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::Engine;
use crate::gestures::GestureCtx;
use crate::requests::{bad_request, not_found, Res};
use crate::spawn::spawn_piped;
use crate::util::log;
use serde_json::{json, Value};
use shelltown_core::protocol::*;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The `initialize` request a `codex app-server` is opened with.
fn codex_initialize() -> Value {
    json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "shelltown", "title": "Shelltown", "version": env!("CARGO_PKG_VERSION")}}})
}

/// How long a resume waits for Codex to unarchive a thread.
const UNARCHIVE_WAIT_SECS: u64 = 10;

/// Values of `codex -a` and `codex --sandbox` Shelltown may pass (codex-cli 0.167).
pub(crate) const CODEX_APPROVALS: [&str; 2] = ["on-request", "never"];
pub(crate) const CODEX_SANDBOXES: [&str; 3] =
    ["read-only", "workspace-write", "danger-full-access"];

/// Without approval or outside the sandbox: the session starts only after a native gesture (issue #30).
pub(crate) fn codex_policy_is_permissive(approval: &str, sandbox: &str) -> bool {
    approval == "never" || sandbox == "danger-full-access"
}

/// The features a discussion runs without (`--disable`, codex-cli 0.167): the shell tool (`exec_command`, `write_stdin`), which
/// reads any file even in the read-only sandbox, and `view_image`, which reads an image file by its path. Seen in the tools `codex
/// debug prompt-input` lists: without them the model has no tool left that reads the person's files. Codex 0.167 refuses a
/// feature it does not know ("Unknown feature flag"), so a version without these should refuse the launch, not run with a shell.
pub(crate) const CODEX_DISCUSSION_DISABLED: [&str; 2] = ["shell_tool", "view_image"];

/// Every `codex` Shelltown launches skips Codex's start-up update check (`-c`, codex-cli 0.167): its "Update available" dialog
/// stood in front of the first message, and its default choice runs `brew upgrade` in the terminal, then quits before the thread
/// exists. The person updates Codex the way they installed it.
pub(crate) const CODEX_NO_UPDATE_CHECK: &str = "check_for_update_on_startup=false";

/// What a `codex` Shelltown launches may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CodexPolicy {
    /// A conversation in its folder (a project, or the folder of a thread taken over): this approval (`-a`) and this sandbox
    /// (`--sandbox`). The settings' at creation, a permissive one only after its native gesture; the cautious one on a resume.
    Workspace { approval: String, sandbox: String },
    /// A discussion (`agent: codex`): live web search (`--search`), none of `CODEX_DISCUSSION_DISABLED`, the files read-only,
    /// anything else asked in its terminal. Fixed, never the settings': nothing permissive, so never a gesture.
    Discussion,
}

impl CodexPolicy {
    /// The approval and the sandbox `codex` is launched with (a discussion's: approval asked, read-only).
    pub(crate) fn pair(&self) -> (&str, &str) {
        match self {
            CodexPolicy::Workspace { approval, sandbox } => (approval, sandbox),
            CodexPolicy::Discussion => ("on-request", "read-only"),
        }
    }

    /// The preset it is, for the conversation's status bar (a discussion reads only its files).
    pub(crate) fn mode(&self) -> CodexMode {
        let (approval, sandbox) = self.pair();
        crate::modes::codex_mode_of(approval, sandbox)
    }
}

#[derive(Default)]
pub struct CodexState {
    pub bin: Option<PathBuf>,
}

impl Engine {
    /// Where `codex` is: the launcher's option, the path chosen in Settings, or the first of the usual install places, its links
    /// followed. Resolved again before every launch (`codex_ready`): after an update the new version is the one launched, and a
    /// version the update removed is never kept.
    pub(crate) fn codex_resolve(&self) -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(p) = &self.o.codex_bin {
            candidates.push(p.clone());
        } else if let Some(p) = self.chosen_tool("setup.codexPath") {
            // Path chosen in Settings, confirmed by a gesture (issue #29).
            candidates.push(p);
        } else {
            let home = &self.o.home;
            for c in ["/opt/homebrew/bin/codex", "/usr/local/bin/codex"] {
                candidates.push(PathBuf::from(c));
            }
            candidates.push(PathBuf::from(format!("{home}/.local/bin/codex")));
        }
        candidates
            .into_iter()
            .find_map(|c| std::fs::canonicalize(&c).ok().filter(|p| p.is_file()))
    }

    pub(crate) fn codex_start(&mut self) {
        self.codex.bin = self.codex_resolve();
        // Without `codex`: nothing changes, no error displayed.
        if self.codex.bin.is_some() {
            if let Some(a) = self
                .adapters
                .iter_mut()
                .find(|a| a.id == SessionSource::Codex)
            {
                a.state = AdapterState::Inactive;
                a.reason = None;
            }
        }
    }

    /// Creates a Codex session: a conversation in a project (`source: codex`) or a discussion (`source: discussion`, `agent:
    /// codex`). Without approval (`never`) or outside the sandbox (`danger-full-access`), nothing starts without a native gesture
    /// that shows the exact policy, like a more permissive Claude mode: the settings are changed from the page, but they launch
    /// nothing by themselves. A discussion never takes the settings' policy (`CodexPolicy::Discussion`), so it needs no gesture.
    pub(crate) fn create_codex(
        &mut self,
        conn: ConnId,
        p: &SessionCreateParams,
    ) -> Res<SessionCreateResult> {
        self.codex_ready()?;
        if p.source == SessionCreateParamsSource::Discussion {
            self.codex_choice_checked(p.model.as_deref(), p.effort.as_deref())?;
            let session = self.create_codex_hosted(p, &CodexPolicy::Discussion)?;
            return Ok(SessionCreateResult::Created(SessionCreateResultCreated {
                status: Default::default(),
                session,
            }));
        }
        if !self
            .projects
            .contains_key(p.project_id.as_deref().ok_or_else(bad_request)?)
        {
            return Err(not_found());
        }
        // A model and an effort are ones Codex lists, or the request is refused before anything starts.
        self.codex_choice_checked(p.model.as_deref(), p.effort.as_deref())?;
        if let Some(status) = self.codex_create_gesture(conn, p)? {
            return Ok(SessionCreateResult::NeedsGesture(status));
        }
        // The provider's own CLI in a terminal of the engine (decision 0030).
        let (approval, sandbox) = self.codex_create_policy(p);
        let session = self.create_codex_hosted(p, &CodexPolicy::Workspace { approval, sandbox })?;
        Ok(SessionCreateResult::Created(SessionCreateResultCreated {
            status: Default::default(),
            session,
        }))
    }

    /// The policy of a new Codex conversation of a project: its own preset, or the default of Settings (`modes.rs`).
    pub(crate) fn codex_create_policy(&mut self, p: &SessionCreateParams) -> (String, String) {
        match p.codex_mode {
            Some(preset) => {
                let (a, s) = crate::modes::codex_preset(preset);
                (a.to_string(), s.to_string())
            }
            None => self.codex_default(),
        }
    }

    /// The native gesture a new Codex conversation waits for: a permissive policy, showing the exact flags that will be launched,
    /// unless the default the person chose with its own gesture covers it in this project (issue #73).
    pub(crate) fn codex_create_gesture(
        &mut self,
        conn: ConnId,
        p: &SessionCreateParams,
    ) -> Res<Option<NeedsGesture>> {
        let (approval, sandbox) = self.codex_create_policy(p);
        if !codex_policy_is_permissive(&approval, &sandbox)
            || (self.default_applies(p) && {
                let (a, s) = self.codex_default();
                // "Allow skipping permissions" covers Full Access, and so every preset (issue #143).
                self.bypass_allowed() || crate::modes::codex_covers((&a, &s), (&approval, &sandbox))
            })
        {
            return Ok(None);
        }
        let project_id = p.project_id.clone().ok_or_else(bad_request)?;
        let name = self
            .projects
            .get(&project_id)
            .map(|x| x.project.name.clone())
            .ok_or_else(not_found)?;
        let mut fields = crate::modes::codex_fields(&approval, &sandbox, "gesture.codex_policy");
        fields.push(DisplayField {
            path: gt("gx.path.project", &[]),
            type_: DisplayFieldType::String,
            value: name,
            flagged: None,
        });
        self.start_gesture(
            conn,
            GestureKind::PermissionMode,
            &gt("gx.codex.title", &[]),
            &crate::modes::codex_sentence(&approval, &sandbox),
            fields,
            false,
            GestureCtx::CreateCodex {
                params: Box::new(p.clone()),
                approval,
                sandbox,
            },
            Some(project_id),
        )
        .map(Some)
    }

    /// Environment of a `codex` process: the person's login-shell environment (`login_env.rs`), Shelltown's own variables, then
    /// the chosen ones. Never an OpenAI API key, from the engine's environment or the shell's (`login_env::kept`).
    pub(crate) fn codex_child_env(&self) -> Vec<(String, String)> {
        let mut env =
            crate::login_env::base(self.login_env.found(), &self.o.home, &self.extra_path());
        for (k, v) in &self.settings.env.0 {
            crate::login_env::set(&mut env, k, v.clone());
        }
        env
    }

    /// Approval and sandbox of the threads Shelltown launches, as the settings hold them (`modes.rs` reads them with their seal).
    pub(crate) fn codex_policy(&self) -> (String, String) {
        let pick = |key: &str, allowed: &[&str], default: &str| {
            self.settings
                .engine_str(key)
                .filter(|v| allowed.contains(v))
                .unwrap_or(default)
                .to_string()
        };
        (
            // `untrusted` is not a value of `codex -a` (codex-cli 0.167): a stored one reads as `on-request`.
            pick("adapters.codex.approval", &CODEX_APPROVALS, "on-request"),
            pick(
                "adapters.codex.sandbox",
                &CODEX_SANDBOXES,
                "workspace-write",
            ),
        )
    }

    /// The thread exists: it takes its real identifier as provider identifier, so that the observation of Codex's files
    /// recognises it instead of making a duplicate.
    pub(crate) fn codex_bind_thread_pub(&mut self, sid: &str, thread: &str) {
        self.codex_bind_thread(sid, thread);
    }

    fn codex_bind_thread(&mut self, sid: &str, thread: &str) {
        if let Some(other) = self.local.by_provider.get(thread).cloned() {
            if other != sid {
                // Observation saw the file before the server's reply: its duplicate is erased (hidden, nothing is lost).
                self.hide_session(&other);
            }
        }
        let old = format!("codex-{sid}");
        self.local.by_provider.remove(&old);
        self.local
            .by_provider
            .insert(thread.to_string(), sid.to_string());
        let mut row = None;
        if let Some(entry) = self.sessions.get_mut(sid) {
            entry.provider_id = Some(thread.to_string());
            entry.session.provider.session_id = Some(thread.to_string());
            row = Some((entry.session.clone(), entry.title_is_custom));
        }
        if let Some((session, custom)) = row {
            if let Err(e) = self.store.save_session(&session, Some(thread), custom) {
                log("store.save_session", &e.to_string());
            }
        }
    }
}

/// Asks a short-lived `codex app-server` to unarchive a thread (`thread/unarchive`), as Codex's own app does, and waits for its
/// answer for a few seconds. True when Codex says it is done. Blocking: on a guard thread only (`runs.rs`).
pub(crate) fn codex_unarchive(
    bin: &Path,
    env: &[(String, String)],
    home: &Path,
    thread: &str,
) -> bool {
    use std::io::BufRead;
    if !crate::sessions::is_thread_id(thread) {
        return false;
    }
    let Ok(piped) = spawn_piped(bin, &["app-server".to_string()], env, home) else {
        return false;
    };
    let pid = piped.pid;
    let mut stderr = piped.stderr;
    let _ = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let mut buf = [0u8; 4096];
            while stderr.read(&mut buf).is_ok_and(|n| n > 0) {}
        });
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let stdout = piped.stdout;
    let _ = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let mut reader = std::io::BufReader::new(stdout).take(4 * 1024 * 1024);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if v.get("id").and_then(Value::as_u64) == Some(2) {
                        let _ = tx.send(v.get("result").is_some() && v.get("error").is_none());
                    }
                }
                line.clear();
            }
            let mut st = 0;
            unsafe { libc::waitpid(pid, &mut st, 0) };
        });
    let mut stdin = piped.stdin;
    let lines = format!(
        "{}\n{}\n{}\n",
        codex_initialize(),
        json!({"method": "initialized"}),
        json!({"id": 2, "method": "thread/unarchive", "params": {"threadId": thread}}),
    );
    let wrote = stdin.write_all(lines.as_bytes()).is_ok();
    let done = wrote
        && rx
            .recv_timeout(Duration::from_secs(UNARCHIVE_WAIT_SECS))
            .unwrap_or(false);
    drop(stdin);
    unsafe { libc::kill(pid, libc::SIGTERM) };
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permissive_codex_policy_needs_a_native_gesture() {
        assert!(!codex_policy_is_permissive("on-request", "workspace-write"));
        assert!(!codex_policy_is_permissive("untrusted", "read-only"));
        assert!(codex_policy_is_permissive("never", "workspace-write"));
        assert!(codex_policy_is_permissive(
            "on-request",
            "danger-full-access"
        ));
        assert!(codex_policy_is_permissive("never", "danger-full-access"));
    }
}
