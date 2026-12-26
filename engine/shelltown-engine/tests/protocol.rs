//! The protocol over a real inherited socket: connection, frame errors, resume, rights, backpressure.
mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

fn welcome_ok(w: &Value) {
    assert_eq!(w["protocol"], json!({"major": 1, "minor": 0}));
    assert_eq!(w["engine"]["name"], "shelltown-engine");
    assert!(w["connectionId"].as_str().unwrap().starts_with("con_"));
    assert!(w["stream"]["id"].as_str().unwrap().starts_with("str_"));
    assert!(w["heartbeatMs"].as_u64().unwrap() > 0);
}

#[test]
fn hello_gives_welcome_snapshot_then_synced_in_that_order() {
    let b = Bench::new("hello");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (w, s) = c.hello();
    welcome_ok(&w);
    assert_eq!(w["sync"], "snapshot");
    assert_eq!(c.log[0]["type"], "welcome");
    assert_eq!(c.log[1]["type"], "snapshot");
    assert_eq!(c.log[2]["type"], "synced");
    assert_eq!(s["seq"], c.log[2]["seq"]);
    // The starting world: the break room, no invented session, no level.
    assert!(s["data"].get("floors").is_none());
    let rooms = s["data"]["rooms"].as_array().unwrap();
    assert!(rooms.iter().any(|r| r["kind"] == "break"
        && r["theme"] == "pause"
        && r["row"] == 0
        && r["order"] == 0));
    assert_eq!(s["data"]["sessions"].as_array().unwrap().len(), 0);
    assert_eq!(s["data"]["demo"]["active"], false);
    assert_eq!(s["data"]["protection"]["state"], "not_installed");
    assert_frames_valid(&c.log);
}

#[test]
fn a_reloaded_page_says_hello_again_on_the_same_connection() {
    // Changing language reloads the host page: its replacement says `hello` again on the same descriptor and starts from scratch.
    let b = Bench::new("rehello");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (first, _) = c.hello();
    assert_eq!(first["locale"], "fr");
    let (second, snapshot) = c.hello_with(json!(null), "de");
    welcome_ok(&second);
    assert_eq!(second["connectionId"], first["connectionId"]);
    assert_eq!(second["locale"], "de");
    assert_eq!(snapshot["type"], "snapshot");
    // The connection still serves.
    c.ok("settings.get", json!({}));
}

#[test]
fn sec_protocol_principal_and_scopes_present() {
    let b = Bench::new("droits");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (w, _) = c.hello();
    assert_eq!(w["principal"]["kind"], "local");
    assert!(w["principal"]["id"].as_str().unwrap().starts_with("prn_"));
    let scopes: Vec<&str> = w["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    for s in [
        "read", "chat", "manage", "settings", "media", "terminal", "local", "demo", "diag",
    ] {
        assert!(scopes.contains(&s), "{s}");
    }
    // No right looks like a decision, and `hello.client.kind` grants no right.
    assert!(!scopes
        .iter()
        .any(|s| s.contains("approve") || s.contains("decide")));
}

#[test]
fn labels_follow_the_locale_of_each_connection() {
    let b = Bench::new("langue");
    let mut e = b.start_clients(&[], 2);
    let mut fr = e.client();
    let mut en = e.client();
    let (_, s_fr) = fr.hello_with(json!(null), "fr");
    let (w_en, s_en) = en.hello_with(json!(null), "en-US");
    assert_eq!(w_en["locale"], "en");
    let pause = |s: &Value| {
        s["data"]["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "break")
            .unwrap()["name"]
            .clone()
    };
    assert_eq!(pause(&s_fr), "Salle de pause");
    assert_eq!(pause(&s_en), "Break room");
}

#[test]
fn request_before_hello_is_not_synced_and_other_frames_get_a_frame_error() {
    let b = Bench::new("avant");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.send(&json!({"type": "request", "id": "x", "method": "settings.get", "params": {}}));
    let r = c.wait_for("response", SECS5, |v| v["type"] == "response");
    assert_eq!(r["ok"], false);
    assert_eq!(r["error"]["code"], "not_synced");
    assert_eq!(r["error"]["retryable"], true);
    c.send(&json!({"type": "autre"}));
    c.wait_for("frame_error", SECS5, |v| v["type"] == "frame_error");
    c.hello();
}

#[test]
fn major_version_mismatch_says_goodbye_with_the_supported_versions() {
    let b = Bench::new("version");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.send(&json!({"type": "hello", "protocol": {"major": 2, "minor": 0}, "client": {"kind": "other", "name": "x", "version": "0"}, "locale": "fr", "features": [], "resume": null, "auth": null}));
    let g = c.wait_for("goodbye", SECS5, |v| v["type"] == "goodbye");
    assert_eq!(g["code"], "protocol_unsupported");
    assert_eq!(g["supported"][0]["major"], 1);
    c.drain(Duration::from_millis(200));
    assert!(c.closed, "the connection closes");
}

#[test]
fn higher_minor_is_lowered_to_what_the_engine_speaks() {
    let b = Bench::new("mineure");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.send(&json!({"type": "hello", "protocol": {"major": 1, "minor": 7}, "client": {"kind": "other", "name": "x", "version": "0"}, "locale": "fr", "features": ["inconnue"], "resume": null, "auth": null}));
    let w = c.wait_for("welcome", SECS5, |v| v["type"] == "welcome");
    assert_eq!(w["protocol"]["minor"], 0);
    assert_eq!(
        w["features"],
        json!([]),
        "only the options understood on both sides"
    );
}

#[test]
fn bad_frames_are_answered_without_repeating_their_content_and_16_in_a_row_end_the_connection() {
    let b = Bench::new("illisible");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    c.send_raw(b"{pas du json SECRET-A-NE-PAS-REPETER\n");
    let f = c.wait_for("frame_error", SECS5, |v| v["type"] == "frame_error");
    assert_eq!(f["code"], "bad_frame");
    assert!(!f.to_string().contains("SECRET-A-NE-PAS-REPETER"));
    // A good frame resets the counter.
    c.ok("settings.get", json!({}));
    for _ in 0..15 {
        c.send_raw(b"nope\n");
    }
    c.ok("settings.get", json!({}));
    for _ in 0..16 {
        c.send_raw(b"nope\n");
    }
    let g = c.wait_for("goodbye", SECS5, |v| v["type"] == "goodbye");
    assert_eq!(g["code"], "too_many_bad_frames");
}

#[test]
fn empty_lines_crlf_and_split_frames_are_tolerated() {
    let b = Bench::new("cadrage");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    c.send_raw(b"\n\n");
    let req = br#"{"type":"request","id":"coupe","method":"settings.get","params":{}}"#;
    c.send_raw(&req[..10]);
    std::thread::sleep(Duration::from_millis(50));
    c.send_raw(&req[10..]);
    c.send_raw(b"\r\n");
    let r = c.wait_for("response", SECS5, |v| {
        v["type"] == "response" && v["id"] == "coupe"
    });
    assert_eq!(r["ok"], true);
    // Unknown field in a request: ignored, the client channel is tolerant.
    let r = c.request("settings.get", json!({"champ_du_futur": 1}));
    assert_eq!(r["ok"], true);
}

#[test]
fn oversized_request_gets_too_large_and_the_connection_survives() {
    let b = Bench::new("grand");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (w, _) = c.hello();
    let max = w["limits"]["maxRequestBytes"].as_u64().unwrap() as usize;
    let mut line = vec![b'x'; max + 1024];
    line.push(b'\n');
    c.send_raw(&line);
    let f = c.wait_for("frame_error", Duration::from_secs(10), |v| {
        v["type"] == "frame_error"
    });
    assert_eq!(f["code"], "too_large");
    assert!(f["bytes"].as_u64().unwrap() as usize > max);
    c.ok("settings.get", json!({}));
}

#[test]
fn sec_protocol_no_decision_frame_on_client_channel() {
    let b = Bench::new("decision");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    for frame in [
        json!({"type": "decision.submit", "permissionId": "prm_x", "fingerprint": {"algo": "sha256-jcs-v1", "value": "0"}, "behavior": "allow", "evidence": {"input": "hardware", "armedMs": 9, "fullyDisplayed": true}}),
        json!({"type": "decision.hello"}),
        json!({"type": "gesture.submit", "gestureId": "ges_x", "action": "confirm"}),
        json!({"type": "hook.verdict", "decision": "allow"}),
        json!({"type": "hook.permission", "payload": {}}),
        json!({"type": "surface.openSession", "sessionId": "ses_x"}),
    ] {
        c.send(&frame);
        let f = c.wait_for("frame_error", SECS5, |v| v["type"] == "frame_error");
        assert_eq!(f["code"], "bad_frame", "{frame}");
    }
    // A "decision request" does not exist: method_not_found.
    for method in [
        "permission.approve",
        "permission.decide",
        "decision.submit",
        "hook.verdict",
    ] {
        assert_eq!(
            c.error_code(
                method,
                json!({"permissionId": "prm_x", "behavior": "allow"})
            ),
            "method_not_found"
        );
    }
    // None of this closes the connection.
    c.ok("settings.get", json!({}));
}

#[test]
fn every_protocol_method_gets_a_response_and_none_panics() {
    let b = Bench::new("methodes");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let methods = [
        "session.list",
        "session.details",
        "session.create",
        "session.send",
        "session.stop",
        "session.resume",
        "session.archive",
        "session.rename",
        "transcript.page",
        "session.changes",
        "transcript.subscribe",
        "transcript.unsubscribe",
        "journal.subscribe",
        "journal.unsubscribe",
        "search",
        "terminal.subscribe",
        "terminal.unsubscribe",
        "session.openOptions",
        "session.openIn",
        "room.rename",
        "room.setTheme",
        "toolstat.sessions",
        "project.add",
        "capabilities.get",
        "handover.prepare",
        "handover.links",
        "knowledge.get",
        "knowledge.file",
        "knowledge.put",
        "knowledge.delete",
        "knowledge.context",
        "memory.summary",
        "memory.list",
        "project.requestTrust",
        "protection.request",
        "settings.get",
        "settings.set",
        "permission.openSurface",
        "gesture.cancel",
        "media.get",
        "media.put",
        "fs.reveal",
        "demo.start",
        "demo.stop",
        "diag.stats",
        "client.setVisibility",
        "request.cancel",
    ];
    for method in methods {
        // The list stays a list of real methods: a name the protocol no longer has would only test `method_not_found`.
        assert!(
            shelltown_core::protocol::METHODS
                .iter()
                .any(|(m, _)| *m == method),
            "{method} is not in the protocol"
        );
        // Without parameters, then with parameters of the wrong type: a clean response, never silence.
        let r = c.request(method, json!({}));
        assert!(r["ok"].is_boolean(), "{method}");
        let r = c.request(
            method,
            json!({"sessionId": 12, "query": [], "limit": "x", "scenario": {}}),
        );
        assert!(r["ok"].is_boolean(), "{method}");
    }
    // Missing parameters: `bad_request`.
    assert_eq!(c.error_code("session.details", json!({})), "bad_request");
    assert_eq!(
        c.error_code("session.details", json!({"sessionId": "ses_inconnue"})),
        "not_found"
    );
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

#[test]
fn request_with_a_non_object_or_missing_id_is_a_frame_error() {
    let b = Bench::new("enveloppe");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    for frame in [
        json!({"type": "request", "method": "settings.get", "params": {}}),
        json!({"type": "request", "id": 3, "method": "settings.get", "params": {}}),
        json!({"type": "request", "id": "x", "params": {}}),
        json!([1, 2]),
        json!(null),
        json!(3),
    ] {
        c.send(&frame);
        c.wait_for("frame_error", SECS5, |v| v["type"] == "frame_error");
    }
}

#[test]
fn sustained_flood_gets_rate_limited_with_a_delay_and_other_clients_stay_served() {
    let b = Bench::new("debit");
    let mut e = b.start_clients(&[], 2);
    let mut flood = e.client();
    let mut other = e.client();
    flood.hello();
    other.hello();
    let mut line = String::new();
    for i in 0..3000 {
        line.push_str(&format!("{{\"type\":\"request\",\"id\":\"f{i}\",\"method\":\"settings.get\",\"params\":{{}}}}\n"));
    }
    flood.send_raw(line.as_bytes());
    let limited = flood.wait_for("rate_limited", Duration::from_secs(10), |v| {
        v["type"] == "response" && v["error"]["code"] == "rate_limited"
    });
    assert!(limited["error"]["retryAfterMs"].as_u64().unwrap() > 0);
    assert_eq!(limited["error"]["retryable"], true);
    other.ok("settings.get", json!({}));
}

// --- Events, resume -----------------------------------------------------------------------------

#[test]
fn effect_events_come_before_the_response() {
    let b = Bench::new("ordre");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let pause = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "break")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let before = c.log.len();
    let r = c.ok(
        "room.rename",
        json!({"roomId": pause, "name": "Café\u{1b}[2J"}),
    );
    assert_eq!(r["room"]["name"], "Café", "name neutralized");
    assert_eq!(r["room"]["nameIsCustom"], true);
    let frames: Vec<&Value> = c.log[before..].iter().collect();
    let event_at = frames
        .iter()
        .position(|f| f["event"] == "room.updated")
        .expect("room.updated");
    let response_at = frames.iter().position(|f| f["type"] == "response").unwrap();
    assert!(event_at < response_at, "event before the response");
}

#[test]
fn seq_grows_and_resume_replays_exactly_what_was_missed() {
    let b = Bench::new("reprise");
    let mut e = b.start_clients(&[], 2);
    let mut first = e.client();
    let mut second = e.client();
    let (w, s) = first.hello();
    let pause = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "break")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    second.hello();
    let cursor = json!({"streamId": w["stream"]["id"], "seq": first.last_seq});
    drop(first);
    // While the first client is gone, the world changes.
    let mut seqs = Vec::new();
    for name in ["Un", "Deux", "Trois"] {
        second.ok("room.rename", json!({"roomId": pause, "name": name}));
    }
    for f in &second.log {
        if f["type"] == "event" && f["event"] == "room.updated" {
            seqs.push(f["seq"].as_u64().unwrap());
        }
    }
    assert_eq!(seqs.len(), 3);
    assert!(seqs.windows(2).all(|p| p[0] < p[1]), "seq increasing");
    let _ = e;
    // An engine with two clients only: we reopen through a new connection of the same process.
    // (voir `resume_after_reconnection_on_a_second_descriptor`).
    let _ = cursor;
}

#[test]
fn resume_after_reconnection_on_a_second_descriptor() {
    let b = Bench::new("reprise2");
    let mut e = b.start_clients(&[], 3);
    let mut first = e.client();
    let mut writer = e.client();
    let mut again = e.client();
    let (w, s) = first.hello();
    let pause = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "break")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    writer.hello();
    let cursor = json!({"streamId": w["stream"]["id"], "seq": first.last_seq});
    drop(first);
    for name in ["Un", "Deux", "Trois"] {
        writer.ok("room.rename", json!({"roomId": pause, "name": name}));
    }
    let (w2, snapshot) = again.hello_with(cursor, "fr");
    assert_eq!(w2["sync"], "replay");
    assert_eq!(snapshot, json!(null), "no snapshot on resume");
    let synced = again.wait_for("synced", SECS5, |v| v["type"] == "synced");
    let replayed: Vec<&Value> = again
        .log
        .iter()
        .filter(|f| f["type"] == "event" && f["event"] == "room.updated")
        .collect();
    assert_eq!(replayed.len(), 3, "exactly what was missing");
    assert_eq!(replayed[2]["data"]["room"]["name"], "Trois");
    assert_eq!(
        synced["seq"],
        writer
            .log
            .iter()
            .rev()
            .find(|f| f["type"] == "event")
            .unwrap()["seq"]
    );
    // Cursor of another stream, or outside retention: snapshot.
}

#[test]
fn resume_with_a_foreign_or_future_cursor_falls_back_to_a_snapshot() {
    let b = Bench::new("reprise3");
    let mut e = b.start_clients(&[], 3);
    let mut a = e.client();
    let mut c = e.client();
    let mut d = e.client();
    let (w, _) = a.hello();
    let (w1, s1) = c.hello_with(json!({"streamId": "str_autre", "seq": 1}), "fr");
    assert_eq!(w1["sync"], "snapshot");
    assert!(s1["data"]["rooms"].is_array());
    let (w2, _) = d.hello_with(
        json!({"streamId": w["stream"]["id"], "seq": 999_999_999}),
        "fr",
    );
    assert_eq!(w2["sync"], "snapshot");
}

#[test]
fn stream_survives_a_restart_and_seq_never_goes_back() {
    let b = Bench::new("redemarrage");
    let (stream, seq) = {
        let mut e = b.start(&[]);
        let mut c = e.client();
        let (w, s) = c.hello();
        let pause = s["data"]["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "break")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        c.ok("room.rename", json!({"roomId": pause, "name": "Gardé"}));
        assert_eq!(e.term(), Some(0), "clean stop on SIGTERM");
        (w["stream"]["id"].as_str().unwrap().to_string(), c.last_seq)
    };
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (w, s) = c.hello_with(json!({"streamId": stream, "seq": seq}), "fr");
    assert_eq!(w["stream"]["id"], stream.as_str(), "bound to the database");
    assert_eq!(
        w["sync"], "snapshot",
        "a restarted engine cannot replay anything"
    );
    assert!(
        w["stream"]["headSeq"].as_u64().unwrap() > seq,
        "seq never goes back"
    );
    assert_eq!(w["stream"]["oldestSeq"], w["stream"]["headSeq"]);
    let pause = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "break")
        .unwrap();
    assert_eq!(pause["name"], "Gardé", "the given name survives");
    assert_eq!(pause["nameIsCustom"], true);
}

#[test]
fn goodbye_on_sigterm_then_exit_zero() {
    let b = Bench::new("arret");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    unsafe { libc::kill(e.pid() as i32, libc::SIGTERM) };
    let g = c.wait_for("goodbye", SECS5, |v| v["type"] == "goodbye");
    assert_eq!(g["code"], "engine_stopping");
    assert_eq!(e.wait_exit(SECS5), Some(0));
}

#[test]
fn engine_exits_when_the_host_closes_its_descriptor() {
    let b = Bench::new("hote");
    let mut e = b.start_clients(&[], 2);
    let a = e.client();
    let d = e.client();
    drop(a);
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        e.child.try_wait().unwrap().is_none(),
        "one client remains: the engine runs"
    );
    drop(d);
    assert_eq!(
        e.wait_exit(SECS5),
        Some(0),
        "no inherited client left: the engine stops"
    );
}

#[test]
fn heartbeat_keeps_coming_and_advances_the_cursor() {
    let b = Bench::new("battement");
    let mut e = b.start(&["--heartbeat-ms", "100"]);
    let mut c = e.client();
    let (w, _) = c.hello();
    assert_eq!(w["heartbeatMs"], 100);
    let beat = c.wait_for("heartbeat", SECS5, |v| v["type"] == "heartbeat");
    assert!(beat["seq"].is_u64());
    assert!(beat["time"].as_u64().unwrap() > 1_700_000_000_000);
}

#[test]
fn hidden_client_gets_only_heartbeats_and_catches_up_on_return() {
    let b = Bench::new("masque");
    let mut e = b.start_clients(&["--heartbeat-ms", "100"], 2);
    let mut page = e.client();
    let mut other = e.client();
    let (_, s) = page.hello();
    let pause = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "break")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    other.hello();
    page.ok("client.setVisibility", json!({"visible": false}));
    let start = page.log.len();
    other.ok("room.rename", json!({"roomId": pause, "name": "Pendant"}));
    let seen = page.drain(Duration::from_millis(400));
    assert!(
        seen.iter().all(|f| f["type"] == "heartbeat"),
        "a hidden page is not woken up: {seen:?}"
    );
    assert!(!seen.is_empty(), "the heartbeat continues");
    let r = page.ok("client.setVisibility", json!({"visible": true}));
    assert!(r["seq"].is_u64());
    let after: Vec<&Value> = page.log[start..]
        .iter()
        .filter(|f| f["event"] == "room.updated")
        .collect();
    assert_eq!(after.len(), 1, "caught up before the response");
    assert_eq!(after[0]["data"]["room"]["name"], "Pendant");
}

#[test]
fn slow_client_gets_sync_reset_and_never_slows_the_others() {
    let b = Bench::new("lent");
    let mut e = b.start_clients(&[], 2);
    let mut lent = e.client();
    let mut other = e.client();
    lent.set_recv_buffer(4096);
    lent.hello();
    other.hello();
    other.ok(
        "demo.start",
        json!({"scenario": "load-100-30", "seed": 7, "speed": 50}),
    );
    // `lent` no longer reads anything. The engine and the other client carry on.
    let mut resets = 0u64;
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < end && resets == 0 {
        other.drain(Duration::from_millis(200));
        let stats = other.ok("diag.stats", json!({}));
        resets = stats["stats"]["events"]["resets"].as_u64().unwrap();
    }
    assert!(resets >= 1, "the slow client was supposed to be reset");
    // When it resumes reading, it sees `sync.reset`, then a snapshot, then `synced`.
    let reset = lent.wait_for("sync.reset", Duration::from_secs(20), |v| {
        v["event"] == "sync.reset"
    });
    assert_eq!(reset["data"]["reason"]["code"], "sync.overflow");
    lent.wait_for("snapshot", Duration::from_secs(20), |v| {
        v["type"] == "snapshot"
    });
    lent.wait_for("synced", Duration::from_secs(20), |v| v["type"] == "synced");
}

// --- Settings ----------------------------------------------------------------------------------

#[test]
fn settings_are_validated_key_by_key_and_survive_a_restart() {
    let b = Bench::new("reglages");
    {
        let mut e = b.start(&[]);
        let mut c = e.client();
        let (_, s) = c.hello();
        assert_eq!(s["data"]["settings"]["engine"]["breakAfterMs"], 90_000);
        assert_eq!(s["data"]["settings"]["principal"]["motion.mode"], "system");
        let r = c.ok("settings.set", json!({"scope": "engine", "values": {"breakAfterMs": 1000, "doneHoldMs": "pas un nombre", "cleInconnue": 1, "locale": "fr", "launchAtLogin": true}}));
        assert_eq!(r["applied"]["breakAfterMs"], 1000);
        let rejected: Vec<&str> = r["rejected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["key"].as_str().unwrap())
            .collect();
        assert!(rejected.contains(&"doneHoldMs"));
        assert!(rejected.contains(&"cleInconnue"));
        assert!(rejected.contains(&"locale"), "wrong scope");
        assert!(
            rejected.contains(&"launchAtLogin"),
            "requires a native gesture"
        );
        // Audio cannot create a decision, accepts only the closed cue enum, and reports an absent helper.
        let cue = c.ok(
            "sound.play",
            json!({"name":"success", "looking":false, "preview":true}),
        );
        assert_eq!(cue["routed"], false);
        let invalid = c.request(
            "sound.play",
            json!({"name":"/tmp/audio.wav", "looking":false, "preview":true}),
        );
        assert_eq!(invalid["ok"], false);
        let sound = c.ok("settings.get", json!({}));
        assert_eq!(sound["principal"]["sound.enabled"], false);
        assert_eq!(sound["principal"]["sound.needsYou"], true);
        assert_eq!(sound["principal"]["sound.finished"], true);
        assert_eq!(sound["principal"]["sound.interface"], true);
        for key in ["sound.needsYou", "sound.finished", "sound.interface"] {
            let rejected = c.ok(
                "settings.set",
                json!({"scope":"principal", "values":{key:"yes"}}),
            );
            assert_eq!(rejected["rejected"][0]["key"], key);
            let applied = c.ok(
                "settings.set",
                json!({"scope":"principal", "values":{key:false}}),
            );
            assert_eq!(applied["applied"][key], false);
        }
        // The effect precedes the response: it is already in the client's log.
        let event = c
            .log
            .iter()
            .find(|f| f["event"] == "settings.updated")
            .expect("settings.updated")
            .clone();
        assert_eq!(event["data"]["scope"], "engine");
        assert_eq!(event["data"]["values"]["breakAfterMs"], 1000);
        let r = c.ok("settings.set", json!({"scope": "principal", "values": {"motion.mode": "reduced", "sound.volume": 3, "render.maxFps": 120}}));
        assert_eq!(r["applied"]["motion.mode"], "reduced");
        assert_eq!(r["applied"]["render.maxFps"], 120);
        assert!(
            r["rejected"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["key"] == "sound.volume"),
            "volume out of bounds"
        );
        e.term();
    }
    let mut e = b.start(&[]);
    let mut c = e.client();
    let got = c.hello().1;
    assert_eq!(got["data"]["settings"]["engine"]["breakAfterMs"], 1000);
    assert_eq!(
        got["data"]["settings"]["principal"]["motion.mode"],
        "reduced"
    );
    let s = c.ok("settings.get", json!({}));
    assert_eq!(s["engine"]["doneHoldMs"], 8000);
    for key in ["sound.needsYou", "sound.finished", "sound.interface"] {
        assert_eq!(s["principal"][key], false);
    }
    assert!(s["readOnly"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k == "launchAtLogin"));
}

#[test]
fn diag_stats_has_only_numbers_and_names() {
    let b = Bench::new("diag");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let s = c.ok("diag.stats", json!({}))["stats"].clone();
    assert!(s["uptimeMs"].is_u64());
    assert!(s["process"]["cpuTimeMs"].is_u64());
    assert!(s["process"]["footprintBytes"].as_u64().unwrap() > 0);
    assert_eq!(s["connections"].as_array().unwrap().len(), 1);
    assert_eq!(s["connections"][0]["clientKind"], "host-webview");
    assert!(s["transcripts"]["filesWatched"].is_u64());
    assert_frames_valid(&[
        json!({"type": "response", "id": "x", "ok": true, "result": {"stats": s}}),
    ]);
}

#[test]
fn request_cancel_answers_even_when_nothing_is_running() {
    let b = Bench::new("annuler");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    assert_eq!(
        c.ok("request.cancel", json!({"requestId": "rien"}))["cancelled"],
        false
    );
}

#[test]
fn media_goes_in_pieces_is_checked_by_content_and_comes_back() {
    let b = Bench::new("media");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    // Base64 of "bonjour le monde", in two chunks.
    let first = c.ok("media.put", json!({"name": "../../dossier/note.txt\u{1b}[2J", "mime": "text/plain", "size": 16, "offset": 0, "data": "Ym9uam91cg==", "final": false}));
    assert_eq!(first["received"], 7);
    assert_eq!(first["media"], json!(null));
    let upload = first["uploadId"].as_str().unwrap().to_string();
    // Wrong position: refusal, the upload stays valid.
    assert_eq!(c.error_code("media.put", json!({"uploadId": upload, "name": "x", "mime": "text/plain", "size": 16, "offset": 3, "data": "IGxl", "final": false})), "conflict");
    let done = c.ok("media.put", json!({"uploadId": upload, "name": "x", "mime": "text/plain", "size": 16, "offset": 7, "data": "IGxlIG1vbmRl", "final": true}));
    let media = &done["media"];
    assert_eq!(media["mime"], "text/plain");
    assert_eq!(media["size"], 16);
    assert_eq!(media["name"], "note.txt", "no folder, no escape sequence");
    assert_eq!(media["origin"], "attachment");
    let got = c.ok("media.get", json!({"mediaId": media["id"]}));
    assert_eq!(got["data"], "Ym9uam91ciBsZSBtb25kZQ==");
    assert_eq!(got["eof"], true);
    let part = c.ok(
        "media.get",
        json!({"mediaId": media["id"], "offset": 8, "length": 2}),
    );
    assert_eq!(part["data"], "bGU=");
    assert_eq!(part["eof"], false);
    // SVG refused, lied-about type refused, too large refused, wrong fingerprint refused.
    assert_eq!(c.error_code("media.put", json!({"name": "a.svg", "mime": "image/svg+xml", "size": 4, "offset": 0, "data": "PHN2Zz4=", "final": true})), "media_refused");
    assert_eq!(c.error_code("media.put", json!({"name": "a.png", "mime": "image/png", "size": 5, "offset": 0, "data": "PHN2Zz4=", "final": true})), "media_refused");
    assert_eq!(c.error_code("media.put", json!({"name": "a.txt", "mime": "text/plain", "size": 1_000_000_000_000u64, "offset": 0, "data": "", "final": false})), "too_large");
    assert_eq!(c.error_code("media.put", json!({"name": "a.txt", "mime": "text/plain", "size": 5, "offset": 0, "data": "PHN2Zz4=", "final": true, "sha256": "00"})), "media_refused");
    assert_eq!(c.error_code("media.put", json!({"name": "a.txt", "mime": "text/plain", "size": 5, "offset": 0, "data": "pas de base64 !", "final": true})), "bad_request");
    assert_eq!(
        c.error_code("media.get", json!({"mediaId": "med_inconnu"})),
        "not_found"
    );
}

#[test]
fn notch_descriptor_is_the_only_decision_channel_and_nothing_is_pending_yet() {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    let b = Bench::new("encoche");
    let (mine, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let (host, host_theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let (fd, host_fd) = (theirs.as_raw_fd(), host_theirs.as_raw_fd());
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_shelltown-engine"));
    cmd.arg("--client-fd")
        .arg(host_fd.to_string())
        .arg("--notch-fd")
        .arg(fd.to_string());
    cmd.arg("--data-dir")
        .arg(&b.data)
        .arg("--claude-home")
        .arg(&b.claude)
        .arg("--home")
        .arg(&b.home)
        .arg("--no-agents-cli");
    unsafe {
        cmd.pre_exec(move || {
            libc::fcntl(fd, libc::F_SETFD, 0);
            libc::fcntl(host_fd, libc::F_SETFD, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    drop(theirs);
    drop(host_theirs);
    let mut notch = Client::new(mine);
    let _host = Client::new(host);
    // Strict reading: one extra field and the frame is refused.
    notch.send(&json!({"type": "decision.hello", "protocol": {"major": 1, "minor": 0}, "helper": {"version": "0", "build": "test", "hardwareWitness": "granted"}, "locale": "fr", "extra": 1}));
    assert_eq!(
        notch.wait_for("refus", SECS5, |v| v["type"] == "frame_error")["code"],
        "bad_frame"
    );
    notch.send(&json!({"type": "decision.hello", "protocol": {"major": 1, "minor": 0}, "helper": {"version": "0", "build": "test", "hardwareWitness": "granted"}, "locale": "fr"}));
    let w = notch.wait_for("welcome", SECS5, |v| v["type"] == "decision.welcome");
    assert_eq!(w["pending"], 0);
    // No request exists: any decision is refused, and nothing is ever approved by default.
    notch.send(&json!({"type": "decision.submit", "permissionId": "prm_inconnue", "fingerprint": {"algo": "sha256-jcs-v1", "value": "0".repeat(64)}, "behavior": "allow", "evidence": {"input": "hardware", "armedMs": 900, "fullyDisplayed": true}}));
    let r = notch.wait_for("result", SECS5, |v| v["type"] == "decision.result");
    assert_eq!(r["accepted"], false);
    assert_eq!(r["refusal"], "unknown_request");
    // The notch also has the client channel, limited to `read` and `local`: it sends nothing there.
    let (w, _) = notch.hello();
    let scopes: Vec<&str> = w["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    assert_eq!(scopes, vec!["read", "local"]);
    assert_eq!(
        notch.error_code("settings.set", json!({"scope": "engine", "values": {}})),
        "scope_denied"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn every_label_code_used_by_the_engine_has_both_languages() {
    // Texts are rendered on send: a code without text would show on screen. Every source file of the engine and of the core
    // is read, at any depth, so that no module, however it is split, keeps a code from this test.
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for dir in ["shelltown-engine/src", "shelltown-core/src"] {
        rust_files(&root.join(dir), &mut files);
    }
    let mut seen = 0;
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap();
        let file = path.strip_prefix(&root).unwrap_or(path).display();
        for marker in ["Label::new(\"", "LocalText::code(\""] {
            for piece in text.split(marker).skip(1) {
                let code = piece.split('"').next().unwrap();
                if code.contains('{') {
                    continue;
                }
                seen += 1;
                assert!(
                    shelltown_core::label::has_translation(code),
                    "{code} ({file}) has no text"
                );
            }
        }
    }
    // The walk reached the sources: they hold over a hundred codes.
    assert!(seen > 80, "{seen}");
    for error in [
        "bad_request",
        "not_found",
        "capability_denied",
        "session_active",
        "rate_limited",
        "conflict",
        "cancelled",
        "internal",
    ] {
        assert!(shelltown_core::label::has_translation(&format!(
            "error.{error}"
        )));
    }
}

/// Every `.rs` file under `dir`, at any depth.
fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn bad_arguments_stop_the_engine_with_a_clear_code() {
    let exe = env!("CARGO_BIN_EXE_shelltown-engine");
    for args in [
        vec!["--option-inconnue"],
        vec!["--client-fd"],
        vec!["--client-fd", "abc"],
        vec!["--client-fd", "99"],
    ] {
        let out = std::process::Command::new(exe)
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn the_notch_buttons_open_the_conversation_window_for_a_known_session_only() {
    // "Open the conversation" and "Terminal" on the notch: the page gets `ui.focus` (the conversation is the terminal).
    let b = Bench::short("focus");
    let mut e = b.start_with_notch(&[]);
    let mut notch = e.notch();
    let mut c = e.client();
    c.hello();
    c.ok(
        "demo.start",
        json!({"scenario": "all-states", "seed": 1, "speed": 0}),
    );
    let sid = c.ok("session.list", json!({"limit": 1}))["sessions"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for kind in ["surface.openSession", "surface.openTerminal"] {
        let mark = c.log.len();
        notch.send(&json!({"type": kind, "sessionId": sid}));
        c.rewind(mark);
        let wanted = sid.clone();
        let focus = c.wait_for("ui.focus", SECS5, move |v| {
            v["stream"] == "ui.focus" && v["data"]["sessionId"] == wanted.as_str()
        });
        assert_eq!(focus["data"]["sessionId"], sid.as_str(), "{kind}");
    }
    // A session the engine does not know opens nothing.
    notch.send(&json!({"type": "surface.openSession", "sessionId": "ses_inconnue"}));
    let quiet = c.drain(Duration::from_millis(400));
    assert!(!quiet
        .iter()
        .any(|f| f["stream"] == "ui.focus" && f["data"]["sessionId"] == "ses_inconnue"));
}
