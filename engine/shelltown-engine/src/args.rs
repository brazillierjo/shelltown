//! Command line. Test and development options only exist under their Cargo feature.
use std::path::PathBuf;

/// Engine options.
#[derive(Debug, Clone)]
pub struct Options {
    pub client_fds: Vec<i32>,
    pub notch_fd: Option<i32>,
    pub host_fd: Option<i32>,
    pub data_dir: PathBuf,
    /// `.claude` folder: `sessions/`, `projects/`.
    pub claude_home: PathBuf,
    /// Home folder, never read from `$HOME`.
    pub home: String,
    pub claude_bin: Option<PathBuf>,
    pub set_config_dir: bool,
    pub count_only: bool,
    pub agents_cli: bool,
    pub history: bool,
    pub local: bool,
    pub heartbeat_ms: u64,
    pub agents_every_ms: u64,
    pub agents_timeout_ms: u64,
    pub archive_after_ms: u64,
    pub room_linger_ms: u64,
    pub dev_ws: Option<u16>,
    /// Environment variables added to the `claude` processes launched (bench: address of the fake API). Test only.
    pub claude_env: Vec<(String, String)>,
    /// How long a message pasted into a hosted CLI may stay without evidence before it is reported (ms). Test only.
    pub hosted_confirm_ms: u64,
    /// The history is indexed whatever the machine's load (the engine normally waits while the machine is busy). Test only: a
    /// test must not depend on what else the machine is doing.
    pub history_any_load: bool,
    /// The signing key of the seals (`seal.rs`) in a file instead of the keychain. Test only.
    pub seal_key_file: Option<PathBuf>,
    /// `codex` program instead of the one on the PATH. Test only.
    pub codex_bin: Option<PathBuf>,
    /// Program that opens files (`open`) instead of `/usr/bin/open`. Test only.
    pub open_bin: Option<PathBuf>,
    /// `gh` program instead of the one in the usual folders. Test only.
    pub gh_bin: Option<PathBuf>,
    /// The `--claude-bin` file is not trusted outright: its "signature check" takes this long on a guard thread, then passes (it
    /// is the launcher's own binary). 0: trusted at once. Test only: what waits for that check can then be seen.
    pub signature_wait_ms: u64,
    /// How long the MCP change budget takes to give one change back (`mcp/policy.rs`). Test only: a test that spends the budget
    /// sets it long enough that no change comes back while it runs, however slow the machine.
    pub mcp_write_every: std::time::Duration,
    #[cfg(feature = "dev-ws")]
    pub dev_ws_info: Option<PathBuf>,
    #[cfg(feature = "dev-ws")]
    pub dev_ws_origins: Vec<String>,
    #[cfg(feature = "dev-ws")]
    pub demo: Option<(String, u64, f64)>,
}

const USAGE: &str = "usage: shelltown-engine --client-fd N [--client-fd N…] [--notch-fd N]";

fn data_dir_name() -> String {
    let raw = include_str!("../../../shared/product.json");
    let parsed: serde_json::Value = serde_json::from_str(raw).expect("shared/product.json invalid");
    let name = parsed["dataDirName"]
        .as_str()
        .expect("dataDirName missing")
        .to_string();
    // The development build never shares the product's data (decision 0004, point 13).
    if cfg!(feature = "dev-ws") {
        format!("{name}-test")
    } else {
        name
    }
}

#[cfg(test)]
impl Options {
    /// The options of an engine a unit test builds: no client to serve, an in-memory store, none of this Mac's sources. The
    /// test sets the fields it needs on top (folders, a seal key file), whatever the build's features.
    pub(crate) fn for_unit_tests() -> Options {
        let mut o = Options::parse(["--client-fd", "3"].into_iter().map(str::to_string))
            .expect("valid arguments");
        o.count_only = true;
        o.local = false;
        o.agents_cli = false;
        o.history = false;
        o
    }
}

impl Options {
    /// Reads the arguments. Returns an error message on refusal: the engine then stops with exit code 2.
    pub fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
        let home = crate::util::home_from_passwd().ok_or("home folder not found")?;
        let mut o = Options {
            client_fds: Vec::new(),
            notch_fd: None,
            host_fd: None,
            data_dir: PathBuf::from(&home)
                .join("Library/Application Support")
                .join(data_dir_name()),
            claude_home: PathBuf::from(&home).join(".claude"),
            home,
            claude_bin: None,
            set_config_dir: false,
            count_only: false,
            agents_cli: true,
            history: true,
            local: true,
            heartbeat_ms: 15_000,
            agents_every_ms: 300_000,
            agents_timeout_ms: 5_000,
            archive_after_ms: 15_000,
            room_linger_ms: 60_000,
            dev_ws: None,
            claude_env: Vec::new(),
            hosted_confirm_ms: crate::hosted::CONFIRM_MS,
            history_any_load: false,
            seal_key_file: None,
            codex_bin: None,
            open_bin: None,
            gh_bin: None,
            signature_wait_ms: 0,
            mcp_write_every: crate::mcp::WRITE_EVERY,
            #[cfg(feature = "dev-ws")]
            dev_ws_info: None,
            #[cfg(feature = "dev-ws")]
            dev_ws_origins: Vec::new(),
            #[cfg(feature = "dev-ws")]
            demo: None,
        };
        let mut it = args;
        while let Some(arg) = it.next() {
            let mut value = |name: &str| it.next().ok_or_else(|| format!("{name}: missing value"));
            match arg.as_str() {
                "--client-fd" => {
                    let v = value("--client-fd")?;
                    o.client_fds.push(
                        v.parse()
                            .map_err(|_| "--client-fd: number expected".to_string())?,
                    );
                }
                "--host-fd" => {
                    o.host_fd = Some(
                        value("--host-fd")?
                            .parse()
                            .map_err(|_| "--host-fd: number expected")?,
                    );
                }
                "--notch-fd" => {
                    let v = value("--notch-fd")?;
                    o.notch_fd = Some(
                        v.parse()
                            .map_err(|_| "--notch-fd: number expected".to_string())?,
                    );
                }
                #[cfg(feature = "test-tools")]
                "--data-dir" => o.data_dir = PathBuf::from(value("--data-dir")?),
                #[cfg(feature = "test-tools")]
                "--claude-home" => {
                    o.claude_home = PathBuf::from(value("--claude-home")?);
                    o.set_config_dir = true;
                }
                #[cfg(feature = "test-tools")]
                "--claude-bin" => o.claude_bin = Some(PathBuf::from(value("--claude-bin")?)),
                #[cfg(feature = "test-tools")]
                "--home" => o.home = value("--home")?,
                #[cfg(feature = "test-tools")]
                "--claude-env" => {
                    let v = value("--claude-env")?;
                    let (k, val) = v
                        .split_once('=')
                        .ok_or("--claude-env: KEY=VALUE expected")?;
                    o.claude_env.push((k.to_string(), val.to_string()));
                }
                #[cfg(feature = "test-tools")]
                "--history-any-load" => o.history_any_load = true,
                #[cfg(feature = "test-tools")]
                "--hosted-confirm-ms" => {
                    o.hosted_confirm_ms = value("--hosted-confirm-ms")?
                        .parse()
                        .map_err(|_| "--hosted-confirm-ms: number expected")?;
                }
                #[cfg(feature = "test-tools")]
                "--seal-key-file" => {
                    o.seal_key_file = Some(PathBuf::from(value("--seal-key-file")?));
                }
                #[cfg(feature = "test-tools")]
                "--codex-bin" => o.codex_bin = Some(PathBuf::from(value("--codex-bin")?)),
                #[cfg(feature = "test-tools")]
                "--open-bin" => o.open_bin = Some(PathBuf::from(value("--open-bin")?)),
                #[cfg(feature = "test-tools")]
                "--gh-bin" => o.gh_bin = Some(PathBuf::from(value("--gh-bin")?)),
                #[cfg(feature = "test-tools")]
                "--count-only" => o.count_only = true,
                #[cfg(feature = "test-tools")]
                "--no-agents-cli" => o.agents_cli = false,
                #[cfg(feature = "test-tools")]
                "--no-history" => o.history = false,
                #[cfg(feature = "test-tools")]
                "--no-local" => o.local = false,
                // File opens block on a FIFO, like `open` waiting for an answer from the system.
                #[cfg(feature = "test-tools")]
                "--test-blocking-open" => shelltown_core::safeio::BLOCKING_OPEN
                    .store(true, std::sync::atomic::Ordering::Relaxed),
                #[cfg(feature = "test-tools")]
                "--test-signature-wait-ms" => {
                    o.signature_wait_ms = number(&value("--test-signature-wait-ms")?)?;
                }
                #[cfg(feature = "test-tools")]
                "--test-mcp-write-every-ms" => {
                    o.mcp_write_every = std::time::Duration::from_millis(number(&value(
                        "--test-mcp-write-every-ms",
                    )?)?);
                }
                #[cfg(feature = "test-tools")]
                "--heartbeat-ms" => o.heartbeat_ms = number(&value("--heartbeat-ms")?)?,
                #[cfg(feature = "test-tools")]
                "--agents-every-ms" => o.agents_every_ms = number(&value("--agents-every-ms")?)?,
                #[cfg(feature = "test-tools")]
                "--agents-timeout-ms" => {
                    o.agents_timeout_ms = number(&value("--agents-timeout-ms")?)?;
                }
                #[cfg(feature = "test-tools")]
                "--archive-after-ms" => o.archive_after_ms = number(&value("--archive-after-ms")?)?,
                #[cfg(feature = "test-tools")]
                "--room-linger-ms" => o.room_linger_ms = number(&value("--room-linger-ms")?)?,
                #[cfg(feature = "dev-ws")]
                "--dev-ws" => {
                    o.dev_ws = Some(
                        value("--dev-ws")?
                            .parse()
                            .map_err(|_| "--dev-ws: port expected".to_string())?,
                    );
                }
                #[cfg(feature = "dev-ws")]
                "--dev-ws-info" => o.dev_ws_info = Some(PathBuf::from(value("--dev-ws-info")?)),
                #[cfg(feature = "dev-ws")]
                "--dev-ws-origin" => o.dev_ws_origins.push(value("--dev-ws-origin")?),
                #[cfg(feature = "dev-ws")]
                "--demo" => {
                    let scenario = value("--demo")?;
                    o.demo = Some((scenario, 42, 1.0));
                }
                other => {
                    let shown = shelltown_core::neutralize::neutralize_line(other, 60);
                    return Err(format!("unknown option: {shown}\n{USAGE}"));
                }
            }
        }
        if o.client_fds.is_empty() && o.dev_ws.is_none() {
            return Err(USAGE.to_string());
        }
        Ok(o)
    }
}

#[cfg(feature = "test-tools")]
fn number(text: &str) -> Result<u64, String> {
    text.parse().map_err(|_| "number expected".to_string())
}

/// Every declared descriptor must be valid, and each is used only once.
pub fn check_descriptors(o: &Options) -> Result<(), String> {
    let mut all: Vec<i32> = o.client_fds.clone();
    all.extend(o.notch_fd);
    all.extend(o.host_fd);
    for (i, fd) in all.iter().enumerate() {
        if *fd <= 2 || all[..i].contains(fd) {
            return Err(format!("descriptor refused: {fd}"));
        }
        if unsafe { libc::fcntl(*fd, libc::F_GETFD) } == -1 {
            return Err(format!("descriptor closed: {fd}"));
        }
    }
    Ok(())
}

/// Closes every undeclared descriptor: I/O on a socket supplied by an attacker would restore the peer's equality
/// (F2). Marks the rest so that no child inherits them.
pub fn close_unknown_fds(keep: &[i32]) {
    let listed: Vec<i32> = match std::fs::read_dir("/dev/fd") {
        Ok(dir) => dir
            .flatten()
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse().ok()))
            .collect(),
        Err(_) => Vec::new(),
    };
    for fd in listed {
        if fd > 2 && !keep.contains(&fd) {
            unsafe { libc::close(fd) };
        }
    }
    for fd in keep {
        unsafe { libc::fcntl(*fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}
