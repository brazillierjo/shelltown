//! Live state of the threads that Codex's shared daemon hosts (the interactive CLI, in 0.167.0). A thread's files
//! never say it is waiting for an approval: the daemon does (`thread/read` → `status.activeFlags`).
//!
//! `codex app-server proxy` relays bytes to the daemon's Unix socket, which speaks WebSocket: we do the handshake
//! and a few text frames by hand, on a dedicated thread, with a timeout. Read-only: never `thread/resume` (which
//! would subscribe to the thread), never a write, never `account/*`. The daemon is never launched by Shelltown:
//! without its socket, nothing is sent. The payload received is hostile: only a strict thread identifier and two booleans come out.
use crate::spawn::spawn_piped;
use serde_json::{json, Value};
use shelltown_core::codexlog::is_thread_id;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(5);
const THREADS_MAX: usize = 12;
const FRAME_MAX: usize = 4 * 1024 * 1024;

/// What the daemon says about a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonStatus {
    pub active: bool,
    pub waiting_on_approval: bool,
    /// Waiting for the person's answer to its question tool (`waitingOnUserInput`, issue 151).
    pub waiting_on_input: bool,
}

/// The daemon's socket, if it exists (symbolic link to a Unix socket: we do not follow it, `codex` does).
pub fn control_socket(root: &Path) -> Option<PathBuf> {
    let p = root.join("app-server-control/app-server-control.sock");
    // A socket left behind after the daemon died must not launch a process: a simple connection attempt.
    std::os::unix::net::UnixStream::connect(&p).ok().map(|_| p)
}

/// Masked text WebSocket frame (mandatory from client to server).
pub fn encode_text(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0x81];
    match payload.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n <= 0xFFFF => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

/// A server frame (never masked). `None`: not complete yet. `Err`: too big.
pub fn decode_frame(buf: &mut Vec<u8>) -> Result<Option<(u8, Vec<u8>)>, ()> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let op = buf[0] & 0x0f;
    let (len, head) = match buf[1] & 0x7f {
        126 if buf.len() >= 4 => (u16::from_be_bytes([buf[2], buf[3]]) as usize, 4),
        127 if buf.len() >= 10 => {
            let n = u64::from_be_bytes(buf[2..10].try_into().map_err(|_| ())?);
            (usize::try_from(n).map_err(|_| ())?, 10)
        }
        126 | 127 => return Ok(None),
        n => (n as usize, 2),
    };
    if len > FRAME_MAX {
        return Err(());
    }
    if buf.len() < head + len {
        return Ok(None);
    }
    let payload = buf[head..head + len].to_vec();
    buf.drain(..head + len);
    Ok(Some((op, payload)))
}

/// Says what the daemon knows about these threads. `None`: daemon absent, unreachable or too slow (the known state does not change).
pub fn read_daemon(
    bin: &Path,
    env: &[(String, String)],
    wanted: &HashSet<String>,
) -> Option<HashMap<String, DaemonStatus>> {
    let piped = spawn_piped(
        bin,
        &["app-server".into(), "proxy".into()],
        env,
        Path::new("/"),
    )
    .ok()?;
    let pid = piped.pid;
    let mut stdin = piped.stdin;
    let mut stdout = piped.stdout;
    let mut stderr = piped.stderr;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let _ = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
    let _ = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let mut sink = [0u8; 4096];
            while stderr.read(&mut sink).is_ok_and(|n| n > 0) {}
        });
    let result = converse(&mut stdin, &rx, wanted);
    unsafe { libc::kill(pid, libc::SIGTERM) };
    let mut st = 0;
    let end = Instant::now() + Duration::from_secs(1);
    while unsafe { libc::waitpid(pid, &mut st, libc::WNOHANG) } == 0 {
        if Instant::now() >= end {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            unsafe { libc::waitpid(pid, &mut st, 0) };
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    result
}

fn converse(
    stdin: &mut std::fs::File,
    rx: &mpsc::Receiver<Vec<u8>>,
    wanted: &HashSet<String>,
) -> Option<HashMap<String, DaemonStatus>> {
    let end = Instant::now() + DEADLINE;
    let key = shelltown_core::ids::random_hex(8);
    let request = format!(
        "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        crate::util::base64_encode(key.as_bytes())
    );
    stdin.write_all(request.as_bytes()).ok()?;
    let mut buf: Vec<u8> = Vec::new();
    // Handshake: "101", then the rest of the bytes are already frames.
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            if !buf.starts_with(b"HTTP/1.1 101") {
                return None;
            }
            buf.drain(..i + 4);
            break;
        }
        if buf.len() > 16 * 1024 {
            return None;
        }
        buf.extend(
            rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                .ok()?,
        );
    }
    let mut send = |v: Value| -> Option<()> {
        let mask: [u8; 4] = rand_mask();
        stdin
            .write_all(&encode_text(v.to_string().as_bytes(), mask))
            .ok()
    };
    send(
        json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "shelltown", "title": "Shelltown", "version": env!("CARGO_PKG_VERSION")}}}),
    )?;
    send(json!({"method": "initialized"}))?;
    send(json!({"id": 2, "method": "thread/loaded/list", "params": {}}))?;
    let mut out: HashMap<String, DaemonStatus> = HashMap::new();
    let mut asked: HashMap<u64, String> = HashMap::new();
    let mut listed = false;
    loop {
        // A frame that is too big stops everything at once: the buffer does not grow until the timeout.
        while let Some((op, payload)) = decode_frame(&mut buf).ok()? {
            if op == 8 {
                return listed.then_some(out);
            }
            if op != 1 {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&payload) else {
                continue;
            };
            let Some(id) = v.get("id").and_then(Value::as_u64) else {
                continue;
            };
            if id == 2 {
                listed = true;
                let ids: Vec<String> = v
                    .pointer("/result/data")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|t| is_thread_id(t) && wanted.contains(*t))
                    .take(THREADS_MAX)
                    .map(str::to_string)
                    .collect();
                for (i, t) in ids.into_iter().enumerate() {
                    let rid = 100 + i as u64;
                    send(
                        json!({"id": rid, "method": "thread/read", "params": {"threadId": t, "includeTurns": false}}),
                    )?;
                    asked.insert(rid, t);
                }
            } else if let Some(t) = asked.remove(&id) {
                let status = v.pointer("/result/thread/status");
                let kind = status.and_then(|s| s.get("type")).and_then(Value::as_str);
                let flag = |name: &str| {
                    status
                        .and_then(|s| s.get("activeFlags"))
                        .and_then(Value::as_array)
                        .is_some_and(|f| f.iter().any(|x| x.as_str() == Some(name)))
                };
                out.insert(
                    t,
                    DaemonStatus {
                        active: kind == Some("active"),
                        waiting_on_approval: flag("waitingOnApproval"),
                        waiting_on_input: flag("waitingOnUserInput"),
                    },
                );
            }
            if listed && asked.is_empty() {
                return Some(out);
            }
        }
        let wait = end.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return None;
        }
        match rx.recv_timeout(wait) {
            Ok(chunk) => buf.extend(chunk),
            Err(_) => return None,
        }
    }
}

fn rand_mask() -> [u8; 4] {
    let h = shelltown_core::ids::random_hex(4);
    let b = h.as_bytes();
    [b[0] ^ 0x5a, b[1] ^ 0xa5, b[2] ^ 0x3c, b[3] ^ 0xc3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_frames_are_masked_and_server_frames_decode() {
        let f = encode_text(b"{\"id\":1}", [1, 2, 3, 4]);
        assert_eq!(f[0], 0x81);
        assert_eq!(f[1], 0x80 | 8);
        assert_eq!(&f[2..6], &[1, 2, 3, 4]);
        assert_eq!(f[6], b'{' ^ 1);
        let mut server = vec![0x81, 3, b'a', b'b', b'c', 0x81];
        assert_eq!(decode_frame(&mut server), Ok(Some((1, b"abc".to_vec()))));
        // An incomplete frame waits for the rest, consuming nothing.
        assert_eq!(decode_frame(&mut server), Ok(None));
        assert_eq!(server, vec![0x81]);
    }

    #[test]
    fn long_and_oversized_frames_are_handled() {
        let payload = vec![b'x'; 300];
        let f = encode_text(&payload, [0; 4]);
        assert_eq!(f[1], 0x80 | 126);
        assert_eq!(u16::from_be_bytes([f[2], f[3]]), 300);
        let mut server = vec![0x81, 126, 1, 44];
        server.extend(&payload);
        assert_eq!(decode_frame(&mut server).unwrap().unwrap().1.len(), 300);
        let mut huge = vec![0x81, 127, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(decode_frame(&mut huge), Err(()));
    }

    #[test]
    fn no_daemon_socket_means_no_reading() {
        assert!(control_socket(Path::new("/nonexistent/.codex")).is_none());
    }
}
