//! Continuity (issue #39): what a quit would stop, and what a session that the app was driving looks like after a relaunch.
//! No real `claude`: the driven sessions are real local sessions turned into driven ones in the database between two runs.
mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

fn impact(c: &mut Client) -> Value {
    c.ok("host.quitImpact", json!({}))
}

/// Starts the demo and waits until one of its simulated sessions is at work (working, running a tool or waiting).
fn demo_at_work(c: &mut Client, scenario: &str) {
    let before = c.cursor_position();
    c.ok(
        "demo.start",
        json!({"scenario": scenario, "seed": 1, "speed": 10.0}),
    );
    // Its first sessions may come before the answer.
    c.rewind(before);
    c.wait_for("a simulated session at work", SECS5, |v| {
        let (id, state) = match v["event"].as_str() {
            Some("session.added") => (&v["data"]["session"]["id"], &v["data"]["session"]["state"]),
            Some("session.updated") => (&v["data"]["sessionId"], &v["data"]["patch"]["state"]),
            _ => return false,
        };
        id.as_str().is_some_and(|id| id.starts_with("ses_demo"))
            && ["working", "tool", "waiting_permission", "waiting_answer"]
                .contains(&state.as_str().unwrap_or(""))
    });
}

#[test]
fn quit_impact_counts_the_work_a_quit_would_stop_and_nothing_else() {
    let b = Bench::new("quit-impact");
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    assert_eq!(
        impact(&mut c),
        json!({"sessions": 0, "meetings": 0, "queuedMessages": 0}),
        "nothing running: nothing to confirm"
    );
    // Demo: the simulated sessions stop nothing real, so a quit asks nothing, even with twenty of them waiting for a permission
    // and others at work (issue #91).
    demo_at_work(&mut c, "permission-burst");
    assert_eq!(
        impact(&mut c),
        json!({"sessions": 0, "meetings": 0, "queuedMessages": 0})
    );
    // The demo's meeting is simulated too: no meeting to stop.
    let before = c.cursor_position();
    c.ok(
        "demo.start",
        json!({"scenario": "meeting", "seed": 1, "speed": 1.0}),
    );
    c.rewind(before);
    c.wait_for("the simulated meeting runs", SECS5, |v| {
        (v["event"] == "meeting.added" || v["event"] == "meeting.updated")
            && v["data"]["meeting"]["state"] == "running"
    });
    assert_eq!(
        impact(&mut c),
        json!({"sessions": 0, "meetings": 0, "queuedMessages": 0})
    );
}

#[test]
fn a_real_session_at_work_beside_the_demo_is_the_only_work_counted() {
    let b = Bench::new("quit-impact-real");
    let repo = b.repo("shop", "main");
    let anchor = Sleeper::new();
    b.write_session(anchor.pid(), UUID_A, &repo, "idle", &[]);
    let t = tui(&b, &[]);
    let mut e = b.start(&t.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = session_in(&snap, UUID_A)["projectId"].clone();
    // A CLI hosted in Shelltown's own terminal, in a turn that only Escape ends: real work a quit would stop.
    let r = c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "quit-real", "prompt": "NEVER_ENDS please"}),
    );
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    c.wait_for("the hosted CLI at work", Duration::from_secs(15), |v| {
        v["event"] == "session.updated"
            && v["data"]["sessionId"] == sid.as_str()
            && v["data"]["patch"]["state"] == "working"
    });
    // The demo starts beside it, with simulated sessions at work: only the real one counts.
    demo_at_work(&mut c, "permission-burst");
    let r = impact(&mut c);
    assert_eq!(
        (&r["sessions"], &r["meetings"]),
        (&json!(1), &json!(0)),
        "{r}"
    );
}

#[test]
fn quit_impact_is_refused_before_the_welcome() {
    let b = Bench::new("quit-impact-sync");
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    // The host asks over the page's channel: before the page has said hello, the answer is "not synchronised" and the host asks
    // the person without counts.
    assert_eq!(c.error_code("host.quitImpact", json!({})), "not_synced");
}

/// The session is in this state, now or soon.
fn in_state(c: &mut Client, snapshot: &Value, uuid: &str, state: &str) {
    let s = session_in(snapshot, uuid);
    if s["state"] != state {
        c.wait_state(s["id"].as_str().unwrap(), state);
    }
}

/// Turns the local session `uuid` into a driven one in the database, while the engine is stopped.
fn make_driven(b: &Bench, uuid: &str, source: &str) {
    let store = shelltown_store::Store::open(&b.data).expect("database");
    let changed = store
        .connection()
        .execute(
            "UPDATE sessions SET source=?1, data=json_set(data,'$.source',?1) WHERE provider_id=?2",
            [source, uuid],
        )
        .expect("update");
    assert_eq!(changed, 1, "the session must have been written");
}

#[test]
fn a_driven_session_working_when_the_app_closed_shows_why_it_stopped_and_what_to_do() {
    let b = Bench::new("interrompue");
    let repo = b.repo("atlas", "main");
    let mut sleeper = Sleeper::new();
    b.write_session(sleeper.pid(), UUID_A, &repo, "busy", &[]);
    let mut sleeper_b = Sleeper::new();
    b.write_session(sleeper_b.pid(), UUID_B, &repo, "busy", &[]);
    let args = ["--no-agents-cli"];
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        in_state(&mut c, &snap, UUID_A, "working");
        in_state(&mut c, &snap, UUID_B, "working");
        // The app closes: the engine ends on SIGTERM and writes what it knows.
        assert_eq!(e.term(), Some(0));
    }
    sleeper.kill();
    sleeper_b.kill();
    for f in std::fs::read_dir(b.claude.join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    make_driven(&b, UUID_A, "claude-spawned");
    make_driven(&b, UUID_B, "discussion");

    // Relaunch, twice: the second time nothing has changed and the explanation must still be there.
    for run in 0..2 {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        let resumable = session_in(&snap, UUID_A);
        assert_eq!(resumable["state"], "stopped", "run {run}: {resumable}");
        assert_eq!(resumable["stateReason"]["code"], "state.interrupted_resume");
        assert_eq!(resumable["processAlive"], false);
        // The next step is real: the field stays open and a message resumes the conversation.
        let reply = &resumable["capabilities"]["canReply"];
        assert_eq!(reply["allowed"], true, "{reply}");
        assert_eq!(reply["modes"], json!(["resume"]));
        // A discussion resumes with its restricted web tools.
        let discussion = session_in(&snap, UUID_B);
        assert_eq!(discussion["state"], "stopped", "run {run}: {discussion}");
        assert_eq!(
            discussion["stateReason"]["code"],
            "state.interrupted_resume"
        );
        assert_eq!(discussion["capabilities"]["canReply"]["allowed"], true);
        // Nothing is running any more: a quit now has nothing to confirm.
        assert_eq!(
            impact(&mut c),
            json!({"sessions": 0, "meetings": 0, "queuedMessages": 0})
        );
        assert_eq!(e.term(), Some(0));
    }
}

#[test]
fn a_driven_session_that_was_idle_ends_quietly_and_is_not_reported_as_interrupted() {
    let b = Bench::new("interrompue-calme");
    let repo = b.repo("atlas", "main");
    let mut sleeper = Sleeper::new();
    b.write_session(sleeper.pid(), UUID_A, &repo, "idle", &[]);
    let args = ["--no-agents-cli"];
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        in_state(&mut c, &snap, UUID_A, "idle");
        assert_eq!(e.term(), Some(0));
    }
    sleeper.kill();
    for f in std::fs::read_dir(b.claude.join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    make_driven(&b, UUID_A, "claude-spawned");
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = session_in(&snap, UUID_A);
    // Its process ended with the app while it was at rest: plainly stopped (instead of "at rest" with nothing running), never
    // "interrupted".
    assert_eq!(s["state"], "stopped", "{s}");
    assert!(s["stateReason"].is_null(), "{s}");
}

#[test]
fn conversations_the_app_was_driving_stay_in_its_list_across_relaunches() {
    // Issue #142: with "List in the Claude app" off, every conversation went to the archives a few seconds after a relaunch.
    // Shelltown's own list keeps them, whatever the other application lists, until the person archives one.
    let b = Bench::new("relance-garde");
    let repo = b.repo("atlas", "main");
    let mut busy = Sleeper::new();
    b.write_session(busy.pid(), UUID_A, &repo, "busy", &[]);
    let mut calm = Sleeper::new();
    b.write_session(calm.pid(), UUID_B, &repo, "idle", &[]);
    let args = ["--no-agents-cli", "--archive-after-ms", "200"];
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        in_state(&mut c, &snap, UUID_A, "working");
        in_state(&mut c, &snap, UUID_B, "idle");
        assert_eq!(e.term(), Some(0));
    }
    busy.kill();
    calm.kill();
    for f in std::fs::read_dir(b.claude.join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    make_driven(&b, UUID_A, "claude-spawned");
    make_driven(&b, UUID_B, "claude-spawned");
    for run in 0..2 {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        let ids: Vec<String> = [UUID_A, UUID_B]
            .iter()
            .map(|u| {
                let s = session_in(&snap, u);
                assert_eq!(s["state"], "stopped", "run {run}: {s}");
                s["id"].as_str().unwrap().to_string()
            })
            .collect();
        // Well past the delay after which an ended conversation is filed.
        std::thread::sleep(Duration::from_millis(800));
        for id in &ids {
            assert!(
                listed(&mut c, id, false).is_some(),
                "run {run}: {id} left the list"
            );
            assert!(
                listed(&mut c, id, true).is_none(),
                "run {run}: {id} was archived"
            );
        }
        assert_eq!(e.term(), Some(0));
    }
}

#[test]
fn the_host_probes_before_the_page_synchronizes_and_the_page_cannot_fake_wake() {
    let b = Bench::new("host-control");
    let mut e = b.start_with_host(&["--no-agents-cli"]);
    let mut host = Client::new(e.host.take().unwrap());
    assert_eq!(host.ok("host.quitImpact", json!({}))["sessions"], 0);
    assert_eq!(host.error_code("session.list", json!({})), "scope_denied");
    assert_eq!(
        host.ok("host.power", json!({"event":"sleep"}))["refreshed"],
        false
    );
    assert_eq!(
        host.ok("host.power", json!({"event":"wake"}))["refreshed"],
        true
    );
    let mut c = e.client();
    c.hello();
    assert_eq!(
        c.error_code("host.power", json!({"event":"wake"})),
        "scope_denied"
    );
}

#[test]
fn a_database_that_cannot_be_trusted_is_set_aside_untouched_and_the_page_is_told() {
    // Issue #142: a list that cannot be read is never silently replaced by an empty one. A damaged file is set aside as it is, and
    // the snapshot says so for this start; the next start, on the fresh database, has nothing to say.
    let b = Bench::new("base-mise-de-cote");
    let args = ["--no-agents-cli"];
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        assert_eq!(snap["data"]["storeSetAside"], false, "{}", snap["data"]);
        assert_eq!(e.term(), Some(0));
    }
    let db = b.data.join(shelltown_store::DB_NAME);
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(b.data.join(format!("{}{suffix}", shelltown_store::DB_NAME)));
    }
    let garbage = b"not a database, but the person's bytes all the same".repeat(200);
    std::fs::write(&db, &garbage).unwrap();
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        assert_eq!(snap["data"]["storeSetAside"], true);
        assert_eq!(e.term(), Some(0));
    }
    let kept: Vec<_> = std::fs::read_dir(&b.data)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .contains(".suspect-")
        })
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        std::fs::read(&kept[0]).unwrap(),
        garbage,
        "set aside untouched"
    );
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    assert_eq!(snap["data"]["storeSetAside"], false);
}
