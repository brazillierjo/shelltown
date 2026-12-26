//! The MCP helper's socket (`<data>/run/mcp.sock`, 0600): one thread per connection, 8 at most, one call per connection. A
//! connection is served only if its peer is the signed MCP helper (`peer.rs`: same user, then the code signature), checked again
//! after the read; who started the helper comes from the signature of its parent process. The `mcp.call` line must arrive whole
//! within `LINE_WAIT`; its nesting is bounded before it is parsed, then it is read strictly and handed to the engine's thread, which
//! decides everything (`mcp.rs`); its `mcp.reply` goes back and the connection ends.
use crate::engine::{Engine, Internal};
use crate::peer;
use crate::util::log;
use serde_json::Value;
use shelltown_core::protocol::{McpAgent, McpCallFrame, McpReplyFrame, McpReplyFrameCode};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A frame is one line of this size at most.
const LINE_MAX: usize = 64 * 1024;
const CONNECTIONS_MAX: usize = 8;
/// The whole call must arrive within this, however slowly its bytes come: a connection cannot hold a slot.
const LINE_WAIT: Duration = Duration::from_secs(3);
/// How long the connection stays after the reply, for the helper to check its peer and close.
const LINGER: Duration = Duration::from_secs(2);
/// Nesting a call may have, counted before any parser runs: the frame's object, nothing deeper (`value` is a scalar).
const DEPTH_MAX: usize = 1;
/// A connection's thread: the strict reader and serde_json recurse, and a stack overflow would abort the engine.
const CONN_STACK: usize = 512 * 1024;
/// How long a call waits for the engine's thread.
const ENGINE_WAIT: Duration = Duration::from_secs(5);

/// The signature the helper must carry: its identifier, and the team when the build is signed with one.
fn helper_requirement() -> String {
    let id = option_env!("SHELLTOWN_MCP_ID").unwrap_or("app.shelltown.mac.mcp");
    let mut r = format!("identifier \"{id}\"");
    if let Some(team) = option_env!("SHELLTOWN_TEAM_ID").filter(|t| !t.is_empty()) {
        r.push_str(&format!(
            " and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
        ));
    }
    r
}

/// The CLIs whose signature names who acted: a `claude` or a `codex` signed by its publisher (the same requirement as the one
/// checked before Shelltown runs `claude`). Anything else is "an agent".
const CLAUDE_CODE: &str = "identifier \"com.anthropic.claude-code\" and anchor apple generic and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";
const CODEX: &str = "identifier \"codex\" and anchor apple generic and certificate leaf[subject.OU] = \"2DC432GLL2\"";

/// The parent of a process. A live child's parent is never a reused pid: when its parent ends, it is given to `launchd`.
fn parent_of(pid: i32) -> Option<i32> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size && info.pbi_ppid > 1).then_some(info.pbi_ppid as i32)
}

/// Who started the helper, from its parent's signature: never from what the client says.
fn agent_of(helper_pid: i32) -> McpAgent {
    match parent_of(helper_pid) {
        Some(p) if peer::pid_satisfies(p, CLAUDE_CODE) => McpAgent::ClaudeCode,
        Some(p) if peer::pid_satisfies(p, CODEX) => McpAgent::Codex,
        _ => McpAgent::Agent,
    }
}

/// Opens the socket and its accept thread. Without it (path too long, folder refused), the MCP server only says Shelltown is not
/// running.
pub fn start(engine: &Engine) {
    if engine.o.count_only {
        return;
    }
    let path = engine.o.data_dir.join("run").join("mcp.sock");
    if path.as_os_str().len() >= 104 {
        return log("mcp.socket_path_too_long", "");
    }
    let listener = match bind(&path) {
        Ok(l) => l,
        Err(e) => return log("mcp.socket_failed", &e.to_string()),
    };
    let tx = engine.internal_tx.clone();
    let count = Arc::new(AtomicUsize::new(0));
    let spawned = std::thread::Builder::new()
        .name("shelltown-mcp".into())
        .stack_size(128 * 1024)
        .spawn(move || accept_loop(&listener, &tx, &count));
    if spawned.is_err() {
        log("mcp.thread_failed", "");
    }
}

fn bind(path: &Path) -> std::io::Result<UnixListener> {
    let dir = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    // An old socket goes only if it is ours and nobody answers on it.
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() == unsafe { libc::geteuid() } && UnixStream::connect(path).is_err() {
            let _ = std::fs::remove_file(path);
        }
    }
    // The folder is 0700: nobody else reaches the socket before the chmod.
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

type Tx = tokio::sync::mpsc::UnboundedSender<Internal>;

fn accept_loop(listener: &UnixListener, tx: &Tx, count: &Arc<AtomicUsize>) {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        if count.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS_MAX {
            count.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (tx, held) = (tx.clone(), count.clone());
        let spawned = std::thread::Builder::new()
            .name("shelltown-mcp-conn".into())
            .stack_size(CONN_STACK)
            .spawn(move || {
                serve(stream, &tx);
                held.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            count.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn serve(mut stream: UnixStream, tx: &Tx) {
    let fd = stream.as_raw_fd();
    let requirement = helper_requirement();
    // Before reading anything: is the peer the signed helper?
    let Some(token) = peer::check_peer(fd, &requirement) else {
        return;
    };
    let agent = agent_of(token.pid());
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(Some(line)) = read_line(&mut stream, Instant::now() + LINE_WAIT) else {
        return;
    };
    // The token names the last process that touched the socket: the same helper, still the signed one.
    if !peer::still_same(fd, &token, &requirement) {
        return;
    }
    let reply = match read_call(&line) {
        Ok(call) => ask_engine(tx, call, agent),
        Err((id, why)) => refusal(id, McpReplyFrameCode::BadCall, why),
    };
    let mut out = serde_json::to_value(&reply).unwrap_or(Value::Null);
    if let Some(m) = out.as_object_mut() {
        m.insert("type".into(), Value::String("mcp.reply".into()));
    }
    let mut bytes = out.to_string().into_bytes();
    bytes.push(b'\n');
    if stream.write_all(&bytes).is_ok() {
        // The helper re-reads its peer's token after reading: a peer already gone would fail that check. It closes first; past
        // `LINGER`, the connection ends anyway, and nothing more it sends is read.
        let _ = stream.set_read_timeout(Some(LINGER));
        let mut sink = [0u8; 256];
        let end = Instant::now() + LINGER;
        while Instant::now() < end && matches!(stream.read(&mut sink), Ok(n) if n > 0) {}
    }
}

/// One line, whole before `deadline`: a peer that sends slowly, or too much, gets nothing.
fn read_line(stream: &mut UnixStream, deadline: Instant) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    loop {
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            buf.truncate(pos);
            return Ok(Some(buf));
        }
        if buf.len() > LINE_MAX {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "line too long",
            ));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "too slow",
            ));
        }
        stream.set_read_timeout(Some(left))?;
        let mut chunk = [0u8; 8192];
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// The deepest nesting of arrays and objects in a JSON text, strings left out: counted without parsing, so a deep text never
/// reaches a recursive parser.
fn depth(line: &[u8]) -> usize {
    let (mut depth, mut deepest, mut in_string, mut escaped) = (0usize, 0usize, false, false);
    for &b in line {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// A call, read strictly: too deep, a duplicated key anywhere, an unknown field, another type or version, a `value` that is not a
/// scalar, and it is refused. The `id` of a refused call is repeated when it can be read, so the helper can answer its agent.
fn read_call(line: &[u8]) -> Result<McpCallFrame, (u64, &'static str)> {
    if depth(line) > DEPTH_MAX {
        return Err((0, "The call is nested too deeply."));
    }
    let unreadable = "Unreadable call.";
    let loose: Option<Value> = serde_json::from_slice(line).ok();
    let id = loose
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_u64)
        .filter(|n| *n <= i32::MAX as u64)
        .unwrap_or(0);
    let mut value = crate::strict::parse_strict(line).map_err(|_| (id, unreadable))?;
    let map = value.as_object_mut().ok_or((id, unreadable))?;
    if map.remove("type").as_ref().and_then(Value::as_str) != Some("mcp.call") {
        return Err((id, unreadable));
    }
    let call = serde_json::from_value::<McpCallFrame>(value)
        .ok()
        .filter(|c| c.id <= i32::MAX as u64)
        .ok_or((id, unreadable))?;
    if !super::policy::is_scalar(&call.value) {
        return Err((id, "The value must be a text, a number or true/false."));
    }
    Ok(call)
}

/// Hands the call to the engine's thread and waits for its reply. A call answered "too late" is never applied afterwards: the
/// engine's thread and this one race for one flag, and only the one that takes it acts.
fn ask_engine(tx: &Tx, call: McpCallFrame, agent: McpAgent) -> McpReplyFrame {
    let id = call.id;
    let taken = Arc::new(AtomicBool::new(false));
    let theirs = taken.clone();
    let (reply_tx, reply_rx) = std::sync::mpsc::channel::<McpReplyFrame>();
    let sent = tx.send(Internal::Guarded(Box::new(move |e: &mut Engine| {
        if !theirs.swap(true, Ordering::SeqCst) {
            let _ = reply_tx.send(e.mcp_call(call, agent));
        }
    })));
    if sent.is_err() {
        return refusal(id, McpReplyFrameCode::Busy, "Shelltown is stopping.");
    }
    match reply_rx.recv_timeout(ENGINE_WAIT) {
        Ok(reply) => reply,
        // Too late, and the engine's thread has not started on it: it never will.
        Err(_) if !taken.swap(true, Ordering::SeqCst) => refusal(
            id,
            McpReplyFrameCode::Busy,
            "Shelltown did not answer in time. Nothing was changed: try again in a moment.",
        ),
        // The engine's thread is on it: its answer comes.
        Err(_) => reply_rx
            .recv()
            .unwrap_or_else(|_| refusal(id, McpReplyFrameCode::Busy, "Shelltown is stopping.")),
    }
}

pub(super) fn refusal(id: u64, code: McpReplyFrameCode, text: &str) -> McpReplyFrame {
    McpReplyFrame {
        id,
        ok: false,
        code: Some(code),
        text: text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_read_strictly() {
        let ok = br#"{"type":"mcp.call","v":1,"id":7,"tool":"change_setting","key":"ui.ambiance","value":"nuit","what":null}"#;
        let call = read_call(ok).unwrap();
        assert_eq!(call.id, 7);
        assert_eq!(call.key.as_deref(), Some("ui.ambiance"));
        // A value that is not a scalar, and anything nested deeper than the frame, are refused before the engine sees them.
        let nested = br#"{"type":"mcp.call","v":1,"id":8,"tool":"change_setting","key":"ui.ambiance","value":{"a":1},"what":null}"#;
        assert_eq!(
            read_call(nested).unwrap_err().0,
            0,
            "deeper than the frame: refused before any parse"
        );
        let list = br#"{"type":"mcp.call","v":1,"id":9,"tool":"change_setting","key":"ui.ambiance","value":"[1]","what":null}"#;
        assert!(read_call(list).is_ok(), "brackets inside a string are text");
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(read_call(deep.as_bytes()).is_err());
        assert_eq!(depth(br#"{"a":"{[{["}"#), 1);
        assert_eq!(call.key.as_deref(), Some("ui.ambiance"));
        for bad in [
            // A duplicated key, an unknown field, an unknown tool, another frame type, another version, an id too large.
            &br#"{"type":"mcp.call","v":1,"id":7,"tool":"change_setting","key":"ui.ambiance","key":"setup.env","value":1,"what":null}"#[..],
            br#"{"type":"mcp.call","v":1,"id":7,"tool":"change_setting","key":"ui.ambiance","value":1,"what":null,"scope":"engine"}"#,
            br#"{"type":"mcp.call","v":1,"id":7,"tool":"run_command","key":null,"value":"ls","what":null}"#,
            br#"{"type":"hook.permission","v":1,"id":7,"tool":"list_settings","key":null,"value":null,"what":null}"#,
            br#"{"type":"mcp.call","v":2,"id":7,"tool":"list_settings","key":null,"value":null,"what":null}"#,
            br#"{"type":"mcp.call","v":1,"id":9999999999,"tool":"list_settings","key":null,"value":null,"what":null}"#,
            b"not json",
        ] {
            assert!(read_call(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(
            read_call(br#"{"type":"mcp.call","v":1,"id":12,"tool":"nope","key":null,"value":null,"what":null}"#)
                .unwrap_err()
                .0,
            12
        );
    }

    /// The MCP socket takes tool calls only: a protocol request, such as the host's `host.input` (which attests an input),
    /// never reaches the engine's request handlers from there.
    #[test]
    fn a_protocol_request_is_not_a_call() {
        for line in [
            &br#"{"type":"request","id":"r1","method":"host.input","params":{}}"#[..],
            br#"{"type":"mcp.call","v":1,"id":3,"tool":"host.input","key":null,"value":null,"what":null}"#,
            br#"{"type":"mcp.call","v":1,"id":4,"tool":"list_settings","key":null,"value":null,"what":null,"method":"host.input"}"#,
        ] {
            assert!(read_call(line).is_err(), "{}", String::from_utf8_lossy(line));
        }
    }

    #[test]
    fn the_helper_requirement_names_its_identifier() {
        assert!(helper_requirement().starts_with("identifier \"app.shelltown.mac.mcp"));
    }

    #[test]
    fn a_process_started_by_this_test_is_not_a_signed_cli() {
        // The test runner's own child: its parent is this test, signed by nobody's team.
        let child = std::process::Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        assert_eq!(parent_of(pid), Some(std::process::id() as i32));
        assert_eq!(agent_of(pid), McpAgent::Agent);
        let mut child = child;
        let _ = child.kill();
        let _ = child.wait();
    }
}
