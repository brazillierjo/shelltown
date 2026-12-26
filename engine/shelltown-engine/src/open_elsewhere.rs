//! "Open elsewhere" (issue #13): resume a Claude Code session in Terminal or in Claude Desktop.
//!
//! Security rules:
//! - the client never gives a path or a command: it gives a session, a target and a way. The engine finds the
//!   folder, validates the identifier (strict UUID) and builds the command itself;
//! - never `--resume` on a live session (two writers): only the copy (`--fork-session`) goes through, or the resume after
//!   the session has stopped, which the client asks for first when it runs under Shelltown;
//! - Terminal: a single-use `.command` file (`0700`, in the engine's data folder, it deletes itself on start),
//!   in which every value is single-quoted; no text coming from a conversation enters it;
//! - Desktop: `claude --desktop --resume <uuid>`, argument array, never a shell, allow-listed environment;
//! - the engine cannot tell a click from a script of the main page: it therefore bounds the rate (one open at a
//!   time) and refuses two resumes of the same session back to back, while the process appears (`OpenState`).
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{bad_request, not_found, ReqError, Res};
use crate::runs::Outcome;
use crate::sessions::{is_uuid, proc_env};
use crate::spawn::run_capture;
use crate::util::log;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU8;
use std::sync::Arc;
use std::time::Duration;

/// Known terminals and editors: closed identifier, bundle identifier for `open -b` (never a name, which any
/// bundle can carry), name of the `.app` bundle (to know whether it is installed).
/// The client and Settings never give a free application name or a path.
pub(crate) const TERMINALS: &[(&str, &str, &str)] = &[
    ("terminal", "com.apple.Terminal", "Terminal.app"),
    ("iterm", "com.googlecode.iterm2", "iTerm.app"),
    ("ghostty", "com.mitchellh.ghostty", "Ghostty.app"),
    ("warp", "dev.warp.Warp-Stable", "Warp.app"),
    ("wezterm", "com.github.wez.wezterm", "WezTerm.app"),
    ("kitty", "net.kovidgoyal.kitty", "kitty.app"),
];
pub(crate) const EDITORS: &[(&str, &str, &str)] = &[
    ("vscode", "com.microsoft.VSCode", "Visual Studio Code.app"),
    ("cursor", "com.todesktop.230313mzl4w4u92", "Cursor.app"),
    ("zed", "dev.zed.Zed", "Zed.app"),
];
pub(crate) const TERMINAL_IDS: &[&str] =
    &["terminal", "iterm", "ghostty", "warp", "wezterm", "kitty"];
pub(crate) const EDITOR_IDS: &[&str] = &["vscode", "cursor", "zed"];

/// Is the application installed? Terminal is always there; the others are in `/Applications` or `~/Applications`.
fn app_installed(bundle: &str, home: &str) -> bool {
    bundle == "Terminal.app"
        || Path::new("/Applications").join(bundle).is_dir()
        || Path::new(home).join("Applications").join(bundle).is_dir()
}

fn pick(
    table: &'static [(&'static str, &'static str, &'static str)],
    id: &str,
    home: &str,
) -> Option<&'static str> {
    table
        .iter()
        .find(|(i, _, _)| *i == id)
        .filter(|(_, _, bundle)| app_installed(bundle, home))
        .map(|(_, name, _)| *name)
}

const OPEN_WAIT: Duration = Duration::from_secs(5);
/// Minimum gap between two opens, all sessions combined.
const OPEN_MIN_GAP_MS: u64 = 1_500;
/// After a resume, the same session is not resumed again before this delay: the launched process is not visible yet.
const RESUME_SETTLE_MS: u64 = 20_000;
/// A `.command` that was never run does not stay: those older than an hour are swept.
const STALE_MS: u64 = 3_600_000;

/// The latest opens: enough to bound the rate and avoid two writers right after a resume.
#[derive(Default)]
pub struct OpenState {
    last_at: u64,
    resumed: std::collections::HashMap<String, u64>,
}

impl OpenState {
    /// Takes the slot of an open, or says why not. `resume`: the same session will be resumed (not a copy).
    fn admit(&mut self, uuid: &str, resume: bool, now: u64) -> Result<(), ErrorCode> {
        let wait = (self.last_at + OPEN_MIN_GAP_MS).saturating_sub(now);
        if wait > 0 && self.last_at != 0 {
            return Err(ErrorCode::RateLimited);
        }
        self.resumed
            .retain(|_, at| now.saturating_sub(*at) < RESUME_SETTLE_MS);
        if resume && self.resumed.contains_key(uuid) {
            return Err(ErrorCode::TwoWriters);
        }
        self.last_at = now;
        if resume {
            self.resumed.insert(uuid.to_string(), now);
        }
        Ok(())
    }

    /// The open failed: nothing ran, the slot is freed.
    fn release(&mut self, uuid: &str) {
        self.resumed.remove(uuid);
    }

    /// `admit`, as the error a client gets: a rate limit says when to try again.
    fn take(&mut self, uuid: &str, resume: bool, now: u64) -> Result<(), ReqError> {
        self.admit(uuid, resume, now).map_err(|code| {
            let mut e = ReqError::new(code);
            if code == ErrorCode::RateLimited {
                e.retry_after_ms = Some(OPEN_MIN_GAP_MS);
            }
            e
        })
    }
}

/// What the engine knows about a session, without launching anything.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpenFacts {
    pub claude_session: bool,
    pub has_uuid: bool,
    pub cwd_known: bool,
    pub alive: bool,
    /// The running `claude` is one Shelltown can stop first (none today: a hosted CLI is stopped from its own terminal).
    pub owned: bool,
    pub desktop_installed: bool,
    /// An editor is chosen in Settings and installed.
    pub editor: bool,
}

/// The ways to open this session elsewhere, and only those that work.
pub(crate) fn compute_options(f: &OpenFacts) -> Vec<OpenOption> {
    let opt = |target, way, stop_first| OpenOption {
        target,
        way,
        stop_first,
    };
    if !(f.claude_session && f.has_uuid && f.cwd_known) {
        return Vec::new();
    }
    let mut out = Vec::new();
    // The folder opens in the editor whatever the state of the session: nothing is resumed or written.
    let editor = f
        .editor
        .then(|| opt(OpenTarget::Editor, OpenWay::Folder, false));
    // A live session: resume only goes through if Shelltown holds it (it is stopped first). Elsewhere, a copy.
    if f.alive {
        if f.owned {
            out.push(opt(OpenTarget::Terminal, OpenWay::Resume, true));
        }
        out.push(opt(OpenTarget::Terminal, OpenWay::Copy, false));
        if f.owned && f.desktop_installed {
            out.push(opt(OpenTarget::Desktop, OpenWay::Resume, true));
        }
    } else {
        out.push(opt(OpenTarget::Terminal, OpenWay::Resume, false));
        if f.desktop_installed {
            out.push(opt(OpenTarget::Desktop, OpenWay::Resume, false));
        }
    }
    out.extend(editor);
    out
}

/// Quotes a value for the shell: in single quotes. Refuses what cannot go in cleanly (null byte, line break).
pub(crate) fn shell_quote(text: &str) -> Option<String> {
    if text.is_empty() || text.chars().any(|c| c == '\0' || c.is_control()) {
        return None;
    }
    Some(format!("'{}'", text.replace('\'', "'\\''")))
}

/// The `claude` arguments for a resume. The identifier is a strict UUID, checked here again.
pub(crate) fn claude_args(desktop: bool, copy: bool, uuid: &str) -> Option<Vec<String>> {
    if !is_uuid(uuid) || (desktop && copy) {
        return None;
    }
    let mut args: Vec<String> = Vec::new();
    if desktop {
        args.push("--desktop".into());
    }
    args.push("--resume".into());
    args.push(uuid.into());
    if copy {
        args.push("--fork-session".into());
    }
    Some(args)
}

/// The content of the `.command`: it deletes itself, goes to the session's folder, then launches `claude`.
pub(crate) fn command_script(cwd: &str, claude: &str, args: &[String]) -> Option<String> {
    let mut line = shell_quote(claude)?;
    for a in args {
        line.push(' ');
        line.push_str(&shell_quote(a)?);
    }
    Some(format!(
        "#!/bin/zsh\n/bin/rm -f -- \"$0\"\ncd -- {} || exit 1\n{}\n",
        shell_quote(cwd)?,
        line
    ))
}

pub(crate) fn fail(code: ErrorCode, label: &str) -> ReqError {
    ReqError::because(code, Some(Label::new(label)))
}

impl Engine {
    /// The terminal chosen in Settings if it is installed, otherwise Terminal.
    fn terminal_app(&self) -> &'static str {
        let id = self
            .settings
            .engine_str("open.terminal")
            .unwrap_or("terminal");
        pick(TERMINALS, id, &self.o.home).unwrap_or("com.apple.Terminal")
    }

    /// Is the session's project approved? (Only a repository whose configuration has been reviewed can open in an editor.)
    fn project_approved(&self, session: &Session) -> bool {
        session
            .project_id
            .as_ref()
            .and_then(|p| self.projects.get(p))
            .is_some_and(|p| p.project.repo_config.state == RepoConfigState::Approved)
    }

    /// The editor chosen in Settings, if there is one and it is installed.
    fn editor_app(&self) -> Option<&'static str> {
        let id = self
            .settings
            .engine_str("open.editor")
            .filter(|i| !i.is_empty())?;
        pick(EDITORS, id, &self.o.home)
    }

    /// Known terminals and editors, with their presence: enough to fill Settings (identifiers only).
    pub(crate) fn open_apps(&self) -> (Vec<SetupApp>, Vec<SetupApp>) {
        let list = |table: &[(&str, &str, &str)]| {
            table
                .iter()
                .map(|(id, _, bundle)| SetupApp {
                    id: (*id).to_string(),
                    installed: app_installed(bundle, &self.o.home),
                })
                .collect()
        };
        (list(TERMINALS), list(EDITORS))
    }

    fn desktop_installed(&self) -> bool {
        Path::new("/Applications/Claude.app").is_dir()
            || Path::new(&format!("{}/Applications/Claude.app", self.o.home)).is_dir()
    }

    /// Alive: a Shelltown process, a process seen elsewhere, or a recent signal. Without launching anything.
    fn open_alive(&self, id: &str, session: &Session) -> bool {
        self.local.proc_alive(id) || session.process_alive == Some(true)
    }

    fn open_facts(&self, id: &str, session: &Session) -> OpenFacts {
        let entry = self.sessions.get(id);
        let cwd_known = entry.is_some_and(|e| {
            e.cwd.is_some()
                || session
                    .project_id
                    .as_ref()
                    .and_then(|p| self.projects.get(p))
                    .is_some_and(|p| p.root.is_some())
        });
        OpenFacts {
            claude_session: !self.is_demo_pub(id)
                && matches!(
                    session.source,
                    SessionSource::ClaudeLocal | SessionSource::ClaudeSpawned
                ),
            has_uuid: session.provider.session_id.as_deref().is_some_and(is_uuid),
            cwd_known,
            alive: self.open_alive(id, session),
            owned: self.hosted_has(id),
            desktop_installed: self.desktop_installed(),
            editor: self.editor_app().is_some() && self.project_approved(session),
        }
    }

    pub(crate) fn h_session_open_options(
        &mut self,
        _conn: ConnId,
        p: SessionOpenOptionsParams,
    ) -> Res<SessionOpenOptionsResult> {
        let session = self.known_session_pub(&p.session_id)?;
        let facts = self.open_facts(&p.session_id, &session);
        Ok(SessionOpenOptionsResult {
            options: compute_options(&facts),
        })
    }

    pub(crate) fn h_session_open_in(
        &mut self,
        _conn: ConnId,
        p: SessionOpenInParams,
    ) -> Res<SessionOpenInResult> {
        // Handled again once its open ran: the answer is that open's, and none of the checks again (the `claude` just opened
        // elsewhere would now read as a second writer).
        if let Some(ok) = self.open_ran() {
            if ok {
                return Ok(open_result(&p));
            }
            let uuid = self
                .known_session_pub(&p.session_id)
                .ok()
                .and_then(|s| s.provider.session_id);
            if let Some(uuid) = uuid {
                self.open.release(&uuid);
            }
            return Err(fail(ErrorCode::ProviderError, "open.failed"));
        }
        // Behind a request on this session that waits for a process run: handled after it, in order (`runs.rs`).
        self.wait_behind(&p.session_id)?;
        let session = self.known_session_pub(&p.session_id)?;
        let facts = self.open_facts(&p.session_id, &session);
        if !facts.claude_session {
            return Err(fail(ErrorCode::CapabilityDenied, "open.unsupported"));
        }
        let uuid = session
            .provider
            .session_id
            .clone()
            .filter(|u| is_uuid(u))
            .ok_or_else(bad_request)?;
        let desktop = p.target == SessionOpenInParamsTarget::Desktop;
        let copy = p.way == SessionOpenInParamsWay::Copy;
        let editor = p.target == SessionOpenInParamsTarget::Editor;
        // `folder` exists only for the editor, and the editor has no other way.
        if editor != (p.way == SessionOpenInParamsWay::Folder) {
            return Err(bad_request());
        }
        if editor {
            return self.open_in_editor(&p.session_id, &session, &uuid);
        }
        let args = claude_args(desktop, copy, &uuid).ok_or_else(bad_request)?;
        // Never two writers: the resume waits until nothing is running (the copy, for its part, is independent).
        if !copy {
            let alive = facts.alive || self.agent_alive_pub(&p.session_id, &uuid)?;
            if alive {
                return Err(ReqError::new(ErrorCode::TwoWriters));
            }
        }
        if desktop && !self.desktop_installed() {
            return Err(fail(ErrorCode::AdapterUnavailable, "open.desktop_absent"));
        }
        // A `claude` it may run: its signature checked off the engine loop the first time (`claude_usable`).
        let claude = self.claude_usable()?;
        // The same folder as a resume here (`resume_cwd`): the session's, else its transcript's own (after a restart, where
        // `claude --resume` finds this very conversation, a worktree included), else its project's root, else a discussion's.
        let root = self
            .sessions
            .get(&p.session_id)
            .and_then(|e| e.cwd.clone())
            .or_else(|| self.transcript_cwd(&uuid))
            .or_else(|| {
                session
                    .project_id
                    .as_ref()
                    .and_then(|id| self.projects.get(id))
                    .and_then(|x| x.root.clone())
            })
            .or_else(|| {
                (session.source == SessionSource::Discussion)
                    .then(|| {
                        self.store
                            .meta(&crate::sessions::discussion_cwd_key(&p.session_id))
                            .ok()
                            .flatten()
                    })
                    .flatten()
            })
            .ok_or_else(not_found)?;
        let cwd = self.folder_checked(&root)?;
        // A discussion opens in Shelltown's discussions folder only, as it resumes there.
        if session.source == SessionSource::Discussion
            && !self.in_discussion_folder(&cwd.to_string_lossy())
        {
            return Err(not_found());
        }
        let env: Vec<(String, String)> = self.session_env();
        let done = if desktop {
            // `claude --desktop`, still the very file that was verified, read again right before it runs.
            let expected = self.claude_identity(&claude);
            self.open_off_loop(&uuid, !copy, move || {
                if !crate::local::still_verified(&claude, expected.as_ref()) {
                    return false;
                }
                let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
                let env_ref: Vec<(&str, &str)> =
                    env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                run_capture(&claude, &arg_refs, &env_ref, OPEN_WAIT * 3, 64 * 1024)
                    .is_ok_and(|out| out.status == Some(0) && !out.timed_out)
            })
        } else {
            let script = command_script(
                cwd.to_str().ok_or_else(bad_request)?,
                claude.to_str().ok_or_else(bad_request)?,
                &args,
            )
            .ok_or_else(bad_request)?;
            let (opener, app, dir) = (
                self.opener(),
                self.terminal_app(),
                self.o.data_dir.join("open"),
            );
            self.open_off_loop(&uuid, !copy, move || {
                let env_ref: Vec<(&str, &str)> =
                    env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                open_in_terminal(&opener, app, &dir, &script, &env_ref).unwrap_or_else(|e| {
                    log("open.failed", &e.to_string());
                    false
                })
            })
        };
        done.map(|()| open_result(&p))
    }

    /// The open this request already ran, when it is handled again (`runs.rs`): whether it ended well. `None` on the first pass.
    pub(crate) fn open_ran(&mut self) -> Option<bool> {
        let ticket = self.run_ticket()?;
        let outcome = self.take_done(&format!("open:{ticket}"))?;
        Some(matches!(outcome, Outcome::Opened(true)))
    }

    /// Opens the session's folder in the chosen editor: `open -b <bundle identifier> <folder>`, without a shell. Approved projects
    /// only (`project.requestTrust`): an editor can run tasks from the folder on open (`.vscode/tasks.json`, Cursor without folder
    /// trust). The engine never runs `git` on this folder (it comes from an observed session); the editor, for its part, applies
    /// its own folder trust.
    fn open_in_editor(
        &mut self,
        id: &str,
        session: &Session,
        uuid: &str,
    ) -> Res<SessionOpenInResult> {
        let app = self
            .editor_app()
            .ok_or_else(|| fail(ErrorCode::AdapterUnavailable, "open.editor_absent"))?;
        // The approval is re-read now: the configuration may have changed since the last check.
        if let Some(pid) = session.project_id.clone() {
            self.refresh_repo_config(&pid);
        }
        if !self.project_approved(session) {
            return Err(fail(ErrorCode::CapabilityDenied, "open.editor_untrusted"));
        }
        let root = self
            .sessions
            .get(id)
            .and_then(|e| e.cwd.clone())
            .or_else(|| {
                session
                    .project_id
                    .as_ref()
                    .and_then(|p| self.projects.get(p))
                    .and_then(|x| x.root.clone())
            })
            .ok_or_else(not_found)?;
        let cwd = self.folder_checked(&root)?;
        let target = cwd.to_str().ok_or_else(bad_request)?;
        self.run_open(uuid, &["-b", app, target])?;
        Ok(SessionOpenInResult {
            target: SessionOpenInResultTarget::Editor,
            way: SessionOpenInResultWay::Folder,
        })
    }

    /// `/usr/bin/open` with these arguments, once the rate limit lets it through (`key` names what is opened): argument array,
    /// allow-listed environment, never a shell, off the engine loop (`open_off_loop`). A failure frees the slot and is
    /// `open.failed`.
    pub(crate) fn run_open(&mut self, key: &str, args: &[&str]) -> Res<()> {
        // `open` hands the file to Launch Services: the app it opens does not inherit this environment, which stays closed.
        let env = proc_env(&self.o, &[], None);
        let opener = self.opener();
        let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
        self.open_off_loop(key, false, move || {
            let env_ref: Vec<(&str, &str)> =
                env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            match run_capture(&opener, &arg_refs, &env_ref, OPEN_WAIT, 4096) {
                Ok(o) => o.status == Some(0) && !o.timed_out,
                Err(e) => {
                    log("open.failed", &e.to_string());
                    false
                }
            }
        })
    }

    /// `/usr/bin/open` with these arguments after a gesture the person confirmed on the notch: there is no request to answer, so it
    /// runs on a thread of its own once the rate limit lets it through. False when the limit refuses it.
    pub(crate) fn open_confirmed(&mut self, args: Vec<String>) -> bool {
        if self
            .open
            .take("terminal-link", false, crate::util::now_ms())
            .is_err()
        {
            return false;
        }
        let env = proc_env(&self.o, &[], None);
        let opener = self.opener();
        std::thread::spawn(move || {
            let env_ref: Vec<(&str, &str)> =
                env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            if !matches!(run_capture(&opener, &arg_refs, &env_ref, OPEN_WAIT, 4096), Ok(o) if o.status == Some(0) && !o.timed_out)
            {
                log("open.failed", "terminal-link");
            }
        });
        true
    }

    /// An open run off the engine loop (`runs.rs`), once per request: the slot (`key`, `resume`: `OpenState`) is taken the first
    /// time; the request handled again when the run is back takes its answer. A failure frees the slot and is `open.failed`.
    fn open_off_loop(
        &mut self,
        key: &str,
        resume: bool,
        work: impl FnOnce() -> bool + Send + 'static,
    ) -> Res<()> {
        let ticket = self.run_ticket().ok_or_else(crate::runs::busy)?;
        let run = format!("open:{ticket}");
        let outcome = match self.take_done(&run) {
            Some(outcome) => outcome,
            None => {
                self.open.take(key, resume, crate::util::now_ms())?;
                // A stop, an archive or a closed connection may call it off until its thread starts it, never after
                // (`runs::may_launch`): then the request answers when the open ends.
                let state = Arc::new(AtomicU8::new(crate::runs::PENDING));
                let starts = state.clone();
                match self.run_for(&run, None, move || {
                    Outcome::Opened(crate::runs::may_launch(&starts) && work())
                }) {
                    Ok(outcome) => {
                        self.take_done(&run);
                        outcome
                    }
                    Err(e) => {
                        if self.runs.is_parked() {
                            self.park_launch(state);
                        } else {
                            self.open.release(key);
                        }
                        return Err(e);
                    }
                }
            }
        };
        if matches!(outcome, Outcome::Opened(true)) {
            return Ok(());
        }
        self.open.release(key);
        Err(fail(ErrorCode::ProviderError, "open.failed"))
    }

    /// The answer of an open that ran (`open_ran`): a failure frees its slot (`key`) and is `open.failed`.
    pub(crate) fn opened(&mut self, ok: bool, key: &str) -> Res<()> {
        if ok {
            return Ok(());
        }
        self.open.release(key);
        Err(fail(ErrorCode::ProviderError, "open.failed"))
    }

    fn opener(&self) -> PathBuf {
        self.o
            .open_bin
            .clone()
            .unwrap_or_else(|| PathBuf::from("/usr/bin/open"))
    }
}

/// What `session.openIn` answers once its open went well.
fn open_result(p: &SessionOpenInParams) -> SessionOpenInResult {
    let (target, way) = match (p.target, p.way) {
        (SessionOpenInParamsTarget::Editor, _) => (
            SessionOpenInResultTarget::Editor,
            SessionOpenInResultWay::Folder,
        ),
        (target, way) => (
            if target == SessionOpenInParamsTarget::Desktop {
                SessionOpenInResultTarget::Desktop
            } else {
                SessionOpenInResultTarget::Terminal
            },
            if way == SessionOpenInParamsWay::Copy {
                SessionOpenInResultWay::Copy
            } else {
                SessionOpenInResultWay::Resume
            },
        ),
    };
    SessionOpenInResult { target, way }
}

/// Writes the `.command` that resumes the conversation in the chosen terminal, then `open -b <terminal> <file>`. Off the engine
/// loop (`open_off_loop`). A failed open takes its file back.
fn open_in_terminal(
    opener: &Path,
    app: &str,
    dir: &Path,
    script: &str,
    env: &[(&str, &str)],
) -> std::io::Result<bool> {
    private_dir(dir)?;
    sweep_stale(dir);
    let file: PathBuf = dir.join(format!("open-{}.command", random_hex(16)));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&file)?;
        f.write_all(script.as_bytes())?;
    }
    let target = file.to_str().ok_or_else(invalid)?;
    let out = run_capture(opener, &["-b", app, target], env, OPEN_WAIT, 4096);
    match out {
        Ok(o) if o.status == Some(0) && !o.timed_out => Ok(true),
        other => {
            let _ = std::fs::remove_file(&file);
            other.map(|_| false)
        }
    }
}

/// The folder of the `.command` files: a real folder (not a link), ours, closed to other accounts. A folder already there that
/// is not so is refused rather than reused.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } {
        return Err(invalid());
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn invalid() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, "value refused")
}

fn sweep_stale(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in read.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age.as_millis() as u64 > STALE_MS);
        if old && entry.file_name().to_string_lossy().starts_with("open-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "0b7e2c1a-4d3f-4a5b-8c6d-1e2f3a4b5c6d";

    fn facts() -> OpenFacts {
        OpenFacts {
            claude_session: true,
            has_uuid: true,
            cwd_known: true,
            alive: false,
            owned: false,
            desktop_installed: true,
            editor: false,
        }
    }
    fn pairs(f: &OpenFacts) -> Vec<(OpenTarget, OpenWay, bool)> {
        compute_options(f)
            .into_iter()
            .map(|o| (o.target, o.way, o.stop_first))
            .collect()
    }

    #[test]
    fn the_editor_option_is_offered_only_with_an_editor_and_never_replaces_the_others() {
        let mut f = facts();
        f.editor = true;
        assert_eq!(
            pairs(&f).last(),
            Some(&(OpenTarget::Editor, OpenWay::Folder, false))
        );
        f.alive = true;
        assert_eq!(
            pairs(&f).last(),
            Some(&(OpenTarget::Editor, OpenWay::Folder, false))
        );
        f.editor = false;
        assert!(!pairs(&f).iter().any(|o| o.0 == OpenTarget::Editor));
        f.claude_session = false;
        f.editor = true;
        assert!(pairs(&f).is_empty());
    }

    #[test]
    fn apps_are_opened_by_bundle_identifier_from_closed_lists() {
        for (_, bundle_id, bundle) in TERMINALS.iter().chain(EDITORS) {
            assert!(bundle_id.contains('.') && !bundle_id.contains(' '));
            assert!(bundle.ends_with(".app"));
        }
        assert_eq!(TERMINALS.len(), TERMINAL_IDS.len());
        assert_eq!(EDITORS.len(), EDITOR_IDS.len());
        assert!(TERMINALS.iter().zip(TERMINAL_IDS).all(|(t, id)| t.0 == *id));
        assert!(EDITORS.iter().zip(EDITOR_IDS).all(|(t, id)| t.0 == *id));
    }

    #[test]
    fn a_stopped_session_opens_in_the_terminal_and_in_desktop() {
        assert_eq!(
            pairs(&facts()),
            vec![
                (OpenTarget::Terminal, OpenWay::Resume, false),
                (OpenTarget::Desktop, OpenWay::Resume, false)
            ]
        );
    }

    #[test]
    fn without_desktop_installed_only_the_terminal_remains() {
        let f = OpenFacts {
            desktop_installed: false,
            ..facts()
        };
        assert_eq!(
            pairs(&f),
            vec![(OpenTarget::Terminal, OpenWay::Resume, false)]
        );
    }

    #[test]
    fn a_live_session_elsewhere_only_offers_a_copy() {
        let f = OpenFacts {
            alive: true,
            ..facts()
        };
        assert_eq!(
            pairs(&f),
            vec![(OpenTarget::Terminal, OpenWay::Copy, false)]
        );
    }

    #[test]
    fn a_live_session_driven_by_shelltown_offers_stop_first_or_a_copy() {
        let f = OpenFacts {
            alive: true,
            owned: true,
            ..facts()
        };
        assert_eq!(
            pairs(&f),
            vec![
                (OpenTarget::Terminal, OpenWay::Resume, true),
                (OpenTarget::Terminal, OpenWay::Copy, false),
                (OpenTarget::Desktop, OpenWay::Resume, true)
            ]
        );
    }

    #[test]
    fn nothing_for_other_sources_or_without_an_id_or_a_folder() {
        for f in [
            OpenFacts {
                claude_session: false,
                ..facts()
            },
            OpenFacts {
                has_uuid: false,
                ..facts()
            },
            OpenFacts {
                cwd_known: false,
                ..facts()
            },
        ] {
            assert!(compute_options(&f).is_empty());
        }
    }

    #[test]
    fn arguments_are_built_from_a_strict_uuid_and_desktop_never_forks() {
        assert_eq!(
            claude_args(false, false, UUID).unwrap(),
            vec!["--resume", UUID]
        );
        assert_eq!(
            claude_args(false, true, UUID).unwrap(),
            vec!["--resume", UUID, "--fork-session"]
        );
        assert_eq!(
            claude_args(true, false, UUID).unwrap(),
            vec!["--desktop", "--resume", UUID]
        );
        assert!(claude_args(true, true, UUID).is_none());
        assert!(claude_args(false, false, "x; rm -rf ~").is_none());
        assert!(claude_args(false, false, "ABCDEF12-0000-4000-8000-000000000000").is_none());
    }

    #[test]
    fn quoting_keeps_odd_names_in_one_word_and_refuses_control_characters() {
        assert_eq!(shell_quote("a b").unwrap(), "'a b'");
        assert_eq!(shell_quote("l'été").unwrap(), "'l'\\''été'");
        assert_eq!(
            shell_quote("$(touch x)`id`;&").unwrap(),
            "'$(touch x)`id`;&'"
        );
        assert!(shell_quote("a\nb").is_none());
        assert!(shell_quote("a\0b").is_none());
        assert!(shell_quote("").is_none());
    }

    #[test]
    fn the_script_removes_itself_changes_folder_then_runs_claude() {
        let s = command_script(
            "/tmp/mon projet",
            "/opt/homebrew/bin/claude",
            &["--resume".into(), UUID.into(), "--fork-session".into()],
        )
        .unwrap();
        assert_eq!(
            s,
            format!(
                "#!/bin/zsh\n/bin/rm -f -- \"$0\"\ncd -- '/tmp/mon projet' || exit 1\n'/opt/homebrew/bin/claude' '--resume' '{UUID}' '--fork-session'\n"
            )
        );
        assert!(command_script("/tmp/a\nb", "/c", &[]).is_none());
    }

    #[test]
    fn opens_are_spaced_and_a_session_is_not_resumed_twice_in_a_row() {
        let mut o = OpenState::default();
        assert_eq!(o.admit(UUID, true, 10_000), Ok(()));
        // Too fast, whatever the session.
        assert_eq!(o.admit("autre", false, 10_500), Err(ErrorCode::RateLimited));
        // Gap elapsed: the same session is not resumed (the process is not visible yet), but can be copied.
        assert_eq!(o.admit(UUID, true, 12_000), Err(ErrorCode::TwoWriters));
        assert_eq!(o.admit(UUID, false, 12_000), Ok(()));
        // After the delay, resume goes through again; a failure frees the slot.
        assert_eq!(o.admit(UUID, true, 12_000 + RESUME_SETTLE_MS), Ok(()));
        o.release(UUID);
        assert_eq!(
            o.admit(UUID, true, 12_000 + RESUME_SETTLE_MS + 2_000),
            Ok(())
        );
    }

    #[test]
    fn the_command_folder_is_private_and_refuses_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("mt-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // A folder already there, too open: closed again.
        let open = base.join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        private_dir(&open).unwrap();
        assert_eq!(
            std::fs::metadata(&open).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // A link in place of the folder: refused, nothing is written there.
        let target = base.join("ailleurs");
        std::fs::create_dir(&target).unwrap();
        let link = base.join("lien");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(private_dir(&link).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
