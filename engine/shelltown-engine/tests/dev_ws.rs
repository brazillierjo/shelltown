//! Development channel. Hand-written WebSocket client: it must be able to lie about `Host` and `Origin`.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Dev {
    child: Child,
    port: u16,
    token: String,
    info: std::path::PathBuf,
}

impl Drop for Dev {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_dev(b: &Bench, extra: &[&str]) -> Dev {
    let info = b.root.join("dev-ws.json");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shelltown-engine"));
    cmd.arg("--dev-ws").arg("0").arg("--dev-ws-info").arg(&info);
    cmd.arg("--data-dir")
        .arg(&b.data)
        .arg("--claude-home")
        .arg(&b.claude)
        .arg("--home")
        .arg(&b.home)
        .arg("--no-agents-cli");
    cmd.args(extra);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let child = cmd.spawn().unwrap();
    let end = Instant::now() + SECS5;
    while !info.exists() || fs::read(&info).unwrap().is_empty() {
        assert!(Instant::now() < end, "info file missing");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(20));
    let doc: Value = serde_json::from_slice(&fs::read(&info).unwrap()).unwrap();
    Dev {
        child,
        port: doc["port"].as_u64().unwrap() as u16,
        token: doc["token"].as_str().unwrap().to_string(),
        info,
    }
}

/// Returns the HTTP code of the handshake, and the stream if it succeeded.
fn handshake(port: u16, host: Option<String>, origin: Option<&str>) -> (u32, Option<TcpStream>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(SECS5)).unwrap();
    let mut request = String::from("GET / HTTP/1.1\r\n");
    if let Some(host) = host {
        request.push_str(&format!("Host: {host}\r\n"));
    }
    if let Some(origin) = origin {
        request.push_str(&format!("Origin: {origin}\r\n"));
    }
    request.push_str("Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n");
    s.write_all(request.as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match s.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => break,
        }
    }
    let text = String::from_utf8_lossy(&head);
    let code: u32 = text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    (code, (code == 101).then_some(s))
}

fn send_text(s: &mut TcpStream, text: &str) {
    let bytes = text.as_bytes();
    let mask = [0x12u8, 0x34, 0x56, 0x78];
    let mut frame = vec![0x81u8];
    if bytes.len() < 126 {
        frame.push(0x80 | bytes.len() as u8);
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    frame.extend(bytes.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.write_all(&frame).unwrap();
}

/// Reads one whole text message from the server.
fn read_text(s: &mut TcpStream) -> Option<Value> {
    let mut head = [0u8; 2];
    s.read_exact(&mut head).ok()?;
    let opcode = head[0] & 0x0f;
    let mut len = u64::from(head[1] & 0x7f);
    if len == 126 {
        let mut b = [0u8; 2];
        s.read_exact(&mut b).ok()?;
        len = u64::from(u16::from_be_bytes(b));
    } else if len == 127 {
        let mut b = [0u8; 8];
        s.read_exact(&mut b).ok()?;
        len = u64::from_be_bytes(b);
    }
    let mut payload = vec![0u8; len as usize];
    s.read_exact(&mut payload).ok()?;
    if opcode == 8 {
        return None;
    }
    assert_eq!(opcode, 1, "the protocol speaks text");
    Some(serde_json::from_slice(&payload).expect("invalid JSON"))
}

fn read_until(s: &mut TcpStream, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + SECS5;
    while Instant::now() < end {
        match read_text(s) {
            Some(v) if pred(&v) => return v,
            Some(_) => {}
            None => break,
        }
    }
    panic!("not received: {what}");
}

fn hello(token: Option<&str>) -> String {
    let auth = token.map_or(json!(null), |t| json!({"scheme": "dev-token", "token": t}));
    json!({"type": "hello", "protocol": {"major": 1, "minor": 0}, "client": {"kind": "browser-dev", "name": "test", "version": "0"}, "locale": "fr", "features": [], "resume": null, "auth": auth}).to_string()
}

const VITE: &str = "http://127.0.0.1:5173";

#[test]
fn sec_dev_ws_host_origin_token() {
    let b = Bench::new("ws-entree");
    let dev = start_dev(&b, &[]);
    let host = format!("127.0.0.1:{}", dev.port);
    // The token is in a private file.
    assert_eq!(
        fs::metadata(&dev.info).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // Only the loopback interface listens.
    let lines = lsof_lines(dev.child.id(), &["-iTCP", "-sTCP:LISTEN"]);
    assert!(
        lines.contains(&format!("127.0.0.1:{}", dev.port)),
        "{lines}"
    );
    assert!(
        !lines.contains("*:"),
        "listening on all interfaces: {lines}"
    );
    // DNS rebinding, another site, no origin: refused before any frame.
    assert_eq!(
        handshake(
            dev.port,
            Some(format!("evil.example:{}", dev.port)),
            Some(VITE)
        )
        .0,
        403
    );
    assert_eq!(
        handshake(dev.port, Some(host.clone()), Some("http://evil.example")).0,
        403
    );
    assert_eq!(handshake(dev.port, Some(host.clone()), Some("null")).0, 403);
    assert_eq!(handshake(dev.port, Some(host.clone()), None).0, 403);
    // Right port, without the token: `goodbye`.
    for token in [None, Some("faux")] {
        let (code, stream) = handshake(dev.port, Some(host.clone()), Some(VITE));
        assert_eq!(code, 101);
        let mut s = stream.unwrap();
        send_text(&mut s, &hello(token));
        let g = read_until(&mut s, "goodbye", |v| v["type"] == "goodbye");
        assert_eq!(g["code"], "auth_failed");
        assert!(!g.to_string().contains(&dev.token));
    }
    // Nothing gets through without an accepted `hello`.
    let (_, stream) = handshake(dev.port, Some(host.clone()), Some(VITE));
    let mut s = stream.unwrap();
    send_text(
        &mut s,
        &json!({"type": "request", "id": "x", "method": "settings.get", "params": {}}).to_string(),
    );
    assert_eq!(
        read_until(&mut s, "response", |v| v["type"] == "response")["error"]["code"],
        "not_synced"
    );
    // With the token.
    send_text(&mut s, &hello(Some(&dev.token)));
    let w = read_until(&mut s, "welcome", |v| v["type"] == "welcome");
    assert_eq!(w["sync"], "snapshot");
    read_until(&mut s, "synced", |v| v["type"] == "synced");
    assert!(
        !w["scopes"].as_array().unwrap().iter().any(|x| x == "local"),
        "the development channel does not act on the Mac screen"
    );
    assert!(w["scopes"].as_array().unwrap().iter().any(|x| x == "demo"));
}

#[test]
fn sec_dev_ws_cannot_decide() {
    let b = Bench::new("ws-decision");
    let dev = start_dev(&b, &[]);
    let (_, stream) = handshake(
        dev.port,
        Some(format!("127.0.0.1:{}", dev.port)),
        Some(VITE),
    );
    let mut s = stream.unwrap();
    send_text(&mut s, &hello(Some(&dev.token)));
    read_until(&mut s, "synced", |v| v["type"] == "synced");
    for frame in [
        json!({"type": "decision.submit", "permissionId": "prm_x", "fingerprint": {"algo": "sha256-jcs-v1", "value": "0"}, "behavior": "allow"}),
        json!({"type": "decision.hello"}),
        json!({"type": "gesture.submit", "gestureId": "ges_x", "action": "confirm"}),
        json!({"type": "surface.openSession", "sessionId": "ses_x"}),
    ] {
        send_text(&mut s, &frame.to_string());
        assert_eq!(
            read_until(&mut s, "frame_error", |v| v["type"] == "frame_error")["code"],
            "bad_frame",
            "{frame}"
        );
    }
    send_text(
        &mut s,
        &json!({"type": "request", "id": "m", "method": "permission.approve", "params": {}})
            .to_string(),
    );
    assert_eq!(
        read_until(&mut s, "response", |v| v["id"] == "m")["error"]["code"],
        "method_not_found"
    );
    // The `local` right is missing: refused by the transport, not by the session.
    send_text(
        &mut s,
        &json!({"type": "request", "id": "l", "method": "fs.reveal", "params": {"ref": "x"}})
            .to_string(),
    );
    assert_eq!(
        read_until(&mut s, "response", |v| v["id"] == "l")["error"]["code"],
        "scope_denied"
    );
}

#[test]
fn demo_runs_over_the_websocket_with_one_frame_per_message() {
    let b = Bench::new("ws-demo");
    let dev = start_dev(&b, &["--demo", "all-states"]);
    let (_, stream) = handshake(
        dev.port,
        Some(format!("127.0.0.1:{}", dev.port)),
        Some(VITE),
    );
    let mut s = stream.unwrap();
    send_text(&mut s, &hello(Some(&dev.token)));
    let snapshot = read_until(&mut s, "snapshot", |v| v["type"] == "snapshot");
    assert_eq!(snapshot["data"]["demo"]["active"], true);
    assert!(snapshot["data"]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["source"] == "demo"));
    // A request much longer than 125 bytes.
    let long = "x".repeat(4_000);
    send_text(&mut s, &json!({"type": "request", "id": "d", "method": "settings.set", "params": {"scope": "principal", "values": {"cle-longue": long}}}).to_string());
    let r = read_until(&mut s, "response", |v| v["id"] == "d");
    assert_eq!(
        r["result"]["rejected"][0]["reason"]["code"],
        "settings.unknown_key"
    );
    assert!(
        r["result"]["rejected"][0]["key"].as_str().unwrap().len() < 200,
        "received key is bounded"
    );
}
