//! Demo mode: the only one allowed to simulate activity, and it says so.
mod common;
use common::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

fn start(c: &mut Client, scenario: &str, seed: u64, speed: f64) -> Value {
    c.ok(
        "demo.start",
        json!({"scenario": scenario, "seed": seed, "speed": speed}),
    )
}

/// Applies the received events to an in-memory world, as a client would.
#[derive(Default)]
struct World {
    sessions: BTreeMap<String, Value>,
    rooms: BTreeMap<String, Value>,
    tools: BTreeMap<String, Value>,
}
impl World {
    fn apply_all(&mut self, frames: &[Value]) {
        for f in frames {
            self.apply(f);
        }
    }
    fn apply(&mut self, f: &Value) {
        if f["type"] == "snapshot" {
            *self = World::default();
            for s in f["data"]["sessions"].as_array().unwrap() {
                self.sessions
                    .insert(s["id"].as_str().unwrap().into(), s.clone());
            }
            for r in f["data"]["rooms"].as_array().unwrap() {
                self.rooms
                    .insert(r["id"].as_str().unwrap().into(), r.clone());
            }
            for t in f["data"]["tools"].as_array().unwrap() {
                self.tools
                    .insert(t["id"].as_str().unwrap().into(), t.clone());
            }
            return;
        }
        if f["type"] != "event" {
            return;
        }
        let d = &f["data"];
        match f["event"].as_str().unwrap() {
            "session.added" => {
                self.sessions.insert(
                    d["session"]["id"].as_str().unwrap().into(),
                    d["session"].clone(),
                );
            }
            "session.updated" => {
                let s = self
                    .sessions
                    .get_mut(d["sessionId"].as_str().unwrap())
                    .expect("update of an unknown session");
                for (k, v) in d["patch"].as_object().unwrap() {
                    s[k] = v.clone();
                }
            }
            "session.removed" => {
                self.sessions.remove(d["sessionId"].as_str().unwrap());
            }
            "room.added" | "room.updated" => {
                self.rooms
                    .insert(d["room"]["id"].as_str().unwrap().into(), d["room"].clone());
            }
            "room.removed" => {
                self.rooms.remove(d["roomId"].as_str().unwrap());
            }
            "toolstat.updated" => {
                self.tools
                    .insert(d["tool"]["id"].as_str().unwrap().into(), d["tool"].clone());
            }
            _ => {}
        }
    }
    fn demo_sessions(&self) -> Vec<&Value> {
        self.sessions
            .values()
            .filter(|s| s["source"] == "demo")
            .collect()
    }
}

#[test]
fn load_100_30_has_the_documented_composition_and_is_clearly_marked() {
    let b = Bench::new("charge");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let start_at = c.log.len();
    let r = start(&mut c, "load-100-30", 42, 1.0);
    assert_eq!(r["demo"]["active"], true);
    assert_eq!(r["demo"]["scenario"], "load-100-30");
    assert_eq!(r["demo"]["seed"], 42);
    let mut w = World::default();
    w.apply(&s);
    w.apply_all(&c.log[start_at..]);

    let projects: Vec<&Value> = w
        .demo_sessions()
        .into_iter()
        .filter(|s| s["projectId"].is_string())
        .collect();
    assert_eq!(projects.len(), 100, "100 sessions in the project rooms");
    let rooms: Vec<&Value> = w
        .rooms
        .values()
        .filter(|r| r["kind"] == "project")
        .collect();
    assert_eq!(rooms.len(), 30, "30 salles");
    assert!(
        w.rooms.values().any(|r| r["kind"] == "break"),
        "the break room remains"
    );

    // 3 rows, 10 rooms per row, never two rooms in the same place.
    let mut per_row: BTreeMap<u64, u32> = BTreeMap::new();
    let mut slots = BTreeSet::new();
    for r in &rooms {
        *per_row.entry(r["row"].as_u64().unwrap()).or_default() += 1;
        assert!(slots.insert((r["row"].as_u64().unwrap(), r["order"].as_u64().unwrap())));
    }
    assert_eq!(
        per_row.values().copied().collect::<Vec<_>>(),
        vec![10, 10, 10]
    );

    // 10 rooms of 5, 10 of 3, 10 of 2, desks in modules of 4.
    let mut sizes: BTreeMap<u64, u32> = BTreeMap::new();
    for r in &rooms {
        *sizes
            .entry(r["activeSessions"].as_u64().unwrap())
            .or_default() += 1;
        let active = r["activeSessions"].as_u64().unwrap();
        assert_eq!(
            r["seats"].as_u64().unwrap(),
            if active == 5 { 8 } else { 4 }
        );
    }
    assert_eq!(sizes, BTreeMap::from([(2, 10), (3, 10), (5, 10)]));

    // The mix aimed for at the start.
    let mut mix: BTreeMap<String, u32> = BTreeMap::new();
    for s in &projects {
        *mix.entry(s["state"].as_str().unwrap().to_string())
            .or_default() += 1;
    }
    assert_eq!(mix["working"], 35);
    assert_eq!(mix["tool"], 25);
    assert_eq!(mix["waiting_permission"] + mix["waiting_answer"], 5);
    assert_eq!(mix["idle"], 5);
    assert_eq!(mix["break"], 20);
    assert_eq!(mix["done"], 3);
    assert_eq!(mix["error"], 2);
    assert_eq!(mix["unknown"], 5);

    // Everything is flagged as simulation, and nothing else carries the mark.
    for s in w.sessions.values() {
        assert_eq!(s["source"], "demo");
        assert_eq!(s["stateSource"], "simulation");
        assert_eq!(s["provider"]["kind"], "simulation");
        // Those that play a conversation started elsewhere say what the real engine says of such a session.
        if s["provider"]["app"].is_null() {
            assert_eq!(s["capabilities"]["canRead"]["modes"][0], "simulated");
            assert_eq!(s["capabilities"]["canApprove"]["modes"][0], "simulated");
        } else {
            assert_eq!(s["capabilities"]["canRead"]["modes"][0], "transcript");
        }
        if s["state"] == "unknown" || s["state"] == "error" {
            assert!(s["stateReason"].is_object());
        }
    }
    let live_subagents: usize = projects
        .iter()
        .map(|s| {
            s["subagents"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|a| a["state"] == "running")
                .count()
        })
        .sum();
    assert_eq!(live_subagents, 20);

    // Bar: 40 entries, 25 of them MCP, 3 down.
    let demo_tools: Vec<&Value> = w.tools.values().collect();
    assert_eq!(demo_tools.len(), 40);
    assert_eq!(
        demo_tools
            .iter()
            .filter(|t| t["mcpServer"].is_string())
            .count(),
        25
    );
    assert_eq!(
        demo_tools
            .iter()
            .filter(|t| t["outage"].is_object())
            .count(),
        3
    );

    // The Hot desks and a meeting room are in the office, each in its own place, with agents in them, so the default demo
    // shows every special room.
    for (kind, room, seated) in [
        ("hotdesks", "rom_demodesks", 4),
        ("meeting", "rom_demomeeting", 3),
    ] {
        assert_eq!(
            w.demo_sessions()
                .iter()
                .filter(|s| s["roomId"] == room)
                .count(),
            seated,
            "{kind}"
        );
        let found: Vec<&Value> = w.rooms.values().filter(|r| r["kind"] == kind).collect();
        assert_eq!(found.len(), 1, "one {kind} room");
        assert!(
            slots.insert((
                found[0]["row"].as_u64().unwrap(),
                found[0]["order"].as_u64().unwrap()
            )),
            "the {kind} room covers no other room"
        );
    }

    // The world starts without any frame outside the schema.
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

#[test]
fn every_state_and_every_icon_really_show_up_over_time() {
    let b = Bench::new("etats");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "tour", 1, 10.0);
    let frames = c.drain(Duration::from_secs(4));
    let mut states = BTreeSet::new();
    let mut tools = BTreeSet::new();
    for f in &frames {
        if f["event"] == "session.updated" {
            if let Some(s) = f["data"]["patch"]["state"].as_str() {
                states.insert(s.to_string());
            }
            if let Some(i) = f["data"]["patch"]["currentTool"]["icon"].as_str() {
                tools.insert(i.to_string());
            }
        }
    }
    for s in [
        "working",
        "tool",
        "waiting_permission",
        "waiting_answer",
        "idle",
        "break",
        "done",
        "error",
        "stopped",
        "unknown",
    ] {
        assert!(states.contains(s), "state {s} never seen: {states:?}");
    }
    for icon in [
        "terminal",
        "file-read",
        "file-edit",
        "file-write",
        "file-search",
        "web-search",
        "web-fetch",
        "agent",
        "task-list",
        "plan",
        "question",
        "notebook",
        "schedule",
        "worktree",
        "message",
        "skill",
        "mcp",
        "generic",
    ] {
        assert!(tools.contains(icon), "icon {icon} never seen: {tools:?}");
    }
    assert_frames_valid(&frames);
}

#[test]
fn same_seed_same_events_different_seed_different_events() {
    fn run(seed: u64) -> Vec<String> {
        let b = Bench::new("graine");
        let mut e = b.start(&[]);
        let mut c = e.client();
        c.hello();
        start(&mut c, "load-100-30", seed, 0.0);
        // Zero speed: the world is frozen, the starting state depends only on the seed.
        let list = c.ok("session.list", json!({"limit": 200}));
        list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                format!(
                    "{} {} {} {}",
                    s["id"], s["state"], s["title"], s["appearanceSeed"]
                )
            })
            .collect()
    }
    let a = run(42);
    assert_eq!(a, run(42));
    assert_ne!(a, run(43));
    assert_eq!(a.len(), 107);
}

#[test]
fn timeline_is_deterministic_under_the_simulated_clock() {
    // The pure run, without a real clock: same seed, same operations.
    let b = Bench::new("deroule");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let d = c.ok(
        "demo.start",
        json!({"scenario": "load-100-30", "seed": 5, "speed": 20}),
    );
    assert_eq!(d["demo"]["speed"], 20.0);
    // The simulated clock runs at 20x, but the ticks are real time: on a loaded machine fewer of them happen in two seconds.
    // Measure the rate over as long as it takes to see enough updates (at most 15 s), and scale the merging caps by the time observed.
    let started = std::time::Instant::now();
    let mut frames = c.drain(Duration::from_secs(2));
    let count = |frames: &[Value], events: &[&str]| {
        frames
            .iter()
            .filter(|f| events.iter().any(|e| f["event"] == *e))
            .count()
    };
    while count(&frames, &["session.updated"]) <= 300 && started.elapsed() < Duration::from_secs(15)
    {
        frames.extend(c.drain(Duration::from_secs(1)));
    }
    let windows = (started.elapsed().as_secs_f64() / 2.0).max(1.0);
    let cap = |n: usize| (n as f64 * windows).ceil() as usize;
    let updates = count(&frames, &["session.updated"]);
    // Expected in real time: 40 to 60 per second. At speed 20, over 2 s, far more, but merged over 100 ms per session.
    assert!(updates > 300, "{updates} updates");
    assert!(
        updates < cap(2_400),
        "{updates}: merging at 100 ms per session must cap this"
    );
    let tools = count(&frames, &["toolstat.updated"]);
    assert!(
        tools > 0 && tools <= cap(40 * 9),
        "merging at 250 ms per entry: {tools}"
    );
    // Four or five windows of 500 ms in two seconds, and one more for a flush before an answer.
    let counters = count(&frames, &["usage.updated"]);
    assert!(
        counters > 0 && counters <= cap(6),
        "merging at 500 ms: {counters}"
    );
    assert_frames_valid(&frames);
}

#[test]
fn stop_removes_everything_it_added_and_the_world_is_back() {
    let b = Bench::new("arret-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let mut w = World::default();
    w.apply(&s);
    let rooms_before = w.rooms.len();
    let at = c.log.len();
    start(&mut c, "load-100-30", 1, 10.0);
    c.drain(Duration::from_millis(300));
    let r = c.ok("demo.stop", json!({}));
    assert_eq!(r["demo"]["active"], false);
    w.apply_all(&c.log[at..]);
    assert_eq!(
        w.sessions.len(),
        0,
        "the simulated sessions leave the world"
    );
    assert_eq!(w.rooms.len(), rooms_before);
    assert!(c.log[at..].iter().any(|f| f["event"] == "session.removed"
        && f["data"]["reason"]["code"] == "session.removed.demo"));
    assert!(c.log[at..]
        .iter()
        .any(|f| f["event"] == "demo.updated" && f["data"]["demo"]["active"] == false));
    // Nothing arrives any more.
    let quiet = c.drain(Duration::from_millis(400));
    assert!(quiet.iter().all(|f| f["type"] == "heartbeat"), "{quiet:?}");
    // Nothing from the demo was written to the database.
    assert_eq!(c.ok("session.list", json!({"archived": true}))["total"], 0);
}

#[test]
fn unknown_scenario_is_refused_and_restart_replaces_the_run() {
    let b = Bench::new("scenario");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    assert_eq!(
        c.error_code("demo.start", json!({"scenario": "inconnu"})),
        "not_found"
    );
    assert_eq!(
        c.error_code("demo.start", json!({"scenario": "../evil"})),
        "bad_request"
    );
    start(&mut c, "all-states", 1, 1.0);
    start(&mut c, "frozen-break", 1, 1.0);
    let list = c.ok("session.list", json!({"limit": 200}));
    assert!(list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["state"] == "break"));
    assert_eq!(list["sessions"].as_array().unwrap().len(), 100);
    let quiet = c.drain(Duration::from_millis(500));
    assert!(
        quiet.iter().all(|f| f["type"] == "heartbeat"),
        "frozen: {quiet:?}"
    );
}

#[test]
fn permission_burst_puts_twenty_sessions_on_hold_within_the_same_second() {
    let b = Bench::new("rafale");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "permission-burst", 1, 10.0);
    let frames = c.drain(Duration::from_secs(2));
    let asked: Vec<&Value> = frames
        .iter()
        .filter(|f| f["event"] == "permission.requested")
        .collect();
    assert_eq!(asked.len(), 20);
    let first = asked.first().unwrap()["at"].as_u64().unwrap();
    let last = asked.last().unwrap()["at"].as_u64().unwrap();
    assert!(
        last - first < 1000,
        "within the same second: {}",
        last - first
    );
    for a in &asked {
        assert_eq!(a["data"]["permission"]["state"], "pending");
        assert!(a["data"]["permission"]["id"]
            .as_str()
            .unwrap()
            .starts_with("prm_"));
        // No decision command towards a client.
        assert!(a.to_string().find("fingerprint").is_none());
    }
    // `waiting_*` goes out at once, without waiting for the 100 ms window.
    let waiting = frames
        .iter()
        .filter(|f| {
            f["event"] == "session.updated" && f["data"]["patch"]["state"] == "waiting_permission"
        })
        .count();
    assert_eq!(waiting, 20);
    // The scenario refuses on its own: the request settles, with a known state.
    let later = c.drain(Duration::from_secs(4));
    let settled = later
        .iter()
        .filter(|f| f["event"] == "permission.resolved")
        .count();
    assert_eq!(settled, 20);
    assert!(later
        .iter()
        .filter(|f| f["event"] == "permission.resolved")
        .all(|f| f["data"]["permission"]["state"] == "denied"));
}

#[test]
fn growth_scenario_builds_rooms_and_sessions_one_by_one() {
    let b = Bench::new("croissance");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "growth", 1, 20.0);
    let frames = c.drain(Duration::from_secs(4));
    let rooms = frames.iter().filter(|f| f["event"] == "room.added").count();
    let sessions = frames
        .iter()
        .filter(|f| f["event"] == "session.added")
        .count();
    assert!(rooms >= 2, "{rooms}");
    assert!(sessions >= 5, "{sessions}");
    // A room grows by modules of 4, without changing place.
    let mut seen: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for f in &frames {
        if f["event"] == "room.added" || f["event"] == "room.updated" {
            let r = &f["data"]["room"];
            let place = (r["row"].as_u64().unwrap(), r["order"].as_u64().unwrap());
            let id = r["id"].as_str().unwrap().to_string();
            if let Some(old) = seen.insert(id, place) {
                assert_eq!(old, place, "a room never changes place");
            }
            assert_eq!(r["seats"].as_u64().unwrap() % 4, 0);
        }
    }
}

#[test]
fn heavy_conversation_pages_deterministically_and_has_ten_thousand_messages() {
    let b = Bench::new("lourde");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "load-100-30", 42, 0.0);
    let list = c.ok("session.list", json!({"limit": 200}));
    let heavy = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["stats"]["messages"] == 10_000)
        .expect("session lourde")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let page = c.ok("transcript.page", json!({"sessionId": heavy, "limit": 100}));
    assert_eq!(page["total"], 10_000);
    let messages = page["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 100);
    assert_eq!(messages.last().unwrap()["ordinal"], 9_999);
    let older = c.ok("transcript.page", json!({"sessionId": heavy, "limit": 50, "cursor": page["olderCursor"], "direction": "older"}));
    assert_eq!(
        older["messages"].as_array().unwrap().last().unwrap()["ordinal"],
        9_899
    );
    // Deterministic: rereading gives the same bytes.
    let again = c.ok("transcript.page", json!({"sessionId": heavy, "limit": 100}));
    assert_eq!(page["messages"], again["messages"]);
    // The announced mix: mostly text, some code and tools too.
    let mut kinds = BTreeSet::new();
    let start_page = c.ok(
        "transcript.page",
        json!({"sessionId": heavy, "limit": 200, "cursor": "o:400", "direction": "older"}),
    );
    for m in start_page["messages"].as_array().unwrap() {
        for bl in m["blocks"].as_array().unwrap() {
            kinds.insert(bl["kind"].as_str().unwrap().to_string());
        }
    }
    for k in ["text", "code", "diff", "tool"] {
        assert!(kinds.contains(k), "{k} : {kinds:?}");
    }
}

#[test]
fn simulated_send_answers_with_a_live_reply_and_final_version_wins() {
    let b = Bench::new("envoi");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 10.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let session = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["state"] == "idle")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sub = c.ok("transcript.subscribe", json!({"sessionId": session}));
    assert!(sub["headRev"].is_u64());
    let mark = c.log.len();
    let r = c.ok(
        "session.send",
        json!({"sessionId": session, "clientMessageId": "client-0001", "text": "bonjour"}),
    );
    assert_eq!(r["delivery"], "started");
    let id = r["messageId"].as_str().unwrap().to_string();
    // Same key: same answer, no new action.
    let again = c.ok(
        "session.send",
        json!({"sessionId": session, "clientMessageId": "client-0001", "text": "bonjour"}),
    );
    assert_eq!(again["messageId"], id.as_str());
    c.rewind(mark);
    let done = c.wait_for("the reply", Duration::from_secs(10), |v| {
        v["event"] == "message.upserted" && v["data"]["message"]["role"] == "assistant"
    });
    assert_eq!(done["seq"], done["data"]["message"]["rev"]);
    assert_eq!(done["data"]["message"]["status"], "complete");
    // The CLI draws the reply in its terminal: the transcript feed brings it whole, never in pieces.
    assert!(done["data"]["message"].get("deltaSeq").is_none());
    assert!(!c.log.iter().any(|v| v["stream"] == "message.delta"));
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

#[test]
fn the_raw_log_replays_the_past_then_streams_only_to_its_subscribers() {
    let b = Bench::new("journal");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 10.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let session = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["state"] == "idle")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        c.error_code("journal.subscribe", json!({"sessionId": "ses_inconnue"})),
        "not_found"
    );
    // Nothing is sent as long as the journal is not open.
    c.ok(
        "session.send",
        json!({"sessionId": session, "clientMessageId": "client-0001", "text": "avant"}),
    );
    let past = c.ok("journal.subscribe", json!({"sessionId": session}));
    let entries = past["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|x| x["kind"] == "message" && x["input"] == "avant"),
        "{entries:?}"
    );
    assert!(entries
        .windows(2)
        .all(|w| w[0]["id"].as_u64() < w[1]["id"].as_u64()));
    // One more line arrives as it happens, with the secret masked.
    let mark = c.log.len();
    c.ok(
        "session.send",
        json!({"sessionId": session, "clientMessageId": "client-0002", "text": "clé sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA fin"}),
    );
    c.rewind(mark);
    let line = c.wait_for("journal line", SECS5, |v| {
        v["stream"] == "journal.entry" && v["data"]["entry"]["kind"] == "message"
    });
    let text = line["data"]["entry"]["input"].as_str().unwrap();
    assert!(!text.contains("AAAAAAAAAAAA"), "{text}");
    c.ok("journal.unsubscribe", json!({"sessionId": session}));
    c.ok(
        "session.send",
        json!({"sessionId": session, "clientMessageId": "client-0003", "text": "après"}),
    );
    let after = c.drain(Duration::from_millis(700));
    assert!(
        after.iter().all(|v| v["stream"] != "journal.entry"),
        "journal.entry received after journal.unsubscribe"
    );
}

#[test]
fn simulated_stop_answer_and_model_follow_the_capabilities() {
    let b = Bench::new("gestes");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 1.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let find = |state: &str| {
        list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["state"] == state)
            .unwrap()
            .clone()
    };
    let working = find("working");
    let mark = c.log.len();
    let r = c.ok(
        "session.stop",
        json!({"sessionId": working["id"], "mode": "interrupt"}),
    );
    assert_eq!(r["status"], "requested");
    c.rewind(mark);
    c.wait_state(working["id"].as_str().unwrap(), "idle");
    // A question is answered and the model changed in the CLI itself: Shelltown has no verb for either, simulation included.
    let waiting = find("waiting_answer");
    for (method, params) in [
        (
            "session.answer",
            json!({"sessionId": waiting["id"], "questionId": "qst_demo0001", "answers": {}}),
        ),
        (
            "session.setModel",
            json!({"sessionId": working["id"], "model": "demo-model"}),
        ),
    ] {
        assert_eq!(c.error_code(method, params), "method_not_found");
    }
    let details = c.ok("session.details", json!({"sessionId": working["id"]}));
    assert!(details["details"].get("models").is_none(), "{details}");
    assert_eq!(
        c.error_code(
            "session.resume",
            json!({"sessionId": working["id"], "idempotencyKey": "cle-00001"})
        ),
        "capability_denied"
    );
    // A demo permission request can be looked at, it is not decided here.
    assert_eq!(c.ok("permission.openSurface", json!({}))["opened"], false);
}

#[test]
fn a_stopped_demo_session_has_no_screen_and_resumes_at_a_prompt() {
    let b = Bench::new("stopped-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 10.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let stopped = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["state"] == "stopped" && s["terminal"]["hosted"] == true)
        .expect("a stopped hosted session")
        .clone();
    // No process, so no screen: the window shows the placard, which offers to resume.
    assert!(stopped["terminal"]["screen"].is_null(), "{stopped}");
    assert_eq!(stopped["capabilities"]["canResume"]["allowed"], true);
    let id = stopped["id"].as_str().unwrap();
    let mark = c.log.len();
    c.ok(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "cle-reprise-1"}),
    );
    c.rewind(mark);
    c.wait_state(id, "idle");
    let list = c.ok("session.list", json!({"limit": 50}));
    let after = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .expect("the resumed session");
    assert_eq!(after["terminal"]["screen"], "idle", "{after}");
}

#[test]
fn a_demo_session_held_elsewhere_has_no_screen_like_a_real_one() {
    let b = Bench::new("terminal-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 10.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let t = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        // Every other simulated session plays one Shelltown hosts: only those held by another application are not.
        .find(|s| s["terminal"]["hosted"] != true)
        .expect("a session held elsewhere")
        .clone();
    assert!(t["provider"]["app"].is_string(), "{t}");
    assert_eq!(t["terminal"]["level"], "none", "{t}");
    let refused = c.request("terminal.subscribe", json!({"sessionId": t["id"]}));
    assert_eq!(refused["error"]["code"], "capability_denied", "{refused}");
    assert_eq!(refused["error"]["reason"]["code"], "term.no_screen");
    assert_eq!(
        c.error_code(
            "terminal.unsubscribe",
            json!({"subscriptionId": "sub_inconnu"})
        ),
        "not_found"
    );
}

#[test]
fn a_simulated_hosted_session_shows_a_drawn_terminal_screen_and_echoes_typing_but_drops_replies() {
    let b = Bench::new("terminal-demo-hosted");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 10.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let t = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["terminal"]["hosted"] == true)
        .expect("a simulated hosted session")
        .clone();
    assert_eq!(t["terminal"]["level"], "live_screen");
    assert!(["idle", "busy"].contains(&t["terminal"]["screen"].as_str().unwrap()));
    let sub = c.ok(
        "terminal.subscribe",
        json!({"sessionId": t["id"], "cols": 100, "rows": 30}),
    );
    assert_eq!(sub["level"], "live_screen");
    assert_eq!(sub["readOnly"], false);
    assert_eq!(sub["notice"]["code"], "term.hosted");
    let id = sub["subscriptionId"].as_str().unwrap().to_string();
    let wanted = id.clone();
    let first = c.wait_for("the screen", SECS5, move |v| {
        v["stream"] == "terminal.frame"
            && v["data"]["subscriptionId"] == wanted.as_str()
            && v["data"]["kind"] == "screen"
    });
    assert_eq!(first["data"]["encoding"], "base64");
    let r = c.ok(
        "terminal.input",
        json!({"subscriptionId": id, "data": "hi\u{1b}[12;40R"}),
    );
    assert_eq!(
        (r["accepted"].as_u64(), r["dropped"].as_u64()),
        (Some(2), Some(8))
    );
    c.ok(
        "terminal.resize",
        json!({"subscriptionId": id, "cols": 90, "rows": 24}),
    );
}

#[test]
fn demo_conversations_carry_drawn_images_that_media_get_serves() {
    let b = Bench::new("images");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "load-100-30", 42, 0.0);
    let list = c.ok("session.list", json!({"limit": 200}));
    let heavy = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["stats"]["messages"] == 10_000)
        .expect("session lourde")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let page = c.ok(
        "transcript.page",
        json!({"sessionId": heavy, "limit": 200, "cursor": "o:400", "direction": "older"}),
    );
    let mut found = None;
    for m in page["messages"].as_array().unwrap() {
        for bl in m["blocks"].as_array().unwrap() {
            if bl["kind"] == "image" && bl["state"] == "available" {
                found = Some(bl["media"].clone());
            }
        }
    }
    let media = found.expect("an image drawn in this page");
    assert_eq!(media["mime"], "image/png");
    let got = c.ok("media.get", json!({"mediaId": media["id"]}));
    assert_eq!(got["eof"], true);
    assert_eq!(got["media"]["size"], media["size"]);
    let data = got["data"].as_str().unwrap();
    // "iVBORw0KGgo" is the PNG signature in base64.
    assert!(
        data.starts_with("iVBORw0KGgo"),
        "{}",
        &data[..20.min(data.len())]
    );
}

#[test]
fn demo_projects_have_invented_memories_and_real_ones_stay_out() {
    let b = Bench::new("memoires");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    // Without the demo, nothing is read from the (empty) personal folders: no counters.
    assert_eq!(c.ok("memory.summary", json!({}))["projects"], json!([]));
    start(&mut c, "load-100-30", 42, 0.0);
    let sum = c.ok("memory.summary", json!({}));
    let projects = sum["projects"].as_array().unwrap();
    assert!(projects.len() >= 30, "every demo project has memories");
    assert!(projects
        .iter()
        .all(|p| p["count"].as_u64().unwrap() >= 4 && p["latestAt"].is_u64()));
    let id = projects[0]["projectId"].as_str().unwrap().to_string();
    let list = c.ok("memory.list", json!({"projectId": id}));
    let providers = list["providers"].as_array().unwrap();
    assert_eq!(providers[0]["provider"], "claude");
    assert_eq!(providers[1]["provider"], "codex");
    assert_eq!(providers[0]["status"], "ok");
    let types: BTreeSet<&str> = providers[0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["type"].as_str().unwrap())
        .collect();
    assert!(types.contains("user") && types.contains("feedback") && types.contains("project"));
    assert!(providers[1]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m["type"].is_null() && m["origin"]["kind"] == "codex_thread"));
    assert!(providers[0]["indexes"][0]["text"]
        .as_str()
        .unwrap()
        .contains("]("));
    assert_eq!(
        c.error_code("memory.list", json!({"projectId": "prj_inconnu"})),
        "not_found"
    );
    assert_eq!(c.error_code("memory.list", json!({})), "bad_request");
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

#[test]
fn demo_sessions_have_changes_and_checks_for_the_review() {
    let b = Bench::new("revue");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "load-100-30", 42, 0.0);
    let list = c.ok("session.list", json!({"limit": 200}));
    let mut with_files = 0;
    let (mut passed, mut failed) = (0, 0);
    for s in list["sessions"].as_array().unwrap() {
        let started = std::time::Instant::now();
        let r = c.ok("session.changes", json!({"sessionId": s["id"]}));
        if s["stats"]["messages"] == 10_000 {
            assert!(
                started.elapsed().as_secs() < 10,
                "the heavy conversation reads in bounded time"
            );
        }
        let files = r["files"].as_array().unwrap();
        assert!(files.len() <= 200 && r["checks"].as_array().unwrap().len() <= 60);
        for f in files {
            let display = f["path"]["display"].as_str().unwrap();
            assert!(
                !display.starts_with('/'),
                "never an absolute path: {display}"
            );
            assert!(f["edits"].as_u64().unwrap() >= 1);
        }
        with_files += usize::from(!files.is_empty());
        for k in r["checks"].as_array().unwrap() {
            match k["outcome"].as_str().unwrap() {
                "passed" => passed += 1,
                "failed" => failed += 1,
                _ => {}
            }
        }
    }
    assert!(with_files > 0, "some demo sessions changed files");
    assert!(passed > 0 && failed > 0, "passed {passed}, failed {failed}");
    assert_eq!(
        c.error_code("session.changes", json!({"sessionId": "ses_inconnu"})),
        "not_found"
    );
}

#[test]
fn demo_sessions_print_a_pull_request_address_and_answer_a_simulated_state_without_running_gh() {
    let b = Bench::new("pr-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello_with(json!(null), "fr");
    start(&mut c, "all-states", 42, 0.0);
    let list = c.ok("session.list", json!({"limit": 200}));
    let mut found = None;
    for s in list["sessions"].as_array().unwrap() {
        let r = c.ok("session.changes", json!({"sessionId": s["id"]}));
        if let Some(l) = r["pullRequests"].as_array().and_then(|a| a.first()) {
            found = Some((s["id"].clone(), l.clone()));
            break;
        }
    }
    let (session, link) = found.expect("a demo conversation opens a pull request");
    assert_eq!(link["kind"], "pull");
    assert_eq!(link["owner"], "acme");
    assert_eq!(link["repo"], "widgets");
    assert_eq!(link["number"], 128);
    // The state is drawn by the engine, in the language of the demo; nothing is asked of a native helper nor of `gh`.
    let r = c.ok(
        "pullRequest.status",
        json!({"sessionId": session, "owner": "acme", "repo": "widgets", "number": 128}),
    );
    assert_eq!(r["access"], "granted");
    assert_eq!(r["pending"], false);
    let info = &r["pullRequest"];
    assert_eq!(info["state"], "open");
    assert_eq!(info["reviewDecision"], "changes_requested");
    assert!(info["title"].as_str().unwrap().contains("session"));
    assert_eq!(info["checks"].as_array().unwrap().len(), 5);
    assert_eq!(info["comments"].as_array().unwrap().len(), 2);
    assert_eq!(info["comments"][0]["kind"], "review");
    // Only what the conversation printed.
    assert_eq!(
        c.error_code(
            "pullRequest.status",
            json!({"sessionId": session, "owner": "acme", "repo": "widgets", "number": 129})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "project.requestGhAccess",
            json!({"projectId": list["sessions"][0]["projectId"], "enabled": true})
        ),
        "not_found",
        "a demo project has no folder to read"
    );
}

#[test]
fn demo_sessions_produce_fictional_deliverables_that_can_be_listed_but_not_opened() {
    let b = Bench::new("livrables-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "load-100-30", 42, 0.0);
    let list = c.ok("session.list", json!({"limit": 200}));
    let mut report = None;
    let mut image = None;
    let mut artifact = None;
    let mut formats = BTreeSet::new();
    for s in list["sessions"].as_array().unwrap() {
        let r = c.ok("session.deliverables", json!({"sessionId": s["id"]}));
        for d in r["deliverables"].as_array().unwrap() {
            if d["kind"] == "artifact" {
                assert!(d["path"].is_null(), "an artifact has no file");
                assert!(d["artifact"]["url"]
                    .as_str()
                    .unwrap()
                    .starts_with("https://claude.ai/artifact/"));
                assert_eq!(d["openable"], false, "a demo's artifact is fictional");
                if artifact.is_none() && d["versionsOmitted"] == 0 {
                    artifact = Some((s["id"].clone(), d.clone()));
                }
                continue;
            }
            assert!(d["artifact"].is_null(), "a file is not an artifact");
            let display = d["path"]["display"].as_str().unwrap();
            assert!(
                !display.starts_with('/'),
                "never an absolute path: {display}"
            );
            assert_eq!(d["openable"], false, "a demo project has no folder to open");
            formats.insert(d["format"].as_str().unwrap().to_string());
            if d["format"] == "png" && image.is_none() {
                image = Some((s["id"].clone(), d["id"].clone()));
            }
            if display == "reports/q3-summary.md" && report.is_none() && d["versionsOmitted"] == 0 {
                report = Some((s["id"].clone(), d.clone()));
            }
        }
    }
    for f in ["md", "csv", "html", "svg", "png"] {
        assert!(formats.contains(f), "{f} missing from {formats:?}");
    }
    let (session, report) = report.expect("a demo session wrote the report");
    let versions = report["versions"].as_array().unwrap();
    assert!(versions.len() >= 2, "the report is written twice");
    assert_eq!(versions[0]["how"], "create");
    assert_eq!(versions[1]["how"], "rewrite");
    assert_ne!(versions[0]["text"], versions[1]["text"]);
    // An image of the demo is drawn by the engine, never read from disk.
    let (image_session, image_id) = image.expect("a demo session wrote an image");
    let read = c.ok(
        "deliverable.read",
        json!({"sessionId": image_session, "deliverableId": image_id}),
    );
    assert_eq!(read["mime"], "image/png");
    assert!(read["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    assert_eq!(
        c.error_code(
            "deliverable.read",
            json!({"sessionId": session, "deliverableId": report["id"]})
        ),
        "capability_denied",
        "a report is not an image"
    );
    // Nothing to open on disk in demo mode.
    assert_eq!(
        c.error_code(
            "deliverable.open",
            json!({"sessionId": session, "deliverableId": report["id"], "action": "reveal"})
        ),
        "not_found"
    );
    // A Claude artifact published twice is one deliverable with two versions, the latest title, and is never opened.
    let (art_session, art) = artifact.expect("a demo session published an artifact");
    let versions = art["versions"].as_array().unwrap();
    assert!(versions.len() >= 2, "the artifact is published twice");
    assert_eq!(versions[0]["how"], "create");
    assert_eq!(versions[1]["how"], "rewrite");
    assert!(art["artifact"]["title"]
        .as_str()
        .is_some_and(|t| !t.is_empty()));
    assert_eq!(art["format"], "");
    for action in ["open", "reveal"] {
        assert_eq!(
            c.error_code(
                "deliverable.open",
                json!({"sessionId": art_session, "deliverableId": art["id"], "action": action})
            ),
            "not_found"
        );
    }
    assert_eq!(
        c.error_code("session.deliverables", json!({"sessionId": "ses_inconnu"})),
        "not_found"
    );
    // A project list for a demo project.
    let some_project = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|s| s["projectId"].as_str())
        .expect("a demo session belongs to a project");
    let pl = c.ok("project.deliverables", json!({"projectId": some_project}));
    assert!(pl["items"].as_array().unwrap().len() <= 200);
    for i in pl["items"].as_array().unwrap() {
        for v in i["deliverable"]["versions"].as_array().unwrap() {
            assert!(v["text"].is_null());
        }
    }
    assert_frames_valid(&c.log);
}

#[test]
fn demo_capabilities_are_invented_and_cover_every_state() {
    let b = Bench::new("capacites-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "load-100-30", 42, 0.0);
    let project = c.ok("memory.summary", json!({}))["projects"][0]["projectId"]
        .as_str()
        .expect("a demo project")
        .to_string();
    let session = c.ok("session.list", json!({"limit": 1}))["sessions"][0]["id"]
        .as_str()
        .expect("a demo session")
        .to_string();
    let none = c.ok("capabilities.get", json!({"projectId": project}));
    assert_eq!(none["live"]["known"], false);
    let live = c.ok(
        "capabilities.get",
        json!({"projectId": project, "sessionId": session}),
    );
    assert_eq!(live["live"], json!({"known": true, "reason": null}));
    let states: BTreeSet<&str> = live["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["state"].as_str().unwrap())
        .collect();
    for s in [
        "loaded",
        "not_loaded",
        "disabled",
        "needs_approval",
        "available",
    ] {
        assert!(states.contains(s), "{states:?}");
    }
    let kinds: BTreeSet<&str> = live["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.len(), 4);
    assert!(live["providers"][1]["provider"] == "codex");
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

/// The text a drawn screen frame carries (base64, standard alphabet).
fn screen_text(frame: &Value) -> String {
    String::from_utf8_lossy(&base64_decode(frame["data"]["data"].as_str().unwrap())).into_owned()
}

fn first_screen(c: &mut Client, sid: &str) -> (String, String) {
    let sub = c.ok(
        "terminal.subscribe",
        json!({"sessionId": sid, "cols": 100, "rows": 30}),
    );
    assert_eq!(sub["level"], "live_screen", "{sub}");
    let id = sub["subscriptionId"].as_str().unwrap().to_string();
    let wanted = id.clone();
    let frame = c.wait_for("the drawn screen", SECS5, move |v| {
        v["stream"] == "terminal.frame"
            && v["data"]["subscriptionId"] == wanted.as_str()
            && v["data"]["kind"] == "screen"
    });
    (id, screen_text(&frame))
}

#[test]
fn the_demo_is_hosted_and_shows_an_outbox_and_notices_around_its_terminals() {
    let b = Bench::new("demo-around");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "all-states", 3, 1.0);
    let list = c.ok("session.list", json!({"limit": 50}));
    let sessions = list["sessions"].as_array().unwrap();
    // Every simulated session is hosted but the two held by another application, one continuable and one refused.
    let held: Vec<&Value> = sessions
        .iter()
        .filter(|s| s["terminal"]["hosted"] != true)
        .collect();
    assert_eq!(held.len(), 2, "{held:#?}");
    assert!(held.iter().all(|s| s["provider"]["app"].is_string()));
    // Each CLI has a drawn screen of its own, with its name as text and no brand logo.
    let codex = sessions
        .iter()
        .find(|s| s["experimental"] == true && s["terminal"]["hosted"] == true)
        .expect("a simulated Codex");
    let (_, screen) = first_screen(&mut c, codex["id"].as_str().unwrap());
    assert!(
        screen.contains("Codex") && !screen.contains("Claude Code"),
        "{screen}"
    );
    let (_, screen) = first_screen(&mut c, "ses_demo0000");
    assert!(screen.contains("Claude Code"), "{screen}");
    assert!(
        !screen.contains('\u{259b}'),
        "no copy of a brand mark: {screen}"
    );
    // The outbox: one message waiting for an empty prompt, one that may already have been delivered.
    let shown = sessions.iter().find(|s| s["id"] == "ses_demo0000").unwrap();
    assert_eq!(shown["outbox"]["queued"], 1, "{shown}");
    let queued = c.ok("session.outbox", json!({"sessionId": "ses_demo0000"}))["items"].clone();
    assert_eq!(queued[0]["state"], "queued", "{queued}");
    let failed = c.ok("session.outbox", json!({"sessionId": "ses_demo0002"}))["items"].clone();
    assert_eq!(failed[0]["state"], "failed", "{failed}");
    assert_eq!(failed[0]["maybeDelivered"], true);
    let id = failed[0]["messageId"].clone();
    let again = c.ok(
        "session.retrySend",
        json!({"sessionId": "ses_demo0002", "messageId": id}),
    );
    assert_eq!(again["delivery"], "unconfirmed", "{again}");
    assert_eq!(again["warnings"][0]["code"], "notice.send_unconfirmed");
    let at = c.cursor_position();
    let forced = c.ok(
        "session.retrySend",
        json!({"sessionId": "ses_demo0002", "messageId": id, "force": true}),
    );
    assert_eq!(forced["delivery"], "started", "{forced}");
    c.rewind(at);
    c.wait_event("outbox.updated", |v| {
        v["data"]["sessionId"] == "ses_demo0002" && v["data"]["items"] == json!([])
    });
    c.ok(
        "session.discardSend",
        json!({"sessionId": "ses_demo0000", "messageId": queued[0]["messageId"]}),
    );
    assert_eq!(
        c.ok("session.outbox", json!({"sessionId": "ses_demo0000"}))["items"],
        json!([])
    );
    // The notices: a handover that links the other conversation, a conversation back from the archives.
    let details = c.ok("session.details", json!({"sessionId": "ses_demo0001"}));
    let notices = details["details"]["notices"].as_array().unwrap();
    assert!(
        notices
            .iter()
            .any(|n| n["label"]["code"] == "notice.handover_to"
                && n["link"]["sessionId"] == "ses_demo0003"),
        "{details}"
    );
    let details = c.ok("session.details", json!({"sessionId": "ses_demo0000"}));
    assert_eq!(
        details["details"]["notices"][0]["label"]["code"],
        "notice.unarchived"
    );
}

#[test]
fn the_demo_meeting_shows_its_relays_in_the_participants_drawn_terminals() {
    let b = Bench::new("demo-meeting-screens");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    start(&mut c, "meeting", 5, 20.0);
    let (_, screen) = first_screen(&mut c, "ses_demo0001");
    assert!(screen.contains("Claude Code"), "{screen}");
    // The meeting talks: a relay is pasted into a participant's terminal, which is drawn again.
    let frame = c.wait_for(
        "a relay drawn in a terminal",
        Duration::from_secs(15),
        |v| {
            v["stream"] == "terminal.frame"
                && v["data"]["kind"] == "screen"
                && screen_text(v).contains("<<<")
        },
    );
    assert!(screen_text(&frame).contains("Claude Code"));
}
