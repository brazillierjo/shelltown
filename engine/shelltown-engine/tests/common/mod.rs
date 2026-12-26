//! Integration test bench: the real binary, a fake client on a socketpair, a fake `~/.claude` in a temporary folder.
#![allow(dead_code)]
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub mod tui;
// Like the rest of the bench (`dead_code` above): not every test file plays a fake TUI.
#[allow(unused_imports)]
pub use tui::*;

pub fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("mt-{name}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

pub struct Bench {
    pub root: PathBuf,
    pub data: PathBuf,
    pub claude: PathBuf,
    pub home: PathBuf,
}

impl Bench {
    pub fn new(name: &str) -> Bench {
        Bench::at(temp_dir(name))
    }

    fn at(root: PathBuf) -> Bench {
        let home = root.join("home");
        let claude = home.join(".claude");
        fs::create_dir_all(claude.join("sessions")).unwrap();
        fs::create_dir_all(claude.join("projects")).unwrap();
        Bench {
            data: root.join("data"),
            claude,
            home,
            root,
        }
    }

    /// A bench under a short path: the hook socket of the decisions module (`<data>/run/hook.sock`) must fit in the 104 bytes
    /// of a Unix socket address, which the per-user temporary folder of macOS does not always leave.
    pub fn short(name: &str) -> Bench {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let root =
            PathBuf::from("/private/tmp").join(format!("mt-{name}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::set_permissions(&root, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        Bench::at(fs::canonicalize(root).unwrap())
    }

    pub fn start(&self, extra: &[&str]) -> Engine {
        Engine::start(self, extra, 1)
    }

    pub fn start_clients(&self, extra: &[&str], clients: usize) -> Engine {
        Engine::start(self, extra, clients)
    }

    /// An engine with a native helper channel (`--notch-fd`); `Engine::notch()` is the fake helper.
    pub fn start_with_notch(&self, extra: &[&str]) -> Engine {
        Engine::start_inner(self, extra, 1, true, false)
    }

    pub fn start_with_host(&self, extra: &[&str]) -> Engine {
        Engine::start_inner(self, extra, 1, false, true)
    }

    /// The native host's channel and the native helper's (`Engine::notch()`).
    pub fn start_with_host_and_notch(&self, extra: &[&str]) -> Engine {
        Engine::start_inner(self, extra, 1, true, true)
    }

    /// The native host's channel and several client connections.
    #[allow(dead_code)]
    pub fn start_with_host_clients(&self, extra: &[&str], clients: usize) -> Engine {
        Engine::start_inner(self, extra, clients, false, true)
    }

    /// Git repository written by hand.
    pub fn repo(&self, name: &str, branch: &str) -> PathBuf {
        let repo = self.root.join("code").join(name);
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(
            repo.join(".git/HEAD"),
            format!("ref: refs/heads/{branch}\n"),
        )
        .unwrap();
        repo
    }

    pub fn worktree(&self, repo: &Path, name: &str, branch: &str) -> PathBuf {
        let wt = self.root.join("arbres").join(name);
        fs::create_dir_all(&wt).unwrap();
        let admin = repo.join(".git/worktrees").join(name);
        fs::create_dir_all(&admin).unwrap();
        fs::write(admin.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", wt.join(".git").display()),
        )
        .unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        wt
    }

    pub fn write_session(
        &self,
        pid: u32,
        uuid: &str,
        cwd: &Path,
        status: &str,
        extra: &[(&str, Value)],
    ) {
        let mut doc = json!({
            "pid": pid, "sessionId": uuid, "cwd": cwd.to_str().unwrap(), "startedAt": now_ms(),
            "version": "2.1.292", "kind": "interactive", "entrypoint": "cli",
            "name": "essai", "status": status, "updatedAt": now_ms(), "statusUpdatedAt": now_ms(),
            "messagingSocketPath": "/tmp/do-not-read.sock",
        });
        for (k, v) in extra {
            doc[*k] = v.clone();
        }
        // Atomic write, like a replaced file.
        let path = self.claude.join("sessions").join(format!("{pid}.json"));
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, doc.to_string()).unwrap();
        fs::rename(&tmp, &path).unwrap();
    }

    pub fn remove_session(&self, pid: u32) {
        fs::remove_file(self.claude.join("sessions").join(format!("{pid}.json"))).unwrap();
    }

    pub fn project_dir(&self, cwd: &Path) -> PathBuf {
        let name: String = cwd
            .to_str()
            .unwrap()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let dir = self.claude.join("projects").join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn transcript_path(&self, cwd: &Path, uuid: &str) -> PathBuf {
        self.project_dir(cwd).join(format!("{uuid}.jsonl"))
    }

    pub fn append(&self, cwd: &Path, uuid: &str, lines: &[Value]) {
        let path = self.transcript_path(cwd, uuid);
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

/// Standard base64 (what `terminal.frame` and `media.get` carry), decoded; padding and unknown characters are skipped.
pub fn base64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

pub const UUID_A: &str = "06e96aee-9c02-4528-8ad5-f8fea6e1f6ff";
pub const UUID_B: &str = "16e96aee-9c02-4528-8ad5-f8fea6e1f6ff";
pub const UUID_C: &str = "26e96aee-9c02-4528-8ad5-f8fea6e1f6ff";

pub fn iso_now() -> String {
    // Close enough for a test: the reader takes the line's time.
    let ms = now_ms();
    let secs = ms / 1000;
    let days = (secs / 86_400) as i64;
    // Inverse civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60,
        ms % 1000
    )
}

pub fn line_human(uuid: &str, text: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "timestamp": iso_now(), "message": {"role": "user", "content": text}, "origin": {"kind": "human"}, "entrypoint": "cli"})
}

pub fn line_tool(message_id: &str, tool_use_id: &str, name: &str, input: Value) -> Value {
    json!({"type": "assistant", "uuid": format!("a-{tool_use_id}"), "timestamp": iso_now(), "entrypoint": "cli",
        "message": {"id": message_id, "role": "assistant", "model": "claude-haiku-4-5-20251001", "stop_reason": "tool_use",
            "usage": {"input_tokens": 100, "output_tokens": 10, "cache_read_input_tokens": 1, "cache_creation_input_tokens": 2},
            "content": [{"type": "tool_use", "id": tool_use_id, "name": name, "input": input}]}})
}

pub fn line_result(tool_use_id: &str, output: &str) -> Value {
    json!({"type": "user", "uuid": format!("r-{tool_use_id}"), "timestamp": iso_now(), "entrypoint": "cli",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_use_id, "content": output, "is_error": false}]},
        "toolUseResult": {"stdout": output, "stderr": "", "interrupted": false}})
}

pub fn line_text(message_id: &str, text: &str) -> Value {
    json!({"type": "assistant", "uuid": format!("t-{message_id}"), "timestamp": iso_now(), "entrypoint": "cli",
        "message": {"id": message_id, "role": "assistant", "model": "claude-haiku-4-5-20251001", "stop_reason": "end_turn",
            "usage": {"input_tokens": 100, "output_tokens": 10, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0},
            "content": [{"type": "text", "text": text}]}})
}

/// A real live process, for a real pid.
pub struct Sleeper(pub Child);
impl Sleeper {
    pub fn new() -> Sleeper {
        Sleeper(
            Command::new("/bin/sleep")
                .arg("600")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
    pub fn pid(&self) -> u32 {
        self.0.id()
    }
    pub fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Drop for Sleeper {
    fn drop(&mut self) {
        self.kill();
    }
}

pub struct Engine {
    pub child: Child,
    pub clients: Vec<UnixStream>,
    pub notch: Option<UnixStream>,
    pub host: Option<UnixStream>,
}

impl Engine {
    fn start(b: &Bench, extra: &[&str], clients: usize) -> Engine {
        Engine::start_inner(b, extra, clients, false, false)
    }

    fn start_inner(
        b: &Bench,
        extra: &[&str],
        clients: usize,
        with_notch: bool,
        with_host: bool,
    ) -> Engine {
        let mut mine = Vec::new();
        let mut theirs = Vec::new();
        for _ in 0..clients {
            let (a, c) = UnixStream::pair().unwrap();
            mine.push(a);
            theirs.push(c);
        }
        let host_pair = with_host.then(|| UnixStream::pair().unwrap());
        let notch_pair = with_notch.then(|| UnixStream::pair().unwrap());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shelltown-engine"));
        for c in &theirs {
            cmd.arg("--client-fd").arg(c.as_raw_fd().to_string());
        }
        if let Some((_, engine_side)) = &notch_pair {
            cmd.arg("--notch-fd")
                .arg(engine_side.as_raw_fd().to_string());
        }
        if let Some((_, side)) = &host_pair {
            cmd.arg("--host-fd").arg(side.as_raw_fd().to_string());
        }
        cmd.arg("--data-dir")
            .arg(&b.data)
            .arg("--claude-home")
            .arg(&b.claude)
            .arg("--home")
            .arg(&b.home)
            // A test never depends on what else the machine is doing: the history is indexed whatever the load.
            .arg("--history-any-load");
        cmd.args(extra);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        let mut fds: Vec<i32> = theirs.iter().map(AsRawFd::as_raw_fd).collect();
        fds.extend(host_pair.as_ref().map(|(_, e)| e.as_raw_fd()));
        fds.extend(notch_pair.as_ref().map(|(_, e)| e.as_raw_fd()));
        unsafe {
            cmd.pre_exec(move || {
                for fd in &fds {
                    libc::fcntl(*fd, libc::F_SETFD, 0);
                }
                Ok(())
            });
        }
        let child = cmd.spawn().expect("engine launch");
        drop(theirs);
        Engine {
            child,
            clients: mine,
            host: host_pair.map(|(host, _)| host),
            notch: notch_pair.map(|(helper, _)| helper),
        }
    }

    /// The fake native helper (an engine started with `start_with_notch`).
    pub fn notch(&mut self) -> Client {
        Client::new(self.notch.take().expect("started with a notch"))
    }

    pub fn client(&mut self) -> Client {
        Client::new(self.clients.remove(0))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn term(&mut self) -> Option<i32> {
        unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        self.wait_exit(Duration::from_secs(5))
    }

    pub fn wait_exit(&mut self, timeout: Duration) -> Option<i32> {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if let Ok(Some(status)) = self.child.try_wait() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Client {
    stream: UnixStream,
    buf: Vec<u8>,
    next_id: u64,
    /// All the frames received, in order.
    pub log: Vec<Value>,
    /// Frames not yet read by `next`.
    cursor: usize,
    pub last_seq: u64,
    pub closed: bool,
}

impl Client {
    pub fn new(stream: UnixStream) -> Client {
        Client {
            stream,
            buf: Vec::new(),
            next_id: 0,
            log: Vec::new(),
            cursor: 0,
            last_seq: 0,
            closed: false,
        }
    }

    pub fn send(&mut self, frame: &Value) {
        let mut line = frame.to_string();
        line.push('\n');
        self.stream.write_all(line.as_bytes()).unwrap();
    }

    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    fn fill(&mut self, timeout: Duration) -> bool {
        // macOS refuses this setting on a socket already closed by the peer: the read will tell the end.
        let _ = self
            .stream
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))));
        let mut chunk = [0u8; 65536];
        match self.stream.read(&mut chunk) {
            Ok(0) => {
                self.closed = true;
                false
            }
            Ok(n) => {
                self.buf.extend_from_slice(&chunk[..n]);
                while let Some(at) = self.buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = self.buf.drain(..=at).collect();
                    let v: Value = serde_json::from_slice(&line[..line.len() - 1])
                        .expect("the engine wrote invalid JSON");
                    if let Some(seq) = v.get("seq").and_then(Value::as_u64) {
                        self.last_seq = seq;
                    }
                    self.log.push(v);
                }
                true
            }
            Err(_) => false,
        }
    }

    /// Next frame, or nothing after `timeout`.
    pub fn next(&mut self, timeout: Duration) -> Option<Value> {
        let end = Instant::now() + timeout;
        loop {
            if self.cursor < self.log.len() {
                self.cursor += 1;
                return Some(self.log[self.cursor - 1].clone());
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.closed {
                return None;
            }
            self.fill(left.min(Duration::from_millis(100)));
        }
    }

    /// Waits for a frame that satisfies `pred`, skipping the others.
    pub fn wait_for(
        &mut self,
        what: &str,
        timeout: Duration,
        pred: impl Fn(&Value) -> bool,
    ) -> Value {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if let Some(v) = self.next(end.saturating_duration_since(Instant::now())) {
                if pred(&v) {
                    return v;
                }
            }
        }
        panic!(
            "not received: {what}. Latest frames: {:#?}",
            self.log.iter().rev().take(6).collect::<Vec<_>>()
        );
    }

    /// Where the next frame will be read from (to `rewind` to it after a request).
    pub fn cursor_position(&self) -> usize {
        self.cursor
    }

    /// Goes back over what has already been received: an event can precede the response we were waiting for.
    pub fn rewind(&mut self, at: usize) {
        self.cursor = at;
    }

    pub fn hello(&mut self) -> (Value, Value) {
        self.hello_with(json!(null), "fr")
    }

    pub fn hello_with(&mut self, resume: Value, locale: &str) -> (Value, Value) {
        self.send(&json!({"type": "hello", "protocol": {"major": 1, "minor": 0},
            "client": {"kind": "host-webview", "name": "test", "version": "0"}, "locale": locale, "features": ["transcript.follow"], "resume": resume, "auth": null}));
        let welcome = self.wait_for("welcome", SECS5, |v| v["type"] == "welcome");
        let snapshot = if welcome["sync"] == "snapshot" {
            self.wait_for("snapshot", SECS5, |v| v["type"] == "snapshot")
        } else {
            json!(null)
        };
        if welcome["sync"] == "snapshot" {
            self.wait_for("synced", SECS5, |v| v["type"] == "synced");
        }
        (welcome, snapshot)
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = format!("t-{}", self.next_id);
        self.send(&json!({"type": "request", "id": id, "method": method, "params": params}));
        let wanted = id.clone();
        self.wait_for(method, SECS5, move |v| {
            v["type"] == "response" && v["id"] == wanted.as_str()
        })
    }

    /// Request that must succeed: returns `result`.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        let response = self.request(method, params);
        assert_eq!(response["ok"], true, "{method}: {response}");
        response["result"].clone()
    }

    pub fn error_code(&mut self, method: &str, params: Value) -> String {
        let response = self.request(method, params);
        assert_eq!(
            response["ok"], false,
            "{method} should have failed: {response}"
        );
        assert!(response["error"]["message"].is_string());
        response["error"]["code"].as_str().unwrap().to_string()
    }

    pub fn wait_event(&mut self, name: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let name = name.to_string();
        let n2 = name.clone();
        self.wait_for(&name, SECS5, move |v| {
            v["type"] == "event" && v["event"] == n2.as_str() && pred(v)
        })
    }

    pub fn wait_state(&mut self, session: &str, state: &str) -> Value {
        let session = session.to_string();
        let state = state.to_string();
        let what = format!("{session} en {state}");
        self.wait_for(&what, SECS5, move |v| {
            v["type"] == "event"
                && v["event"] == "session.updated"
                && v["data"]["sessionId"] == session.as_str()
                && v["data"]["patch"]["state"] == state.as_str()
        })
    }

    /// Reads what arrives during `d`.
    pub fn drain(&mut self, d: Duration) -> Vec<Value> {
        let mut out = Vec::new();
        let end = Instant::now() + d;
        while Instant::now() < end {
            if let Some(v) = self.next(end.saturating_duration_since(Instant::now())) {
                out.push(v);
            }
        }
        out
    }

    pub fn set_recv_buffer(&mut self, bytes: i32) {
        unsafe {
            libc::setsockopt(
                self.stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&bytes as *const i32).cast(),
                4,
            );
        }
    }
}

pub const SECS5: Duration = Duration::from_secs(5);

/// Checks the frames against `shared/protocol/schema/protocol.schema.json`, with the same validator as `check.mjs`.
pub fn assert_frames_valid(frames: &[Value]) {
    let dir = temp_dir("schema");
    let path = dir.join("frames.ndjson");
    let mut text = String::new();
    for f in frames {
        text.push_str(&f.to_string());
        text.push('\n');
    }
    fs::write(&path, text).unwrap();
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/validate-frames.mjs");
    let out = Command::new("node")
        .arg(&script)
        .arg(&path)
        .output()
        .expect("node missing");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "frames outside the schema:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn session_in<'a>(snapshot: &'a Value, uuid: &str) -> &'a Value {
    snapshot["data"]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["provider"]["sessionId"] == uuid)
        .unwrap_or_else(|| panic!("session {uuid} missing from the snapshot"))
}

pub fn lsof_lines(pid: u32, extra: &[&str]) -> String {
    let mut cmd = Command::new("/usr/sbin/lsof");
    cmd.args(["-nP", "-a", "-p", &pid.to_string()]).args(extra);
    String::from_utf8_lossy(&cmd.output().unwrap().stdout).into_owned()
}

/// The fake notch says hello as a test build with a hardware witness, and waits for the engine's welcome.
pub fn notch_greet(n: &mut Client) {
    n.send(&json!({"type":"decision.hello","protocol":{"major":1,"minor":0},"helper":{"version":"0","build":"test","hardwareWitness":"granted"},"locale":"en"}));
    n.wait_for("native welcome", Duration::from_secs(5), |v| {
        v["type"] == "decision.welcome"
    });
}

/// Asks a default mode for new conversations (issue #73) and confirms its native gesture with a hardware input on the fake notch
/// (`n` has said hello); returns once the engine announces the values. A cautious value needs no gesture: use `settings.set`.
pub fn confirm_default(c: &mut Client, n: &mut Client, values: Value) -> Value {
    let set = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": values.clone()}),
    );
    assert_eq!(
        set["applied"],
        json!({}),
        "nothing applied before the notch: {set}"
    );
    assert_eq!(set["gestures"][0]["kind"], "default_mode", "{set}");
    let g = n.wait_for("the default mode gesture", Duration::from_secs(5), |v| {
        v["type"] == "gesture.request" && v["gesture"]["kind"] == "default_mode"
    })["gesture"]
        .clone();
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                   "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    let key = values.as_object().unwrap().keys().next().unwrap().clone();
    c.wait_for("the default is written", Duration::from_secs(5), move |v| {
        v["event"] == "settings.updated" && v["data"]["values"].get(&key).is_some()
    });
    g
}

/// The session as `session.list` shows it, in the archives or not.
pub fn listed(c: &mut Client, sid: &str, archived: bool) -> Option<Value> {
    let list = c.ok("session.list", json!({"archived": archived, "limit": 200}));
    list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == sid)
        .cloned()
}
