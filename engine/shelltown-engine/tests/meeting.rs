//! Meeting room, protocol side: the simulated meeting of demo mode goes through the engine's real state machine.
//! Meetings with real `claude` processes are in `tools/cc-probe/tests/engine_driven.py` (`meeting` flow).
mod common;
use common::*;
use serde_json::{json, Value};

/// Starts the `meeting` demo; the first events precede the response, so we come back to read them.
fn start_demo(c: &mut Client, speed: u64) {
    let at = c.log.len();
    c.ok(
        "demo.start",
        json!({"scenario": "meeting", "seed": 1, "speed": speed}),
    );
    c.rewind(at);
}

fn create_params(key: &str) -> Value {
    json!({"subject": "Un sujet", "agents": [{}, {"role": "Relecteur"}], "idempotencyKey": key})
}

#[test]
fn the_demo_meeting_seats_agents_at_the_table_talks_in_turn_and_ends_with_a_summary() {
    let b = Bench::new("reunion-demo");
    let mut e = b.start_clients(&[], 2);
    let mut c = e.client();
    c.hello();
    start_demo(&mut c, 25);
    let added = c.wait_event("meeting.added", |_| true);
    let m = &added["data"]["meeting"];
    assert_eq!(m["state"], "running");
    assert_eq!(m["participants"].as_array().unwrap().len(), 3);
    assert_eq!(m["maxTurns"], 12);
    let room = m["roomId"].as_str().unwrap().to_string();
    // The participants are real sessions of the world, seated in the meeting room, flagged as simulated.
    let list = c.ok("session.list", json!({"limit": 50}));
    let seated: Vec<&Value> = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["roomId"] == room.as_str())
        .collect();
    assert_eq!(seated.len(), 3);
    assert!(seated
        .iter()
        .all(|s| s["source"] == "demo" && s["stateSource"] == "simulation"));
    // A second client arriving midway receives the meeting in the snapshot.
    let mut late = e.client();
    let (_, snapshot) = late.hello();
    assert_eq!(snapshot["data"]["meetings"].as_array().unwrap().len(), 1);
    // The speaking turn advances, then the summary arrives.
    let done = c.wait_event("meeting.updated", |v| {
        v["data"]["meeting"]["state"] == "done"
    });
    let m = &done["data"]["meeting"];
    assert_eq!(m["reason"]["code"], "meeting.reason.agreed");
    assert_eq!(m["turnsUsed"], 7);
    assert_eq!(m["speaker"], Value::Null);
    assert!(m["summary"]
        .as_str()
        .unwrap()
        .contains("interface publique"));
    let exchanges = m["exchanges"].as_array().unwrap();
    assert_eq!(exchanges.len(), 8, "seven turns and the summary");
    assert_eq!(exchanges[0]["from"], m["participants"][0]["sessionId"]);
    assert_eq!(exchanges[0]["to"], m["participants"][1]["sessionId"]);
    assert_eq!(
        exchanges[7]["to"],
        Value::Null,
        "the summary is relayed to no one"
    );
    // The demo did play turns in order: 0, 1, 2, 0, 1, 2, 0.
    let froms: Vec<&str> = exchanges
        .iter()
        .map(|x| x["from"].as_str().unwrap())
        .collect();
    let order: Vec<&str> = (0..3)
        .map(|i| m["participants"][i]["sessionId"].as_str().unwrap())
        .collect();
    assert_eq!(
        froms[..7].to_vec(),
        vec![order[0], order[1], order[2], order[0], order[1], order[2], order[0]]
    );
    assert_frames_valid(&c.log);
    // Stopping the demo removes the meeting.
    let at = c.log.len();
    c.ok("demo.stop", json!({}));
    c.rewind(at);
    c.wait_event("meeting.removed", |_| true);
}

#[test]
fn stopping_and_the_limits_of_meeting_create_are_enforced() {
    let b = Bench::new("reunion-arret");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start_demo(&mut c, 1);
    let added = c.wait_event("meeting.added", |_| true);
    let id = added["data"]["meeting"]["id"].as_str().unwrap().to_string();
    // A meeting is running: another one is refused, with the reason.
    let refused = c.request("meeting.create", create_params("cle-un-12345"));
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["code"], "capability_denied");
    assert_eq!(refused["error"]["reason"]["code"], "meeting.busy");
    // Malformed requests: one agent, five agents, too many turns, empty subject, key too short.
    for bad in [
        json!({"subject": "x", "agents": [{}], "idempotencyKey": "cle-un-12345"}),
        json!({"subject": "x", "agents": [{},{},{},{},{}], "idempotencyKey": "cle-un-12345"}),
        json!({"subject": "x", "agents": [{},{}], "maxTurns": 25, "idempotencyKey": "cle-un-12345"}),
        json!({"subject": "  ", "agents": [{},{}], "idempotencyKey": "cle-un-12345"}),
        json!({"subject": "x", "agents": [{},{}], "idempotencyKey": "court"}),
    ] {
        assert_eq!(c.error_code("meeting.create", bad), "bad_request");
    }
    // A subject over the limit: `too_large`, as the protocol lists it.
    assert_eq!(
        c.error_code(
            "meeting.create",
            json!({"subject": "a".repeat(601), "agents": [{},{}], "idempotencyKey": "cle-un-12345"})
        ),
        "too_large"
    );
    assert_eq!(
        c.error_code("meeting.stop", json!({"meetingId": "mtg_inconnue"})),
        "not_found"
    );
    // Stop: the meeting moves to `stopped`, so do its sessions, and nobody speaks any more.
    let at = c.log.len();
    let stopped = c.ok("meeting.stop", json!({"meetingId": id}));
    c.rewind(at);
    assert_eq!(stopped["meeting"]["state"], "stopped");
    assert_eq!(
        stopped["meeting"]["reason"]["code"],
        "meeting.reason.stopped"
    );
    assert_eq!(stopped["meeting"]["speaker"], Value::Null);
    let participants = stopped["meeting"]["participants"]
        .as_array()
        .unwrap()
        .clone();
    // The three sessions move to `stopped`, in any order (the updates are grouped).
    let mut waiting: std::collections::BTreeSet<String> = participants
        .iter()
        .map(|p| p["sessionId"].as_str().unwrap().to_string())
        .collect();
    while !waiting.is_empty() {
        let f = c.wait_for("sessions stopped", SECS5, |v| {
            v["event"] == "session.updated" && v["data"]["patch"]["state"] == "stopped"
        });
        waiting.remove(f["data"]["sessionId"].as_str().unwrap());
    }
    let again = c.ok("meeting.stop", json!({"meetingId": id}));
    assert_eq!(
        again["meeting"]["state"], "stopped",
        "stopping twice changes nothing"
    );
    let quiet = c.drain(std::time::Duration::from_millis(500));
    assert!(
        !quiet
            .iter()
            .any(|f| f["event"] == "meeting.updated" && f["data"]["meeting"]["state"] != "stopped"),
        "no more speaking turns after the stop"
    );
    assert_frames_valid(&c.log);
}
