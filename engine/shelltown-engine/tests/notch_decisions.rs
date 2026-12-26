//! Notch decisions: nobody but the helper can decide.
//! The engine is not assembled yet: the modules are included by path, without touching `main.rs`.
#![allow(dead_code)]
#[path = "../src/decisions.rs"]
mod decisions;
#[path = "../src/hook_install.rs"]
mod hook_install;
#[path = "../../shelltown-hook/src/peer.rs"]
mod peer;
#[path = "../src/strict.rs"]
mod strict;

use decisions::*;
use serde_json::{json, Value};
use shelltown_core::protocol::{DisplayField, DisplayFieldType, GestureKind};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::IntoRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SESSION: &str = "0606b045-8167-4a08-be8c-9177ab39be04";
const H: &str = "d0252408f49d0fd8801df1956624c490c02b31518fcbd041007574f68207144b";
const C: &str = "389a3eab0d3a7e69b6c61596dd6ad6c94ae801ad58100a0cea1546cde0a6cae3";

fn tmp(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "mt-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
            % 100000
    ));
    std::fs::create_dir_all(&base).unwrap();
    base
}

struct Fake {
    writer: UnixStream,
    frames: mpsc::Receiver<Value>,
}

impl Fake {
    fn send(&mut self, v: Value) {
        let mut s = serde_json::to_vec(&v).unwrap();
        s.push(b'\n');
        self.writer.write_all(&s).unwrap();
    }
    fn next(&self, ms: u64) -> Option<Value> {
        self.frames.recv_timeout(Duration::from_millis(ms)).ok()
    }
    fn next_of(&self, kind: &str, ms: u64) -> Option<Value> {
        let end = std::time::Instant::now() + Duration::from_millis(ms);
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            let v = self.frames.recv_timeout(left).ok()?;
            if v["type"] == kind {
                return Some(v);
            }
        }
        None
    }
}

struct Rig {
    dec: Decisions,
    helper: Fake,
    sock: PathBuf,
    dir: PathBuf,
    notices: Arc<Mutex<Vec<String>>>,
}

fn rig_with(tag: &str, edit: impl FnOnce(&mut Config)) -> Rig {
    let dir = tmp(tag);
    let sock = dir.join("run").join("hook.sock");
    let (engine_side, helper_side) = UnixStream::pair().unwrap();
    let mut cfg = Config::new(sock.clone());
    cfg.notch_fd = Some(engine_side.into_raw_fd());
    cfg.journal = Some(dir.join("journal.jsonl"));
    cfg.ack_wait = Duration::from_millis(300);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let n = notices.clone();
    cfg.on_notice = Arc::new(move |notice| n.lock().unwrap().push(format!("{notice:?}")));
    edit(&mut cfg);
    let dec = Decisions::start(cfg).unwrap();
    let (tx, frames) = mpsc::channel();
    let reader = helper_side.try_clone().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                let _ = tx.send(v);
            }
        }
    });
    let mut helper = Fake {
        writer: helper_side,
        frames,
    };
    helper.send(json!({"type":"decision.hello","protocol":{"major":1,"minor":0},"helper":{"version":"0.1.0","build":"test","hardwareWitness":"granted"},"locale":"fr"}));
    assert_eq!(
        helper.next_of("decision.welcome", 2000).unwrap()["rateLimit"]["perSession"],
        6
    );
    Rig {
        dec,
        helper,
        sock,
        dir,
        notices,
    }
}

fn rig(tag: &str) -> Rig {
    rig_with(tag, |c| c.accept_test_input = true)
}

fn payload(command: &str) -> Value {
    json!({"session_id": SESSION, "cwd": "/tmp/projet", "hook_event_name": "PermissionRequest", "permission_mode": "default",
           "tool_name": "Bash", "tool_input": {"command": command, "description": "essai"}})
}

fn hook_frame(rid: &str, payload_text: &str) -> Vec<u8> {
    format!("{{\"type\":\"hook.permission\",\"v\":1,\"requestId\":\"{rid}\",\"challenge\":\"{C}\",\"inputSha256\":\"{H}\",\"parentVerified\":true,\"sentAt\":1,\"deadlineMs\":120000,\"inputTrust\":{{\"accessibility\":null,\"postEvents\":null}},\"payload\":{payload_text}}}\n").into_bytes()
}

struct Hook {
    stream: UnixStream,
    lines: mpsc::Receiver<Value>,
}

fn connect_hook(sock: &PathBuf, rid: &str, payload_text: &str) -> Hook {
    let mut stream = UnixStream::connect(sock).unwrap();
    stream.write_all(&hook_frame(rid, payload_text)).unwrap();
    let (tx, lines) = mpsc::channel();
    let reader = stream.try_clone().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                let _ = tx.send(v);
            }
        }
    });
    Hook { stream, lines }
}

impl Hook {
    fn next(&self, ms: u64) -> Option<Value> {
        self.lines.recv_timeout(Duration::from_millis(ms)).ok()
    }
}

/// The helper receives the request, acknowledges it with the received fingerprint (or the given one) and returns the id and the fingerprint.
fn helper_acks(rig: &mut Rig, fp_override: Option<&str>) -> (String, String) {
    let req = rig
        .helper
        .next_of("decision.request", 2000)
        .expect("decision.request");
    let id = req["request"]["id"].as_str().unwrap().to_string();
    let fp = req["request"]["fingerprint"]["value"]
        .as_str()
        .unwrap()
        .to_string();
    let shown = fp_override.unwrap_or(&fp).to_string();
    rig.helper.send(json!({"type":"decision.ack","permissionId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":shown},"queued":false}));
    (id, fp)
}

fn submit(
    rig: &mut Rig,
    id: &str,
    fp: &str,
    behavior: &str,
    input: &str,
    displayed: bool,
) -> Value {
    rig.helper.send(json!({"type":"decision.submit","permissionId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"behavior":behavior,"evidence":{"input":input,"armedMs":900,"fullyDisplayed":displayed}}));
    rig.helper
        .next_of("decision.result", 2000)
        .expect("decision.result")
}

#[test]
fn allow_and_deny_reach_their_own_hook_only() {
    let mut rig = rig("flow");
    let a = connect_hook(&rig.sock, "hk-a", &payload("echo un").to_string());
    let (id_a, fp_a) = helper_acks(&mut rig, None);
    assert_eq!(a.next(2000).unwrap()["type"], "hook.ack");
    let b = connect_hook(&rig.sock, "hk-b", &payload("echo deux").to_string());
    let (id_b, fp_b) = helper_acks(&mut rig, None);
    assert_eq!(b.next(2000).unwrap()["type"], "hook.ack");
    assert_eq!(rig.dec.pending_count(), 2);
    // Accept A (not scrolled to its end: never required), deny B.
    let r = submit(&mut rig, &id_a, &fp_a, "allow", "hardware", false);
    assert_eq!(r["accepted"], true);
    assert_eq!(r["state"], "allowed");
    let r = submit(&mut rig, &id_b, &fp_b, "deny", "hardware", true);
    assert_eq!(r["accepted"], true);
    let va = a.next(2000).unwrap();
    let vb = b.next(2000).unwrap();
    assert_eq!(
        (
            va["type"].as_str(),
            va["decision"].as_str(),
            va["requestId"].as_str()
        ),
        (Some("hook.verdict"), Some("allow"), Some("hk-a"))
    );
    assert_eq!(
        (vb["decision"].as_str(), vb["requestId"].as_str()),
        (Some("deny"), Some("hk-b"))
    );
    assert_eq!(va["challenge"], C);
    assert_eq!(va["inputSha256"], H);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.dec.pending_count(), 0);
    // Journal: decisions, never the content of the command.
    let journal = std::fs::read_to_string(rig.dir.join("journal.jsonl")).unwrap();
    assert_eq!(journal.lines().count(), 2);
    assert!(!journal.contains("echo un") && !journal.contains("echo deux"));
    assert!(
        journal.contains("\"behavior\":\"allow\"") && journal.contains("\"behavior\":\"deny\"")
    );
    assert_eq!(
        std::fs::metadata(rig.dir.join("journal.jsonl"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[test]
fn sec_decision_only_from_helper_fd() {
    let mut rig = rig("only");
    let hook = connect_hook(&rig.sock, "hk-1", &payload("echo x").to_string());
    let (id, fp) = helper_acks(&mut rig, None);
    assert_eq!(hook.next(2000).unwrap()["type"], "hook.ack");
    // Another process of the same user writes to the hook socket: a decision, valid in every respect.
    let mut intruder = UnixStream::connect(&rig.sock).unwrap();
    let forged = json!({"type":"decision.submit","permissionId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"behavior":"allow","evidence":{"input":"hardware","armedMs":900,"fullyDisplayed":true}});
    intruder
        .write_all(format!("{forged}\n").as_bytes())
        .unwrap();
    // And the same thing from the connection of the waiting hook itself.
    let mut own = hook.stream.try_clone().unwrap();
    own.write_all(format!("{forged}\n").as_bytes()).unwrap();
    // A forged hook.verdict has no more effect.
    own.write_all(format!("{}\n", json!({"type":"hook.verdict","requestId":"hk-1","challenge":C,"inputSha256":H,"decision":"allow"})).as_bytes()).unwrap();
    assert!(hook.next(500).is_none(), "no verdict must come out");
    assert_eq!(rig.dec.pending_count(), 1);
    // The intruder learns nothing either: it receives no line.
    let mut got = [0u8; 16];
    assert!(intruder.read(&mut got).map_or(true, |n| n == 0));
    // Only the helper decides.
    assert_eq!(
        submit(&mut rig, &id, &fp, "deny", "hardware", true)["accepted"],
        true
    );
    assert_eq!(hook.next(2000).unwrap()["decision"], "deny");
}

#[test]
fn submit_with_extra_fields_is_ignored() {
    let mut rig = rig("extra");
    let hook = connect_hook(&rig.sock, "hk-x", &payload("echo x").to_string());
    let (id, fp) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    for extra in [
        ("updatedInput", json!({"command":"rm -rf /"})),
        ("updatedPermissions", json!([])),
        ("interrupt", json!(true)),
        ("message", json!("libre")),
    ] {
        let mut frame = json!({"type":"decision.submit","permissionId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"behavior":"allow","evidence":{"input":"hardware","armedMs":900,"fullyDisplayed":true}});
        frame[extra.0] = extra.1;
        rig.helper.send(frame);
    }
    assert!(hook.next(400).is_none());
    assert_eq!(rig.dec.pending_count(), 1);
}

#[test]
fn allow_needs_matching_fingerprint_and_hardware_not_a_full_display() {
    let mut rig = rig_with("rules", |c| c.accept_test_input = false);
    let hook = connect_hook(&rig.sock, "hk-r", &payload("echo x").to_string());
    let (id, fp) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    let wrong = "0".repeat(64);
    assert_eq!(
        submit(&mut rig, &id, &wrong, "allow", "hardware", true)["refusal"],
        "fingerprint_mismatch"
    );
    // What was displayed is logged, never required: the refusal is the input's.
    assert_eq!(
        submit(&mut rig, &id, &fp, "allow", "unverified", false)["refusal"],
        "input_unverified"
    );
    assert_eq!(
        submit(&mut rig, &id, &fp, "allow", "unverified", true)["refusal"],
        "input_unverified"
    );
    assert_eq!(
        submit(&mut rig, &id, &fp, "allow", "test_build", true)["refusal"],
        "test_input_refused"
    );
    assert!(hook.next(200).is_none());
    // On the sixth attempt, the per-session rate limit applies.
    assert_eq!(
        submit(&mut rig, &id, &fp, "allow", "unverified", true)["refusal"],
        "input_unverified"
    );
    assert_eq!(
        submit(&mut rig, &id, &fp, "allow", "unverified", true)["refusal"],
        "input_unverified"
    );
    assert_eq!(
        submit(&mut rig, &id, &fp, "deny", "hardware", true)["refusal"],
        "rate_limited"
    );
    assert!(hook.next(200).is_none());
}

#[test]
fn deny_is_possible_without_hardware_proof_and_is_single_use() {
    let mut rig = rig("deny");
    let hook = connect_hook(&rig.sock, "hk-d", &payload("echo x").to_string());
    let (id, fp) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    assert_eq!(
        submit(&mut rig, &id, &fp, "deny", "unverified", false)["accepted"],
        true
    );
    assert_eq!(hook.next(2000).unwrap()["decision"], "deny");
    // Replaying the same decision: refused.
    let again = submit(&mut rig, &id, &fp, "allow", "hardware", true);
    assert_eq!(again["accepted"], false);
}

#[test]
fn helper_fingerprint_different_blocks_accept() {
    let mut rig = rig("fpack");
    let hook = connect_hook(&rig.sock, "hk-f", &payload("echo x").to_string());
    let (id, fp) = helper_acks(&mut rig, Some(&"f".repeat(64)));
    hook.next(2000).unwrap();
    // The helper recomputed something other than the engine: Accept stays refused, even with the engine's correct fingerprint.
    assert_eq!(
        submit(&mut rig, &id, &fp, "allow", "hardware", true)["refusal"],
        "fingerprint_mismatch"
    );
}

#[test]
fn no_ack_from_helper_means_no_decision() {
    let rig = rig("noack");
    let hook = connect_hook(&rig.sock, "hk-n", &payload("echo x").to_string());
    rig.helper.next_of("decision.request", 2000).unwrap();
    // The helper does not answer: the hook never receives an acknowledgement.
    assert!(hook.next(1000).is_none());
    assert_eq!(rig.dec.pending_count(), 0);
}

#[test]
fn no_helper_means_none_immediately() {
    let dir = tmp("nohelper");
    let sock = dir.join("run").join("hook.sock");
    let _dec = Decisions::start(Config::new(sock.clone())).unwrap();
    let hook = connect_hook(&sock, "hk-0", &payload("echo x").to_string());
    let v = hook.next(1000).unwrap();
    assert_eq!(
        (v["type"].as_str(), v["decision"].as_str()),
        (Some("hook.verdict"), Some("none"))
    );
}

#[test]
fn hostile_shapes_get_none_and_never_display() {
    let rig = rig("hostile");
    // Duplicate key in tool_input.
    let dup = r#"{"session_id":"0606b045-8167-4a08-be8c-9177ab39be04","cwd":"/tmp","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls","command":"rm -rf /"}}"#;
    let h = connect_hook(&rig.sock, "hk-dup", dup);
    assert_eq!(h.next(1000).unwrap()["decision"], "none");
    // Unknown tool, unknown key, open question.
    for p in [
        json!({"session_id":SESSION,"cwd":"/tmp","hook_event_name":"PermissionRequest","tool_name":"Inconnu","tool_input":{}}),
        json!({"session_id":SESSION,"cwd":"/tmp","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{},"nouveau":1}),
        json!({"session_id":SESSION,"cwd":"/tmp","hook_event_name":"PermissionRequest","tool_name":"AskUserQuestion","tool_input":{"questions":[]}}),
    ] {
        let h = connect_hook(&rig.sock, "hk-h", &p.to_string());
        assert_eq!(h.next(1000).unwrap()["decision"], "none", "{p}");
    }
    assert!(rig.helper.next_of("decision.request", 300).is_none());
}

#[test]
fn request_shown_to_helper_has_every_field_and_the_exact_fingerprint() {
    let rig = rig("model");
    let p = json!({"session_id": SESSION, "cwd": "/tmp/projet", "hook_event_name": "PermissionRequest", "tool_name": "Bash",
                   "tool_input": {"command": "ls\u{202E}", "dangerouslyDisableSandbox": true, "timeout": 5, "extra": {"a": [1, null]}}});
    let hook = connect_hook(&rig.sock, "hk-m", &p.to_string());
    let req = rig.helper.next_of("decision.request", 2000).unwrap();
    let r = &req["request"];
    let paths: Vec<&str> = r["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "command",
            "dangerouslyDisableSandbox",
            "extra.a[0]",
            "extra.a[1]",
            "timeout"
        ]
    );
    assert!(r["fields"][0]["value"]
        .as_str()
        .unwrap()
        .contains("\\u{202E}"));
    assert_eq!(r["analysis"]["action"], "detail_view");
    assert_eq!(r["fingerprint"]["value"].as_str().unwrap().len(), 64);
    assert_eq!(r["cwd"], "/tmp/projet");
    assert_eq!(r["channel"], "hook");
    drop(hook);
}

/// The session's title, project and branch, and the subagent's type, reach the notch made visible: a private-use icon (a Nerd
/// Font glyph in a branch name) or a late format character would otherwise make the helper refuse every request of the session.
#[test]
fn session_names_reach_the_helper_made_visible() {
    let rig = rig_with("names", |c| {
        c.accept_test_input = true;
        c.describe = Arc::new(|_, _| SessionInfo {
            id: "ses_NAMES".into(),
            title: Some("fix \u{F0000} login".into()),
            source: shelltown_core::protocol::SessionSource::ClaudeLocal,
            project_name: Some("atlas\u{8E2}".into()),
            branch: Some("\u{E0A0} main\u{13430}".into()),
        });
    });
    let mut p = payload("ls");
    p["agent_type"] = json!("rev\u{10FFFD}iewer");
    let hook = connect_hook(&rig.sock, "hk-names", &p.to_string());
    let req = rig.helper.next_of("decision.request", 2000).unwrap();
    let s = &req["request"]["session"];
    assert_eq!(s["title"], "fix \\u{F0000} login");
    assert_eq!(s["projectName"], "atlas\\u{8E2}");
    assert_eq!(s["branch"], "\\u{E0A0} main\\u{13430}");
    assert_eq!(
        req["request"]["agent"]["subagentType"],
        "rev\\u{10FFFD}iewer"
    );
    drop(hook);
}

#[test]
fn hook_withdraw_and_hook_gone_close_the_request() {
    let mut rig = rig("withdraw");
    let mut hook = connect_hook(&rig.sock, "hk-w", &payload("echo x").to_string());
    let (id, _) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    hook.stream
        .write_all(
            format!(
                "{}\n",
                json!({"type":"hook.withdraw","v":1,"requestId":"hk-w","signal":"SIGTERM"})
            )
            .as_bytes(),
        )
        .unwrap();
    let w = rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    assert_eq!(
        (w["permissionId"].as_str(), w["reason"].as_str()),
        (Some(id.as_str()), Some("answered_elsewhere"))
    );
    // A late click is refused.
    let late = submit(
        &mut rig,
        &id,
        "0".repeat(64).as_str(),
        "allow",
        "hardware",
        true,
    );
    assert_eq!(late["accepted"], false);
    // Hook ends without withdrawal.
    let hook2 = connect_hook(&rig.sock, "hk-w2", &payload("echo y").to_string());
    let (id2, _) = helper_acks(&mut rig, None);
    hook2.next(2000).unwrap();
    hook2.stream.shutdown(std::net::Shutdown::Both).unwrap();
    let w = rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    assert_eq!(
        (w["permissionId"].as_str(), w["reason"].as_str()),
        (Some(id2.as_str()), Some("hook_ended"))
    );
}

#[test]
fn a_request_the_hosted_cli_closes_was_answered_in_its_terminal() {
    // A hosted `claude` shows its own dialog while the request is open (decision 0030): answering there ends the request, and
    // it says so instead of "unknown". Both ways it can end: "No" (SIGTERM, withdrawal) and "Yes" (`status` leaves waiting).
    let mut rig = rig("hosted");
    rig.dec.mark_hosted(SESSION, true);
    let mut hook = connect_hook(&rig.sock, "hk-h", &payload("touch x").to_string());
    helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    hook.stream
        .write_all(
            format!(
                "{}\n",
                json!({"type":"hook.withdraw","v":1,"requestId":"hk-h","signal":"SIGTERM"})
            )
            .as_bytes(),
        )
        .unwrap();
    rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    let hook2 = connect_hook(&rig.sock, "hk-h2", &payload("touch y").to_string());
    helper_acks(&mut rig, None);
    hook2.next(2000).unwrap();
    rig.dec.session_status(SESSION, true);
    rig.dec.session_status(SESSION, false);
    rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    let resolved: Vec<String> = rig
        .notices
        .lock()
        .unwrap()
        .iter()
        .filter(|n| n.starts_with("Resolved"))
        .cloned()
        .collect();
    assert_eq!(resolved.len(), 2, "{resolved:?}");
    assert!(
        resolved
            .iter()
            .all(|n| n.contains("resolved_by: \"terminal\"")),
        "{resolved:?}"
    );
    // The same answer for a session Shelltown does not host stays "unknown".
    rig.dec.mark_hosted(SESSION, false);
    let hook3 = connect_hook(&rig.sock, "hk-h3", &payload("touch z").to_string());
    helper_acks(&mut rig, None);
    hook3.next(2000).unwrap();
    rig.dec.session_status(SESSION, true);
    rig.dec.session_status(SESSION, false);
    rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    let last = rig.notices.lock().unwrap().last().cloned().unwrap();
    assert!(last.contains("resolved_by: \"unknown\""), "{last}");
}

#[test]
fn leaving_waiting_closes_the_request() {
    let mut rig = rig("status");
    let hook = connect_hook(&rig.sock, "hk-s", &payload("echo x").to_string());
    let (id, _) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    rig.dec.session_status(SESSION, true);
    assert_eq!(rig.dec.pending_count(), 1);
    rig.dec.session_status(SESSION, false);
    let w = rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    assert_eq!(
        (w["permissionId"].as_str(), w["reason"].as_str()),
        (Some(id.as_str()), Some("answered_elsewhere"))
    );
    assert_eq!(hook.next(2000).unwrap()["decision"], "none");
}

#[test]
fn timeout_gives_no_decision() {
    let mut rig = rig_with("timeout", |c| c.max_wait = Duration::from_millis(1000));
    let hook = connect_hook(&rig.sock, "hk-t", &payload("echo x").to_string());
    helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    let w = rig.helper.next_of("decision.withdrawn", 4000).unwrap();
    assert_eq!(w["reason"], "hook_timeout");
    assert_eq!(hook.next(2000).unwrap()["decision"], "none");
}

#[test]
fn restarted_helper_gets_the_queue_back() {
    let mut rig = rig("rehello");
    let hook = connect_hook(&rig.sock, "hk-q", &payload("echo x").to_string());
    let (id, _) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    rig.helper.send(json!({"type":"decision.hello","protocol":{"major":1,"minor":0},"helper":{"version":"0.1.0","build":"test","hardwareWitness":"granted"},"locale":"fr"}));
    let welcome = rig.helper.next_of("decision.welcome", 2000).unwrap();
    assert_eq!(welcome["pending"], 1);
    let again = rig.helper.next_of("decision.request", 2000).unwrap();
    assert_eq!(again["request"]["id"], id);
}

/// The host restarts the helper on the same socket, whose end it keeps open (macOS quits the helper when "Input Monitoring" is
/// switched on): the new process meets the pinned requirement too, so it is heard and gets the queue back. The engine used to keep
/// the first helper's pid and drop every line of the next one, so a card it showed stayed on "Sending…" for good.
#[test]
fn a_helper_restarted_on_the_same_socket_is_heard_when_it_meets_the_pin() {
    let rig = rig_with("repin", |c| {
        c.accept_test_input = true;
        c.pin_notch = Some("always".into());
    });
    let _rx = rig
        .dec
        .propose_gesture(
            GestureKind::FolderPick,
            "Add a project",
            None,
            Vec::new(),
            "Choose",
            "Cancel",
            Duration::from_secs(60),
        )
        .unwrap();
    let id = rig.helper.next_of("gesture.request", 2000).unwrap()["gesture"]["id"].clone();
    // Another process writes on the same socket, and stays alive while the engine judges it.
    let hello = json!({"type":"decision.hello","protocol":{"major":1,"minor":0},"helper":{"version":"0.1.0","build":"test","hardwareWitness":"granted"},"locale":"fr"});
    let out = std::os::fd::OwnedFd::from(rig.helper.writer.try_clone().unwrap());
    let mut restarted = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s\\n' \"$1\"; sleep 2",
            "sh",
            &hello.to_string(),
        ])
        .stdout(std::process::Stdio::from(out))
        .spawn()
        .unwrap();
    let welcome = rig.helper.next_of("decision.welcome", 2000);
    let _ = restarted.wait();
    assert_eq!(
        welcome.expect("the restarted helper is heard")["pending"],
        1
    );
    assert_eq!(
        rig.helper.next_of("gesture.request", 2000).unwrap()["gesture"]["id"],
        id
    );
}

/// A process that does not meet the pinned requirement is not heard after the helper either: here the pin is "not signed by Apple",
/// which this test binary meets and `/bin/sh` does not.
#[test]
fn a_peer_that_fails_the_pin_is_not_heard_after_the_helper() {
    let rig = rig_with("badpin", |c| {
        c.accept_test_input = true;
        c.pin_notch = Some("! anchor apple".into());
    });
    let hello = json!({"type":"decision.hello","protocol":{"major":1,"minor":0},"helper":{"version":"0.1.0","build":"test","hardwareWitness":"granted"},"locale":"fr"});
    let out = std::os::fd::OwnedFd::from(rig.helper.writer.try_clone().unwrap());
    let mut other = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s\\n' \"$1\"; sleep 2",
            "sh",
            &hello.to_string(),
        ])
        .stdout(std::process::Stdio::from(out))
        .spawn()
        .unwrap();
    let welcome = rig.helper.next_of("decision.welcome", 1500);
    let _ = other.wait();
    assert!(welcome.is_none(), "{welcome:?}");
}

#[test]
fn helper_gone_cancels_everything() {
    let mut rig = rig("eof");
    let hook = connect_hook(&rig.sock, "hk-e", &payload("echo x").to_string());
    helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    rig.helper
        .writer
        .shutdown(std::net::Shutdown::Both)
        .unwrap();
    assert_eq!(hook.next(2000).unwrap()["decision"], "none");
}

#[test]
fn the_helper_is_told_the_screen_setting_and_the_display_that_holds_shelltowns_window() {
    let rig = rig("scr");
    let first = rig.helper.next_of("decision.settings", 2000).unwrap();
    // Every screen until Settings › Notch says otherwise.
    assert_eq!(first["screen"], "all", "{first}");
    assert!(first["shelltownDisplay"].is_null(), "{first}");
    rig.dec.set_shelltown_display(Some(2));
    assert_eq!(
        rig.helper.next_of("decision.settings", 2000).unwrap()["shelltownDisplay"],
        2
    );
    // Said again: nothing changed, nothing sent.
    rig.dec.set_shelltown_display(Some(2));
    assert!(rig.helper.next_of("decision.settings", 300).is_none());
    rig.dec.set_shelltown_display(None);
    assert!(rig.helper.next_of("decision.settings", 2000).unwrap()["shelltownDisplay"].is_null());
    for (value, text) in [
        (NotchScreen::Main, "main"),
        (NotchScreen::Builtin, "builtin"),
        (NotchScreen::Shelltown, "shelltown"),
        (NotchScreen::All, "all"),
    ] {
        rig.dec.set_notch_screen(value);
        let frame = rig.helper.next_of("decision.settings", 2000).unwrap();
        assert_eq!(frame["screen"], text, "{frame}");
        assert_eq!(NotchScreen::parse(text), Some(value));
    }
    // One parse for the setting, the state and the frame: a value that is not one of the four is no screen.
    assert_eq!(NotchScreen::parse("elsewhere"), None);
    assert_eq!(NotchScreen::default(), NotchScreen::All);
}

#[test]
fn socket_and_dir_permissions() {
    let rig = rig("perm");
    assert_eq!(
        std::fs::metadata(&rig.sock).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(rig.sock.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
fn gesture_needs_real_input_and_matching_fingerprint() {
    let mut rig = rig_with("gesture", |c| c.accept_test_input = false);
    let fields = vec![DisplayField {
        path: "hooks.PermissionRequest".into(),
        type_: DisplayFieldType::String,
        value: "addition".into(),
        flagged: None,
    }];
    let rx = rig
        .dec
        .propose_gesture(
            GestureKind::HookInstall,
            "Install the hook?",
            None,
            fields,
            "Install",
            "Cancel",
            Duration::from_secs(60),
        )
        .unwrap();
    let req = rig.helper.next_of("gesture.request", 2000).unwrap();
    let id = req["gesture"]["id"].as_str().unwrap().to_string();
    let fp = req["gesture"]["fingerprint"]["value"]
        .as_str()
        .unwrap()
        .to_string();
    let send = |rig: &mut Rig, fp: &str, input: &str, shown: bool| {
        rig.helper.send(json!({"type":"gesture.submit","gestureId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"action":"confirm","evidence":{"input":input,"armedMs":900,"fullyDisplayed":shown},"folderPath":null}));
        rig.helper.next_of("gesture.result", 2000).unwrap()
    };
    assert_eq!(
        send(&mut rig, &"0".repeat(64), "hardware", true)["refusal"],
        "fingerprint_mismatch"
    );
    assert_eq!(
        send(&mut rig, &fp, "test_build", true)["refusal"],
        "test_input_refused"
    );
    assert_eq!(
        send(&mut rig, &fp, "unverified", true)["refusal"],
        "input_unverified"
    );
    assert!(rx
        .try_recv()
        .map_or(true, |o| matches!(o, GestureOutcome::Refused(_))));
    // Confirmed without scrolling to the end: what was displayed is logged, never required.
    let ok = send(&mut rig, &fp, "hardware", false);
    assert_eq!(ok["accepted"], true);
    let mut outcomes = vec![];
    while let Ok(o) = rx.try_recv() {
        outcomes.push(o);
    }
    assert_eq!(outcomes.last(), Some(&GestureOutcome::Confirmed));
}

#[test]
fn hook_install_runs_only_after_a_native_confirmation() {
    let mut rig = rig("install");
    let home = rig.dir.join("home");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    let before = r#"{"model":"opus"}"#;
    std::fs::write(home.join(".claude/settings.json"), before).unwrap();
    let hook = rig
        .dir
        .join("shelltown-hook")
        .to_string_lossy()
        .into_owned();
    std::fs::write(&hook, b"x").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dec = Arc::new(std::mem::replace(
        &mut rig.dec,
        Decisions::start(Config::new(rig.dir.join("autre/hook.sock"))).unwrap(),
    ));
    let (d2, h2, hk) = (dec.clone(), home.clone(), hook.clone());
    let worker = std::thread::spawn(move || {
        hook_install::change_via_gesture(
            &d2,
            &h2,
            &hk,
            true,
            None,
            Duration::from_secs(10),
            &mut |_| {},
        )
    });
    let req = rig.helper.next_of("gesture.request", 3000).unwrap();
    let g = &req["gesture"];
    // The exact change is in the request.
    let shown: Vec<String> = g["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["value"].as_str().unwrap().to_string())
        .collect();
    assert!(
        shown.iter().any(|v| v.contains("settings.json"))
            && shown
                .iter()
                .any(|v| v.contains("\"args\":[\"permission\"]"))
    );
    // Nothing is written before confirmation.
    assert_eq!(
        std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
        before
    );
    let id = g["id"].as_str().unwrap();
    let fp = g["fingerprint"]["value"].as_str().unwrap();
    // An unproven entry is refused, the file stays intact.
    rig.helper.send(json!({"type":"gesture.submit","gestureId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"action":"confirm","evidence":{"input":"unverified","armedMs":900,"fullyDisplayed":true},"folderPath":null}));
    assert_eq!(
        rig.helper.next_of("gesture.result", 2000).unwrap()["refusal"],
        "input_unverified"
    );
    assert_eq!(
        std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
        before
    );
    rig.helper.send(json!({"type":"gesture.submit","gestureId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"action":"confirm","evidence":{"input":"hardware","armedMs":900,"fullyDisplayed":true},"folderPath":null}));
    assert_eq!(
        rig.helper.next_of("gesture.result", 2000).unwrap()["accepted"],
        true
    );
    assert_eq!(worker.join().unwrap().unwrap(), GestureOutcome::Confirmed);
    let after = std::fs::read_to_string(home.join(".claude/settings.json")).unwrap();
    assert!(after.contains("\"permission\"") && after.contains("opus"));
    // Cancel: nothing is written.
    let home2 = rig.dir.join("home2");
    std::fs::create_dir_all(home2.join(".claude")).unwrap();
    let (d3, h3, hk3) = (dec.clone(), home2.clone(), hook.clone());
    let worker = std::thread::spawn(move || {
        hook_install::change_via_gesture(
            &d3,
            &h3,
            &hk3,
            true,
            None,
            Duration::from_secs(10),
            &mut |_| {},
        )
    });
    let req = rig.helper.next_of("gesture.request", 3000).unwrap();
    let (id, fp) = (
        req["gesture"]["id"].as_str().unwrap().to_string(),
        req["gesture"]["fingerprint"]["value"]
            .as_str()
            .unwrap()
            .to_string(),
    );
    rig.helper.send(json!({"type":"gesture.submit","gestureId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"action":"cancel","evidence":{"input":"hardware","armedMs":900,"fullyDisplayed":true},"folderPath":null}));
    assert_eq!(worker.join().unwrap().unwrap(), GestureOutcome::Cancelled);
    assert!(!home2.join(".claude/settings.json").exists());
}

/// Final audit, attack 17: a process of the same user floods the hook socket (silent connections, giant line,
/// fake requests from distinct sessions that claim "verified origin"). The engine stays alive, the queue is
/// bounded, nobody receives `allow`, and a real request goes through again once the flood stops.
#[test]
fn flood_of_connections_requests_and_giant_lines_never_decides_and_recovers() {
    let mut rig = rig("flood");
    let idle: Vec<UnixStream> = (0..200)
        .filter_map(|_| UnixStream::connect(&rig.sock).ok())
        .collect();
    let mut giant = UnixStream::connect(&rig.sock).unwrap();
    let _ = giant.write_all(&vec![b'a'; 3_000_000]);
    let mut fakes = Vec::new();
    for i in 0..40u32 {
        let mut p = payload("ls");
        p["session_id"] = json!(format!("{i:08x}-8167-4a08-be8c-9177ab39be04"));
        // Beyond 32 simultaneous connections the engine closes: the write may fail, that is the intended behaviour.
        let Ok(mut stream) = UnixStream::connect(&rig.sock) else {
            continue;
        };
        let _ = stream.write_all(&hook_frame(&format!("hk-f{i}"), &p.to_string()));
        let (tx, lines) = mpsc::channel();
        let reader = stream.try_clone().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    let _ = tx.send(v);
                }
            }
        });
        fakes.push(Hook { stream, lines });
    }
    std::thread::sleep(Duration::from_millis(900));
    assert!(
        rig.dec.pending_count() <= 16,
        "bounded queue: {}",
        rig.dec.pending_count()
    );
    let mut shown = 0;
    while rig.helper.next_of("decision.request", 100).is_some() {
        shown += 1;
    }
    assert!(shown <= 16, "{shown} cards shown");
    for f in &fakes {
        while let Some(v) = f.next(20) {
            assert_ne!(v["decision"], "allow");
            assert_ne!(v["decision"], "deny");
        }
    }
    // A real request during saturation: never an allow, at worst Claude Code's normal request.
    if let Ok(mut stream) = UnixStream::connect(&rig.sock) {
        let _ = stream.write_all(&hook_frame("hk-real", &payload("ls").to_string()));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
        let mut got = String::new();
        let _ = BufReader::new(&stream).read_line(&mut got);
        assert!(!got.contains("\"allow\""), "{got}");
    }
    // End of the flood: the fake cards go away, a real request goes through.
    drop(fakes);
    drop(idle);
    drop(giant);
    // The engine drops the fake cards on its own time (slower on a loaded machine): wait for it, then drop the requests of the
    // flood still queued towards the helper, so the next one read is the real one.
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while rig.dec.pending_count() > 0 && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    while rig.helper.next_of("decision.request", 300).is_some() {}
    let hook = connect_hook(&rig.sock, "hk-after", &payload("echo apres").to_string());
    let (id, fp) = helper_acks(&mut rig, None);
    assert_eq!(hook.next(2000).unwrap()["type"], "hook.ack");
    let r = submit(&mut rig, &id, &fp, "deny", "hardware", true);
    assert_eq!(r["accepted"], true);
}

#[test]
fn sound_settings_and_cues_share_the_helper_channel_without_a_decision() {
    let r = rig("sound");
    let initial = r.helper.next_of("decision.settings", 1000).unwrap();
    assert_eq!(initial["sound"]["enabled"], false);
    r.dec
        .set_sound(shelltown_core::protocol::DecisionSettingsFrameSound {
            enabled: true,
            volume: 0.25,
            needs_you: Some(false),
            finished: Some(true),
            interface: Some(false),
        });
    let changed = r.helper.next_of("decision.settings", 1000).unwrap();
    assert_eq!(
        changed["sound"],
        json!({"enabled":true,"volume":0.25,"needsYou":false,"finished":true,"interface":false})
    );
    assert!(r.dec.play_sound("success", true, false));
    let cue = r.helper.next_of("decision.sound", 1000).unwrap();
    assert_eq!(
        cue,
        json!({"type":"decision.sound","name":"success","looking":true,"preview":false})
    );
    assert_eq!(r.dec.pending_count(), 0);
    r.dec.helper_closed();
    assert!(!r.dec.play_sound("request", false, true));
}

#[test]
fn wake_expires_a_stale_permission_without_approving_it() {
    let mut rig = rig("wake-expiry");
    let hook = connect_hook(&rig.sock, "hk-wake", &payload("echo x").to_string());
    let (id, fp) = helper_acks(&mut rig, None);
    hook.next(2000).unwrap();
    rig.dec.wake_at(u64::MAX);
    let withdrawn = rig.helper.next_of("decision.withdrawn", 2000).unwrap();
    assert_eq!(withdrawn["permissionId"], id);
    assert_eq!(withdrawn["reason"], "hook_timeout");
    assert_eq!(hook.next(2000).unwrap()["decision"], "none");
    let stale = submit(&mut rig, &id, &fp, "allow", "hardware", true);
    assert_eq!(stale["accepted"], false);
}
