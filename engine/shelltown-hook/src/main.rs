//! `shelltown-hook`: Shelltown's `command` hook.
//!
//! This binary never decides. It submits what Claude Code gives it on standard input and waits for the answer to its
//! own request. It ignores the environment and the current folder, judges the engine before sending it anything,
//! and writes only two constant strings (`allow`, `deny`), never `updatedInput` nor `updatedPermissions`.
//! Any anomaly: nothing on the output, exit code 0, hence Claude Code's normal request (never `onFailure: "block"`).
//! The `statusline` mode is the status line command of a Claude Code Shelltown hosts (`statusline.rs`).
//! Protocol: shared/protocol/PROTOCOL.md, section 14.
mod peer;
mod statusline;

use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_STDIN: usize = 1 << 20;
const MAX_REPLY_LINE: usize = 16 * 1024;
const ACK_WAIT: Duration = Duration::from_millis(500);
/// Explicit hook timeout, slightly below the one the installation declares to Claude Code (`timeout: 125`).
const DEADLINE_MS: u64 = 120_000;
const SOCKET_PATH_MAX: usize = 104;

const ENGINE_ID: &str = match option_env!("SHELLTOWN_ENGINE_ID") {
    Some(v) => v,
    None => "app.shelltown.mac.engine",
};
const DATA_DIR: &str = match option_env!("SHELLTOWN_DATA_DIR_NAME") {
    Some(v) => v,
    None => "Shelltown",
};
const CLAUDE_TEAM: &str = match option_env!("SHELLTOWN_CLAUDE_TEAM_ID") {
    Some(v) => v,
    None => "Q6L2SF6YDW",
};

static TERMINATED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_: libc::c_int) {
    TERMINATED.store(true, Ordering::SeqCst);
}

/// Compiled requirement on the engine: identifier, team if known, and cdhash pinned in the final build.
fn engine_requirement() -> String {
    let mut r = format!("identifier \"{ENGINE_ID}\"");
    if let Some(team) = option_env!("SHELLTOWN_TEAM_ID") {
        if !team.is_empty() {
            r.push_str(&format!(
                " and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
            ));
        }
    }
    if let Some(hash) = option_env!("SHELLTOWN_PIN_ENGINE_CDHASH") {
        if !hash.is_empty() {
            r.push_str(&format!(" and cdhash H\"{hash}\""));
        }
    }
    r
}

fn home_from_passwd() -> Option<String> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    let rc = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };
    if rc != 0 || result.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    let dir = unsafe { CStr::from_ptr(entry.pw_dir) }
        .to_str()
        .ok()?
        .to_string();
    (dir.starts_with('/')).then_some(dir)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Bytes as lowercase hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

fn random_hex(n: usize) -> Option<String> {
    let mut bytes = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    Some(hex(&bytes))
}

/// Standard input, 1 MiB at most. Anything larger: no decision.
fn read_stdin() -> Option<Vec<u8>> {
    let mut out = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_STDIN as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() <= MAX_STDIN && !out.is_empty()).then_some(out)
}

/// Removes whitespace outside strings: the frame fits on one line, duplicate keys remain for the strict reader.
/// The input is already validated as JSON.
fn compact_json(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let (mut in_string, mut escaped) = (false, false);
    for &b in input {
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else if b == b'"' {
            in_string = true;
            out.push(b);
        } else if !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            out.push(b);
        }
    }
    out
}

/// Test build only: the value of `--<name>` on the command line. The final build reads no path argument, and the option's
/// name is not even in it (`tests/notch/hook_security.py` checks the binary): the literal sits inside the gated block.
macro_rules! test_arg {
    ($name:literal) => {{
        #[cfg(feature = "test-tools")]
        let value = {
            let args: Vec<String> = std::env::args().collect();
            args.iter()
                .position(|a| a == $name)
                .and_then(|i| args.get(i + 1).cloned())
        };
        #[cfg(not(feature = "test-tools"))]
        let value: Option<String> = None;
        value
    }};
}

fn socket_path() -> Option<String> {
    if let Some(path) = test_arg!("--socket") {
        return Some(path);
    }
    let home = home_from_passwd()?;
    let path = format!("{home}/Library/Application Support/{DATA_DIR}/run/hook.sock");
    (path.len() < SOCKET_PATH_MAX).then_some(path)
}

fn set_blocking(stream: &UnixStream, timeout: Duration) {
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
}

/// Reads a line, waiting at most `wait`, while watching for SIGTERM. `None`: timeout, end of file, line too long.
fn read_line(stream: &UnixStream, buf: &mut Vec<u8>, wait: Duration) -> Option<Vec<u8>> {
    let start = Instant::now();
    loop {
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            return Some(line[..line.len() - 1].to_vec());
        }
        if buf.len() > MAX_REPLY_LINE || TERMINATED.load(Ordering::SeqCst) {
            return None;
        }
        let left = wait.checked_sub(start.elapsed())?;
        let mut pfd = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let slice = left.min(Duration::from_millis(50)).as_millis() as libc::c_int;
        let rc = unsafe { libc::poll(&mut pfd, 1, slice) };
        if rc < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return None;
        }
        if rc == 0 {
            continue;
        }
        let mut chunk = [0u8; 4096];
        let n = unsafe { libc::read(stream.as_raw_fd(), chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n as usize]);
    }
}

/// Trial diagnostics: never in the final build (the feature is not there).
fn trace(stage: &str) {
    #[cfg(feature = "test-tools")]
    eprintln!("shelltown-hook: {stage}");
    #[cfg(not(feature = "test-tools"))]
    let _ = stage;
}

fn connect_checked(path: &str) -> Option<(UnixStream, peer::Token, String)> {
    let stream = UnixStream::connect(path).ok()?;
    set_blocking(&stream, Duration::from_secs(2));
    let req = engine_requirement();
    // Before sending anything: is the peer the engine?
    let token = peer::check_peer(stream.as_raw_fd(), &req);
    if token.is_none() {
        trace(&format!("peer rejected (requirement: {req})"));
    }
    let token = token?;
    Some((stream, token, req))
}

fn json_str(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}

fn main() {
    // The status line of the person runs where Claude Code started this one: remembered before leaving it.
    let started_in = std::env::current_dir().ok();
    // The current folder is not the project's: we leave it.
    unsafe {
        libc::chdir(c"/".as_ptr());
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_term as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let mode = std::env::args().nth(1).unwrap_or_default();
    // Any failure exits without writing anything, code 0.
    match mode.as_str() {
        "observe" => observe(),
        "permission" => permission(),
        "statusline" => status_line(started_in),
        _ => {}
    }
}

/// What Claude Code gives its status line: the numbers go to the engine, then the person's own status line is printed.
fn status_line(started_in: Option<std::path::PathBuf>) {
    use std::process::{Command, Stdio};
    let input = read_stdin().unwrap_or_default();
    let home = test_arg!("--home").or_else(home_from_passwd);
    // The person's own line starts first: it runs while the frame goes out. Same input, environment and folder as Claude
    // Code would give it; its output goes straight to Claude Code.
    let mut own = home
        .as_deref()
        .and_then(statusline::read_settings)
        .and_then(|s| statusline::own_command(&s))
        .and_then(|command| {
            let mut c = Command::new("/bin/sh");
            c.arg("-c").arg(command).stdin(Stdio::piped());
            if let Some(dir) = &started_in {
                c.current_dir(dir);
            }
            c.spawn().ok()
        });
    if let Some(mut stdin) = own.as_mut().and_then(|c| c.stdin.take()) {
        let bytes = input.clone();
        // A command that never reads its input must not hold this one up.
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }
    // The frame goes out on its own thread: the person's line never waits for the engine's checks.
    let (sent_tx, sent) = std::sync::mpsc::channel::<()>();
    if let Some(frame) = serde_json::from_slice::<serde_json::Value>(&input)
        .ok()
        .and_then(|v| statusline::frame(&v, now_ms()))
    {
        std::thread::spawn(move || {
            send_status(&frame);
            let _ = sent_tx.send(());
        });
    } else {
        drop(sent_tx);
    }
    let code = own.map_or(0, |mut c| {
        c.wait().ok().map_or(1, |s| s.code().unwrap_or(1))
    });
    // Then a bounded wait for it: a frame not sent by then is dropped, silently.
    let _ = sent.recv_timeout(statusline::SEND_TIMEOUT);
    std::process::exit(code);
}

/// One frame, no reply, short timeouts: silent on any failure.
fn send_status(frame: &serde_json::Value) {
    let Some(path) = socket_path() else { return };
    let Some((mut stream, _, _)) = connect_checked(&path) else {
        return;
    };
    let _ = stream.set_write_timeout(Some(statusline::SEND_TIMEOUT));
    let mut line = frame.to_string().into_bytes();
    line.push(b'\n');
    let _ = stream.write_all(&line);
}

fn observe() {
    let Some(input) = read_stdin() else { return };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&input) else {
        return;
    };
    let Some(event) = json_str(&value, "hook_event_name") else {
        return;
    };
    let Some(path) = socket_path() else { return };
    let Some((mut stream, _, _)) = connect_checked(&path) else {
        return;
    };
    let event_json = serde_json::to_string(&event).unwrap_or_default();
    let mut frame = format!(
        "{{\"type\":\"hook.observe\",\"v\":1,\"event\":{event_json},\"sentAt\":{},\"payload\":",
        now_ms()
    )
    .into_bytes();
    frame.extend_from_slice(&compact_json(&input));
    frame.extend_from_slice(b"}\n");
    let _ = stream.write_all(&frame);
}

fn permission() {
    let Some(input) = read_stdin() else { return };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&input) else {
        return;
    };
    if json_str(&value, "hook_event_name").as_deref() != Some("PermissionRequest") {
        return;
    }
    let Some(path) = socket_path() else { return };
    let Some((mut stream, token, req)) = connect_checked(&path) else {
        trace("connection or peer rejected");
        return;
    };
    let fd = stream.as_raw_fd();

    let input_sha = hex(&Sha256::digest(&input));
    // Challenge drawn after the first check of the peer.
    let (Some(challenge), Some(rid)) = (random_hex(32), random_hex(5)) else {
        return;
    };
    let request_id = format!("hk-{rid}");
    let parent = unsafe { libc::getppid() };
    let parent_verified = if parent > 1 {
        Some(peer::pid_satisfies(
            parent,
            &format!("anchor apple generic and certificate leaf[subject.OU] = \"{CLAUDE_TEAM}\""),
        ))
    } else {
        None
    };
    let mut frame = format!(
        "{{\"type\":\"hook.permission\",\"v\":1,\"requestId\":\"{request_id}\",\"challenge\":\"{challenge}\",\"inputSha256\":\"{input_sha}\",\"parentVerified\":{},\"sentAt\":{},\"deadlineMs\":{DEADLINE_MS},\"inputTrust\":{{\"accessibility\":null,\"postEvents\":null}},\"payload\":",
        parent_verified.map_or("null".to_string(), |b| b.to_string()),
        now_ms()
    )
    .into_bytes();
    frame.extend_from_slice(&compact_json(&input));
    frame.extend_from_slice(b"}\n");
    if stream.write_all(&frame).is_err() {
        return;
    }

    let mut buf = Vec::new();
    // Acknowledgement: without it within 500 ms, the normal request stands alone.
    let Some(line) = read_line(&stream, &mut buf, ACK_WAIT) else {
        trace("no acknowledgement");
        return withdraw(&mut stream, &request_id);
    };
    if !peer::still_same(fd, &token, &req) {
        trace(&format!(
            "peer changed after reading the acknowledgement: {:?} then {:?}",
            token,
            peer::peer_token(fd)
        ));
        return;
    }
    let Ok(ack) = serde_json::from_slice::<serde_json::Value>(&line) else {
        return;
    };
    let same = |v: &serde_json::Value| {
        json_str(v, "requestId").as_deref() == Some(request_id.as_str())
            && json_str(v, "challenge").as_deref() == Some(challenge.as_str())
            && json_str(v, "inputSha256").as_deref() == Some(input_sha.as_str())
    };
    if json_str(&ack, "type").as_deref() != Some("hook.ack") || !same(&ack) {
        trace("incorrect acknowledgement");
        return;
    }

    // Bounded wait for the verdict. SIGTERM: we tell the engine, we exit without writing anything.
    let Some(line) = read_line(&stream, &mut buf, Duration::from_millis(DEADLINE_MS)) else {
        if TERMINATED.load(Ordering::SeqCst) {
            withdraw(&mut stream, &request_id);
        }
        return;
    };
    if !peer::still_same(fd, &token, &req) {
        return;
    }
    let Ok(verdict) = serde_json::from_slice::<serde_json::Value>(&line) else {
        return;
    };
    if json_str(&verdict, "type").as_deref() != Some("hook.verdict") || !same(&verdict) {
        trace("verdict incorrect");
        return;
    }
    let out = match json_str(&verdict, "decision").as_deref() {
        Some("allow") => Some(ALLOW),
        Some("deny") => Some(DENY),
        _ => None,
    };
    if let Some(text) = out {
        let mut stdout = unsafe { std::fs::File::from_raw_fd(1) };
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
        std::mem::forget(stdout);
    }
}

/// The only possible outputs. No `updatedInput`, no `updatedPermissions`, no `interrupt`.
const ALLOW: &str = "{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"allow\"}}}\n";
const DENY: &str = "{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"deny\",\"message\":\"Refused from Shelltown.\"}}}\n";

fn withdraw(stream: &mut UnixStream, request_id: &str) {
    let _ = stream.write_all(format!("{{\"type\":\"hook.withdraw\",\"v\":1,\"requestId\":\"{request_id}\",\"signal\":\"SIGTERM\"}}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_keeps_strings_and_duplicates() {
        let raw = b"{ \"a\" : \"x y\\\" z\",\n \"a\": 2 }";
        assert_eq!(compact_json(raw), b"{\"a\":\"x y\\\" z\",\"a\":2}");
    }

    #[test]
    fn outputs_are_the_two_constants() {
        for text in [ALLOW, DENY] {
            let v: serde_json::Value = serde_json::from_str(text).unwrap();
            let decision = &v["hookSpecificOutput"]["decision"];
            assert!(
                decision.get("updatedInput").is_none()
                    && decision.get("updatedPermissions").is_none()
                    && decision.get("interrupt").is_none()
            );
            assert_eq!(
                v["hookSpecificOutput"]["hookEventName"],
                "PermissionRequest"
            );
        }
    }
}
