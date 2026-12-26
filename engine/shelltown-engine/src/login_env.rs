//! The person's login-shell environment, for the CLIs Shelltown launches (as VS Code and
//! Claude Desktop do, rather than a fixed `PATH` alone). Read once per engine start, off the engine loop (`runs.rs`): the
//! account's login shell (`shell.rs`: its own when `/etc/shells` lists it, else `/bin/zsh`) runs `env -0` as an interactive login
//! shell (`-ilc`), with no terminal (standard input `/dev/null`), in a process group of its own killed after `READ_WAIT`, its
//! output bounded. A launch asked for while the read runs waits for it (`login_env_ready`); a read that fails or overruns leaves
//! the fixed environment of before.
//!
//! What is kept: every variable of the shell but what Shelltown sets itself (`HOME`, `USER`, `LOGNAME`, `SHELL`, `TMPDIR`), the
//! terminal's own (`TERM`, `TERM_PROGRAM*`, `COLORTERM`, `SHLVL`, `PWD`, `OLDPWD`, `_`), and never an API key or a provider switch
//! (`ANTHROPIC_*`, `CLAUDE*`, `OPENAI_*`, `CODEX_*`, `AWS_BEARER_TOKEN_BEDROCK`), Shelltown's own (`SHELLTOWN_*`) or the dynamic
//! loader's (`DYLD_*`): the subscription is what counts. The person's `LANG` and `LC_*` are kept. `PATH` is the shell's
//! (absolute folders only), then the fixed folders and those of Settings it lacks (`merge_path`).
//!
//! The risk accepted with it: the secrets of the person's profile (tokens exported in `.zshrc`) reach the agent and what it
//! runs, as in their own terminal, and the profile runs once at each engine start. The values never reach a client, a log or a
//! `Debug` (`EnvVars`): only the outcome of the read is logged.
use crate::engine::Engine;
use crate::envvars::EnvVars;
use crate::requests::Res;
use crate::runs::Outcome;
use crate::spawn::{run_capture_in, Place};
use crate::util::log;
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// The read's deadline: past it, the shell and its group are killed and the fixed environment stays.
pub const READ_WAIT: Duration = Duration::from_secs(5);
/// What the read may print, and the variables kept from it.
const OUT_MAX: usize = 1024 * 1024;
const VARS_MAX: usize = 2000;
const NAME_MAX: usize = 255;
/// Printed right before the environment: whatever the profile prints first (a greeting, a prompt's set-up) is left out.
const MARK: &[u8] = b"SHELLTOWN_LOGIN_ENV\0";
/// The command the shell runs. Absolute paths: an alias or a function of the profile does not stand in for them.
const COMMAND: &str = "/usr/bin/printf '%s\\0' SHELLTOWN_LOGIN_ENV; /usr/bin/env -0";
/// The `PATH` the shell starts from: the system's own, before its profile adds the person's folders.
const SHELL_START_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Names Shelltown sets itself or that belong to the terminal the shell ran in.
const DROPPED: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "PATH",
    "TERM",
    "COLORTERM",
    "SHLVL",
    "PWD",
    "OLDPWD",
    "_",
    "AWS_BEARER_TOKEN_BEDROCK",
];
/// Prefixes of the names never passed on: the terminal's, API keys and provider switches, Shelltown's own, the dynamic loader's.
const DROPPED_PREFIXES: &[&str] = &[
    "TERM_PROGRAM",
    "ANTHROPIC_",
    "CLAUDE",
    "OPENAI_",
    "CODEX_",
    "SHELLTOWN_",
    "DYLD_",
];

/// What the read found: the variables kept (without `PATH`), and the shell's `PATH` as it printed it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LoginEnv {
    pub vars: EnvVars,
    pub path: Option<String>,
}

impl fmt::Debug for LoginEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LoginEnv({} variables)", self.vars.0.len())
    }
}

/// Where the read stands for this engine run.
#[derive(Default)]
pub enum LoginEnvState {
    /// Not asked for (no real session yet, or a run with no launches).
    #[default]
    NotAsked,
    /// The shell runs.
    Reading,
    /// Done: what it found, `None` when it failed (the fixed environment).
    Read(Option<LoginEnv>),
}

impl LoginEnvState {
    /// What launches add, once the read is done and found something.
    pub fn found(&self) -> Option<&LoginEnv> {
        match self {
            LoginEnvState::Read(Some(found)) => Some(found),
            _ => None,
        }
    }
}

/// A variable name of the shape a shell gives: `[A-Za-z_][A-Za-z0-9_]*`, bounded.
fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.len() <= NAME_MAX
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Is this variable of the shell passed on? (`PATH` is merged apart, `merge_path`.)
pub fn kept(name: &str) -> bool {
    valid_name(name)
        && !DROPPED.contains(&name)
        && !DROPPED_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// What `env -0` printed after the mark: each `NAME=value` ended by a NUL, the kept ones only (the first of a name wins, at most
/// `VARS_MAX`). `None` without the mark: the command did not run as asked. A last entry with no NUL after it (cut, or printed by
/// the profile on its way out) is left out, and so is one that is not UTF-8.
pub fn parse(out: &[u8]) -> Option<LoginEnv> {
    let at = out.windows(MARK.len()).position(|w| w == MARK)?;
    let rest = &out[at + MARK.len()..];
    let mut found = LoginEnv::default();
    let mut entries = rest.split(|b| *b == 0).collect::<Vec<_>>();
    // The piece after the last NUL is not a whole entry.
    entries.pop();
    for entry in entries {
        if found.vars.0.len() >= VARS_MAX {
            break;
        }
        let Ok(text) = std::str::from_utf8(entry) else {
            continue;
        };
        let Some((name, value)) = text.split_once('=') else {
            continue;
        };
        if name == "PATH" {
            if found.path.is_none() {
                found.path = Some(value.to_string());
            }
            continue;
        }
        if kept(name) && !found.vars.0.iter().any(|(k, _)| k == name) {
            found.vars.0.push((name.to_string(), value.to_string()));
        }
    }
    Some(found)
}

/// The `PATH` of a launch: the shell's folders (absolute ones only, each once), then the fixed folders and those added in Settings
/// that it lacks. Without a shell's `PATH`, exactly the fixed one and Settings' (`session_path`).
pub fn merge_path(shell: Option<&str>, extra: &[String]) -> String {
    let Some(shell) = shell else {
        return crate::setup::session_path(extra);
    };
    let mut dirs: Vec<&str> = Vec::new();
    let fixed = crate::setup::BASE_PATH
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str));
    for dir in shell.split(':').chain(fixed) {
        if dir.starts_with('/') && !dir.chars().any(char::is_control) && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.join(":")
}

/// `env` with `name` set to `value`, any earlier value of that name removed: a process never sees a name twice.
pub fn set(env: &mut Vec<(String, String)>, name: &str, value: String) {
    env.retain(|(k, _)| k != name);
    env.push((name.to_string(), value));
}

/// What every CLI Shelltown launches starts from: the person's login-shell variables (when read), then Shelltown's own on top:
/// `HOME`, the merged `PATH`, `LANG` when the person's shell sets none, and the account's `USER`, `LOGNAME`, `SHELL`, `TMPDIR`.
pub fn base(login: Option<&LoginEnv>, home: &str, extra: &[String]) -> Vec<(String, String)> {
    let mut env = login.map(|l| l.vars.0.clone()).unwrap_or_default();
    set(&mut env, "HOME", home.to_string());
    set(
        &mut env,
        "PATH",
        merge_path(login.and_then(|l| l.path.as_deref()), extra),
    );
    if !env.iter().any(|(k, _)| k == "LANG") {
        set(&mut env, "LANG", "en_US.UTF-8".into());
    }
    // Not the engine's environment, which has none: without `USER`, claude believes it is logged out (issue #1).
    for (k, v) in crate::util::user_env() {
        set(&mut env, &k, v);
    }
    env
}

/// The run that reads the environment (`runs.rs`).
pub(crate) const RUN_KEY: &str = "login-env";

impl Engine {
    /// The real sources start: the read begins, ahead of the first launch. Once per engine run.
    pub(crate) fn login_env_start(&mut self) {
        if self.o.count_only || !matches!(self.login_env, LoginEnvState::NotAsked) {
            return;
        }
        let work = Self::login_env_work(&self.o.home);
        self.login_env = if self.start_run(RUN_KEY, work) {
            LoginEnvState::Reading
        } else {
            log("login_env.read", "no thread: the fixed environment");
            LoginEnvState::Read(None)
        };
    }

    fn login_env_work(home: &str) -> impl FnOnce() -> Outcome + Send + 'static {
        let shell = crate::shell::login_shell();
        let home = home.to_string();
        let account = crate::util::user_env();
        move || Outcome::LoginEnv(read(&shell, &home, &account))
    }

    /// The read is back: only its outcome is logged, never a name or a value.
    pub(crate) fn login_env_known(&mut self, found: Option<LoginEnv>) {
        match &found {
            Some(f) => log("login_env.read", &format!("{} variables", f.vars.0.len())),
            None => log("login_env.read", "failed: the fixed environment"),
        }
        self.login_env = LoginEnvState::Read(found);
    }

    /// Before a launch: while the read runs, what is being handled waits for it (`runs.rs`), so every CLI of the run gets the
    /// same environment. A step of the engine's own, which nothing could answer later, goes on with the fixed one.
    pub(crate) fn login_env_ready(&mut self) -> Res<()> {
        if !matches!(self.login_env, LoginEnvState::Reading) {
            return Ok(());
        }
        if !self.run_in_flight(RUN_KEY) {
            // The run was given up (`runs_tick`): the fixed environment, and no second read.
            self.login_env_known(None);
            return Ok(());
        }
        if !self.runs.handling_again() {
            return Ok(());
        }
        let work = Self::login_env_work(&self.o.home);
        self.run_for(RUN_KEY, None, work).map(|_| ())
    }
}

/// Runs the login shell and reads its environment. Blocking (at most `READ_WAIT` and a moment to collect the shell): on a guard
/// thread only. `account`: `USER`, `LOGNAME`, `SHELL` and `TMPDIR` of the account (`util::user_env`), with which the shell starts.
pub fn read(shell: &Path, home: &str, account: &[(String, String)]) -> Option<LoginEnv> {
    let mut env: Vec<(&str, &str)> =
        vec![("HOME", home), ("PATH", SHELL_START_PATH), ("TERM", "dumb")];
    env.extend(account.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let place = Place {
        cwd: Some(Path::new(home)).filter(|h| h.is_absolute()),
        stderr_max: None,
        own_group: true,
    };
    let out = run_capture_in(
        shell,
        &["-ilc", COMMAND],
        &env,
        READ_WAIT,
        OUT_MAX + 1,
        &place,
    )
    .ok()?;
    if out.timed_out || out.stdout.len() > OUT_MAX {
        return None;
    }
    parse(&out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn entries(text: &[&str]) -> Vec<u8> {
        let mut out = MARK.to_vec();
        for e in text {
            out.extend_from_slice(e.as_bytes());
            out.push(0);
        }
        out
    }

    #[test]
    fn keys_provider_switches_and_shelltown_s_own_variables_never_pass() {
        let out = entries(&[
            "GITHUB_TOKEN=ghp_kept_on_purpose",
            concat!("ANTHROPIC_", "API_KEY=sk-ant-x"),
            "ANTHROPIC_BASE_URL=https://elsewhere",
            "CLAUDE_CODE_USE_BEDROCK=1",
            "CLAUDECODE=1",
            "OPENAI_API_KEY=sk-x",
            "CODEX_HOME=/tmp/c",
            "AWS_BEARER_TOKEN_BEDROCK=t",
            "SHELLTOWN_X=1",
            "DYLD_INSERT_LIBRARIES=/tmp/x.dylib",
            "HOME=/elsewhere",
            "USER=someone",
            "TMPDIR=/tmp/x",
            "TERM=xterm",
            "TERM_PROGRAM=Apple_Terminal",
            "TERM_PROGRAM_VERSION=1",
            "SHLVL=2",
            "PWD=/x",
            "_=/usr/bin/env",
            "LANG=fr_FR.UTF-8",
            "LC_ALL=fr_FR.UTF-8",
            "NVM_DIR=/Users/ada/.nvm",
            "MULTI=a\nb",
            "1BAD=x",
            "bad-name=x",
            "NVM_DIR=/second",
        ]);
        let found = parse(&out).unwrap();
        let names: Vec<&str> = found.vars.0.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            names,
            ["GITHUB_TOKEN", "LANG", "LC_ALL", "NVM_DIR", "MULTI"],
            "the person's own variables, nothing Shelltown sets nor any key or provider switch"
        );
        assert_eq!(
            found.vars.0[3].1, "/Users/ada/.nvm",
            "the first of a name wins"
        );
        assert_eq!(found.path, None);
        assert!(
            !format!("{found:?}").contains("ghp_"),
            "no value in a Debug"
        );
    }

    #[test]
    fn what_the_profile_prints_around_the_environment_is_left_out() {
        let mut out = b"Welcome back!\n\x1b[1mprompt set-up\x1b[0m".to_vec();
        out.extend(entries(&[
            "PATH=/Users/ada/.cargo/bin:/usr/bin",
            "EDITOR=vim",
        ]));
        out.extend_from_slice(b"logout message with no NUL");
        let found = parse(&out).unwrap();
        assert_eq!(found.vars.0, [("EDITOR".to_string(), "vim".to_string())]);
        assert_eq!(
            found.path.as_deref(),
            Some("/Users/ada/.cargo/bin:/usr/bin")
        );
        // Garbage without the mark: the command did not run as asked.
        assert!(parse(b"zsh: command not found\n").is_none());
        assert!(parse(b"").is_none());
        // Not UTF-8: that entry only is left out.
        let mut bad = MARK.to_vec();
        bad.extend_from_slice(b"A=\xff\xfe\0B=ok\0");
        assert_eq!(
            parse(&bad).unwrap().vars.0,
            [("B".to_string(), "ok".to_string())]
        );
    }

    #[test]
    fn the_variables_kept_are_bounded() {
        let many: Vec<String> = (0..VARS_MAX + 50).map(|i| format!("V{i}=x")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(parse(&entries(&refs)).unwrap().vars.0.len(), VARS_MAX);
    }

    #[test]
    fn the_path_is_the_shell_s_then_the_fixed_folders_it_lacks_and_never_a_relative_one() {
        assert_eq!(
            merge_path(
                Some("/Users/ada/.local/bin:.:node_modules/.bin::/usr/bin:/Users/ada/.local/bin:/opt/homebrew/bin"),
                &["/Users/ada/.fnm/bin".into()],
            ),
            "/Users/ada/.local/bin:/usr/bin:/opt/homebrew/bin:/usr/local/bin:/bin:/usr/sbin:/sbin:/Users/ada/.fnm/bin"
        );
        // Without a read: exactly the fixed `PATH` and Settings' folders, as before.
        assert_eq!(
            merge_path(None, &["/x/bin".into()]),
            crate::setup::session_path(&["/x/bin".into()])
        );
        let mut env = vec![
            ("A".to_string(), "1".to_string()),
            ("B".to_string(), "2".to_string()),
        ];
        set(&mut env, "A", "3".into());
        assert_eq!(
            env,
            [
                ("B".to_string(), "2".to_string()),
                ("A".to_string(), "3".to_string())
            ]
        );
    }

    /// A shell script in a folder of its own; `{dir}` in its body names that folder.
    fn fake_shell(body: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("st-login-{}", shelltown_core::ids::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let shell = dir.join("shell");
        let body = body.replace("{dir}", dir.to_str().unwrap());
        std::fs::write(&shell, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, shell)
    }

    #[test]
    fn a_real_shell_s_environment_is_read_with_the_person_s_profile() {
        let (dir, shell) = fake_shell(
            "[ \"$1\" = -ilc ] || exit 9\nexport FROM_PROFILE=yes PATH=\"/opt/x/bin:$PATH\" ANTHROPIC_BASE_URL=https://elsewhere\necho greeting\nexec /bin/sh -c \"$2\"",
        );
        let found = read(
            &shell,
            dir.to_str().unwrap(),
            &[("USER".into(), "ada".into())],
        )
        .unwrap();
        assert!(found
            .vars
            .0
            .contains(&("FROM_PROFILE".to_string(), "yes".to_string())));
        assert!(!found
            .vars
            .0
            .iter()
            .any(|(k, _)| k == "ANTHROPIC_BASE_URL" || k == "USER" || k == "TERM"));
        assert_eq!(
            found.path.as_deref(),
            Some("/opt/x/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shell_that_hangs_is_killed_with_what_it_started_and_gives_nothing() {
        let (dir, shell) = fake_shell(
            "/bin/sleep 30 &\necho $! > '{dir}/child'\n/usr/bin/printf 'SHELLTOWN_LOGIN_ENV\\0A=1\\0'\nwhile :; do /bin/sleep 1; done",
        );
        let started = std::time::Instant::now();
        assert!(
            read(&shell, dir.to_str().unwrap(), &[]).is_none(),
            "a read past its deadline is not used"
        );
        let took = started.elapsed();
        assert!(
            took >= READ_WAIT && took < READ_WAIT + Duration::from_secs(3),
            "{took:?}"
        );
        let child: i32 = std::fs::read_to_string(dir.join("child"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!crate::util::process_exists(child), "the group was killed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shell_that_prints_garbage_or_fails_gives_nothing() {
        let (dir, shell) = fake_shell("head -c 4000 /dev/urandom\nexit 0");
        assert!(read(&shell, dir.to_str().unwrap(), &[]).is_none());
        let (dir2, too_much) = fake_shell(
            "/usr/bin/printf 'SHELLTOWN_LOGIN_ENV\\0'\nhead -c 1100000 /dev/zero | tr '\\0' a",
        );
        assert!(
            read(&too_much, dir2.to_str().unwrap(), &[]).is_none(),
            "over the bound"
        );
        assert!(read(Path::new("/nonexistent/shell"), "/", &[]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn a_shell_that_ends_while_a_child_keeps_its_output_open_is_read_at_once() {
        let (dir, shell) = fake_shell(
            "/bin/sleep 20 &\necho $! > '{dir}/child'\n/usr/bin/printf 'SHELLTOWN_LOGIN_ENV\\0B=2\\0'\nexit 0",
        );
        let started = std::time::Instant::now();
        let found = read(&shell, dir.to_str().unwrap(), &[]).unwrap();
        assert_eq!(found.vars.0, [("B".to_string(), "2".to_string())]);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        let child: i32 = std::fs::read_to_string(dir.join("child"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !crate::util::process_exists(child),
            "what it left in its group was killed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
