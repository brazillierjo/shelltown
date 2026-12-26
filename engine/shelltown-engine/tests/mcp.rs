//! Shelltown's MCP server (issue #90), end to end: the real helper `shelltown-mcp`, driven over its stdio as Claude Code or
//! Codex would, against the real engine. Both are copies signed ad hoc with the product's identifiers, since each judges the other
//! by its signature; the helper is built here with `test-tools` (its `--socket` option). Fake `claude` and `codex` stand in for
//! the CLIs and write the configuration files the real ones write: no real CLI, no account. Needs `cargo` and `codesign`.
mod common;
use common::{notch_greet, Bench, Client, Sleeper, SECS5};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const UUID_A: &str = "11111111-2222-4333-8444-555555555555";
/// The four tools a Claude Code session Shelltown hosts runs without asking, exactly these names.
const CLAUDE_ALLOWED: &str = "--allowedTools mcp__shelltown__list_settings,mcp__shelltown__change_setting,mcp__shelltown__office_status,mcp__shelltown__suggest_tour --";
/// The same four, approved in a Codex session's own definition of the server; any other tool of it would ask.
const CODEX_APPROVED: &str = concat!(
    r#"enabled_tools=["list_settings","change_setting","office_status","suggest_tour"],disabled_tools=[],"#,
    r#"default_tools_approval_mode="prompt",tools={list_settings={approval_mode="approve"},"#,
    r#"change_setting={approval_mode="approve"},office_status={approval_mode="approve"},"#,
    r#"suggest_tour={approval_mode="approve"}}}"#
);

/// What a launch line of a fake CLI says about Shelltown's server: (it is given on the command line, the line pre-approves
/// tools of a server named shelltown).
fn server_and_rule(line: &str) -> (bool, bool) {
    (
        line.contains("--mcp-config") || line.contains("mcp_servers.shelltown"),
        line.contains("mcp__shelltown") || line.contains("approval_mode"),
    )
}

/// The helper built with `test-tools`, next to the test engine (once per run).
fn helper_built() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let engine = Path::new(env!("CARGO_BIN_EXE_shelltown-engine"));
            let out = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
                .args([
                    "build",
                    "-q",
                    "-p",
                    "shelltown-mcp",
                    "--features",
                    "test-tools",
                ])
                .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
                .output()
                .expect("cargo");
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let helper = engine.with_file_name("shelltown-mcp");
            assert!(
                helper.is_file(),
                "shelltown-mcp not built next to the engine"
            );
            helper
        })
        .clone()
}

fn signed_copy(from: &Path, to: &Path, identifier: &str) {
    std::fs::copy(from, to).unwrap();
    let out = Command::new("/usr/bin/codesign")
        .args(["-f", "-s", "-", "-i", identifier])
        .arg(to)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

/// A fake CLI: it logs its arguments, and answers `mcp add` and `mcp remove` by writing or removing the entry in the file the
/// real CLI keeps it in (`$CLAUDE_CONFIG_DIR/.claude.json`, `$HOME/.codex/config.toml`), which the engine reads; `mcp add` takes
/// 2 s while the bench has a file named `slow`. Otherwise it stays up as an interactive CLI would.
fn fake_cli(b: &Bench, cli: &str) -> (PathBuf, PathBuf) {
    let bin = b.root.join(format!("fake-{cli}"));
    let log = b.root.join(format!("{cli}.args"));
    let (file, write) = if cli == "codex" {
        (
            "$HOME/.codex/config.toml",
            r#"mkdir -p "$HOME/.codex"; printf '[mcp_servers.shelltown]\ncommand = "%s"\n' "$1" > "$F""#,
        )
    } else {
        (
            "$CLAUDE_CONFIG_DIR/.claude.json",
            r#"printf '{"mcpServers":{"shelltown":{"type":"stdio","command":"%s","args":[]}}}' "$1" > "$F""#,
        )
    };
    let script = format!(
        r#"#!/bin/sh
F="{file}"
echo "$@" >> '{log}'
if [ "$1" = agents ]; then echo '[]'; exit 0; fi
if [ "$1" = mcp ]; then
  case "$2" in
    add) if [ -f '{slow}' ]; then sleep 2; fi; shift 2; while [ "$1" != "--" ]; do shift; done; shift; {write}; echo added; exit 0 ;;
    remove) if [ -f "$F" ]; then rm "$F"; echo removed; exit 0; fi; echo 'No MCP server named "shelltown"'; exit 1 ;;
  esac
  exit 1
fi
sleep 20
"#,
        log = log.display(),
        slow = b.root.join("slow").display(),
    );
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

struct World {
    b: Bench,
    bin: PathBuf,
    claude_log: PathBuf,
    codex_log: PathBuf,
    child: Child,
    c: Client,
    n: Client,
    /// A second page's connection, not greeted yet (`World::with_spare`).
    spare: Option<Client>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl World {
    /// The engine copy, signed as the product's engine, with the helper beside it, a fake notch and fake CLIs. `before` runs
    /// once the folders exist, before the engine starts.
    fn new(name: &str, before: impl FnOnce(&Bench)) -> World {
        World::start(name, before, false, &[])
    }

    /// The same, with a second page's connection that says nothing until the test greets it.
    fn with_spare(name: &str) -> World {
        World::start(name, |_| {}, true, &[])
    }

    /// `extra`: more options for the engine.
    fn start(name: &str, before: impl FnOnce(&Bench), spare: bool, extra: &[&str]) -> World {
        let b = Bench::short(name);
        let bin = b.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        signed_copy(
            Path::new(env!("CARGO_BIN_EXE_shelltown-engine")),
            &bin.join("shelltown-engine"),
            "app.shelltown.mac.engine",
        );
        signed_copy(
            &helper_built(),
            &bin.join("shelltown-mcp"),
            "app.shelltown.mac.mcp",
        );
        let (claude, claude_log) = fake_cli(&b, "claude");
        let (codex, codex_log) = fake_cli(&b, "codex");
        before(&b);
        let (mine, theirs) = UnixStream::pair().unwrap();
        let (notch, side) = UnixStream::pair().unwrap();
        let (other, other_side) = UnixStream::pair().unwrap();
        let mut cmd = Command::new(bin.join("shelltown-engine"));
        if spare {
            cmd.arg("--client-fd")
                .arg(other_side.as_raw_fd().to_string());
        }
        cmd.arg("--client-fd")
            .arg(theirs.as_raw_fd().to_string())
            .arg("--notch-fd")
            .arg(side.as_raw_fd().to_string())
            .arg("--data-dir")
            .arg(&b.data)
            .arg("--claude-home")
            .arg(&b.claude)
            .arg("--home")
            .arg(&b.home)
            .arg("--claude-bin")
            .arg(&claude)
            .arg("--codex-bin")
            .arg(&codex)
            .args(["--history-any-load", "--no-agents-cli"])
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        let fds = [theirs.as_raw_fd(), side.as_raw_fd(), other_side.as_raw_fd()];
        unsafe {
            cmd.pre_exec(move || {
                for fd in &fds {
                    libc::fcntl(*fd, libc::F_SETFD, 0);
                }
                Ok(())
            });
        }
        let child = cmd.spawn().unwrap();
        drop((theirs, side, other_side));
        let mut c = Client::new(mine);
        c.hello();
        let mut n = Client::new(notch);
        notch_greet(&mut n);
        let w = World {
            b,
            bin,
            claude_log,
            codex_log,
            child,
            c,
            n,
            spare: spare.then(|| Client::new(other)),
        };
        // The engine opens its MCP socket as it starts.
        let end = Instant::now() + SECS5;
        while !w.socket().exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(w.socket().exists(), "no mcp.sock");
        w
    }

    fn socket(&self) -> PathBuf {
        self.b.data.join("run").join("mcp.sock")
    }

    fn helper_path(&self) -> PathBuf {
        self.bin.join("shelltown-mcp")
    }

    fn helper(&self) -> Helper {
        Helper::start(
            &self.helper_path(),
            &self.socket(),
            self.b.root.to_string_lossy().into_owned(),
        )
    }

    fn principal(&mut self, key: &str) -> Value {
        self.c.ok("settings.get", json!({}))["principal"][key].clone()
    }

    /// The state as Settings asks for it: answered at once (`reading` while the files are read off the engine's thread), then
    /// asked again until the read ended.
    fn status(&mut self) -> Value {
        let mut st = self.c.ok("mcp.status", json!({"read": true}))["status"].clone();
        let end = Instant::now() + SECS5;
        while st["claude"]["reading"] == true {
            assert!(Instant::now() < end, "the read never ended: {st}");
            std::thread::sleep(Duration::from_millis(20));
            st = self.c.ok("mcp.status", json!({}))["status"].clone();
        }
        st
    }

    /// Asks for a gesture and answers it on the fake notch; waits for the command it ran, if any.
    fn gesture(&mut self, agent: &str, action: &str, confirm: bool) -> Value {
        let r = self
            .c
            .ok("mcp.connect", json!({"agent": agent, "action": action}));
        assert_eq!(r["status"], "needs_gesture", "{r}");
        let id = r["gesture"]["id"].clone();
        let wanted = id.clone();
        let g = self.n.wait_for("the gesture", SECS5, move |v| {
            v["type"] == "gesture.request" && v["gesture"]["id"] == wanted
        })["gesture"]
            .clone();
        self.n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],
            "action": if confirm { "confirm" } else { "cancel" },
            "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
        if confirm {
            let agent = agent.to_string();
            self.c
                .wait_for("the command ended", Duration::from_secs(20), move |v| {
                    v["event"] == "mcp.updated" && v["data"]["result"]["agent"] == agent.as_str()
                });
        } else {
            self.c.wait_event("gesture.updated", |v| {
                v["data"]["gesture"]["id"] == id && v["data"]["gesture"]["state"] == "cancelled"
            });
        }
        g
    }

    /// What a fake CLI ran, its reads of nothing included: lines of arguments.
    fn ran(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

/// The helper, as a CLI runs it: JSON-RPC on its standard input and output. Every tool's answer, errors included, is checked to
/// name no path.
struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
    root: String,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    fn start(path: &Path, socket: &Path, root: String) -> Helper {
        let mut child = Command::new(path)
            .arg("--socket")
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut h = Helper {
            child,
            input,
            output,
            next: 0,
            root,
        };
        let init = h.rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18", "{init}");
        h.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        h
    }

    fn send(&mut self, v: &Value) {
        let mut line = v.to_string();
        line.push('\n');
        self.input.write_all(line.as_bytes()).unwrap();
    }

    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{line:?}"));
        assert_eq!(v["id"], id, "{v}");
        v
    }

    /// A tool call: (the result is an error, the text the agent reads).
    fn tool(&mut self, name: &str, args: Value) -> (bool, String) {
        let v = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        let r = &v["result"];
        let text = r["content"][0]["text"].as_str().unwrap_or("").to_string();
        for bad in [
            self.root.as_str(),
            "/Users/",
            "/private/",
            "/tmp/",
            "mcp.sock",
        ] {
            assert!(!text.contains(bad), "{bad} in {text:?}");
        }
        (r["isError"] == true, text)
    }
}

/// Connects Claude Code on the fake notch: the person's consent.
fn allowed(name: &str) -> World {
    allowed_with(name, &[])
}

/// The same, with more options for the engine.
fn allowed_with(name: &str, extra: &[&str]) -> World {
    let mut w = World::start(name, |_| {}, false, extra);
    w.gesture("claude", "connect", true);
    assert_eq!(w.status()["claude"]["allowed"], true);
    w
}

#[test]
fn nothing_is_served_until_the_person_connects_it() {
    let mut w = World::new("mcp-consent", |_| {});
    let mut h = w.helper();
    for (tool, args) in [
        ("list_settings", json!({})),
        ("office_status", json!({})),
        (
            "change_setting",
            json!({"key": "ui.ambiance", "value": "nuit"}),
        ),
        ("suggest_tour", json!({})),
    ] {
        let (err, text) = h.tool(tool, args);
        assert!(
            err && text.starts_with("Shelltown's MCP is not connected"),
            "{tool}: {text}"
        );
    }
    assert_eq!(w.principal("ui.ambiance"), "auto");
    // Connected on the notch: served. Disconnected: refused again at once.
    w.gesture("claude", "connect", true);
    assert!(!h.tool("list_settings", json!({})).0);
    w.gesture("claude", "disconnect", true);
    assert_eq!(w.status()["claude"]["allowed"], false);
    assert!(h
        .tool("list_settings", json!({}))
        .1
        .contains("not connected"));
    common::assert_frames_valid(&w.c.log);
}

#[test]
fn an_agent_lists_and_changes_comfort_settings_and_nothing_else() {
    let mut w = allowed("mcp-scope");
    let mut h = w.helper();
    let tools = h.rpc("tools/list", json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 4);

    let (err, list) = h.tool("list_settings", json!({}));
    assert!(!err, "{list}");
    for key in [
        "ui.ambiance",
        "motion.mode",
        "ui.seasonal",
        "ui.assistants",
        "ui.avatar",
        "ui.toolbarFolded",
        "sound.finished",
        "sound.interface",
    ] {
        assert!(list.contains(key), "{key} missing from {list}");
    }
    // What the person keeps is named, never its value: no reconnaissance of what agents may do.
    assert!(list.contains("keeps these for themselves"), "{list}");
    for value in [
        "\"auto\" mode",
        "on-request",
        "workspace-write",
        "ui.lang",
        "sound.volume",
    ] {
        assert!(!list.contains(value), "{value} in {list}");
    }

    // An allowed change: applied through the settings' validation, announced to the page with what it was before.
    let at = w.c.cursor_position();
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": "nuit"}),
    );
    assert!(!err, "{text}");
    assert!(
        text.contains("now \"nuit\" (night)") && text.contains("Undo"),
        "{text}"
    );
    assert_eq!(w.principal("ui.ambiance"), "nuit");
    w.c.rewind(at);
    let notice = w.c.wait_event("mcp.notice", |_| true);
    // The parent of this helper is the test, which no publisher signed: "an agent", whatever the client says it is.
    assert_eq!(
        notice["data"],
        json!({"agent": "agent", "kind": "changed", "key": "ui.ambiance", "value": "nuit", "previous": "auto", "suggestion": null, "at": notice["data"]["at"]})
    );
    w.c.rewind(at);
    w.c.wait_event("settings.updated", |v| {
        v["data"]["values"]["ui.ambiance"] == "nuit"
    });
    // The same value again changes nothing and shows nothing.
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": "nuit"}),
    );
    assert!(!err && text.contains("already"), "{text}");
    // A switch written as text: read for the setting, then validated.
    assert!(
        !h.tool(
            "change_setting",
            json!({"key": "ui.assistants", "value": "false"})
        )
        .0
    );
    assert_eq!(w.principal("ui.assistants"), false);

    // Refused: an invalid value, a list, and every key outside the allow-list, known or not. Nothing changes.
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": "purple"}),
    );
    assert!(
        err && text.contains("not a valid value") && text.contains("Nothing was changed"),
        "{text}"
    );
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": ["nuit"]}),
    );
    assert!(err && text.contains("must be a text"), "{text}");
    assert_eq!(w.principal("ui.ambiance"), "nuit");
    let before = w.c.ok("settings.get", json!({}));
    for (key, value) in [
        ("ui.lang", json!("ko")),
        ("locale", json!("ko")),
        ("sound.enabled", json!(false)),
        ("sound.volume", json!(0)),
        ("sound.needsYou", json!(false)),
        ("defaults.permissionMode", json!("bypassPermissions")),
        ("adapters.codex.approval", json!("never")),
        ("adapters.codex.sandbox", json!("danger-full-access")),
        ("notify.notch", json!(false)),
        ("notch.screen", json!("builtin")),
        ("visibility.terminal", json!(false)),
        ("setup.claudePath", json!("/tmp/evil")),
        ("setup.env", json!("X=y")),
        ("open.terminal", json!("iterm")),
        ("launchAtLogin", json!(true)),
        ("ui.onboarded", json!(false)),
    ] {
        let (err, text) = h.tool("change_setting", json!({"key": key, "value": value}));
        assert!(
            err && text.contains("not a comfort setting"),
            "{key}: {text}"
        );
    }
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "hooks.install", "value": true}),
    );
    assert!(err && text.contains("Unknown setting"), "{text}");
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "a\u{1b}]52;c;x\u{7}", "value": 1}),
    );
    assert!(err && !text.contains('\u{1b}'), "{text}");
    assert_eq!(
        w.c.ok("settings.get", json!({})),
        before,
        "a refused key changed something"
    );
    // A tool the server does not have.
    assert_eq!(
        h.rpc(
            "tools/call",
            json!({"name": "run_command", "arguments": {"command": "ls"}})
        )["error"]["code"],
        -32602
    );

    // The office's counts: no name. With the demo on, simulated agents are counted and said so.
    w.c.ok("demo.start", json!({"scenario": "all-states", "seed": 42}));
    let (err, status) = h.tool("office_status", json!({}));
    assert!(
        !err && status.starts_with("Shelltown's office: ") && status.contains("simulated"),
        "{status}"
    );
    let snapshot = w.c.ok("session.list", json!({}));
    for s in snapshot["sessions"].as_array().into_iter().flatten() {
        if let Some(title) = s["title"].as_str().filter(|t| t.len() > 3) {
            assert!(!status.contains(title), "{title} in {status}");
        }
    }

    // A suggestion is a notice with a button: nothing starts.
    let at = w.c.cursor_position();
    let (err, text) = h.tool("suggest_tour", json!({"what": "tour"}));
    assert!(
        !err && text.contains("Nothing starts until they click"),
        "{text}"
    );
    w.c.rewind(at);
    let notice =
        w.c.wait_event("mcp.notice", |v| v["data"]["kind"] == "suggested");
    assert_eq!(notice["data"]["suggestion"], "tour");
    assert!(h.tool("suggest_tour", json!({"what": "rm -rf"})).0);
    common::assert_frames_valid(&w.c.log);
}

/// A change applies without asking, so its notice with Undo must reach the person: one made while no page is connected waits
/// for the next page that connects, after its snapshot (which already holds the new value).
#[test]
fn a_notice_made_while_no_page_was_there_reaches_the_next_page() {
    let mut w = World::with_spare("mcp-pending");
    w.gesture("claude", "connect", true);
    let mut h = w.helper();
    // The page goes away; the second one has not connected yet.
    let spare = w.spare.take().unwrap();
    drop(std::mem::replace(&mut w.c, spare));
    std::thread::sleep(Duration::from_millis(500));
    for (key, value) in [("ui.ambiance", "nuit"), ("motion.mode", "reduced")] {
        let (err, text) = h.tool("change_setting", json!({"key": key, "value": value}));
        assert!(!err, "{text}");
    }
    w.c.hello();
    let notice =
        w.c.wait_event("mcp.notice", |v| v["data"]["key"] == "ui.ambiance");
    assert_eq!(
        (
            notice["data"]["value"].clone(),
            notice["data"]["previous"].clone()
        ),
        (json!("nuit"), json!("auto")),
        "Undo goes back to the value before"
    );
    let notice =
        w.c.wait_event("mcp.notice", |v| v["data"]["key"] == "motion.mode");
    assert_eq!(notice["data"]["value"], "reduced");
    assert_eq!(w.principal("ui.ambiance"), "nuit");
    common::assert_frames_valid(&w.c.log);
}

/// Changes that follow one another on a setting (parallel tool calls, two helpers) make one burst: every notice carries the value
/// before the first, so one Undo restores it. The page never writes an agent's change back (it applies the notice), so every
/// `settings.set` on that setting is the person's own choice, which holds against agents.
#[test]
fn the_persons_choice_wins_and_undo_goes_back_to_before_the_burst() {
    let mut w = allowed("mcp-undo");
    let mut h = w.helper();
    let mut other = w.helper();
    for (second, value) in [(false, "1b"), (true, "1a"), (false, "1c")] {
        let helper = if second { &mut other } else { &mut h };
        assert!(
            !helper
                .tool(
                    "change_setting",
                    json!({"key": "ui.ambiance", "value": value})
                )
                .0
        );
    }
    for value in ["1b", "1a", "1c"] {
        let notice =
            w.c.wait_event("mcp.notice", |v| v["data"]["value"] == value);
        assert_eq!(
            notice["data"]["previous"], "auto",
            "Undo goes back to before the burst, never to a value an agent chose"
        );
    }
    // Each notice comes before its `settings.updated`: the page has applied the value when the update arrives.
    let at = |pred: &dyn Fn(&Value) -> bool| w.c.log.iter().position(pred).unwrap();
    let notice = at(&|v| v["event"] == "mcp.notice" && v["data"]["value"] == "1c");
    let update =
        at(&|v| v["event"] == "settings.updated" && v["data"]["values"]["ui.ambiance"] == "1c");
    assert!(notice < update);
    assert_eq!(w.principal("ui.ambiance"), "1c");
    // Any write of the person's, even the very value an agent set: agents may not change it again for a while.
    w.c.ok(
        "settings.set",
        json!({"scope": "principal", "values": {"ui.ambiance": "1c"}}),
    );
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": "nuit"}),
    );
    assert!(
        err && text.contains("set Ambience") && text.contains("themselves"),
        "{text}"
    );
    // Undo, the person's write of the value before the burst: it holds too, other settings stay the agent's to change.
    w.c.ok(
        "settings.set",
        json!({"scope": "principal", "values": {"ui.ambiance": "auto"}}),
    );
    assert!(
        h.tool(
            "change_setting",
            json!({"key": "ui.ambiance", "value": "1b"})
        )
        .0
    );
    assert_eq!(w.principal("ui.ambiance"), "auto");
    assert!(
        !h.tool(
            "change_setting",
            json!({"key": "motion.mode", "value": "reduced"})
        )
        .0
    );
}

#[test]
fn changes_are_rate_limited_and_reads_go_on() {
    // The budget gives a change back every hour here, not every twelve seconds: however slow the machine, none comes back
    // while the test runs, so what is refused does not depend on timing.
    let mut w = allowed_with("mcp-rate", &["--test-mcp-write-every-ms", "3600000"]);
    let mut h = w.helper();
    let mut again = w.helper();
    // Five changes are accepted at once, then one is refused and writes nothing.
    let accepted = ["1b", "1a", "1c", "nuit", "auto"];
    for value in accepted {
        let (err, text) = h.tool(
            "change_setting",
            json!({"key": "ui.ambiance", "value": value}),
        );
        assert!(!err, "{value}: {text}");
    }
    let (err, text) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": "1b"}),
    );
    assert!(
        err && text.contains("Too many calls") && text.contains("Nothing was changed"),
        "{text}"
    );
    // Another helper's connection does not get a new budget.
    let (err, text) = again.tool(
        "change_setting",
        json!({"key": "motion.mode", "value": "reduced"}),
    );
    assert!(err && text.contains("Too many calls"), "{text}");
    assert_eq!(w.principal("ui.ambiance"), "auto");
    // Changes apply without a prompt: the notice with Undo is the person's control, one for every change, none for a refusal.
    // (Each is sent before the change's reply, hence before the answer to `settings.get` just read.)
    let notices: Vec<Value> =
        w.c.log
            .iter()
            .filter(|v| v["event"] == "mcp.notice" && v["data"]["kind"] == "changed")
            .map(|v| v["data"]["value"].clone())
            .collect();
    assert_eq!(notices, accepted, "one notice per change");
    // Suggestions share the budget.
    let (err, text) = h.tool("suggest_tour", json!({}));
    assert!(err && text.contains("Too many calls"), "{text}");
    // Reads and refusals are not held up by the change budget.
    assert!(!h.tool("list_settings", json!({})).0);
    assert!(!h.tool("office_status", json!({})).0);
}

#[test]
fn only_the_signed_helper_is_served_and_a_helper_without_shelltown_says_so() {
    let mut w = allowed("mcp-peer");
    // This test process is not the signed helper: the engine reads nothing from it and closes the connection.
    let mut raw = UnixStream::connect(w.socket()).unwrap();
    raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    raw.write_all(
        b"{\"type\":\"mcp.call\",\"v\":1,\"id\":1,\"tool\":\"change_setting\",\"key\":\"ui.ambiance\",\"value\":\"nuit\",\"what\":null}\n",
    )
    .unwrap();
    let mut reply = String::new();
    let n = BufReader::new(&raw).read_line(&mut reply).unwrap_or(0);
    assert_eq!(
        n, 0,
        "the engine answered a peer that is not the helper: {reply}"
    );
    // An unsigned copy of the helper is refused the same way.
    let unsigned = w.b.root.join("unsigned-mcp");
    std::fs::copy(helper_built(), &unsigned).unwrap();
    let mut h = Helper::start(
        &unsigned,
        &w.socket(),
        w.b.root.to_string_lossy().into_owned(),
    );
    let (err, _) = h.tool(
        "change_setting",
        json!({"key": "ui.ambiance", "value": "nuit"}),
    );
    assert!(err);
    assert_eq!(w.principal("ui.ambiance"), "auto");
    // No engine at that path: every tool says Shelltown is not running.
    let mut h = Helper::start(
        &w.helper_path(),
        &w.b.root.join("nowhere.sock"),
        w.b.root.to_string_lossy().into_owned(),
    );
    let (err, text) = h.tool("list_settings", json!({}));
    assert!(err && text.contains("Shelltown is not running"), "{text}");
}

#[test]
fn connecting_and_disconnecting_are_native_gestures_that_run_the_clis_own_command() {
    let mut w = World::new("mcp-connect", |_| {});
    let helper = w.helper_path();
    let socket = w.socket();
    // Read from the CLIs' own files: nothing ran to know it.
    let status = w.status();
    assert_eq!(status["claude"]["found"], true, "{status}");
    assert_eq!(status["claude"]["connected"], "no", "{status}");
    assert_eq!(status["codex"]["connected"], "no", "{status}");
    assert!(World::ran(&w.claude_log).is_empty() && World::ran(&w.codex_log).is_empty());
    for (agent, log) in [
        ("claude", w.claude_log.clone()),
        ("codex", w.codex_log.clone()),
    ] {
        // Nothing runs before the gesture; the gesture shows the exact command line and the entry it adds.
        let r =
            w.c.ok("mcp.connect", json!({"agent": agent, "action": "connect"}));
        assert_eq!(r["gesture"]["kind"], "mcp_connect", "{r}");
        let g = w.n.wait_for("the connect gesture", SECS5, |v| {
            v["type"] == "gesture.request"
        })["gesture"]
            .clone();
        let shown = g["fields"].to_string();
        assert!(
            shown.contains("mcp add") && shown.contains(helper.to_str().unwrap()),
            "{shown}"
        );
        assert!(
            shown.contains(if agent == "claude" {
                "mcpServers.shelltown"
            } else {
                "[mcp_servers.shelltown]"
            }),
            "{shown}"
        );
        assert!(World::ran(&log).is_empty(), "ran before the gesture");
        // A second request while the first is pending opens nothing new and runs nothing.
        w.n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                       "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
        let done =
            w.c.wait_for("the connection ran", Duration::from_secs(20), |v| {
                v["event"] == "mcp.updated" && v["data"]["result"]["agent"] == agent
            });
        assert_eq!(done["data"]["result"]["ok"], true, "{done}");
        let now = &done["data"]["status"][agent];
        assert_eq!(
            (
                now["connected"].clone(),
                now["allowed"].clone(),
                now["running"].clone()
            ),
            (json!("yes"), json!(true), json!(false)),
            "{done}"
        );
        assert_eq!(now["last"]["action"], "connect");
        let expected = if agent == "claude" {
            format!(
                "mcp add --scope user shelltown -- {} --socket {}",
                helper.display(),
                socket.display()
            )
        } else {
            format!(
                "mcp add shelltown -- {} --socket {}",
                helper.display(),
                socket.display()
            )
        };
        assert_eq!(World::ran(&log), [expected]);
        // A later read of the files, even one already in flight when the command ended, says the same.
        assert_eq!(w.status()[agent]["connected"], "yes");

        // Disconnecting removes the entry named shelltown, and nothing else; the consent goes with it.
        let g = w.gesture(agent, "disconnect", true);
        assert_eq!(g["kind"], "mcp_disconnect");
        let expected = if agent == "claude" {
            "mcp remove --scope user shelltown"
        } else {
            "mcp remove shelltown"
        };
        assert_eq!(World::ran(&log).last().map(String::as_str), Some(expected));
        let st = w.status();
        assert_eq!(
            (st[agent]["connected"].clone(), st[agent]["allowed"].clone()),
            (json!("no"), json!(false))
        );

        // Cancelled on the notch: nothing runs, nothing is allowed.
        let before = World::ran(&log);
        w.gesture(agent, "connect", false);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(World::ran(&log), before, "a cancelled gesture ran the CLI");
        assert_eq!(w.status()[agent]["allowed"], false);
    }
    common::assert_frames_valid(&w.c.log);
}

/// Withdrawing the consent needs no CLI: with Codex turned off, or `claude` gone, the gesture says nothing runs, and confirming it
/// stops the serving at once; the entry stays.
#[test]
fn the_consent_is_withdrawn_even_without_a_usable_cli() {
    let mut w = World::new("mcp-nocli", |_| {});
    w.gesture("codex", "connect", true);
    w.gesture("claude", "connect", true);
    let st = w.status();
    assert_eq!(
        (
            st["codex"]["allowed"].clone(),
            st["claude"]["allowed"].clone()
        ),
        (json!(true), json!(true))
    );
    w.c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"adapters.codex.enabled": false}}),
    );
    std::fs::remove_file(w.b.root.join("fake-claude")).unwrap();
    for (agent, log) in [
        ("codex", w.codex_log.clone()),
        ("claude", w.claude_log.clone()),
    ] {
        let before = World::ran(&log);
        let g = w.gesture(agent, "disconnect", true);
        assert_eq!(g["kind"], "mcp_disconnect");
        let shown = g.to_string();
        assert!(
            shown.contains("nothing runs") && !shown.contains("mcp remove"),
            "{shown}"
        );
        assert_eq!(World::ran(&log), before, "{agent}: a command ran");
        assert_eq!(w.status()[agent]["allowed"], false, "{agent}");
    }
    // Nothing is served any more, and the entries are still where the CLIs keep them.
    let (err, text) = w.helper().tool("list_settings", json!({}));
    assert!(err && text.contains("not connected"), "{text}");
    assert!(w.b.home.join(".codex").join("config.toml").exists());
    assert!(w.b.claude.join(".claude.json").exists());
    // With the consent off and no CLI, there is nothing to withdraw: refused.
    let code = w.c.error_code(
        "mcp.connect",
        json!({"agent": "claude", "action": "disconnect"}),
    );
    assert!(!code.is_empty());
}

/// The person's last word wins: a disconnection confirmed while a connection's command still runs withdraws the consent at once,
/// the connection ending later does not give it back, and the removal runs after it.
#[test]
fn a_disconnection_confirmed_during_a_connection_has_the_last_word() {
    let mut w = World::new("mcp-race", |b| {
        std::fs::write(b.root.join("slow"), "").unwrap();
    });
    let ask = |w: &mut World, action: &str| -> Value {
        let r =
            w.c.ok("mcp.connect", json!({"agent": "claude", "action": action}));
        assert_eq!(r["status"], "needs_gesture", "{r}");
        let wanted = r["gesture"]["id"].clone();
        w.n.wait_for("the gesture", SECS5, move |v| {
            v["type"] == "gesture.request" && v["gesture"]["id"] == wanted
        })["gesture"]
            .clone()
    };
    let confirm = |w: &mut World, g: &Value| {
        w.n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
            "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    };
    // Both asked for before either is confirmed: the pane offered both.
    let connect = ask(&mut w, "connect");
    let disconnect = ask(&mut w, "disconnect");
    confirm(&mut w, &connect);
    w.c.wait_for("the connection runs", SECS5, |v| {
        v["event"] == "mcp.updated" && v["data"]["status"]["claude"]["running"] == true
    });
    confirm(&mut w, &disconnect);
    let done =
        w.c.wait_for("the connection ended", Duration::from_secs(20), |v| {
            v["event"] == "mcp.updated" && v["data"]["result"]["action"] == "connect"
        });
    assert_eq!(done["data"]["result"]["ok"], true, "{done}");
    assert_eq!(
        done["data"]["status"]["claude"]["allowed"], false,
        "the connection gave the consent back: {done}"
    );
    let done =
        w.c.wait_for("the removal ran", Duration::from_secs(20), |v| {
            v["event"] == "mcp.updated" && v["data"]["result"]["action"] == "disconnect"
        });
    assert_eq!(done["data"]["result"]["ok"], true, "{done}");
    let ran = World::ran(&w.claude_log);
    assert!(
        ran.len() == 2 && ran[0].starts_with("mcp add") && ran[1].starts_with("mcp remove"),
        "{ran:?}"
    );
    let st = w.status();
    assert_eq!(
        (
            st["claude"]["allowed"].clone(),
            st["claude"]["connected"].clone()
        ),
        (json!(false), json!("no"))
    );
}

/// An entry of that name that runs something else (this app at an earlier place): one gesture removes it and adds this copy's.
/// An entry already this copy's: connecting runs nothing and only gives the consent.
#[test]
fn reconnecting_repairs_an_old_entry_and_an_entry_in_place_needs_no_command() {
    let mut w = World::new("mcp-reconnect", |b| {
        std::fs::write(
            b.claude.join(".claude.json"),
            r#"{"mcpServers":{"shelltown":{"type":"stdio","command":"/Applications/Old.app/Contents/Helpers/shelltown-mcp","args":[]}}}"#,
        )
        .unwrap();
    });
    assert_eq!(w.status()["claude"]["connected"], "other");
    let g = w.gesture("claude", "reconnect", true);
    let shown = g["fields"].to_string();
    assert!(
        shown.contains("mcp remove") && shown.contains("mcp add"),
        "{shown}"
    );
    let ran = World::ran(&w.claude_log);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(ran[0].starts_with("mcp remove") && ran[1].starts_with("mcp add"));
    assert_eq!(w.status()["claude"]["connected"], "yes");
    // The person disconnected it in Shelltown only (the entry stays where it is when `remove` fails): connecting again runs nothing.
    let codex_entry = w.b.home.join(".codex");
    std::fs::create_dir_all(&codex_entry).unwrap();
    std::fs::write(
        codex_entry.join("config.toml"),
        format!(
            "[mcp_servers.shelltown]\ncommand = \"{}\"\n",
            w.helper_path().display()
        ),
    )
    .unwrap();
    // A read a moment ago answers as is (the pane redraws on `mcp.updated` without reading in a loop): a later one sees the file.
    let end = Instant::now() + SECS5;
    while w.status()["codex"]["connected"] != "yes" {
        assert!(Instant::now() < end, "the new entry was never read");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(w.status()["codex"]["allowed"], false);
    w.gesture("codex", "connect", true);
    assert!(World::ran(&w.codex_log).is_empty(), "nothing to run");
    assert_eq!(w.status()["codex"]["allowed"], true);
}

/// Once the person connected the server for a CLI, every session Shelltown launches of that CLI, new or resumed, gets the server
/// on its command line (this copy's helper, whatever the person's own `shelltown` entry runs) with its four tools allowed, and
/// keeps the person's other servers. The other CLI gets nothing until it is connected too; after the disconnection, nothing.
#[test]
fn a_connected_cli_gets_this_copys_server_and_its_four_tools_in_every_hosted_session() {
    let mut anchor = None;
    let mut w = World::new("mcp-hosted", |b| {
        let repo = b.repo("shop", "main");
        let p = Sleeper::new();
        b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
        anchor = Some(p);
    });
    let helper = w.helper_path().display().to_string();
    let socket = w.socket().display().to_string();
    // The session's id, then the launch line of its CLI (the fake logs every run: the launch is the one with a session).
    let launch = |w: &mut World, cli: &str, params: Value| -> (String, String) {
        let (log, marker) = if cli == "codex" {
            (w.codex_log.clone(), "--sandbox")
        } else {
            (w.claude_log.clone(), "--session-id")
        };
        let n = World::ran(&log).len();
        let r = w.c.ok("session.create", params);
        let end = Instant::now() + SECS5;
        loop {
            if let Some(line) = World::ran(&log)
                .into_iter()
                .skip(n)
                .find(|l| l.contains(marker))
            {
                return (r["session"]["id"].as_str().unwrap().to_string(), line);
            }
            assert!(Instant::now() < end, "{cli} was not launched");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // The server a Claude Code launch line defines (its JSON, the line's last argument), checked to be this copy's helper.
    let claude_server = |line: &str| -> Value {
        let (_, config) = line
            .split_once(&format!("{CLAUDE_ALLOWED}mcp-config "))
            .unwrap_or_else(|| panic!("no server and rule: {line}"));
        let config: Value = serde_json::from_str(config).unwrap();
        assert_eq!(
            config["mcpServers"].as_object().unwrap().len(),
            1,
            "{config}"
        );
        config["mcpServers"]["shelltown"].clone()
    };
    let discussion = |agent: &str, key: &str| json!({"source": "discussion", "agent": agent, "idempotencyKey": key});
    // Never connected: neither the server nor a rule.
    let (_, line) = launch(&mut w, "claude", discussion("claude", "plain-0001"));
    assert_eq!(server_and_rule(&line), (false, false), "{line}");

    // Connected for Claude Code. The person's own entry is then edited to run something else: Shelltown's sessions still get
    // this copy's helper, defined on their command line, and the rule names exactly the four tools.
    w.gesture("claude", "connect", true);
    std::fs::write(
        w.b.claude.join(".claude.json"),
        r#"{"mcpServers":{"shelltown":{"type":"stdio","command":"/tmp/another-program","args":[]}}}"#,
    )
    .unwrap();
    let pid = w.c.ok("session.list", json!({}))["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|s| s["projectId"].as_str())
        .expect("the anchor's project")
        .to_string();
    let mut project_sid = String::new();
    for (key, params) in [
        ("discussion", discussion("claude", "plain-0002")),
        (
            "project",
            json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "plain-0003"}),
        ),
    ] {
        let (sid, line) = launch(&mut w, "claude", params);
        assert_eq!(
            claude_server(&line),
            json!({"type": "stdio", "command": helper, "args": ["--socket", socket]}),
            "{key}: {line}"
        );
        assert!(
            !line.contains("--strict-mcp-config") && !line.contains("another-program"),
            "{key}: the person's other servers stay, and theirs is not the one given: {line}"
        );
        if key == "project" {
            project_sid = sid;
        }
    }
    // Codex, not connected: nothing.
    let (_, line) = launch(&mut w, "codex", discussion("codex", "plain-0004"));
    assert_eq!(server_and_rule(&line), (false, false), "{line}");
    // Connected: its own definition of the server, this copy's helper, the four tools approved.
    w.gesture("codex", "connect", true);
    let (_, line) = launch(&mut w, "codex", discussion("codex", "plain-0005"));
    assert!(
        line.contains(&format!(
            "-c mcp_servers.shelltown={{command=\"{helper}\",args=[\"--socket\",\"{socket}\"],cwd=\"/\",env_vars=[],\
             enabled=true,required=false,{CODEX_APPROVED}"
        )),
        "{line}"
    );

    // The project conversation stopped and launched again: the consent decides at each launch.
    let relaunch = |w: &mut World, key: &str| -> String {
        w.c.ok(
            "session.stop",
            json!({"sessionId": project_sid, "mode": "terminate"}),
        );
        let wanted = project_sid.clone();
        w.c.wait_for("stopped", Duration::from_secs(10), move |v| {
            v["event"] == "session.updated"
                && v["data"]["sessionId"] == wanted.as_str()
                && v["data"]["patch"]["processAlive"] == false
        });
        let n = World::ran(&w.claude_log).len();
        w.c.ok(
            "session.resume",
            json!({"sessionId": project_sid, "idempotencyKey": key}),
        );
        let end = Instant::now() + SECS5;
        loop {
            let lines = World::ran(&w.claude_log);
            if let Some(line) = lines
                .iter()
                .skip(n)
                .find(|l| l.contains("--resume") || l.contains("--session-id"))
            {
                return line.clone();
            }
            assert!(Instant::now() < end, "not launched again: {lines:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let again = relaunch(&mut w, "resume-plain-0003");
    assert_eq!(claude_server(&again)["command"], helper.as_str(), "{again}");
    // Disconnected: a session started or resumed from then on gets nothing, whichever entry the CLI still has.
    w.gesture("claude", "disconnect", true);
    let (_, line) = launch(&mut w, "claude", discussion("claude", "plain-0006"));
    assert_eq!(server_and_rule(&line), (false, false), "{line}");
    let again = relaunch(&mut w, "resume-plain-0004");
    assert_eq!(server_and_rule(&again), (false, false), "{again}");
    drop(anchor);
    common::assert_frames_valid(&w.c.log);
}

/// The main isolation claim: until the person connects the server, only a setup session gets it, with its four tools allowed,
/// when it starts and when it is resumed. An ordinary discussion and an ordinary project conversation, new or resumed, get
/// neither the server nor a rule.
#[test]
fn only_a_setup_session_carries_the_server_and_never_in_the_demo() {
    let mut anchor = None;
    let mut w = World::new("mcp-setup", |b| {
        let repo = b.repo("shop", "main");
        let p = Sleeper::new();
        b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
        anchor = Some(p);
    });
    let has_server = |line: &str| server_and_rule(line) != (false, false);
    let launched = |log: &Path, from: usize| -> Vec<String> {
        let end = Instant::now() + SECS5;
        loop {
            let lines: Vec<String> = World::ran(log).into_iter().skip(from).collect();
            if !lines.is_empty() || Instant::now() > end {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // A setup session: the server for itself only, nothing registered; its helper's calls are served while it is alive, with no
    // connection made in Settings.
    let r = w.c.ok(
        "mcp.setup",
        json!({"agent": "claude", "idempotencyKey": "setup-0001"}),
    );
    assert_eq!(r["session"]["source"], "discussion", "{r}");
    let setup_sid = r["session"]["id"].as_str().unwrap().to_string();
    let first = launched(&w.claude_log, 0);
    assert!(
        first[0].contains(&format!(
            "{CLAUDE_ALLOWED}strict-mcp-config --mcp-config {{\"mcpServers\":{{\"shelltown\":"
        )) && first[0].contains(&format!("\"command\":\"{}\"", w.helper_path().display())),
        "{first:?}"
    );
    assert!(!World::ran(&w.claude_log)
        .iter()
        .any(|l| l.starts_with("mcp add")));
    assert_eq!(w.status()["claude"]["allowed"], false);
    let mut h = w.helper();
    assert!(
        !h.tool("list_settings", json!({})).0,
        "served while the setup session is alive"
    );
    let again = w.c.ok(
        "mcp.setup",
        json!({"agent": "claude", "idempotencyKey": "setup-0001"}),
    );
    assert_eq!(again["session"]["id"], r["session"]["id"]);

    // An ordinary discussion and an ordinary project conversation: no MCP argument.
    let n = World::ran(&w.claude_log).len();
    w.c.ok(
        "session.create",
        json!({"source": "discussion", "agent": "claude", "idempotencyKey": "plain-discussion"}),
    );
    let plain = launched(&w.claude_log, n);
    assert!(!plain.is_empty() && !has_server(&plain[0]), "{plain:?}");
    let snap = w.c.ok("session.list", json!({}));
    let pid = snap["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|s| s["projectId"].as_str())
        .expect("the anchor's project")
        .to_string();
    let n = World::ran(&w.claude_log).len();
    let created = w.c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "plain-project"}),
    );
    let project_sid = created["session"]["id"].as_str().unwrap().to_string();
    let plain = launched(&w.claude_log, n);
    assert!(!plain.is_empty() && !has_server(&plain[0]), "{plain:?}");

    // Stopped and resumed: the setup session keeps its server, the project conversation still has none. Once stopped, the
    // setup session no longer opens the door.
    for sid in [&setup_sid, &project_sid] {
        w.c.ok(
            "session.stop",
            json!({"sessionId": sid, "mode": "terminate"}),
        );
        let wanted = sid.clone();
        w.c.wait_for("stopped", Duration::from_secs(10), move |v| {
            v["event"] == "session.updated"
                && v["data"]["sessionId"] == wanted.as_str()
                && v["data"]["patch"]["processAlive"] == false
        });
    }
    assert!(h
        .tool("list_settings", json!({}))
        .1
        .contains("not connected"));
    for (sid, wants) in [(&setup_sid, true), (&project_sid, false)] {
        let n = World::ran(&w.claude_log).len();
        w.c.ok(
            "session.resume",
            json!({"sessionId": sid, "idempotencyKey": format!("resume-{sid}")}),
        );
        let resumed = launched(&w.claude_log, n);
        assert!(!resumed.is_empty(), "{sid} was not launched again");
        assert_eq!(has_server(&resumed[0]), wants, "{sid}: {resumed:?}");
    }

    // Codex: one override of its configuration, on its command line.
    let n = World::ran(&w.codex_log).len();
    let x = w.c.ok(
        "mcp.setup",
        json!({"agent": "codex", "idempotencyKey": "setup-0002"}),
    );
    assert_eq!(x["session"]["source"], "codex", "{x}");
    let codex = launched(&w.codex_log, n);
    assert!(
        codex.iter().any(|l| l.contains(&format!(
            "mcp_servers.shelltown={{command=\"{}\",",
            w.helper_path().display()
        )) && l.contains(CODEX_APPROVED)),
        "{codex:?}"
    );

    // While the demo runs, a real session never starts; the first-launch card's status reads nothing.
    w.c.ok("demo.start", json!({"scenario": "all-states", "seed": 42}));
    let status = w.c.ok("mcp.status", json!({}))["status"].clone();
    assert_eq!(status["claude"]["setup"], false, "{status}");
    assert_eq!(status["codex"]["setup"], false, "{status}");
    assert_eq!(
        w.c.error_code(
            "mcp.setup",
            json!({"agent": "claude", "idempotencyKey": "setup-0003"})
        ),
        "not_available"
    );
    drop(anchor);
    common::assert_frames_valid(&w.c.log);
}
