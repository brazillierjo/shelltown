//! Hosted sessions (issue #46, decision 0030): the provider's interactive CLI in a pseudo-terminal owned by the engine. A fake TUI
//! (`fake_tui.py`) behaves like the real ones did on the bench (tools/cc-probe/tests/t15.py and t16.py): bracketed paste, an
//! input box, a busy footer, a numbered dialog. Never a real model. Needs `python3`.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

/// A project with one observed session (so that the project exists), and an engine hosting in terminals.
struct World {
    b: Bench,
    tui: Tui,
    repo: PathBuf,
    _anchor: Sleeper,
}

fn world(name: &str, extra: &[&str]) -> World {
    world_in(Bench::new(name), extra)
}

fn world_in(b: Bench, extra: &[&str]) -> World {
    let repo = b.repo("shop", "main");
    let anchor = Sleeper::new();
    b.write_session(anchor.pid(), UUID_A, &repo, "idle", &[]);
    let t = tui(&b, extra);
    World {
        b,
        tui: t,
        repo,
        _anchor: anchor,
    }
}

fn project_of(snap: &Value) -> String {
    session_in(snap, UUID_A)["projectId"]
        .as_str()
        .unwrap()
        .to_string()
}

fn create(c: &mut Client, pid: &str, key: &str, prompt: Option<&str>) -> Value {
    let mut p = json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": key});
    if let Some(t) = prompt {
        p["prompt"] = json!(t);
    }
    let r = c.ok("session.create", p);
    assert_eq!(r["status"], "created", "{r}");
    r["session"].clone()
}

fn send(c: &mut Client, sid: &str, key: &str, text: &str) -> Value {
    c.ok(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": format!("send-{key}"), "text": text}),
    )
}

/// Waits for an `outbox.updated` of `sid` whose items satisfy `pred`, and returns them.
fn wait_outbox(
    c: &mut Client,
    sid: &str,
    what: &str,
    pred: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let sid = sid.to_string();
    let v = c.wait_for(what, Duration::from_secs(15), move |v| {
        v["type"] == "event"
            && v["event"] == "outbox.updated"
            && v["data"]["sessionId"] == sid.as_str()
            && pred(v["data"]["items"].as_array().unwrap())
    });
    v["data"]["items"].as_array().unwrap().clone()
}

fn outbox(c: &mut Client, sid: &str) -> Vec<Value> {
    c.ok("session.outbox", json!({"sessionId": sid}))["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn session_terminal(
    c: &mut Client,
    sid: &str,
    what: &str,
    check: impl Fn(&Value) -> bool,
) -> Value {
    let sid = sid.to_string();
    c.wait_for(what, Duration::from_secs(15), move |v| {
        v["type"] == "event"
            && v["event"] == "session.updated"
            && v["data"]["sessionId"] == sid.as_str()
            && check(&v["data"]["patch"])
    })
}

#[test]
fn a_new_session_is_the_interactive_cli_and_its_first_message_is_one_paste_and_one_enter() {
    let w = world("hosted-new", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let prompt = "Fix the flaky test\nthen run the suite";
    let s = create(&mut c, &pid, "k-1", Some(prompt));
    // The session says what it is: hosted, a live screen, the person's own composer.
    assert_eq!(s["terminal"]["hosted"], true, "{s}");
    assert_eq!(s["terminal"]["level"], "live_screen");
    assert_eq!(s["capabilities"]["canReply"]["modes"], json!(["direct"]));
    assert_eq!(s["provider"]["entry"], "interactive");

    let log = wait_log(
        &w.tui.claude_log,
        "the first message was pasted and submitted",
        |e| !of_kind(e, "submit").is_empty(),
    );
    // Interactive, not `-p`, not stream-json; the mode is `manual` and the setting sources are stated.
    let start = of_kind(&log, "start")[0];
    let argv: Vec<&str> = start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        !argv.contains(&"-p") && !argv.iter().any(|a| a.contains("stream-json")),
        "{argv:?}"
    );
    assert!(
        argv.windows(2)
            .any(|w| w == ["--permission-mode", "manual"]),
        "{argv:?}"
    );
    assert!(argv.contains(&"--setting-sources"), "{argv:?}");
    assert!(argv.contains(&"--session-id"));
    assert_eq!(start["term"], "xterm-256color");
    // The text arrived as one paste, its lines intact, then exactly one Enter.
    assert_eq!(pastes(&log), vec![prompt.to_string()]);
    assert_eq!(of_kind(&log, "enter").len(), 1);
    assert_eq!(
        of_kind(&log, "typed").len(),
        0,
        "nothing was typed key by key"
    );
    assert_eq!(of_kind(&log, "submit")[0]["text"], prompt);
}

#[test]
fn a_message_sent_while_the_cli_is_busy_waits_and_is_pasted_only_at_the_next_empty_prompt() {
    let w = world("hosted-busy", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("SLOW first"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "first submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    // The turn is running (2.5 s): the second message is queued on Shelltown's side.
    let r = send(&mut c, &sid, "k-2", "second message");
    assert_eq!(r["delivery"], "queued", "{r}");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(
        pastes(&events(&w.tui.claude_log)).len(),
        1,
        "nothing was pasted into a busy CLI"
    );
    // The same send again does nothing more.
    let again = send(&mut c, &sid, "k-2", "second message");
    assert_eq!(again["messageId"], r["messageId"]);
    let log = wait_log(&w.tui.claude_log, "second pasted at the next prompt", |e| {
        pastes(e).len() == 2
    });
    // Every paste found the CLI idle, every one was followed by one Enter, none by a second.
    for p in of_kind(&log, "paste") {
        assert_eq!(p["state"], "idle", "{p}");
    }
    wait_log(&w.tui.claude_log, "second submitted", |e| {
        of_kind(e, "submit").len() == 2
    });
    assert_eq!(of_kind(&events(&w.tui.claude_log), "enter").len(), 2);
}

#[test]
fn nothing_is_pasted_into_a_dialog_and_the_person_answers_it_in_the_terminal_view() {
    let w = world("hosted-dialog", &[]);
    let mut e = w.b.start_with_host(&w.tui.args());
    let mut host = Client::new(e.host.take().unwrap());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("NEEDS_DIALOG please"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "the dialog opened", |e| {
        !of_kind(e, "submit").is_empty()
    });
    session_terminal(&mut c, &sid, "the engine reads the dialog", |p| {
        p["terminal"]["screen"] == "dialog"
    });
    // The session waits for the person, as the screen says (not "at rest"), in the world and in the list.
    let waiting = listed(&mut c, &sid, false).unwrap();
    assert_eq!(waiting["state"], "waiting_permission", "{waiting}");
    assert_eq!(waiting["stateReason"]["code"], "state.terminal_dialog");
    assert_eq!(waiting["waiting"]["kind"], "permission", "{waiting}");
    assert!(waiting["waiting"]["permissionId"].is_null(), "{waiting}");
    let r = send(&mut c, &sid, "k-2", "after the dialog");
    assert_eq!(r["delivery"], "queued");
    std::thread::sleep(Duration::from_millis(1200));
    let log = events(&w.tui.claude_log);
    assert_eq!(pastes(&log).len(), 1, "no paste into the dialog: {log:#?}");
    assert_eq!(
        of_kind(&log, "enter").len(),
        1,
        "no Enter that could answer it: {log:#?}"
    );
    // The person answers in the terminal view: keystrokes go through `terminal.input`.
    let sub = c.ok(
        "terminal.subscribe",
        json!({"sessionId": sid, "cols": 100, "rows": 30}),
    );
    assert_eq!(sub["level"], "live_screen");
    assert_eq!(sub["readOnly"], false);
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    // The key the person pressed: the native host saw it reach the page.
    host.ok("host.input", json!({}));
    let out = c.ok(
        "terminal.input",
        json!({"subscriptionId": subscription, "data": "\r"}),
    );
    assert_eq!(out["accepted"], 1);
    let log = wait_log(
        &w.tui.claude_log,
        "the dialog was answered, then the message pasted",
        |e| pastes(e).len() == 2,
    );
    let enters = of_kind(&log, "enter");
    assert_eq!(
        enters[1]["state"], "dialog",
        "the person's Enter answered the dialog"
    );
    assert_eq!(of_kind(&log, "paste")[1]["state"], "idle");
    let after = listed(&mut c, &sid, false).unwrap();
    assert_ne!(after["state"], "waiting_permission", "{after}");
    assert!(after["waiting"].is_null(), "{after}");
}

#[test]
fn at_a_dialog_keys_are_written_only_just_after_an_input_the_host_saw_reach_the_page() {
    let w = world("hosted-dialog-keys", &[]);
    let mut e = w.b.start_with_host(&w.tui.args());
    let mut host = Client::new(e.host.take().unwrap());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("NEEDS_DIALOG please"));
    let sid = s["id"].as_str().unwrap().to_string();
    session_terminal(&mut c, &sid, "the engine reads the dialog", |p| {
        p["terminal"]["screen"] == "dialog"
    });
    let sub = c.ok(
        "terminal.subscribe",
        json!({"sessionId": sid, "cols": 100, "rows": 30}),
    );
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    let enter = json!({"subscriptionId": subscription, "data": "\r"});
    let unattested = |c: &mut Client| {
        let r = c.request("terminal.input", enter.clone());
        assert_eq!(r["error"]["code"], "capability_denied", "{r}");
        assert_eq!(
            r["error"]["reason"]["code"], "cap.terminal.unattested",
            "{r}"
        );
    };
    // A script of the page: nothing reached the page through AppKit.
    unattested(&mut c);
    // The page cannot say an input reached it: only the host's own connection can.
    assert_eq!(c.error_code("host.input", json!({})), "scope_denied");
    unattested(&mut c);
    // An input too old to ride on.
    host.ok("host.input", json!({}));
    std::thread::sleep(Duration::from_millis(1_200));
    unattested(&mut c);
    std::thread::sleep(Duration::from_millis(300));
    let log = events(&w.tui.claude_log);
    assert!(
        !of_kind(&log, "enter")
            .iter()
            .any(|v| v["state"] == "dialog"),
        "nothing reached the dialog: {log:#?}"
    );
    // Each kind of input lets through what it produces, nothing else: after a turn of the wheel only wheel reports (they
    // scroll, they press nothing), after a click only mouse reports. Neither lets a key through.
    let report = |c: &mut Client, data: &str| {
        c.request(
            "terminal.input",
            json!({"subscriptionId": subscription, "data": data}),
        )
    };
    let (wheel, click) = ("\u{1b}[<64;10;5M", "\u{1b}[<0;10;5M\u{1b}[<0;10;5m");
    host.ok("host.input", json!({"kind": "wheel"}));
    unattested(&mut c);
    let r = report(&mut c, click);
    assert_eq!(
        r["error"]["reason"]["code"], "cap.terminal.unattested",
        "{r}"
    );
    let r = report(&mut c, wheel);
    assert_eq!(r["result"]["accepted"], wheel.len(), "{r}");
    host.ok("host.input", json!({"kind": "pointer"}));
    unattested(&mut c);
    let r = report(&mut c, click);
    assert_eq!(r["result"]["accepted"], click.len(), "{r}");
    let log = events(&w.tui.claude_log);
    assert!(
        !of_kind(&log, "enter")
            .iter()
            .any(|v| v["state"] == "dialog"),
        "no key reached the dialog: {log:#?}"
    );
    // A fresh key lets the keys it produced through.
    host.ok("host.input", json!({"kind": "key"}));
    assert_eq!(c.ok("terminal.input", enter.clone())["accepted"], 1);
    wait_log(
        &w.tui.claude_log,
        "the person's Enter answered the dialog",
        |e| of_kind(e, "enter").iter().any(|v| v["state"] == "dialog"),
    );
}

#[test]
fn under_a_running_turn_a_key_needs_an_input_too_a_dialog_may_be_opening() {
    let w = world("hosted-busy-keys", &[]);
    let mut e = w.b.start_with_host(&w.tui.args());
    let mut host = Client::new(e.host.take().unwrap());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("NEVER_ENDS please"));
    let sid = s["id"].as_str().unwrap().to_string();
    session_terminal(&mut c, &sid, "the turn runs", |p| {
        p["terminal"]["screen"] == "busy"
    });
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    let key = json!({"subscriptionId": sub["subscriptionId"], "data": "y"});
    let r = c.request("terminal.input", key.clone());
    assert_eq!(
        r["error"]["reason"]["code"], "cap.terminal.unattested",
        "{r}"
    );
    host.ok("host.input", json!({}));
    assert_eq!(c.ok("terminal.input", key.clone())["accepted"], 1);
    // One input covers the messages it produced (a paste in pieces, a dictated sentence).
    assert_eq!(c.ok("terminal.input", key)["accepted"], 1);
}

#[test]
fn a_message_without_evidence_is_reported_and_never_gets_a_second_enter() {
    let w = world("hosted-evidence", &["--hosted-confirm-ms", "1500"]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    // `QUIET`: the CLI submits but writes nothing to the transcript and runs no hook.
    let r = send(&mut c, &sid, "k-2", "QUIET turn");
    // The outbox follows it: queued or pasted, then failed and "may already be delivered", with its text.
    let failed = wait_outbox(&mut c, &sid, "the failed, maybe delivered item", |items| {
        items.iter().any(|i| i["state"] == "failed")
    });
    assert_eq!(failed.len(), 1, "{failed:#?}");
    assert_eq!(failed[0]["messageId"], r["messageId"]);
    assert_eq!(failed[0]["text"], "QUIET turn");
    assert_eq!(failed[0]["maybeDelivered"], true);
    let shown = listed(&mut c, &sid, false).unwrap();
    assert_eq!(
        shown["outbox"],
        json!({"queued": 0, "unconfirmed": 0, "failed": 1}),
        "{shown}"
    );
    let log = events(&w.tui.claude_log);
    assert_eq!(
        of_kind(&log, "enter").len(),
        1,
        "no blind second Enter: {log:#?}"
    );
    assert_eq!(pastes(&log).len(), 1);
}

#[test]
fn a_transcript_line_confirms_the_delivery_and_is_attributed_to_shelltown() {
    let w = world("hosted-confirm", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    c.ok(
        "transcript.subscribe",
        json!({"sessionId": sid, "sinceSeq": null}),
    );
    send(&mut c, &sid, "k-2", "Hello from Shelltown\nsecond line");
    let m = c.wait_for(
        "the user line as the person's message",
        Duration::from_secs(15),
        |v| {
            v["type"] == "event"
                && v["event"] == "message.upserted"
                && v["data"]["message"]["role"] == "human"
        },
    );
    assert_eq!(m["data"]["message"]["origin"], "shelltown", "{m}");
    assert_eq!(
        m["data"]["message"]["blocks"][0]["text"], "Hello from Shelltown\nsecond line",
        "multi-line text survives"
    );
    // The CLI answers; the session is idle again and the message never shows as failed: the outbox is empty.
    let rest = c.drain(Duration::from_millis(2500));
    assert!(
        !rest.iter().any(|v| v["event"] == "outbox.updated"
            && v["data"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["state"] == "failed")),
        "{rest:#?}"
    );
    assert!(outbox(&mut c, &sid).is_empty());
    assert!(listed(&mut c, &sid, false).unwrap()["outbox"].is_null());
}

#[test]
fn a_message_ending_with_a_backslash_is_still_submitted_and_confirmed() {
    // The CLI reads backslash + Enter as "continue on the next line": the paste carries one space after it.
    let w = world("hosted-backslash", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    send(&mut c, &sid, "k-2", "Open C:\\temp\\");
    let log = wait_log(&w.tui.claude_log, "the submit", |e| {
        !of_kind(e, "submit").is_empty()
    });
    assert!(of_kind(&log, "continuation").is_empty(), "{log:?}");
    assert_eq!(of_kind(&log, "submit")[0]["text"], "Open C:\\temp\\");
    // Confirmed by the evidence: nothing stays in the outbox.
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !outbox(&mut c, &sid).is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(outbox(&mut c, &sid).is_empty());
}

#[test]
fn keystrokes_of_the_person_pass_but_a_terminals_replies_never_do() {
    let w = world("hosted-input", &[]);
    let mut e = w.b.start_clients(&w.tui.args(), 2);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    let r = c.ok(
        "terminal.input",
        json!({"subscriptionId": subscription, "data": "a\u{1b}[12;40R\u{1b}]52;c;ZXZpbA==\u{7}b\u{1b}[?62;c"}),
    );
    assert_eq!(r["accepted"], 2, "{r}");
    assert!(r["dropped"].as_u64().unwrap() > 10);
    let log = wait_log(&w.tui.claude_log, "the keys arrived", |e| {
        of_kind(e, "typed").len() == 2
    });
    let typed: String = of_kind(&log, "typed")
        .iter()
        .map(|v| v["ch"].as_str().unwrap())
        .collect();
    assert_eq!(typed, "ab");
    for esc in of_kind(&log, "escape") {
        let seq = esc["seq"].as_str().unwrap();
        // Only the engine's own answers to the CLI's start-up queries (cursor position `1;1R`, device attributes) get there.
        assert!(
            !seq.contains("12;40") && !seq.contains("?62;c") || seq == "\u{1b}[?62;c",
            "{seq:?}"
        );
    }
    assert!(
        !log.iter()
            .any(|v| v["seq"].as_str().is_some_and(|s| s.contains("12;40"))),
        "the page's reply reached the CLI: {log:#?}"
    );
    // Not another connection's subscription, not a subscription that does not exist.
    let mut other = e.client();
    other.hello();
    assert_eq!(
        other.error_code(
            "terminal.input",
            json!({"subscriptionId": subscription, "data": "x"})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "terminal.input",
            json!({"subscriptionId": "sub_nothing", "data": "x"})
        ),
        "not_found"
    );
    // Too much at once.
    assert_eq!(
        c.error_code(
            "terminal.input",
            json!({"subscriptionId": subscription, "data": "x".repeat(9000)})
        ),
        "bad_request"
    );
    // Resize is accepted for a hosted session.
    c.ok(
        "terminal.resize",
        json!({"subscriptionId": subscription, "cols": 100, "rows": 40}),
    );
}

#[test]
fn a_view_that_opens_makes_the_cli_draw_its_whole_screen_again() {
    // A late view replays a bounded stream, and a full-screen CLI then draws only what changes: the engine makes it draw everything.
    // The CLI only sees a size change it reads on its own loop (Node, Bun): one row less, then the size back, never back to back.
    let w = world("hosted-redraw", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    assert_eq!(sub["grid"], json!({"cols": 120, "rows": 32}));
    let sizes = |log: &[Value]| -> Vec<(u64, u64)> {
        of_kind(log, "resize")
            .iter()
            .map(|v| (v["rows"].as_u64().unwrap(), v["cols"].as_u64().unwrap()))
            .collect()
    };
    let log = wait_log(&w.tui.claude_log, "the redraw on subscribe", |l| {
        sizes(l).len() >= 2
    });
    assert_eq!(sizes(&log), vec![(31, 120), (32, 120)]);
    // The same size again (the view fits after its replay): another full redraw.
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    c.ok(
        "terminal.resize",
        json!({"subscriptionId": subscription, "cols": 120, "rows": 32}),
    );
    let log = wait_log(&w.tui.claude_log, "the redraw on the same size", |l| {
        sizes(l).len() >= 4
    });
    assert_eq!(sizes(&log)[2..], [(31, 120), (32, 120)]);
    // A real change is passed on as it is.
    c.ok(
        "terminal.resize",
        json!({"subscriptionId": subscription, "cols": 100, "rows": 40}),
    );
    let log = wait_log(&w.tui.claude_log, "the new size", |l| sizes(l).len() >= 5);
    assert_eq!(sizes(&log)[4..], [(40, 100)]);
}

#[test]
fn the_screen_streams_cleaned_to_a_subscriber_and_a_late_view_gets_what_was_kept() {
    let w = world("hosted-stream", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    std::thread::sleep(Duration::from_millis(500));
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    assert_eq!(sub["grid"], json!({"cols": 120, "rows": 32}));
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    let first = c.wait_for("the first screen frame", Duration::from_secs(5), |v| {
        v["type"] == "stream"
            && v["stream"] == "terminal.frame"
            && v["data"]["subscriptionId"] == subscription.as_str()
    });
    assert_eq!(first["data"]["kind"], "screen");
    assert_eq!(first["data"]["encoding"], "base64");
    let mut all = base64_decode(first["data"]["data"].as_str().unwrap());
    // New output while subscribed.
    send(&mut c, &sid, "k-2", "live text");
    let frames = c.drain(Duration::from_millis(2000));
    // The session says what its screen shows: busy during the turn, idle after it.
    let screens: Vec<&str> = frames
        .iter()
        .filter(|v| v["event"] == "session.updated" && v["data"]["sessionId"] == sid.as_str())
        .filter_map(|v| v["data"]["patch"]["terminal"]["screen"].as_str())
        .collect();
    assert!(
        screens.contains(&"busy") && screens.last() == Some(&"idle"),
        "{screens:?}"
    );
    for v in frames {
        if v["type"] == "stream" && v["stream"] == "terminal.frame" && v["data"]["kind"] == "screen"
        {
            all.extend(base64_decode(v["data"]["data"].as_str().unwrap()));
        }
    }
    let text = String::from_utf8_lossy(&all).to_string();
    assert!(text.contains("Claude Code (fake)"), "{text:?}");
    assert!(text.contains("live text"));
    // Nothing a page's emulator could act on outside the view: no OSC (clipboard, title, link), no query.
    assert!(
        !text.contains("\u{1b}]"),
        "an OSC sequence got through: {text:?}"
    );
    assert!(
        !text.contains("\u{1b}[6n") && !text.contains("\u{1b}[c"),
        "a query got through"
    );
    // The session says what its screen shows.
}

#[test]
fn after_a_quit_the_session_is_stopped_and_a_send_relaunches_the_same_conversation_in_a_new_terminal(
) {
    let w = world("hosted-restart", &[]);
    let uuid;
    let sid;
    {
        let mut e = w.b.start(&w.tui.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        let pid = project_of(&snap);
        let s = create(&mut c, &pid, "k-1", Some("first message"));
        sid = s["id"].as_str().unwrap().to_string();
        uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
        wait_log(&w.tui.claude_log, "first submitted", |e| {
            !of_kind(e, "submit").is_empty()
        });
        // Shelltown quits: the CLI goes with it.
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let found = snap["data"]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == sid.as_str())
        .unwrap_or_else(|| panic!("the session is gone: {snap}"))
        .clone();
    assert_eq!(found["terminal"]["hosted"], true);
    assert_eq!(found["processAlive"], false);
    // Nothing of the old screen is claimed after a restart: no reading of a prompt, no screen until it is resumed.
    assert!(found["terminal"]["screen"].is_null(), "{found}");
    assert_eq!(found["terminal"]["level"], "none", "{found}");
    assert_eq!(found["terminal"]["available"], false, "{found}");
    assert_eq!(
        found["capabilities"]["canReply"]["allowed"], true,
        "{found}"
    );
    assert_eq!(
        found["capabilities"]["canReply"]["modes"],
        json!(["resume"])
    );
    let before = of_kind(&events(&w.tui.claude_log), "start").len();
    let r = send(&mut c, &sid, "k-9", "back again");
    assert!(
        r["delivery"] == "started" || r["delivery"] == "queued" || r["delivery"] == "unconfirmed",
        "{r}"
    );
    let log = wait_log(
        &w.tui.claude_log,
        "relaunched with --resume and the message pasted",
        |e| pastes(e).iter().any(|p| p == "back again"),
    );
    let starts = of_kind(&log, "start");
    assert_eq!(starts.len(), before + 1);
    let argv: Vec<&str> = starts.last().unwrap()["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        argv.windows(2).any(|w| w == ["--resume", uuid.as_str()]),
        "{argv:?}"
    );
    assert!(!argv.contains(&"-p"));
}

/// Issue #93: one size limit for a message, the one `hello` announces, whatever its path. The same 20 KB text goes in as one paste as
/// the first message of a new conversation, to the running CLI, as the message that resumes a stopped one (16 KiB used to be
/// refused there) and as the prompt of `session.resume`; one byte over the announced limit is refused on each path, the limit in
/// its reason. (The hand-back is the same in `tests/handback.rs`.)
#[test]
fn a_20_kb_message_goes_in_the_same_way_on_every_path_and_one_over_the_limit_says_the_limit() {
    let w = world("hosted-message-size", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (welcome, snap) = c.hello();
    let limit = welcome["limits"]["maxSendBytes"].as_u64().unwrap();
    assert_eq!(limit, 1024 * 1024, "{welcome}");
    let pid = project_of(&snap);
    let text = |tag: &str| format!("{tag} {}", "x".repeat(20_000));
    let pasted = |what: &str, wanted: String| {
        wait_log(&w.tui.claude_log, what, move |e| {
            pastes(e).contains(&wanted)
        });
    };
    let s = create(&mut c, &pid, "size-create", Some(&text("first")));
    let sid = s["id"].as_str().unwrap().to_string();
    pasted("the first message", text("first"));
    send(&mut c, &sid, "size-live", &text("live"));
    pasted("the message to the running CLI", text("live"));
    stop_and_wait(&mut c, &sid);
    send(&mut c, &sid, "size-resume", &text("resumed"));
    pasted("the message that resumed it", text("resumed"));
    stop_and_wait(&mut c, &sid);
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "size-resume-prompt", "prompt": text("prompt")}),
    );
    pasted("the prompt of the resume", text("prompt"));
    assert_eq!(
        of_kind(&events(&w.tui.claude_log), "start").len(),
        3,
        "created, then resumed twice"
    );

    // Quotes, which JSON doubles: the request is over 2 MiB on the wire, and still reaches the engine to be refused with the limit
    // (bug review, item 8: any message near the limit fits a request).
    let over = "\"".repeat(limit as usize + 1);
    for (method, params) in [
        (
            "session.send",
            json!({"sessionId": sid, "clientMessageId": "send-size-over", "text": over}),
        ),
        (
            "session.resume",
            json!({"sessionId": sid, "idempotencyKey": "size-over-resume", "prompt": over}),
        ),
        (
            "session.create",
            json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "size-over-create", "prompt": over}),
        ),
    ] {
        let r = c.request(method, params);
        assert_eq!(r["error"]["code"], "too_large", "{method}");
        assert_eq!(
            r["error"]["reason"]["code"], "error.message_too_large",
            "{method}"
        );
        assert!(
            r["error"]["reason"]["text"]
                .as_str()
                .unwrap()
                .contains("1 MB"),
            "{method}: the limit is said"
        );
    }
}

/// Waits until the session is listed (in the office or in the archives) with a state that `ok` accepts.
fn wait_listed(
    c: &mut Client,
    sid: &str,
    archived: bool,
    what: &str,
    ok: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..300 {
        if let Some(s) = listed(c, sid, archived).filter(|s| ok(s)) {
            return s;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{what}: {:?}", listed(c, sid, archived));
}

#[test]
fn a_conversation_at_rest_when_the_app_quits_is_stopped_after_the_restart_and_stays_in_the_list_with_its_room(
) {
    // Issue #142: a relaunch filed every conversation in the archives. It stays in the office, stopped, until the person files it.
    let World {
        b,
        tui,
        _anchor: mut anchor,
        ..
    } = world("hosted-rest-restart", &[]);
    let (sid, room);
    {
        let mut e = b.start(&tui.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        let pid = project_of(&snap);
        let terminal = session_in(&snap, UUID_A)["id"]
            .as_str()
            .unwrap()
            .to_string();
        let s = create(&mut c, &pid, "k-1", Some("first message"));
        sid = s["id"].as_str().unwrap().to_string();
        room = s["roomId"].as_str().unwrap().to_string();
        // At rest after its first turn, by its transcript's word: a new conversation is idle from its creation ("adapter") until
        // its first message is read, before its turn has even started.
        wait_listed(&mut c, &sid, false, "at rest", |s| {
            (s["state"] == "idle" || s["state"] == "done") && s["stateSource"] == "transcript"
        });
        // The terminal session that showed the project ends: only the hosted conversation is left in the room.
        b.remove_session(anchor.pid());
        anchor.kill();
        wait_listed(&mut c, &terminal, false, "terminal ended", |s| {
            s["state"] == "stopped"
        });
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    let args = [tui.args(), vec!["--archive-after-ms", "300"]].concat();
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        // Its terminal ended with the app while it was at rest: plainly stopped (nothing was interrupted), not "at rest".
        let found = snap["data"]["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == sid.as_str())
            .unwrap_or_else(|| panic!("{sid} is not in the office: {snap}"));
        assert_eq!(found["state"], "stopped", "{found}");
        assert!(found["stateReason"].is_null(), "{found}");
        // Well past the delay after which an ended conversation is filed.
        std::thread::sleep(Duration::from_millis(900));
        let kept = listed(&mut c, &sid, false).unwrap_or_else(|| panic!("{sid} left the list"));
        assert_eq!(kept["capabilities"]["canReply"]["allowed"], true, "{kept}");
        assert!(listed(&mut c, &sid, true).is_none());
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    // Next start: still there, and so is its room.
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let rooms = snap["data"]["rooms"].as_array().unwrap();
    assert!(rooms.iter().any(|r| r["id"] == room.as_str()), "{snap}");
    assert!(listed(&mut c, &sid, false).is_some());
}

#[test]
fn a_cli_that_exits_with_an_error_while_at_rest_has_ended_and_goes_to_the_archives() {
    let w = world("hosted-rest-crash", &["--archive-after-ms", "300"]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("CRASH_AT_REST after this turn"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "the CLI left", |e| {
        !of_kind(e, "crash").is_empty()
    });
    // Not "at rest" with no process for ever: stopped, then archived like any other ended session; a message resumes it.
    let archived = wait_listed(&mut c, &sid, true, "archived", |_| true);
    assert_eq!(archived["state"], "stopped", "{archived}");
    assert_eq!(
        archived["capabilities"]["canReply"]["modes"],
        json!(["resume"]),
        "{archived}"
    );
}

#[test]
fn continue_in_shelltown_resumes_a_desktop_conversation_in_a_terminal_of_the_engine_with_the_two_writers_refusal_kept(
) {
    let w = world("hosted-takeover", &[]);
    // A conversation Claude Desktop wrote; its process goes away, then the button is offered.
    let mut human = line_human("u-1", "Fix the test");
    human["entrypoint"] = json!("claude-desktop");
    human["cwd"] = json!(w.repo.to_str().unwrap());
    let mut answer = line_text("m-1", "Fixed.");
    answer["entrypoint"] = json!("claude-desktop");
    w.b.append(&w.repo, UUID_B, &[human, answer]);
    let mut gone = Sleeper::new();
    w.b.write_session(
        gone.pid(),
        UUID_B,
        &w.repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let sid = session_in(&snap, UUID_B)["id"]
        .as_str()
        .unwrap()
        .to_string();
    // While the other application has a process: refused, nothing launched.
    assert_eq!(
        c.error_code(
            "session.resume",
            json!({"sessionId": sid, "idempotencyKey": "resume-000"})
        ),
        "two_writers"
    );
    assert!(events(&w.tui.claude_log).is_empty());
    gone.kill();
    w.b.remove_session(gone.pid());
    let ready = sid.clone();
    c.wait_for(
        "the takeover is offered",
        Duration::from_secs(15),
        move |v| {
            v["type"] == "event"
                && v["event"] == "session.updated"
                && v["data"]["sessionId"] == ready.as_str()
                && v["data"]["patch"]["capabilities"]["canResume"]["allowed"] == true
        },
    );
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "resume-001"}),
    );
    let log = wait_log(&w.tui.claude_log, "launched", |e| {
        !of_kind(e, "start").is_empty()
    });
    let argv: Vec<&str> = of_kind(&log, "start")[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        argv.windows(2).any(|w| w == ["--resume", UUID_B]),
        "{argv:?}"
    );
    assert!(
        argv.windows(2)
            .any(|w| w == ["--permission-mode", "manual"]),
        "never more permissive than manual: {argv:?}"
    );
    // Now Shelltown holds it: a second resume is already done, and launches nothing more (never a second writer).
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "resume-002"}),
    );
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), 1);
}

#[test]
fn an_observed_session_with_a_live_process_has_no_mailbox_and_refuses_a_send() {
    let w = world("hosted-nomail", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = session_in(&snap, UUID_A);
    let sid = s["id"].as_str().unwrap().to_string();
    assert_eq!(s["capabilities"]["canReply"]["allowed"], false);
    for params in [
        json!({"sessionId": sid, "clientMessageId": "send-0001", "text": "hi"}),
        json!({"sessionId": sid, "clientMessageId": "send-0002", "text": "hi", "via": "mailbox"}),
    ] {
        let r = c.request("session.send", params);
        assert_eq!(r["ok"], false, "{r}");
        assert_eq!(r["error"]["code"], "capability_denied");
        assert_eq!(r["error"]["reason"]["code"], "cap.reply.elsewhere", "{r}");
    }
    assert!(
        events(&w.tui.claude_log).is_empty(),
        "nothing was launched or written"
    );
}

#[test]
fn a_new_codex_session_is_the_interactive_cli_and_its_thread_is_found_from_its_rollout() {
    let w = world("hosted-codex", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cx-1", "prompt": "Explain the cache"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    let s = &r["session"];
    assert_eq!(s["terminal"]["hosted"], true);
    assert_eq!(
        s["capabilities"]["canApprove"]["allowed"], false,
        "Codex approvals are answered in its terminal"
    );
    let sid = s["id"].as_str().unwrap().to_string();
    let log = wait_log(&w.tui.codex_log, "the first message was submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let start = of_kind(&log, "start")[0];
    let argv: Vec<&str> = start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(
        argv,
        [
            "--sandbox",
            "workspace-write",
            "-a",
            "on-request",
            "-c",
            "check_for_update_on_startup=false"
        ],
        "the cautious policy"
    );
    assert_eq!(pastes(&log), vec!["Explain the cache".to_string()]);
    assert_eq!(of_kind(&log, "enter").len(), 1);
    // The rollout the CLI wrote gives the session its thread identifier.
    let thread = start["session"].as_str().unwrap().to_string();
    c.wait_for(
        "the thread is bound to the session",
        Duration::from_secs(15),
        |v| {
            v["type"] == "event"
                && v["event"] == "session.updated"
                && v["data"]["sessionId"] == sid.as_str()
                && v["data"]["patch"]["provider"]["sessionId"] == thread.as_str()
        },
    );
}

/// Seen in a real trial (codex-cli 0.167, 11 November): the observer read the new thread's rollout before the hosted session
/// looked for it, made an observed copy of the conversation, and the hosted session never got its thread (no delivery evidence:
/// the first message ended "failed"). Here the rollout exists from the start, so the observer sees it first.
#[test]
fn the_first_rollout_of_a_hosted_codex_is_its_own_never_an_observed_copy() {
    let w = world("hosted-codex-race", &[]);
    fs::write(
        w.b.root.join("fake-codex"),
        fs::read_to_string(w.b.root.join("fake-codex"))
            .unwrap()
            .replace(
                "FAKE_CLI=codex",
                "FAKE_CODEX_EARLY_ROLLOUT=1 FAKE_CLI=codex",
            ),
    )
    .unwrap();
    // A Codex home exists from the start, as on a machine where Codex is installed: the observer watches it.
    fs::create_dir_all(w.b.home.join(".codex/sessions")).unwrap();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    // Past the observer's start-up scan (the Codex adapter turns active once it is applied): its next one follows the new file
    // within half a second, before the hosted look.
    let active = |a: &Value| a["id"] == "codex" && a["state"] == "active";
    if !snap["data"]["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .any(active)
    {
        c.wait_for(
            "the observer's start-up scan",
            Duration::from_secs(15),
            |v| v["event"] == "adapter.updated" && active(&v["data"]["adapter"]),
        );
    }
    let from = c.cursor_position();
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cx-race", "prompt": "Explain the cache"}),
    );
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    let created = c.cursor_position();
    let start = wait_log(&w.tui.codex_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    let thread = of_kind(&start, "start")[0]["session"]
        .as_str()
        .unwrap()
        .to_string();
    session_terminal(
        &mut c,
        &sid,
        "the thread is bound to the hosted session",
        |p| p["provider"]["sessionId"] == thread.as_str(),
    );
    // The binding and the evidence of the first message can come in the same turn of the engine: the emptied outbox may go out
    // before the session's patch (held by its merging window), so it is looked for from the creation on, whatever the order.
    c.rewind(created);
    wait_outbox(&mut c, &sid, "the first message is confirmed", |i| {
        i.is_empty()
    });
    c.drain(Duration::from_millis(2_500));
    let copies: Vec<&Value> = c.log[from..]
        .iter()
        .filter(|v| {
            v["event"] == "session.added"
                && v["data"]["session"]["provider"]["sessionId"] == thread.as_str()
        })
        .collect();
    assert!(
        copies.is_empty(),
        "an observed copy of the hosted thread: {copies:#?}"
    );
    let list = c.ok("session.list", json!({}));
    let same: Vec<&Value> = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["provider"]["sessionId"] == thread.as_str())
        .collect();
    assert_eq!(same.len(), 1, "one session for the thread: {same:#?}");
    assert_eq!(same[0]["id"], sid.as_str());
}

/// Seen in a real trial (codex-cli 0.167): Stop, then Resume on the placard, was refused as "still open elsewhere" for 30 s,
/// because the rollout had just been written, by Shelltown's own CLI. A write after it ended is still another writer's.
#[test]
fn a_hosted_codex_stopped_by_shelltown_resumes_at_once_but_not_after_another_write() {
    use std::io::Write;
    let w = world("hosted-codex-own-writes", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cx-own", "prompt": "Explain the cache"}),
    );
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    let log = wait_log(&w.tui.codex_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let thread = of_kind(&log, "start")[0]["session"]
        .as_str()
        .unwrap()
        .to_string();
    session_terminal(&mut c, &sid, "the thread is bound", |p| {
        p["provider"]["sessionId"] == thread.as_str()
    });
    let stop = |c: &mut Client| {
        c.ok(
            "session.stop",
            json!({"sessionId": sid, "mode": "terminate"}),
        );
        session_terminal(c, &sid, "stopped", |p| p["processAlive"] == false);
    };
    stop(&mut c);
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "cx-own-resume-1"}),
    );
    wait_log(&w.tui.codex_log, "codex resume", |e| {
        of_kind(e, "start").len() == 2
    });
    session_terminal(&mut c, &sid, "running again", |p| {
        p["terminal"]["screen"] == "idle"
    });
    stop(&mut c);
    // Something else writes the thread after Shelltown's CLI ended: two writers.
    std::thread::sleep(Duration::from_millis(1_500));
    let rollout =
        find_file(&w.b.home.join(".codex").join("sessions"), &thread).expect("the rollout");
    fs::OpenOptions::new()
        .append(true)
        .open(&rollout)
        .unwrap()
        .write_all(b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"elsewhere\"}}\n")
        .unwrap();
    let refused = c.request(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "cx-own-resume-2"}),
    );
    assert_eq!(refused["error"]["code"], "two_writers", "{refused}");
    // Codex's own places, not Claude Desktop's.
    assert_eq!(
        refused["error"]["reason"]["code"],
        "cap.resume.codex_elsewhere"
    );
}

#[test]
fn a_permissive_codex_policy_keeps_its_native_gesture_then_is_the_cli_with_those_flags_and_a_resume_is_cautious(
) {
    let w = world_in(Bench::short("cx"), &[]);
    let mut e = w.b.start_with_notch(&w.tui.args());
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    // Full Access for this conversation only, under the cautious default of Settings: its own gesture.
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cx-perm-1", "prompt": "Explain the cache", "codexMode": "full-access"}),
    );
    assert_eq!(r["status"], "needs_gesture", "{r}");
    assert!(
        of_kind(&events(&w.tui.codex_log), "start").is_empty(),
        "nothing starts before the gesture"
    );
    let g = n.wait_for("the policy gesture", SECS5, |v| {
        v["type"] == "gesture.request"
    })["gesture"]
        .clone();
    let shown = g["fields"].to_string();
    assert!(
        shown.contains("never") && shown.contains("danger-full-access"),
        "{shown}"
    );
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm","evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    let log = wait_log(
        &w.tui.codex_log,
        "the CLI started and got its message",
        |e| !of_kind(e, "submit").is_empty(),
    );
    let start = of_kind(&log, "start")[0];
    // The interactive CLI (no `app-server`), with exactly the flags the person read.
    assert_eq!(
        argv_of(start),
        [
            "--sandbox",
            "danger-full-access",
            "-a",
            "never",
            "-c",
            "check_for_update_on_startup=false"
        ],
        "{start}"
    );
    let thread = start["session"].as_str().unwrap().to_string();
    let sid = c.wait_for("the thread is bound", Duration::from_secs(15), |v| {
        v["event"] == "session.updated"
            && v["data"]["patch"]["provider"]["sessionId"] == thread.as_str()
    })["data"]["sessionId"]
        .as_str()
        .unwrap()
        .to_string();

    // The CLI ends. A resume never keeps a permissive policy, whatever the conversation started with.
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    session_terminal(&mut c, &sid, "the Codex session stopped", |p| {
        p["capabilities"]["canResume"]["allowed"] == true
    });
    // The rollout was written a moment ago by the CLI that just ended: age it past the two-writers guard.
    let rollout = fs::read_dir(w.b.home.join(".codex").join("sessions"))
        .ok()
        .and_then(|_| find_file(&w.b.home.join(".codex").join("sessions"), &thread))
        .expect("the rollout of the thread");
    let old = std::time::SystemTime::now() - Duration::from_secs(120);
    fs::File::options()
        .write(true)
        .open(&rollout)
        .unwrap()
        .set_modified(old)
        .unwrap();
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "cx-perm-resume"}),
    );
    let log = wait_log(&w.tui.codex_log, "codex resume", |e| {
        of_kind(e, "start").len() == 2
    });
    assert_eq!(
        argv_of(of_kind(&log, "start")[1]),
        [
            "resume",
            thread.as_str(),
            "--sandbox",
            "workspace-write",
            "-a",
            "on-request",
            "-c",
            "check_for_update_on_startup=false"
        ],
    );
}

fn find_file(dir: &std::path::Path, needle: &str) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, needle) {
                return Some(found);
            }
        } else if path.to_string_lossy().contains(needle) {
            return Some(path);
        }
    }
    None
}

#[test]
fn the_codex_approval_untrusted_is_no_longer_a_setting_and_a_session_starts_on_request() {
    let w = world("hosted-codex-untrusted", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let set = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"adapters.codex.approval": "untrusted", "adapters.codex.sandbox": "read-only"}}),
    );
    assert_eq!(
        set["rejected"][0]["key"], "adapters.codex.approval",
        "{set}"
    );
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cx-untrusted"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    let log = wait_log(&w.tui.codex_log, "the CLI started", |e| {
        !of_kind(e, "start").is_empty()
    });
    // `codex -a` (0.167) has no `untrusted`: the session starts with `on-request`, never refused, never permissive.
    assert_eq!(
        argv_of(of_kind(&log, "start")[0]),
        [
            "--sandbox",
            "read-only",
            "-a",
            "on-request",
            "-c",
            "check_for_update_on_startup=false"
        ]
    );
}

#[test]
fn a_codex_thread_started_elsewhere_is_continued_with_codex_resume_unless_it_was_just_written() {
    let w = world("hosted-codex-takeover", &[]);
    let thread = "0197e2a4-1111-7222-8333-444455556666";
    let day = w.b.home.join(".codex/sessions/2026/11/01");
    fs::create_dir_all(&day).unwrap();
    let rollout = day.join(format!("rollout-2026-11-01T10-00-00-{thread}.jsonl"));
    fs::write(
        &rollout,
        format!(
            "{}\n{}\n",
            json!({"timestamp": "2026-11-01T10:00:00.000Z", "type": "session_meta", "payload": {"id": thread, "cwd": w.repo.to_str().unwrap(), "timestamp": "2026-11-01T10:00:00.000Z", "originator": "codex_cli_rs", "cli_version": "0.167.0", "source": "cli"}}),
            json!({"timestamp": "2026-11-01T10:00:05.000Z", "type": "event_msg", "payload": {"type": "task_complete"}}),
        ),
    )
    .unwrap();
    // Old: nothing writes to it.
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&rollout)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let known = snap["data"]["sessions"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["provider"]["sessionId"] == thread))
        .cloned();
    let sid = match known {
        Some(s) => s["id"].as_str().unwrap().to_string(),
        None => {
            let added = c.wait_for(
                "the Codex thread is observed",
                Duration::from_secs(15),
                |v| {
                    v["type"] == "event"
                        && v["event"] == "session.added"
                        && v["data"]["session"]["provider"]["sessionId"] == thread
                },
            );
            added["data"]["session"]["id"].as_str().unwrap().to_string()
        }
    };
    let r = send(&mut c, &sid, "cx-k1", "pick this up");
    assert!(
        ["queued", "started", "unconfirmed"].contains(&r["delivery"].as_str().unwrap()),
        "{r}"
    );
    let log = wait_log(
        &w.tui.codex_log,
        "codex resume launched and the message pasted",
        |e| pastes(e).iter().any(|p| p == "pick this up"),
    );
    let argv: Vec<&str> = of_kind(&log, "start")[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(
        argv,
        [
            "resume",
            thread,
            "--sandbox",
            "workspace-write",
            "-a",
            "on-request",
            "-c",
            "check_for_update_on_startup=false"
        ]
    );
    // A second takeover while Shelltown holds it: already running here, nothing more is launched (never "open elsewhere").
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "cx-resume-2"}),
    );
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.codex_log), "start").len(), 1);
}

#[test]
fn a_discussion_is_the_interactive_cli_with_web_tools_only_in_one_shared_folder_and_resumes_the_same_way(
) {
    let w = world("hosted-discussion", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    let discussion = |c: &mut Client, key: &str, prompt: &str| {
        let r = c.ok(
            "session.create",
            json!({"source": "discussion", "idempotencyKey": key, "prompt": prompt}),
        );
        assert_eq!(r["status"], "created", "{r}");
        r["session"].clone()
    };
    let first = discussion(&mut c, "disc-1", "What is a monad?");
    assert_eq!(first["source"], "discussion", "{first}");
    assert_eq!(first["terminal"]["hosted"], true, "{first}");
    assert_eq!(first["roomId"], "rom_hotdesks");
    assert!(first["projectId"].is_null(), "{first}");
    let second = discussion(&mut c, "disc-2", "And a functor?");
    let log = wait_log(&w.tui.claude_log, "both first messages pasted", |e| {
        of_kind(e, "submit").len() == 2
    });
    let shared = fs::canonicalize(w.b.data.join("discussions")).unwrap();
    let starts = of_kind(&log, "start");
    assert_eq!(starts.len(), 2);
    for start in &starts {
        let argv = argv_of(start);
        assert!(
            !argv.iter().any(|a| a == "-p" || a.contains("stream-json")),
            "{argv:?}"
        );
        assert!(
            has_pair(&argv, "--tools", "WebSearch,WebFetch,ToolSearch"),
            "{argv:?}"
        );
        assert!(has_pair(&argv, "--setting-sources", "user"), "{argv:?}");
        assert!(
            !argv.iter().any(|a| a == "--append-system-prompt-file"),
            "{argv:?}"
        );
        // One folder for every discussion: the CLI's trust question is asked once, not per discussion.
        assert_eq!(start["cwd"].as_str().unwrap(), shared.to_str().unwrap());
    }
    let mut texts = pastes(&log);
    texts.sort();
    assert_eq!(texts, vec!["And a functor?", "What is a monad?"]);

    // The CLI ends; a message brings the same conversation back in a terminal, with the same tools.
    let sid = second["id"].as_str().unwrap().to_string();
    let uuid = second["provider"]["sessionId"]
        .as_str()
        .unwrap()
        .to_string();
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    session_terminal(&mut c, &sid, "the discussion stopped", |p| {
        p["capabilities"]["canReply"]["modes"] == json!(["resume"])
    });
    send(&mut c, &sid, "disc-again", "One more question");
    let log = wait_log(&w.tui.claude_log, "the discussion resumed", |e| {
        pastes(e).iter().any(|p| p == "One more question")
    });
    let argv = argv_of(of_kind(&log, "start").last().unwrap());
    assert!(has_pair(&argv, "--resume", &uuid), "{argv:?}");
    assert!(
        has_pair(&argv, "--tools", "WebSearch,WebFetch,ToolSearch"),
        "{argv:?}"
    );
    assert!(has_pair(&argv, "--permission-mode", "manual"), "{argv:?}");
    assert!(!argv.iter().any(|a| a == "-p"), "{argv:?}");
}

#[test]
fn after_a_clear_in_the_hosted_cli_the_session_follows_the_new_conversation_for_evidence_and_resume(
) {
    let w = world("hosted-clear", &[]);
    // The CLI writes `sessions/<pid>.json`, which is how a new conversation identifier is learned.
    fs::write(
        w.b.root.join("fake-claude"),
        fs::read_to_string(w.b.root.join("fake-claude"))
            .unwrap()
            .replace("FAKE_CLI=claude", "FAKE_SESSION_FILE=1 FAKE_CLI=claude"),
    )
    .unwrap();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-clear-1", Some("first message"));
    let sid = s["id"].as_str().unwrap().to_string();
    let old = s["provider"]["sessionId"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "first submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    send(&mut c, &sid, "k-clear-2", "/clear");
    let log = wait_log(&w.tui.claude_log, "the CLI cleared", |e| {
        !of_kind(e, "clear").is_empty()
    });
    let new = of_kind(&log, "clear")[0]["session"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new, old);
    session_terminal(
        &mut c,
        &sid,
        "the session follows the new conversation",
        |p| p["provider"]["sessionId"] == new.as_str(),
    );
    // A message after the reset: its user line is in the new transcript, and it still confirms the delivery.
    c.ok(
        "transcript.subscribe",
        json!({"sessionId": sid, "sinceSeq": null}),
    );
    send(&mut c, &sid, "k-clear-3", "after the reset");
    c.wait_for("the delivery is confirmed", Duration::from_secs(15), |v| {
        v["event"] == "message.upserted"
            && v["data"]["message"]["origin"] == "shelltown"
            && v["data"]["message"]["delivery"] == "started"
            && v["data"]["message"]["blocks"][0]["text"] == "after the reset"
    });
    // The CLI ends; the resume is the conversation the person was last in, not the one that was cleared.
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    session_terminal(&mut c, &sid, "stopped", |p| {
        p["capabilities"]["canResume"]["allowed"] == true
    });
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "k-clear-resume"}),
    );
    let log = wait_log(&w.tui.claude_log, "resumed", |e| {
        of_kind(e, "start").len() == 2
    });
    let argv = argv_of(of_kind(&log, "start")[1]);
    assert!(has_pair(&argv, "--resume", &new), "{argv:?}");
}

// --- Meetings: the participants are hosted CLIs, a relay is a paste -----------------------------------------------------

fn meeting_event(c: &mut Client, what: &str, check: impl Fn(&Value) -> bool) -> Value {
    c.wait_for(what, Duration::from_secs(20), move |v| {
        v["type"] == "event" && v["event"] == "meeting.updated" && check(&v["data"]["meeting"])
    })["data"]["meeting"]
        .clone()
}

#[test]
fn a_meeting_relays_each_reply_as_one_paste_to_the_next_hosted_cli_and_ends_with_a_summary() {
    let w = world("hosted-meeting", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let r = c.ok(
        "meeting.create",
        json!({"subject": "Split the sync module?", "projectId": pid, "agents": [{}, {}],
               "maxTurns": 2, "idempotencyKey": "meeting-key-1"}),
    );
    let participants: Vec<String> = r["meeting"]["participants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["sessionId"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(participants.len(), 2);
    let done = meeting_event(&mut c, "the meeting ended", |m| m["state"] != "running");
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["reason"]["code"], "meeting.reason.cap", "{done}");
    assert_eq!(done["turnsUsed"], 2);
    // The fake CLI answers "Done." to everything: that is the summary the first agent gave.
    assert_eq!(done["summary"], "Done.");

    let log = events(&w.tui.claude_log);
    // Two interactive CLIs, in the project's folder, never `-p`.
    let starts = of_kind(&log, "start");
    assert_eq!(starts.len(), 2, "{starts:#?}");
    for start in &starts {
        let argv = argv_of(start);
        assert!(
            !argv.iter().any(|a| a == "-p" || a.contains("stream-json")),
            "{argv:?}"
        );
        assert!(has_pair(&argv, "--permission-mode", "manual"), "{argv:?}");
    }
    // Three pastes: the opening to the first agent, its reply relayed to the second, then the summary request.
    let texts = pastes(&log);
    assert_eq!(texts.len(), 3, "{texts:#?}");
    assert!(texts[0].starts_with("You are Agent 1"), "{}", texts[0]);
    assert!(texts[0].contains("Split the sync module?"));
    assert!(texts[1].starts_with("You are Agent 2"), "{}", texts[1]);
    assert!(
        texts[1].contains("Message from Agent 1:") && texts[1].contains("Done."),
        "{}",
        texts[1]
    );
    assert!(texts[2].starts_with("The meeting ends"), "{}", texts[2]);
    // Every text Shelltown composes begins with a letter: the CLIs give `/`, `!`, `#`, `@`, `$` a meaning.
    assert!(texts
        .iter()
        .all(|t| t.chars().next().is_some_and(char::is_alphabetic)));
    // One Enter per paste, never more.
    assert_eq!(of_kind(&log, "enter").len(), 3);
    // The participants' CLIs are ended with the meeting.
    for sid in &participants {
        c.rewind(0);
        session_terminal(&mut c, sid, "participant stopped", |p| {
            p["state"] == "stopped" || p["processAlive"] == false
        });
    }
}

#[test]
fn a_meeting_whose_relay_is_never_confirmed_fails_with_its_reason_instead_of_stalling() {
    let w = world("hosted-meeting-lost", &["--hosted-confirm-ms", "1200"]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    // `QUIET`: the CLI swallows the message, no user line, no hook.
    c.ok(
        "meeting.create",
        json!({"subject": "QUIET subject", "projectId": pid, "agents": [{}, {}],
               "idempotencyKey": "meeting-key-2"}),
    );
    let failed = meeting_event(&mut c, "the meeting failed", |m| m["state"] != "running");
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(
        failed["reason"]["code"], "meeting.reason.undelivered",
        "{failed}"
    );
    let log = events(&w.tui.claude_log);
    assert_eq!(pastes(&log).len(), 1, "no second attempt: {log:#?}");
    assert_eq!(of_kind(&log, "enter").len(), 1);
}

#[test]
fn a_meeting_says_which_terminal_waits_for_the_person_when_a_participant_sits_at_a_dialog() {
    let w = world("hosted-meeting-dialog", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let r = c.ok(
        "meeting.create",
        json!({"subject": "NEEDS_DIALOG first", "projectId": pid, "agents": [{"role": "Ada"}, {"role": "Lin"}],
               "idempotencyKey": "meeting-key-3"}),
    );
    let id = r["meeting"]["id"].as_str().unwrap().to_string();
    let waiting = meeting_event(&mut c, "the meeting says who it waits for", |m| {
        m["reason"]["code"] == "meeting.waiting_terminal"
    });
    assert_eq!(waiting["state"], "running", "{waiting}");
    assert_eq!(waiting["reason"]["params"]["name"], "Ada", "{waiting}");
    assert!(
        waiting["reason"]["text"].as_str().unwrap().contains("Ada"),
        "{waiting}"
    );
    // Nothing was written into the dialog.
    let log = events(&w.tui.claude_log);
    assert_eq!(pastes(&log).len(), 1, "{log:#?}");
    let stopped = c.ok("meeting.stop", json!({"meetingId": id}));
    assert_eq!(stopped["meeting"]["state"], "stopped");
    assert_eq!(
        stopped["meeting"]["reason"]["code"],
        "meeting.reason.stopped"
    );
}

// --- Archived work comes back (decision 0032) -----------------------------------------------------------------------------

fn notice_codes(c: &mut Client, sid: &str) -> Vec<String> {
    let page = c.ok("transcript.page", json!({"sessionId": sid, "limit": 100}));
    page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| {
            m["blocks"]
                .as_array()?
                .iter()
                .find(|b| b["kind"] == "notice")
                .map(|b| b["label"]["code"].as_str().unwrap().to_string())
        })
        .collect()
}

#[test]
fn an_archived_hosted_conversation_says_it_can_be_resumed_and_a_message_brings_it_back() {
    let w = world("hosted-archived", &[]);
    let uuid;
    let sid;
    {
        let mut e = w.b.start(&w.tui.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        let pid = project_of(&snap);
        let s = create(&mut c, &pid, "k-1", Some("first message"));
        sid = s["id"].as_str().unwrap().to_string();
        uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
        wait_log(&w.tui.claude_log, "first submitted", |e| {
            !of_kind(e, "submit").is_empty()
        });
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, _) = c.hello();
    // To the archives, by hand.
    let r = c.ok(
        "session.archive",
        json!({"sessionId": sid, "archived": true}),
    );
    assert_eq!(r["session"]["archived"], true, "{r}");
    // The capability and the resume agree: the conversation can be continued, and it says what that does.
    {
        let found = listed(&mut c, &sid, true).expect("in the archives");
        let caps = &found["capabilities"];
        assert_eq!(caps["canResume"]["allowed"], true, "{found}");
        assert_eq!(
            caps["canResume"]["reason"]["code"], "cap.resume.unarchive",
            "{found}"
        );
        assert_eq!(caps["canReply"]["allowed"], true, "{found}");
        assert_eq!(caps["canReply"]["modes"], json!(["resume"]), "{found}");
        assert_eq!(
            caps["canReply"]["reason"]["code"], "cap.reply.unarchive",
            "{found}"
        );
    }
    // A message resumes it in a terminal, and it is back in the world, with a line saying so.
    let before = of_kind(&events(&w.tui.claude_log), "start").len();
    send(&mut c, &sid, "k-arch", "back from the archives");
    let log = wait_log(&w.tui.claude_log, "relaunched with --resume", |e| {
        pastes(e).iter().any(|p| p == "back from the archives")
    });
    let starts = of_kind(&log, "start");
    assert_eq!(starts.len(), before + 1);
    let argv: Vec<&str> = starts.last().unwrap()["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        argv.windows(2).any(|w| w == ["--resume", uuid.as_str()]),
        "{argv:?}"
    );
    assert!(
        listed(&mut c, &sid, true).is_none(),
        "still in the archives"
    );
    let back = listed(&mut c, &sid, false).expect("back in the world");
    assert_eq!(back["archived"], false, "{back}");
    assert_eq!(
        notice_codes(&mut c, &sid)
            .iter()
            .filter(|n| *n == "notice.unarchived")
            .count(),
        1
    );
    // The same line is published around the terminal, and the details list it.
    c.rewind(0);
    let published = c.wait_event("session.notice", |v| {
        v["data"]["sessionId"] == sid.as_str()
            && v["data"]["notice"]["label"]["code"] == "notice.unarchived"
    });
    let details = c.ok("session.details", json!({"sessionId": sid}));
    let notices = details["details"]["notices"].as_array().unwrap();
    assert!(
        notices
            .iter()
            .any(|n| n["id"] == published["data"]["notice"]["id"] && n["level"] == "info"),
        "{details}"
    );
}

#[test]
fn an_archived_desktop_conversation_is_taken_over_by_session_resume_and_comes_back() {
    let w = world("hosted-archived-desktop", &[]);
    let mut human = line_human("u-1", "Fix the test");
    human["entrypoint"] = json!("claude-desktop");
    human["cwd"] = json!(w.repo.to_str().unwrap());
    let mut answer = line_text("m-1", "Fixed.");
    answer["entrypoint"] = json!("claude-desktop");
    w.b.append(&w.repo, UUID_B, &[human, answer]);
    let mut gone = Sleeper::new();
    w.b.write_session(
        gone.pid(),
        UUID_B,
        &w.repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let sid = session_in(&snap, UUID_B)["id"]
        .as_str()
        .unwrap()
        .to_string();
    gone.kill();
    w.b.remove_session(gone.pid());
    let ready = sid.clone();
    c.wait_for(
        "nothing holds it any more",
        Duration::from_secs(15),
        move |v| {
            v["type"] == "event"
                && v["event"] == "session.updated"
                && v["data"]["sessionId"] == ready.as_str()
                && v["data"]["patch"]["capabilities"]["canResume"]["allowed"] == true
        },
    );
    c.ok(
        "session.archive",
        json!({"sessionId": sid, "archived": true}),
    );
    let found = listed(&mut c, &sid, true).expect("in the archives");
    assert_eq!(
        found["capabilities"]["canResume"]["allowed"], true,
        "{found}"
    );
    assert_eq!(
        found["capabilities"]["canResume"]["modes"],
        json!(["takeover"])
    );
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "resume-arch"}),
    );
    let log = wait_log(&w.tui.claude_log, "launched", |e| {
        !of_kind(e, "start").is_empty()
    });
    let argv: Vec<&str> = of_kind(&log, "start")[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        argv.windows(2).any(|w| w == ["--resume", UUID_B]),
        "{argv:?}"
    );
    // It resumed in the folder it ran in, not at the root of some project.
    assert_eq!(
        fs::canonicalize(of_kind(&log, "start")[0]["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(&w.repo).unwrap()
    );
    assert!(listed(&mut c, &sid, false).is_some());
    let codes = notice_codes(&mut c, &sid);
    let at = |code: &str| codes.iter().position(|c| c == code);
    assert!(
        at("notice.unarchived").is_some() && at("notice.continued_in_shelltown").is_some(),
        "{codes:?}"
    );
    assert!(at("notice.unarchived") < at("notice.continued_in_shelltown"));
}

const THREAD: &str = "0197e2a4-1111-7222-8333-444455556666";

fn codex_rollout(w: &World, folder: &str) -> PathBuf {
    let day = w.b.home.join(folder).join("2026/11/01");
    let dir = if folder.ends_with("archived_sessions") {
        w.b.home.join(folder)
    } else {
        day
    };
    fs::create_dir_all(&dir).unwrap();
    let rollout = dir.join(format!("rollout-2026-11-01T10-00-00-{THREAD}.jsonl"));
    fs::write(
        &rollout,
        format!(
            "{}\n{}\n",
            json!({"timestamp": "2026-11-01T10:00:00.000Z", "type": "session_meta", "payload": {"id": THREAD, "cwd": w.repo.to_str().unwrap(), "timestamp": "2026-11-01T10:00:00.000Z", "originator": "codex_cli_rs", "cli_version": "0.167.0", "source": "cli"}}),
            json!({"timestamp": "2026-11-01T10:00:05.000Z", "type": "event_msg", "payload": {"type": "task_complete"}}),
        ),
    )
    .unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&rollout)
        .unwrap()
        .set_modified(old)
        .unwrap();
    rollout
}

/// The Codex thread, once the engine shows it (in the world or in the archives).
fn codex_session(c: &mut Client, snap: &Value, archived: bool) -> String {
    let known = snap["data"]["sessions"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["provider"]["sessionId"] == THREAD))
        .cloned();
    if let Some(s) = known {
        return s["id"].as_str().unwrap().to_string();
    }
    for _ in 0..200 {
        let list = c.ok("session.list", json!({"archived": archived, "limit": 200}));
        if let Some(s) = list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["provider"]["sessionId"] == THREAD)
        {
            return s["id"].as_str().unwrap().to_string();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the Codex thread never showed up");
}

#[test]
fn a_codex_thread_archived_in_shelltown_is_continued_with_codex_resume_and_comes_back() {
    let w = world("hosted-codex-archived", &[]);
    codex_rollout(&w, ".codex/sessions");
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let sid = codex_session(&mut c, &snap, false);
    c.ok(
        "session.archive",
        json!({"sessionId": sid, "archived": true}),
    );
    let found = listed(&mut c, &sid, true).expect("in the archives");
    assert_eq!(
        found["capabilities"]["canResume"]["allowed"], true,
        "{found}"
    );
    assert_eq!(
        found["capabilities"]["canReply"]["allowed"], true,
        "{found}"
    );
    send(&mut c, &sid, "cx-arch", "pick this up again");
    let log = wait_log(&w.tui.codex_log, "codex resume launched", |e| {
        pastes(e).iter().any(|p| p == "pick this up again")
    });
    let argv: Vec<&str> = of_kind(&log, "start")[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(argv[..2], ["resume", THREAD]);
    assert!(listed(&mut c, &sid, false).is_some(), "back in the world");
    // Codex was not asked to unarchive anything: its own list never had it archived.
    assert!(of_kind(&events(&w.tui.codex_log), "rpc").is_empty());
}

#[test]
fn a_codex_thread_archived_in_codex_is_unarchived_there_first_then_continued() {
    let w = world("hosted-codex-archived-in-codex", &[]);
    let rollout = codex_rollout(&w, ".codex/archived_sessions");
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let sid = codex_session(&mut c, &snap, true);
    let found = listed(&mut c, &sid, true).expect("Codex archived it: it is in the archives");
    assert_eq!(
        found["capabilities"]["canResume"]["allowed"], true,
        "{found}"
    );
    // Codex answers a moment after it moved (and wrote) the rollout. That write is Shelltown's own unarchive, never "two
    // writers"; and a second message sent in that moment waits behind the first (bug review, item 4).
    fs::write(w.b.home.join(".codex/fake-unarchive-slow"), "1.5").unwrap();
    c.send(&json!({"type": "request", "id": "cx-cdx-1", "method": "session.send",
                   "params": {"sessionId": sid, "clientMessageId": "send-cx-cdx", "text": "continue"}}));
    let moved = rollout.clone();
    for _ in 0..100 {
        if !moved.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(!moved.exists(), "Codex moved the rollout back");
    c.send(&json!({"type": "request", "id": "cx-cdx-2", "method": "session.send",
                   "params": {"sessionId": sid, "clientMessageId": "send-cx-cdx-2", "text": "and then this"}}));
    let first = response_to(&mut c, "cx-cdx-1", Duration::from_secs(10));
    assert_eq!(
        first["ok"], true,
        "Shelltown's own unarchive is no other writer: {first}"
    );
    let second = response_to(&mut c, "cx-cdx-2", Duration::from_secs(10));
    assert_eq!(second["ok"], true, "{second}");
    let at = |id: &str| {
        c.log
            .iter()
            .position(|v| v["type"] == "response" && v["id"] == id)
            .unwrap()
    };
    assert!(
        at("cx-cdx-1") < at("cx-cdx-2"),
        "the second waited behind the first"
    );
    let log = wait_log(&w.tui.codex_log, "unarchived, then resumed", |e| {
        pastes(e).iter().any(|p| p == "continue")
    });
    assert_eq!(
        of_kind(&log, "start").len(),
        1,
        "one CLI, launched for the first"
    );
    let queued: Vec<String> = outbox(&mut c, &sid)
        .iter()
        .map(|i| i["text"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        queued.iter().all(|t| t != "continue")
            || queued.first().map(String::as_str) == Some("continue"),
        "in order: {queued:?}"
    );
    let unarchive: Vec<&Value> = of_kind(&log, "rpc")
        .into_iter()
        .filter(|v| v["method"] == "thread/unarchive")
        .collect();
    assert_eq!(unarchive.len(), 1, "{log:#?}");
    assert_eq!(unarchive[0]["params"]["threadId"], THREAD);
    assert!(!rollout.exists(), "Codex moved the file back");
    assert!(listed(&mut c, &sid, false).is_some(), "back in the world");
}

// --- Images in a hosted Claude Code ----------------------------------------------------------------------------------------

fn b64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A one-pixel PNG.
const PNG: [u8; 64] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0xff, 0xff, 0x3f, 0, 5, 0xfe, 2, 0xfe, 0xa7, 0x35, 0x81, 0x84, 0, 0, 0,
    0, 0x49, 0x45, 0x4e,
];

fn put_media(c: &mut Client, name: &str, mime: &str, bytes: &[u8]) -> String {
    let r = c.ok(
        "media.put",
        json!({"name": name, "mime": mime, "size": bytes.len(), "offset": 0, "data": b64(bytes), "final": true}),
    );
    r["media"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{r}"))
        .to_string()
}

#[test]
fn an_image_attached_to_a_hosted_claude_message_is_pasted_as_a_private_file_path_and_the_path_never_reaches_the_page(
) {
    let w = world("hosted-image", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    std::thread::sleep(Duration::from_millis(500));
    let png = PNG.to_vec();
    let id = put_media(&mut c, "red.png", "image/png", &png);
    let r = c.ok(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-img-1", "text": "what colour is it", "attachments": [id]}),
    );
    assert_eq!(r["warnings"], json!([]), "{r}");
    let log = wait_log(
        &w.tui.claude_log,
        "the text and the image path were pasted",
        |e| !pastes(e).is_empty(),
    );
    let argv: Vec<&str> = of_kind(&log, "start")[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let dir = w.b.data.join("hosted").join(&sid).join("attachments");
    assert!(
        argv.windows(2)
            .any(|p| p[0] == "--add-dir" && std::path::Path::new(p[1]) == dir),
        "the CLI reads the folder without asking: {argv:?}"
    );
    let pasted = pastes(&log).remove(0);
    let (text, path) = pasted.split_once("\n\n").expect("text, blank line, path");
    assert_eq!(text, "what colour is it");
    let path = PathBuf::from(path);
    assert!(
        path.starts_with(&dir) && path.extension().unwrap() == "png",
        "{path:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), png);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    // The CLI recorded the message with its image marker and without the path: the delivery is confirmed, nothing is "unconfirmed".
    wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    std::thread::sleep(Duration::from_millis(2500));
    let page = c.ok("transcript.page", json!({"sessionId": sid, "limit": 100}));
    let text_of_page = page.to_string();
    assert!(
        !text_of_page.contains("/hosted/"),
        "a path reached the page: {text_of_page}"
    );
    assert!(text_of_page.contains("what colour is it"));
    assert!(!notice_codes(&mut c, &sid).contains(&"notice.send_unconfirmed".to_string()));
    // The folder is one the agent may write in (issue #86): a link it puts under the name of a staged image is not followed.
    // The next attachment of that image writes its own file again, and the file the link named is neither read nor changed.
    let secret = w.b.root.join("secret.txt");
    fs::write(&secret, "not an image").unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&secret, &path).unwrap();
    let again = put_media(&mut c, "red.png", "image/png", &png);
    c.ok(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-img-3", "text": "and now", "attachments": [again]}),
    );
    let log = wait_log(&w.tui.claude_log, "the second paste", |e| {
        pastes(e).len() > 1
    });
    assert_eq!(pastes(&log)[1], format!("and now\n\n{}", path.display()));
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_file());
    assert_eq!(fs::read(&path).unwrap(), png);
    assert_eq!(fs::read_to_string(&secret).unwrap(), "not an image");
    // A folder put under that name cannot block the image: it is staged under a name of its own.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    fs::write(path.join("x"), "x").unwrap();
    let third = put_media(&mut c, "red.png", "image/png", &png);
    c.ok(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-img-4", "text": "once more", "attachments": [third]}),
    );
    let log = wait_log(&w.tui.claude_log, "the third paste", |e| {
        pastes(e).len() > 2
    });
    let other = PathBuf::from(pastes(&log)[2].strip_prefix("once more\n\n").unwrap());
    assert!(other.starts_with(&dir) && other != path, "{other:?}");
    assert_eq!(fs::read(&other).unwrap(), png);
    // Only images: a text file is refused, with a reason.
    let txt = put_media(&mut c, "a.txt", "text/plain", b"hello");
    let err = c.request(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-img-2", "text": "read", "attachments": [txt]}),
    );
    assert_eq!(err["error"]["code"], "media_refused", "{err}");
    assert_eq!(
        err["error"]["reason"]["code"], "cap.attach.images_only",
        "{err}"
    );
    // Nothing of it survives the engine: the folder is gone at the next start.
    e.term();
    e.wait_exit(Duration::from_secs(10));
    let mut again = w.b.start(&w.tui.args());
    again.client().hello();
    assert!(
        !w.b.data.join("hosted").join(&sid).exists(),
        "attachments kept after a restart"
    );
}

#[test]
fn an_image_pasted_on_the_terminal_goes_into_the_input_box_and_nothing_is_sent() {
    // As in the person's own terminal: the image joins what they are typing, and their Enter sends both.
    let w = world("hosted-attach", &[]);
    let mut e = w.b.start_clients(&w.tui.args(), 2);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    std::thread::sleep(Duration::from_millis(500));
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    c.ok(
        "terminal.input",
        json!({"subscriptionId": subscription, "data": "what is "}),
    );
    session_terminal(&mut c, &sid, "the engine reads the words typed", |p| {
        p["terminal"]["screen"] == "typing"
    });
    let id = put_media(&mut c, "red.png", "image/png", &PNG);
    let r = c.ok(
        "terminal.attach",
        json!({"subscriptionId": subscription, "attachments": [id]}),
    );
    assert_eq!(r["pasted"], 1, "{r}");
    let log = wait_log(&w.tui.claude_log, "the image path was pasted", |e| {
        !pastes(e).is_empty()
    });
    let pasted = pastes(&log).remove(0);
    let dir = w.b.data.join("hosted").join(&sid).join("attachments");
    let path = PathBuf::from(&pasted);
    assert!(
        path.starts_with(&dir) && path.extension().unwrap() == "png",
        "{pasted:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), PNG.to_vec());
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        of_kind(&events(&w.tui.claude_log), "submit").is_empty(),
        "the image was sent without the person's Enter"
    );
    // The person's Enter sends their words with the image.
    c.ok(
        "terminal.input",
        json!({"subscriptionId": subscription, "data": "\r"}),
    );
    let log = wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let text = of_kind(&log, "submit")[0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.starts_with("what is ") && text.contains(&pasted),
        "{text:?}"
    );
    // Not another connection's subscription; not a text file.
    let mut other = e.client();
    other.hello();
    assert_eq!(
        other.error_code(
            "terminal.attach",
            json!({"subscriptionId": subscription, "attachments": [id]})
        ),
        "not_found"
    );
    let txt = put_media(&mut c, "a.txt", "text/plain", b"hello");
    assert_eq!(
        c.error_code(
            "terminal.attach",
            json!({"subscriptionId": subscription, "attachments": [txt]})
        ),
        "media_refused"
    );
}

#[test]
fn an_image_pasted_while_the_terminal_asks_a_question_is_refused_and_nothing_is_written() {
    let w = world("hosted-attach-dialog", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("NEEDS_DIALOG please"));
    let sid = s["id"].as_str().unwrap().to_string();
    session_terminal(&mut c, &sid, "the engine reads the dialog", |p| {
        p["terminal"]["screen"] == "dialog"
    });
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    let before = pastes(&events(&w.tui.claude_log)).len();
    let id = put_media(&mut c, "red.png", "image/png", &PNG);
    let err = c.request(
        "terminal.attach",
        json!({"subscriptionId": subscription, "attachments": [id]}),
    );
    assert_eq!(err["error"]["code"], "capability_denied", "{err}");
    assert_eq!(
        err["error"]["reason"]["code"], "cap.attach.no_prompt",
        "{err}"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        pastes(&events(&w.tui.claude_log)).len(),
        before,
        "something was written into the dialog"
    );
}

#[test]
fn an_attachment_to_a_hosted_codex_message_is_refused_plainly() {
    let w = world("hosted-codex-image", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cx-new"}),
    );
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.codex_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    let id = put_media(&mut c, "red.png", "image/png", &PNG);
    let err = c.request(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-cx-img", "text": "look", "attachments": [id]}),
    );
    assert_eq!(err["error"]["code"], "media_refused", "{err}");
    assert_eq!(
        err["error"]["reason"]["code"], "cap.attach.codex_terminal",
        "{err}"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        pastes(&events(&w.tui.codex_log)).is_empty(),
        "nothing was sent"
    );
}

// --- A hidden view is told, once, that it missed output --------------------------------------------------------------------

#[test]
fn a_view_that_was_hidden_is_told_it_missed_output_only_if_it_did() {
    let w = world("hosted-stale", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    std::thread::sleep(Duration::from_millis(500));
    let sub = c.ok("terminal.subscribe", json!({"sessionId": sid}));
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    c.wait_for("the first screen", Duration::from_secs(5), |v| {
        v["type"] == "stream" && v["stream"] == "terminal.frame"
    });
    let stale = |frames: &[Value]| {
        frames
            .iter()
            .filter(|v| {
                v["type"] == "stream"
                    && v["stream"] == "terminal.frame"
                    && v["data"]["kind"] == "stale"
            })
            .count()
    };
    // The told frame precedes the response of `client.setVisibility`: read from where the call started.
    let back = |c: &mut Client| -> Vec<Value> {
        let at = c.cursor_position();
        c.ok("client.setVisibility", json!({"visible": true}));
        c.rewind(at);
        c.drain(Duration::from_millis(600))
    };
    // Hidden and nothing happens: back, nothing is said.
    c.drain(Duration::from_millis(500));
    c.ok("client.setVisibility", json!({"visible": false}));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stale(&back(&mut c)), 0);
    // Hidden while the screen changes: back, told once.
    c.ok("client.setVisibility", json!({"visible": false}));
    send(&mut c, &sid, "k-hidden", "output while hidden");
    wait_log(&w.tui.claude_log, "pasted", |e| {
        pastes(e).iter().any(|p| p == "output while hidden")
    });
    std::thread::sleep(Duration::from_millis(1500));
    let frames = back(&mut c);
    assert_eq!(stale(&frames), 1, "{frames:#?}");
    let f = frames
        .iter()
        .find(|v| v["data"]["kind"] == "stale")
        .unwrap();
    assert_eq!(f["data"]["subscriptionId"], subscription.as_str());
    c.ok("client.setVisibility", json!({"visible": false}));
    assert_eq!(stale(&back(&mut c)), 0, "told once");
}

// --- The host's questions ---------------------------------------------------------------------------------------------------

#[test]
fn quitting_counts_a_working_hosted_cli_as_work_and_the_window_screen_is_validated() {
    let w = world("hosted-quit", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", Some("SLOW work"));
    let sid = s["id"].as_str().unwrap().to_string();
    c.wait_state(&sid, "working");
    let impact = c.ok("host.quitImpact", json!({}));
    assert_eq!(
        impact["sessions"], 1,
        "a CLI hosted in Shelltown ends with it: {impact}"
    );
    // The notch's channel is not attached in this bench: nothing to tell, said plainly.
    assert_eq!(
        c.ok("host.windowScreen", json!({"display": 3}))["applied"],
        false
    );
    assert_eq!(
        c.error_code("host.windowScreen", json!({"display": -1})),
        "bad_request"
    );
    assert_eq!(
        c.error_code("host.windowScreen", json!({"display": "main"})),
        "bad_request"
    );
}

#[test]
fn a_stopped_hosted_session_tells_the_page_its_screen_is_gone() {
    let w = world("hosted-screen-gone", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    session_terminal(&mut c, &sid, "a screen reading", |p| {
        p["terminal"]["screen"].is_string()
    });
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate", "cancelQueued": false}),
    );
    // A merge patch: what is gone is said as null, or the page keeps the old screen and thinks a process still runs.
    session_terminal(&mut c, &sid, "the screen is removed", |p| {
        p["terminal"]["screen"].is_null() && p["terminal"].get("screen").is_some()
    });
}

#[test]
fn hosted_codex_never_gets_project_notes_on_its_command_line() {
    let w = world("host-notes", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    c.ok("knowledge.put",json!({"projectId":pid,"kind":"instructions","title":"Rules","text":"Use this fixture note.\nQuotes: \"quoted\"."}));
    c.ok(
        "session.create",
        json!({"source":"codex","projectId":pid,"idempotencyKey":"host-notes-included"}),
    );
    let events = wait_log(&w.tui.codex_log, "notes launch", |e| {
        of_kind(e, "start").len() == 1
    });
    let start = of_kind(&events, "start")[0];
    // codex-cli 0.167 has no file-based channel that keeps its own instructions: nothing about the notes is on argv.
    let argv = start["argv"].to_string();
    assert!(!argv.contains("developer_instructions") && !argv.contains("fixture note"));
}

#[test]
fn queued_text_returns_after_exit_and_restart_and_retry_keeps_its_key() {
    let w = world("continuity-queue", &[]);
    let sid;
    let message;
    {
        let mut e = w.b.start(&w.tui.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        let s = create(
            &mut c,
            &project_of(&snap),
            "continuity-create",
            Some("SLOW first"),
        );
        sid = s["id"].as_str().unwrap().to_string();
        c.ok("transcript.subscribe", json!({"sessionId":sid}));
        wait_log(&w.tui.claude_log, "busy turn", |e| {
            of_kind(e, "submit").len() == 1
        });
        message = send(&mut c, &sid, "retained-key", "Keep this queued text");
        assert_eq!(message["delivery"], "queued");
        assert_eq!(c.ok("host.quitImpact", json!({}))["sessions"], 1);
        let before_stop = c.log.len();
        c.ok(
            "session.stop",
            json!({"sessionId":sid,"mode":"terminate","cancelQueued":false}),
        );
        c.rewind(before_stop);
        // The session ended: the queued message is a failed item of the outbox, with its text, never lost.
        let id = message["messageId"].clone();
        wait_outbox(&mut c, &sid, "the queued text failed", move |items| {
            items.iter().any(|i| {
                i["messageId"] == id
                    && i["state"] == "failed"
                    && i["text"] == "Keep this queued text"
                    && i["maybeDelivered"] == false
            })
        });
        assert_eq!(e.term(), Some(0));
    }
    {
        let mut e = w.b.start(&w.tui.args());
        let mut c = e.client();
        c.hello();
        // After a restart it is still there, and the session counts it.
        let items = outbox(&mut c, &sid);
        assert_eq!(items.len(), 1, "{items:#?}");
        assert_eq!(items[0]["messageId"], message["messageId"]);
        assert_eq!(items[0]["text"], "Keep this queued text");
        assert_eq!(items[0]["state"], "failed");
        let s = c.ok("session.details", json!({"sessionId": sid}))["session"].clone();
        assert_eq!(s["outbox"]["failed"], 1, "{s}");
        c.ok(
            "session.retrySend",
            json!({"sessionId":sid,"messageId":message["messageId"]}),
        );
        wait_log(&w.tui.claude_log, "retry submitted", |e| {
            of_kind(e, "submit")
                .iter()
                .any(|v| v["text"] == "Keep this queued text")
        });
        wait_outbox(&mut c, &sid, "delivered: the outbox is empty", |items| {
            items.is_empty()
        });
        c.drain(Duration::from_millis(800));
        assert_eq!(e.term(), Some(0));
    }
    // The delivered key survives a second restart. Retrying it cannot launch a process or submit again.
    let before = of_kind(&events(&w.tui.claude_log), "start").len();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    send(&mut c, &sid, "retained-key", "Keep this queued text");
    c.drain(Duration::from_millis(500));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), before);
    assert_eq!(
        of_kind(&events(&w.tui.claude_log), "submit")
            .iter()
            .filter(|v| v["text"] == "Keep this queued text")
            .count(),
        1
    );
}

#[test]
fn crash_retains_queue_and_stops_only_the_recorded_hosted_process() {
    let w = world(
        "continuity-crash",
        &["--claude-env", "FAKE_KEEP_AFTER_HUP=1"],
    );
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(
        &mut c,
        &project_of(&snap),
        "crash-create",
        Some("SLOW first"),
    );
    let sid = s["id"].as_str().unwrap();
    wait_log(&w.tui.claude_log, "first submit", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let r = send(&mut c, sid, "crash-retained", "Survive a crash");
    assert_eq!(r["delivery"], "queued");
    let store = shelltown_store::Store::open(&w.b.data).unwrap();
    let children = store.children().unwrap();
    assert_eq!(children.len(), 1);
    let (pid, _) = children[0];
    e.child.kill().unwrap();
    e.child.wait().unwrap();
    drop(c);
    drop(e);
    wait_log(
        &w.tui.claude_log,
        "a stubborn orphan awaiting cleanup",
        |e| !of_kind(e, "orphan_wait").is_empty(),
    );
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        0,
        "the child really survived the engine"
    );
    let mut restarted = w.b.start(&w.tui.args());
    let mut c = restarted.client();
    c.hello();
    c.drain(Duration::from_millis(400));
    assert!(
        unsafe { libc::kill(pid, 0) } != 0,
        "the pty child must not survive unseen"
    );
    let items = outbox(&mut c, sid);
    assert_eq!(items.len(), 1, "{items:#?}");
    assert_eq!(items[0]["messageId"], r["messageId"]);
    assert_eq!(items[0]["text"], "Survive a crash");
    assert_eq!(items[0]["state"], "failed");
    assert!(store.children().unwrap().is_empty());
    assert!(
        unsafe { libc::kill(w._anchor.pid() as i32, 0) } == 0,
        "observed processes are untouched"
    );
}

#[test]
fn an_ambiguous_submission_is_kept_but_retry_after_restart_never_submits_twice() {
    let w = world("continuity-ambiguous", &["--hosted-confirm-ms", "500"]);
    let sid;
    let r;
    {
        let mut e = w.b.start(&w.tui.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        let s = create(&mut c, &project_of(&snap), "ambiguous-create", None);
        sid = s["id"].as_str().unwrap().to_string();
        r = send(
            &mut c,
            &sid,
            "ambiguous-key",
            "QUIET no transcript evidence",
        );
        let id = r["messageId"].clone();
        wait_outbox(&mut c, &sid, "the ambiguous item", move |items| {
            items.iter().any(|i| {
                i["messageId"] == id && i["state"] == "failed" && i["maybeDelivered"] == true
            })
        });
        e.term();
    }
    let submitted = of_kind(&events(&w.tui.claude_log), "submit").len();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    let retry = c.ok(
        "session.retrySend",
        json!({"sessionId":sid,"messageId":r["messageId"]}),
    );
    assert_eq!(retry["delivery"], "unconfirmed");
    assert_eq!(retry["warnings"][0]["code"], "notice.send_unconfirmed");
    c.drain(Duration::from_millis(300));
    assert_eq!(
        of_kind(&events(&w.tui.claude_log), "submit").len(),
        submitted
    );
    let items = outbox(&mut c, &sid);
    assert_eq!(items[0]["text"], "QUIET no transcript evidence");
    assert_eq!(items[0]["maybeDelivered"], true);
    // The person chooses "it may already have been delivered, send it again anyway": one new attempt, the same record.
    let forced = c.ok(
        "session.retrySend",
        json!({"sessionId":sid,"messageId":r["messageId"],"force":true}),
    );
    assert_eq!(forced["messageId"], r["messageId"]);
    assert_ne!(forced["delivery"], "failed", "{forced}");
    wait_log(&w.tui.claude_log, "sent again once", |e| {
        of_kind(e, "submit").len() == submitted + 1
    });
    c.drain(Duration::from_millis(500));
    assert_eq!(
        of_kind(&events(&w.tui.claude_log), "submit").len(),
        submitted + 1
    );
}

#[test]
fn a_resume_with_a_prompt_is_idempotent_across_an_engine_restart() {
    let w = world("continuity-resume-key", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(
        &mut c,
        &project_of(&snap),
        "resume-key-create",
        Some("Initial message"),
    );
    let sid = s["id"].as_str().unwrap();
    wait_log(&w.tui.claude_log, "initial submit", |e| {
        !of_kind(e, "submit").is_empty()
    });
    e.term();
    let p = json!({"sessionId":sid,"idempotencyKey":"persistent-resume-key","prompt":"Resume just once"});
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    c.ok("session.resume", p.clone());
    wait_log(&w.tui.claude_log, "resume prompt", |e| {
        of_kind(e, "submit")
            .iter()
            .any(|v| v["text"] == "Resume just once")
    });
    e.term();
    let starts = of_kind(&events(&w.tui.claude_log), "start").len();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    c.ok("session.resume", p);
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), starts);
}

#[test]
fn a_queued_message_discarded_from_the_outbox_is_never_pasted() {
    let w = world("outbox-discard", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "k-1", Some("SLOW first"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "first submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let r = send(&mut c, &sid, "k-2", "never paste this");
    assert_eq!(r["delivery"], "queued");
    let items = outbox(&mut c, &sid);
    assert_eq!(items.len(), 1, "{items:#?}");
    assert_eq!(items[0]["state"], "queued");
    assert_eq!(items[0]["maybeDelivered"], false);
    assert_eq!(listed(&mut c, &sid, false).unwrap()["outbox"]["queued"], 1);
    c.ok(
        "session.discardSend",
        json!({"sessionId": sid, "messageId": r["messageId"]}),
    );
    wait_outbox(
        &mut c,
        &sid,
        "the outbox emptied",
        <[serde_json::Value]>::is_empty,
    );
    assert_eq!(
        c.error_code(
            "session.discardSend",
            json!({"sessionId": sid, "messageId": r["messageId"]})
        ),
        "not_found"
    );
    // The busy turn ends (2.5 s) and the CLI is idle: nothing more is pasted.
    std::thread::sleep(Duration::from_millis(3500));
    assert_eq!(pastes(&events(&w.tui.claude_log)).len(), 1);
    assert!(outbox(&mut c, &sid).is_empty());
}

/// A `hook.statusline` frame, as `shelltown-hook statusline` writes it, sent on the engine's hook socket.
fn statusline_frame(b: &Bench, uuid: &str, percent: f64, windows: Value) {
    use std::io::Write;
    let frame = json!({
        "type": "hook.statusline", "v": 1, "sentAt": 1, "sessionId": uuid,
        "model": {"id": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5"},
        "context": {"usedPercentage": percent, "windowSize": 200000},
        "costUsd": 0.07389,
        "rateLimits": windows,
    });
    let mut s =
        std::os::unix::net::UnixStream::connect(b.data.join("run").join("hook.sock")).unwrap();
    s.write_all(format!("{frame}\n").as_bytes()).unwrap();
    // As the hook does, the connection stays open a moment: the engine reads its peer first.
    std::thread::sleep(Duration::from_millis(150));
}

#[test]
fn a_hosted_claude_gets_shelltowns_status_line_and_its_frames_fill_the_quota_model_context_and_cost(
) {
    let b = Bench::short("statusline");
    let repo = b.repo("shop", "main");
    let anchor = Sleeper::new();
    b.write_session(anchor.pid(), UUID_A, &repo, "idle", &[]);
    let t = tui(&b, &[]);
    let mut e = b.start_with_notch(&t.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "k-1", None);
    let sid = s["id"].as_str().unwrap().to_string();
    let uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
    let log = wait_log(&t.claude_log, "launched", |e| {
        !of_kind(e, "start").is_empty()
    });
    // The launch passes a private settings file whose status line is Shelltown's hook, both paths quoted for the shell.
    let argv = argv_of(of_kind(&log, "start")[0]);
    assert_eq!(
        fs::metadata(flag_value(&argv, "--settings"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let settings = settings_of(&argv);
    let command = settings["statusLine"]["command"].as_str().unwrap();
    assert_eq!(settings["statusLine"]["type"], "command");
    assert!(
        command.starts_with('\'') && command.contains("/shelltown-hook' statusline --socket '"),
        "{command}"
    );
    assert!(command.ends_with("/run/hook.sock'"), "{command}");
    // By default the person's own view applies (issue #108), and one tip of Shelltown's among its own says how to switch.
    assert!(settings["viewMode"].is_null(), "{settings}");
    assert!(
        settings["spinnerTipsOverride"]["tips"][0]
            .as_str()
            .is_some_and(|t| t.contains("/focus")),
        "{settings}"
    );
    assert!(settings["spinnerTipsOverride"]["excludeDefault"].is_null());
    // The setting on, the next launch starts in the focus view; the tip stays.
    let set = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"claude.focusView": true}}),
    );
    assert_eq!(set["rejected"], json!([]), "{set}");
    create(&mut c, &project_of(&snap), "k-2", None);
    wait_log(&t.claude_log, "second launch", |e| {
        of_kind(e, "start").len() >= 2
    });
    let plain = settings_of(&argv);
    assert_eq!(plain["viewMode"], "focus", "{plain}");
    assert!(
        plain["spinnerTipsOverride"]["tips"][0]
            .as_str()
            .is_some_and(|t| t.contains("/focus")),
        "{plain}"
    );
    // A frame for a session Shelltown does not host changes nothing.
    statusline_frame(
        &b,
        UUID_A,
        50.0,
        json!([{"id": "five_hour", "usedPercentage": 99, "resetsAt": null}]),
    );
    let quiet = c.drain(Duration::from_millis(400));
    assert!(
        !quiet.iter().any(|v| v["event"] == "quota.updated"),
        "{quiet:#?}"
    );
    // The hosted one: quota, model, context and cost from the CLI's own status line.
    let resets = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 86_400_000;
    statusline_frame(
        &b,
        &uuid,
        18.0,
        json!([{"id": "five_hour", "usedPercentage": 35, "resetsAt": resets}, {"id": "seven_day", "usedPercentage": 58, "resetsAt": resets}]),
    );
    let q = c.wait_event("quota.updated", |v| {
        v["data"]["provider"]["provider"] == "claude"
    });
    let p = &q["data"]["provider"];
    assert_eq!(p["source"], "statusline", "{p}");
    assert_eq!(p["availability"], "known");
    assert_eq!(p["windows"][0]["id"], "five_hour");
    assert_eq!(p["windows"][0]["durationMinutes"], 300);
    assert_eq!(p["windows"][0]["percentUsed"], 35.0);
    assert_eq!(p["windows"][1]["id"], "seven_day");
    assert_eq!(p["windows"][1]["resetsAt"], resets);
    let got = c.ok("quota.get", json!({}))["providers"][0].clone();
    assert_eq!(got["source"], "statusline", "{got}");
    let shown = c.ok("session.details", json!({"sessionId": sid}))["session"].clone();
    assert_eq!(
        shown["model"],
        json!({"id": "claude-haiku-4-5-20251001", "label": "Haiku 4.5"})
    );
    assert_eq!(shown["context"]["percent"], 18.0, "{shown}");
    assert_eq!(shown["context"]["maxTokens"], 200000);
    assert_eq!(shown["context"]["usedTokens"], 36000);
    assert_eq!(shown["context"]["source"], "statusline");
    assert_eq!(shown["cost"]["usd"], 0.07389);
    assert_eq!(shown["cost"]["source"], "statusline");
    // A burst of updates: the last value is the one shown.
    for pct in [20.0, 21.0, 22.0] {
        statusline_frame(&b, &uuid, pct, json!([]));
    }
    std::thread::sleep(Duration::from_millis(500));
    let shown = c.ok("session.details", json!({"sessionId": sid}))["session"].clone();
    assert_eq!(shown["context"]["percent"], 22.0, "{shown}");
}

#[test]
fn the_codex_quota_comes_from_the_rate_limits_of_a_rollout() {
    let w = world("codex-quota-rollout", &[]);
    let rollout = codex_rollout(&w, ".codex/sessions");
    // A `token_count` as codex-cli 0.167 writes it (values made up), resets in a day.
    let resets = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 86_400;
    let line = json!({"timestamp": "2026-11-01T10:00:06.000Z", "type": "event_msg", "payload": {"type": "token_count", "info": null,
        "rate_limits": {"limit_id": "codex", "primary": {"used_percent": 51.0, "window_minutes": 300, "resets_at": resets},
            "secondary": {"used_percent": 12.0, "window_minutes": 10080, "resets_at": resets},
            "credits": {"has_credits": false, "unlimited": false, "balance": "0"}, "plan_type": "plus"}}});
    let mut text = fs::read_to_string(&rollout).unwrap();
    text.push_str(&format!("{line}\n"));
    fs::write(&rollout, text).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&rollout)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    codex_session(&mut c, &snap, false);
    let mut codex = Value::Null;
    for _ in 0..100 {
        codex = c.ok("quota.get", json!({}))["providers"][1].clone();
        if codex["availability"] == "known" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(codex["provider"], "codex", "{codex}");
    assert_eq!(codex["source"], "rollout", "{codex}");
    assert_eq!(codex["windows"][0]["id"], "primary");
    assert_eq!(codex["windows"][0]["percentUsed"], 51.0);
    assert_eq!(codex["windows"][0]["durationMinutes"], 300);
    assert_eq!(codex["windows"][0]["resetsAt"], resets * 1000);
    assert_eq!(codex["windows"][1]["durationMinutes"], 10080);
    assert_eq!(codex["state"], "normal");
}

#[test]
fn a_shell_of_the_tools_dock_opens_on_a_gesture_takes_only_attested_keys_and_ends_with_its_tab() {
    let w = world("shell", &[]);
    // A shell that reads no profile of the person's: the bench's home has empty ones.
    for name in [".zshrc", ".zprofile", ".zshenv", ".bashrc", ".bash_profile"] {
        fs::write(w.b.home.join(name), "").unwrap();
    }
    let mut e = w.b.start_with_host_clients(&w.tui.args(), 2);
    let mut host = Client::new(e.host.take().unwrap());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    // No input of the person: no shell.
    assert_eq!(
        c.error_code("shell.open", json!({"projectId": pid})),
        "capability_denied"
    );
    host.ok("host.input", json!({"kind": "pointer"}));
    let shell = c.ok("shell.open", json!({"projectId": pid}))["shellId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(shell.starts_with("shl_"), "{shell}");
    // Its screen, through the subscriptions of the terminal view; one identifier at a time.
    assert_eq!(
        c.error_code(
            "terminal.subscribe",
            json!({"sessionId": "ses_none", "shellId": shell})
        ),
        "bad_request"
    );
    let sub = c.ok(
        "terminal.subscribe",
        json!({"shellId": shell, "cols": 100, "rows": 30}),
    );
    assert_eq!(sub["readOnly"], false, "{sub}");
    let subscription = sub["subscriptionId"].as_str().unwrap().to_string();
    // Only the connection that opened it sees it, or closes it.
    let mut other = e.client();
    other.hello();
    assert_eq!(
        other.error_code("terminal.subscribe", json!({"shellId": shell})),
        "not_found"
    );
    assert_eq!(
        other.error_code("shell.close", json!({"shellId": shell})),
        "not_found"
    );
    // Text with no key of the person behind it is refused (a click attests a click, not text)...
    let line = "echo shell$((40+2))\r";
    assert_eq!(
        c.error_code(
            "terminal.input",
            json!({"subscriptionId": subscription, "data": line})
        ),
        "capability_denied"
    );
    // ...and written once the native host saw a key; the shell runs it and its answer comes in the frames.
    host.ok("host.input", json!({}));
    let out = c.ok(
        "terminal.input",
        json!({"subscriptionId": subscription, "data": line}),
    );
    assert_eq!(out["accepted"], line.len() as u64, "{out}");
    let s = subscription.clone();
    c.wait_for("the shell's answer", Duration::from_secs(20), move |v| {
        v["type"] == "stream"
            && v["stream"] == "terminal.frame"
            && v["data"]["subscriptionId"] == s.as_str()
            && v["data"]["kind"] == "screen"
            && String::from_utf8_lossy(&base64_decode(v["data"]["data"].as_str().unwrap_or("")))
                .contains("shell42")
    });
    // A shell takes no image.
    assert_eq!(
        c.error_code(
            "terminal.attach",
            json!({"subscriptionId": subscription, "attachments": ["med_none"]})
        ),
        "capability_denied"
    );
    // Four at most.
    for _ in 0..3 {
        host.ok("host.input", json!({"kind": "pointer"}));
        c.ok("shell.open", json!({"projectId": pid}));
    }
    host.ok("host.input", json!({"kind": "pointer"}));
    assert_eq!(
        c.error_code("shell.open", json!({"projectId": pid})),
        "capability_denied"
    );
    // Its tab closed: the shell ends, its view is closed and the connection hears of it.
    c.ok("shell.close", json!({"shellId": shell}));
    let s = shell.clone();
    c.wait_for("shell.closed", Duration::from_secs(10), move |v| {
        v["type"] == "stream" && v["stream"] == "shell.closed" && v["data"]["shellId"] == s.as_str()
    });
    assert_eq!(
        c.error_code(
            "terminal.input",
            json!({"subscriptionId": subscription, "data": "x"})
        ),
        "not_found"
    );
    // A project whose folder went away says so, rather than a bare failure.
    fs::rename(&w.repo, w.b.home.join("moved")).unwrap();
    host.ok("host.input", json!({"kind": "pointer"}));
    let gone = c.request("shell.open", json!({"projectId": pid}));
    assert_eq!(gone["error"]["code"], "capability_denied", "{gone}");
    assert_eq!(
        gone["error"]["reason"]["code"], "cap.shell.no_folder",
        "{gone}"
    );
}

/// Ends the hosted CLI of `sid` from the page and waits until its process is gone.
fn stop_and_wait(c: &mut Client, sid: &str) {
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    session_terminal(c, sid, "stopped", |p| p["processAlive"] == false);
}

#[test]
fn a_conversation_stopped_before_its_first_message_starts_again_under_its_own_identifier() {
    let w = world("resume-never-written", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "never-written", None);
    let sid = s["id"].as_str().unwrap().to_string();
    let uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "started", |e| {
        !of_kind(e, "start").is_empty()
    });
    stop_and_wait(&mut c, &sid);
    // No transcript was ever written: `--resume` would end at once ("No conversation found").
    let r = send(&mut c, &sid, "first-after-stop", "Hello after the stop");
    assert_eq!(r["delivery"], "queued", "{r}");
    let log = wait_log(&w.tui.claude_log, "the message went in", |e| {
        of_kind(e, "submit")
            .iter()
            .any(|v| v["text"] == "Hello after the stop")
    });
    let starts = of_kind(&log, "start");
    assert_eq!(starts.len(), 2);
    let argv = argv_of(starts[1]);
    assert!(has_pair(&argv, "--session-id", &uuid), "{argv:?}");
    assert!(!argv.iter().any(|a| a == "--resume"), "{argv:?}");
    assert!(of_kind(&log, "no_conversation").is_empty());
}

#[test]
fn a_conversation_whose_transcript_is_gone_is_refused_with_its_reason_and_nothing_is_launched() {
    let w = world("resume-transcript-gone", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(
        &mut c,
        &project_of(&snap),
        "gone-create",
        Some("Remember this"),
    );
    let sid = s["id"].as_str().unwrap().to_string();
    let uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
    // The conversation has messages: its transcript was read.
    let end = std::time::Instant::now() + Duration::from_secs(15);
    while c.ok("session.details", json!({"sessionId": sid}))["session"]["stats"]["messages"]
        .as_u64()
        .unwrap_or(0)
        == 0
    {
        assert!(std::time::Instant::now() < end, "no message was read");
        std::thread::sleep(Duration::from_millis(100));
    }
    stop_and_wait(&mut c, &sid);
    let transcript = find_file(&w.b.claude.join("projects"), &uuid).expect("the transcript");
    fs::remove_file(&transcript).unwrap();
    let starts = of_kind(&events(&w.tui.claude_log), "start").len();
    let refused = c.request(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "gone-resume-1"}),
    );
    assert_eq!(refused["error"]["code"], "capability_denied", "{refused}");
    assert_eq!(
        refused["error"]["reason"]["code"],
        "cap.resume.transcript_gone"
    );
    // A message is refused the same way, and leaves no failed item behind.
    let r = c.request(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-gone-1", "text": "Still there?"}),
    );
    assert_eq!(
        r["error"]["reason"]["code"], "cap.resume.transcript_gone",
        "{r}"
    );
    assert!(outbox(&mut c, &sid).is_empty());
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), starts);
    // The page reads the same reason in the capabilities, after a restart too.
    e.term();
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let row = snap["data"]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == sid.as_str())
        .cloned()
        .expect("the session after a restart");
    assert_eq!(
        row["capabilities"]["canResume"]["reason"]["code"], "cap.resume.transcript_gone",
        "{row}"
    );
}

/// Issue #94: the folder of a conversation was moved or deleted (a project moved, a worktree removed). Its resume says so in words
/// of its own, never with the path and never "Unknown object", and nothing is launched; a creation confirmed on the notch that
/// then finds the folder gone says so on the gesture's status.
#[test]
fn the_resume_of_a_conversation_whose_folder_is_gone_says_so_and_launches_nothing() {
    let w = world_in(Bench::short("fg"), &[]);
    let mut e = w.b.start_with_notch(&w.tui.args());
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "folder-gone-1", Some("Remember this"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    stop_and_wait(&mut c, &sid);
    let starts = of_kind(&events(&w.tui.claude_log), "start").len();
    // A permissive creation waits for its gesture while the folder goes away.
    let asked = c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "folder-gone-2", "permissionMode": "bypassPermissions"}),
    );
    assert_eq!(asked["status"], "needs_gesture", "{asked}");
    let moved = w.repo.with_file_name("shop-moved");
    fs::rename(&w.repo, &moved).unwrap();
    let path = |p: &PathBuf| p.to_string_lossy().into_owned();
    for (method, params) in [
        (
            "session.resume",
            json!({"sessionId": sid, "idempotencyKey": "folder-gone-resume"}),
        ),
        (
            "session.send",
            json!({"sessionId": sid, "clientMessageId": "send-folder-gone", "text": "Still there?"}),
        ),
    ] {
        let r = c.request(method, params);
        assert_eq!(r["error"]["code"], "not_found", "{method}: {r}");
        assert_eq!(r["error"]["reason"]["code"], "folder.gone", "{method}: {r}");
        let text = r["error"]["reason"]["text"].as_str().unwrap();
        assert!(
            !text.is_empty() && !text.contains(&path(&w.repo)) && !text.contains(&path(&moved)),
            "never the path: {text}"
        );
    }
    let g = n.wait_for("the creation's gesture", SECS5, |v| {
        v["type"] == "gesture.request"
    })["gesture"]
        .clone();
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm","evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    let failed = c.wait_for("the gesture failed, with why", SECS5, |v| {
        v["event"] == "gesture.updated" && v["data"]["gesture"]["state"] == "failed"
    });
    assert_eq!(
        failed["data"]["gesture"]["reason"]["code"], "folder.gone",
        "{failed}"
    );
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), starts);
}

#[test]
fn resume_while_shelltowns_own_cli_runs_is_not_two_writers() {
    let w = world("resume-twice", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "twice-create", Some("Hello"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    // A double click on Resume: the CLI already runs here, nothing to do, and never "open in Claude Desktop".
    let r = c.request(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "twice-resume-1"}),
    );
    assert!(r["error"].is_null(), "{r}");
    let with_prompt = c.request(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "twice-resume-2", "prompt": "again"}),
    );
    assert_eq!(
        with_prompt["error"]["reason"]["code"], "cap.resume.alive",
        "{with_prompt}"
    );
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), 1);
}

/// The response to request `id`, already received or within `within`.
fn response_to(c: &mut Client, id: &str, within: Duration) -> Value {
    if let Some(v) = c
        .log
        .iter()
        .find(|v| v["type"] == "response" && v["id"] == id)
    {
        return v.clone();
    }
    let wanted = id.to_string();
    c.wait_for(id, within, move |v| {
        v["type"] == "response" && v["id"] == wanted.as_str()
    })
}

/// Issue #92: `claude agents --json --all`, which a resume asks before it launches, can take seconds. It never runs on the engine's
/// thread: another request is answered meanwhile, and the resume when the list is back. A session stopped while its resume waits
/// does not come back, and two resumes of one session launch one CLI.
#[test]
fn a_slow_claude_agents_never_holds_the_engine_and_the_resume_is_answered_when_it_is_back() {
    let w = world("resume-slow-agents", &[]);
    let at = w.tui.args.iter().position(|a| a == "--claude-bin").unwrap();
    let fake = w.tui.args[at + 1].clone();
    let slow = w.b.root.join("slow-claude");
    fs::write(
        &slow,
        format!("#!/bin/sh\nif [ \"$1\" = agents ]; then sleep 3; echo '[]'; exit 0; fi\nexec '{fake}' \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(&slow, PermissionsExt::from_mode(0o755)).unwrap();
    let mut args = w.tui.args();
    args.extend(["--claude-bin", slow.to_str().unwrap()]);
    let mut e = w.b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "slow-create", Some("Hello"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    stop_and_wait(&mut c, &sid);
    let starts = of_kind(&events(&w.tui.claude_log), "start").len();
    let resume = |c: &mut Client, id: &str| {
        c.send(
            &json!({"type": "request", "id": id, "method": "session.resume",
                       "params": {"sessionId": sid, "idempotencyKey": format!("key-{id}")}}),
        );
    };

    // A message to it (it resumes the conversation), then a stop while `claude agents` runs: the send is cancelled, and nothing
    // comes back when the list does. While it waits, its record is in the outbox: a quit counts it (bug review, item 9).
    c.send(&json!({"type": "request", "id": "slow-dropped", "method": "session.send",
                   "params": {"sessionId": sid, "clientMessageId": "send-slow-dropped", "text": "Back?"}}));
    let asked = std::time::Instant::now();
    c.ok("session.list", json!({"limit": 5}));
    assert!(
        asked.elapsed() < Duration::from_millis(1_500),
        "the engine waited for claude agents: {:?}",
        asked.elapsed()
    );
    let impact = c.ok("host.quitImpact", json!({}));
    assert_eq!(impact["queuedMessages"], 1, "{impact}");
    assert_eq!(outbox(&mut c, &sid).len(), 1, "durable while it waits");
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    let dropped = response_to(&mut c, "slow-dropped", Duration::from_secs(2));
    assert_eq!(dropped["error"]["code"], "cancelled", "{dropped}");
    assert!(outbox(&mut c, &sid).is_empty(), "the page keeps the text");
    std::thread::sleep(Duration::from_millis(3_500));
    assert_eq!(
        of_kind(&events(&w.tui.claude_log), "start").len(),
        starts,
        "a stopped session does not come back"
    );

    // Two resumes at once: each waits for the list, then one CLI is launched and both are answered.
    resume(&mut c, "slow-a");
    resume(&mut c, "slow-b");
    let asked = std::time::Instant::now();
    c.ok("session.list", json!({"limit": 5}));
    assert!(
        asked.elapsed() < Duration::from_millis(1_500),
        "{:?}",
        asked.elapsed()
    );
    assert!(
        !c.log
            .iter()
            .any(|v| v["type"] == "response" && (v["id"] == "slow-a" || v["id"] == "slow-b")),
        "the resumes wait for the list"
    );
    for id in ["slow-a", "slow-b"] {
        let r = response_to(&mut c, id, Duration::from_secs(10));
        assert_eq!(r["ok"], true, "{id}: {r}");
    }
    wait_log(&w.tui.claude_log, "relaunched", |e| {
        of_kind(e, "start").len() == starts + 1
    });
    c.drain(Duration::from_millis(500));
    assert_eq!(
        of_kind(&events(&w.tui.claude_log), "start").len(),
        starts + 1,
        "never two CLIs"
    );
}

/// Security review, finding 4: a resume (or a send) that waits for the signature check of `claude` is dropped by Stop and by
/// Archive, whatever run it waits for: the conversation the person just stopped or archived does not come back. The check is
/// slowed down by a test option (`--test-signature-wait-ms`); a file whose identity changed is checked again.
#[test]
fn stop_and_archive_drop_a_resume_that_waits_for_the_signature_check() {
    let w = world(
        "resume-slow-signature",
        &["--test-signature-wait-ms", "1500"],
    );
    let at = w.tui.args.iter().position(|a| a == "--claude-bin").unwrap();
    let fake = PathBuf::from(&w.tui.args[at + 1]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    // The first creation waits for the check too, then the file is known.
    let s = create(&mut c, &project_of(&snap), "sig-create", Some("Hello"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    stop_and_wait(&mut c, &sid);
    let starts = of_kind(&events(&w.tui.claude_log), "start").len();
    // `claude` updated in place: another identity, checked again before it may run.
    let touch = || fs::write(&fake, fs::read(&fake).unwrap()).unwrap();
    for (id, drop) in [
        (
            "sig-stopped",
            json!({"method": "session.stop", "params": {"sessionId": sid, "mode": "terminate"}}),
        ),
        (
            "sig-archived",
            json!({"method": "session.archive", "params": {"sessionId": sid, "archived": true}}),
        ),
    ] {
        touch();
        c.send(&json!({"type": "request", "id": id, "method": "session.send",
                       "params": {"sessionId": sid, "clientMessageId": format!("send-{id}"), "text": "Back?"}}));
        c.ok(drop["method"].as_str().unwrap(), drop["params"].clone());
        let r = response_to(&mut c, id, Duration::from_secs(2));
        assert_eq!(r["error"]["code"], "cancelled", "{id}: {r}");
        // The check comes back meanwhile: nothing is launched, and the cancelled send left nothing in the outbox.
        std::thread::sleep(Duration::from_millis(2_000));
        assert_eq!(
            of_kind(&events(&w.tui.claude_log), "start").len(),
            starts,
            "{id}: the stopped conversation came back"
        );
        assert!(outbox(&mut c, &sid).is_empty(), "{id}");
    }
    assert!(
        listed(&mut c, &sid, true).is_some(),
        "the archived conversation stays in the archives"
    );
}

#[test]
fn a_blank_message_to_a_stopped_conversation_launches_nothing() {
    let w = world("resume-blank", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "blank-create", Some("Hello"));
    let sid = s["id"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    stop_and_wait(&mut c, &sid);
    let r = c.request(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "send-blank-1", "text": "  \n\t "}),
    );
    assert_eq!(r["error"]["code"], "bad_request", "{r}");
    c.drain(Duration::from_millis(300));
    assert_eq!(of_kind(&events(&w.tui.claude_log), "start").len(), 1);
    assert!(outbox(&mut c, &sid).is_empty());
}

#[test]
fn a_new_send_with_the_words_of_a_maybe_delivered_message_is_a_new_message_and_is_pasted() {
    let w = world("ambiguous-new-send", &["--hosted-confirm-ms", "500"]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "ambiguous-new-create", None);
    let sid = s["id"].as_str().unwrap().to_string();
    let first = send(&mut c, &sid, "ambiguous-first", "QUIET same words");
    let id = first["messageId"].clone();
    wait_outbox(&mut c, &sid, "the ambiguous item", move |items| {
        items
            .iter()
            .any(|i| i["messageId"] == id && i["maybeDelivered"] == true)
    });
    let submitted = of_kind(&events(&w.tui.claude_log), "submit").len();
    let again = send(&mut c, &sid, "ambiguous-second", "QUIET same words");
    assert_ne!(again["messageId"], first["messageId"], "{again}");
    wait_log(&w.tui.claude_log, "the new message is pasted", |e| {
        of_kind(e, "submit").len() == submitted + 1
    });
}

#[test]
fn without_the_cli_on_this_mac_nothing_is_created_and_the_refusal_says_what_to_do() {
    let b = Bench::new("cli-missing");
    let repo = b.repo("shop", "main");
    let anchor = Sleeper::new();
    b.write_session(anchor.pid(), UUID_A, &repo, "idle", &[]);
    let claude = b.root.join("nowhere").join("claude");
    let codex = b.root.join("nowhere").join("codex");
    let args = [
        "--claude-bin",
        claude.to_str().unwrap(),
        "--codex-bin",
        codex.to_str().unwrap(),
        "--no-agents-cli",
    ];
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let before = snap["data"]["sessions"].as_array().unwrap().len();
    for (params, label) in [
        (
            json!({"source": "discussion", "agent": "claude", "idempotencyKey": "missing-1", "prompt": "Bonjour"}),
            "setup.claude_missing",
        ),
        (
            json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "missing-2", "prompt": "Bonjour"}),
            "setup.claude_missing",
        ),
        (
            json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "missing-3", "permissionMode": "acceptEdits"}),
            "setup.claude_missing",
        ),
        (
            json!({"source": "discussion", "agent": "codex", "idempotencyKey": "missing-4", "prompt": "Bonjour"}),
            "setup.codex_missing",
        ),
        (
            json!({"source": "codex", "projectId": pid, "idempotencyKey": "missing-5", "prompt": "Bonjour"}),
            "setup.codex_missing",
        ),
    ] {
        let r = c.request("session.create", params.clone());
        assert_eq!(r["error"]["code"], "adapter_unavailable", "{params}: {r}");
        assert_eq!(r["error"]["reason"]["code"], label, "{params}: {r}");
    }
    let meeting = c.request(
        "meeting.create",
        json!({"subject": "The cache", "projectId": pid, "agents": [{}, {}], "idempotencyKey": "missing-meeting"}),
    );
    assert_eq!(
        meeting["error"]["reason"]["code"], "setup.claude_missing",
        "{meeting}"
    );
    let added = c.drain(Duration::from_millis(300));
    assert!(
        !added.iter().any(|v| v["event"] == "session.added"),
        "{added:#?}"
    );
    // Settings say where the CLI is missing.
    let setup = c.ok("setup.get", json!({}));
    assert_eq!(setup["setup"]["claude"]["found"], false, "{setup}");
    assert_eq!(setup["setup"]["codex"]["found"], false, "{setup}");
    // Nothing was kept either: after a restart, the same sessions as before.
    e.term();
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    assert_eq!(
        snap["data"]["sessions"].as_array().unwrap().len(),
        before,
        "{snap}"
    );
    assert!(
        !b.data.join("worktrees").exists()
            || fs::read_dir(b.data.join("worktrees"))
                .unwrap()
                .next()
                .is_none()
    );
}

#[test]
fn a_cli_that_ends_in_error_as_it_starts_leaves_a_notice_and_the_conversation_can_still_start_again(
) {
    let b = Bench::new("cli-early-exit");
    let repo = b.repo("shop", "main");
    let anchor = Sleeper::new();
    b.write_session(anchor.pid(), UUID_A, &repo, "idle", &[]);
    let claude = b.root.join("broken-claude");
    let args_log = b.root.join("claude-args.log");
    // The first launch fails at once, saying a path on its screen; the next ones stay up.
    fs::write(
        &claude,
        format!(
            "#!/bin/sh\nif [ \"$1\" = agents ]; then echo '[]'; exit 0; fi\necho \"$@\" >> '{log}'\nif [ ! -f '{log}.once' ]; then touch '{log}.once'; echo 'Error: cannot read /Users/someone/.claude/settings.json'; exit 2; fi\nexec sleep 30\n",
            log = args_log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&claude, PermissionsExt::from_mode(0o755)).unwrap();
    let mut e = b.start(&["--claude-bin", claude.to_str().unwrap(), "--no-agents-cli"]);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let s = create(&mut c, &project_of(&snap), "early-exit", None);
    let sid = s["id"].as_str().unwrap().to_string();
    let uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
    session_terminal(&mut c, &sid, "the CLI ended", |p| {
        p["processAlive"] == false
    });
    let end = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let page = c.ok("transcript.page", json!({"sessionId": sid, "limit": 100}));
        let text = page.to_string();
        if text.contains("notice.cli_exited_early") {
            // The exit code, never the screen's text: it names absolute paths, which no client gets.
            assert!(!text.contains("/Users/someone"), "{text}");
            assert!(!text.contains("cannot read"), "{text}");
            break;
        }
        assert!(std::time::Instant::now() < end, "no notice: {text}");
        std::thread::sleep(Duration::from_millis(100));
    }
    // The notice is not a message of the conversation: it never had one, so it starts again under its own identifier.
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "early-exit-resume"}),
    );
    let end = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let launches = fs::read_to_string(&args_log).unwrap_or_default();
        if launches.lines().count() >= 2 {
            let second = launches.lines().nth(1).unwrap();
            assert!(
                second.contains(&format!("--session-id {uuid}")),
                "{launches}"
            );
            assert!(!second.contains("--resume"), "{launches}");
            break;
        }
        assert!(
            std::time::Instant::now() < end,
            "no second launch: {launches}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The Claude app's index entries (`local_*.json`) that name `cli`.
fn desktop_entries(dir: &std::path::Path, cli: &str) -> usize {
    fs::read_dir(dir).map_or(0, |rd| {
        rd.flatten()
            .filter(|e| {
                e.file_name().to_string_lossy().starts_with("local_")
                    && fs::read_to_string(e.path())
                        .ok()
                        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                        .is_some_and(|v| v["cliSessionId"] == cli)
            })
            .count()
    })
}

/// Issue 103: a session started before the consent gets its entry in the Claude app's list once the consent is confirmed on the
/// notch, and a resume in place never adds a second one.
#[test]
fn the_consent_lists_the_sessions_running_now_and_a_resume_never_lists_one_twice() {
    let w = world_in(Bench::short("desk"), &[]);
    let index =
        w.b.home
            .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    fs::create_dir_all(&index).unwrap();
    let mut e = w.b.start_with_notch(&w.tui.args());
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-desk", Some("before the consent"));
    let sid = s["id"].as_str().unwrap().to_string();
    let uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
    wait_log(&w.tui.claude_log, "first submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    assert_eq!(desktop_entries(&index, &uuid), 0, "no consent yet");

    let r = c.ok("claude.desktopListing", json!({"on": true}));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    let g = n.wait_for("the listing gesture", Duration::from_secs(5), |v| {
        v["type"] == "gesture.request" && v["gesture"]["kind"] == "managed_write"
    })["gesture"]
        .clone();
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                   "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while desktop_entries(&index, &uuid) == 0 {
        assert!(std::time::Instant::now() < end, "never listed");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Stopped and resumed in place: already listed, nothing more.
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    session_terminal(&mut c, &sid, "stopped", |p| p["processAlive"] == false);
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "desk-resume-1"}),
    );
    wait_log(&w.tui.claude_log, "resumed", |e| {
        of_kind(e, "start").len() == 2
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(desktop_entries(&index, &uuid), 1, "listed once");
}

/// Issue 151: the entry Shelltown writes in the Claude app's list is its own word, not the app's. Its placeholder title
/// ("Shelltown") never replaces the CLI's own, and its "not archived" never brings a conversation the person archived back from
/// the archives at the next start; a name the person gives in the app still counts.
#[test]
fn shelltowns_own_entry_in_the_claude_app_neither_titles_a_conversation_nor_brings_it_back() {
    let w = world_in(Bench::short("desk151"), &[]);
    let index =
        w.b.home
            .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    fs::create_dir_all(&index).unwrap();
    let (sid, uuid);
    {
        let mut e = w.b.start_with_notch(&w.tui.args());
        let mut n = e.notch();
        notch_greet(&mut n);
        let mut c = e.client();
        let (_, snap) = c.hello();
        let pid = project_of(&snap);
        let r = c.ok("claude.desktopListing", json!({"on": true}));
        let g = n.wait_for("the listing gesture", Duration::from_secs(5), |v| {
            v["type"] == "gesture.request" && v["gesture"]["kind"] == "managed_write"
        })["gesture"]
            .clone();
        assert_eq!(r["status"], "needs_gesture", "{r}");
        n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                       "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
        c.wait_event("settings.updated", |v| {
            v["data"]["values"]["claude.listInDesktop"] == true
        });
        let s = create(&mut c, &pid, "k-151", Some("first message"));
        sid = s["id"].as_str().unwrap().to_string();
        uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while desktop_entries(&index, &uuid) == 0 {
            assert!(std::time::Instant::now() < end, "never listed");
            std::thread::sleep(Duration::from_millis(50));
        }
        // The CLI names its conversation; the app's index, read again since the entry was written, does not rename it.
        w.b.append(
            &w.repo,
            &uuid,
            &[json!({"type": "ai-title", "aiTitle": "Fix the login page", "sessionId": uuid})],
        );
        wait_listed(&mut c, &sid, false, "the CLI's title", |s| {
            s["title"] == "Fix the login page"
        });
        std::thread::sleep(Duration::from_millis(1000));
        let kept = listed(&mut c, &sid, false).unwrap();
        assert_eq!(kept["title"], "Fix the login page", "{kept}");

        c.ok(
            "session.stop",
            json!({"sessionId": sid, "mode": "terminate"}),
        );
        session_terminal(&mut c, &sid, "stopped", |p| p["processAlive"] == false);
        c.ok(
            "session.archive",
            json!({"sessionId": sid, "archived": true}),
        );
        assert!(listed(&mut c, &sid, true).is_some());
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    // The next start reads the app's index again: the entry still says "not archived", as Shelltown wrote it.
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        listed(&mut c, &sid, false).is_none(),
        "back from the archives"
    );
    let archived = listed(&mut c, &sid, true).expect("still in the archives");
    assert_eq!(archived["title"], "Fix the login page", "{archived}");

    // The person renames it in the app: that name is the app's word.
    let entry = fs::read_dir(&index)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .is_some_and(|v| v["cliSessionId"] == uuid.as_str())
        })
        .unwrap();
    let mut v: Value = serde_json::from_str(&fs::read_to_string(&entry).unwrap()).unwrap();
    v["title"] = json!("Login page, renamed");
    v["titleSource"] = json!("user");
    fs::write(&entry, v.to_string()).unwrap();
    wait_listed(&mut c, &sid, true, "the app's name", |s| {
        s["title"] == "Login page, renamed"
    });
}

/// Issue 151, the other way round: a conversation started in the Claude app and taken over by Shelltown is in the app's list by the
/// app's own entry, never by one Shelltown wrote. That entry stays the app's word once Shelltown runs the conversation: its title
/// (one the app made up too) names it rather than the CLI's, and its "not archived" brings it back from the archives at the next
/// start, as for any conversation the app lists (decision 0016).
#[test]
fn a_conversation_taken_over_from_the_claude_app_keeps_the_apps_title_and_archived_state() {
    let w = world_in(Bench::short("desk151t"), &[]);
    let index =
        w.b.home
            .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    fs::create_dir_all(&index).unwrap();
    let app_entry = "local_0a1b2c3d-1111-4222-8333-444455556666";
    fs::write(
        index.join(format!("{app_entry}.json")),
        json!({"sessionId": app_entry, "cliSessionId": UUID_B, "cwd": w.repo.to_str().unwrap(), "isArchived": false,
               "title": "Login page, from the app", "titleSource": "auto"})
        .to_string(),
    )
    .unwrap();
    let mut human = line_human("u-1", "Fix the login page");
    human["entrypoint"] = json!("claude-desktop");
    human["cwd"] = json!(w.repo.to_str().unwrap());
    let mut answer = line_text("m-1", "Fixed.");
    answer["entrypoint"] = json!("claude-desktop");
    w.b.append(&w.repo, UUID_B, &[human, answer]);
    let mut gone = Sleeper::new();
    w.b.write_session(
        gone.pid(),
        UUID_B,
        &w.repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    let sid;
    {
        let mut e = w.b.start(&w.tui.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        sid = session_in(&snap, UUID_B)["id"]
            .as_str()
            .unwrap()
            .to_string();
        wait_listed(&mut c, &sid, false, "the app's title", |s| {
            s["title"] == "Login page, from the app"
        });
        gone.kill();
        w.b.remove_session(gone.pid());
        let ready = sid.clone();
        c.wait_for(
            "the takeover is offered",
            Duration::from_secs(15),
            move |v| {
                v["type"] == "event"
                    && v["event"] == "session.updated"
                    && v["data"]["sessionId"] == ready.as_str()
                    && v["data"]["patch"]["capabilities"]["canResume"]["allowed"] == true
            },
        );
        c.ok(
            "session.resume",
            json!({"sessionId": sid, "idempotencyKey": "resume-151"}),
        );
        wait_log(&w.tui.claude_log, "launched", |e| {
            !of_kind(e, "start").is_empty()
        });
        // The CLI names the conversation: the app's title stays.
        w.b.append(
            &w.repo,
            UUID_B,
            &[json!({"type": "ai-title", "aiTitle": "Fix the login page", "sessionId": UUID_B})],
        );
        let seen = c.drain(Duration::from_millis(1500));
        assert!(
            !seen.iter().any(|v| v["event"] == "session.updated"
                && v["data"]["sessionId"] == sid.as_str()
                && v["data"]["patch"]["title"] == "Fix the login page"),
            "renamed by the CLI: {seen:#?}"
        );
        let kept = listed(&mut c, &sid, false).unwrap();
        assert_eq!(kept["title"], "Login page, from the app", "{kept}");

        c.ok(
            "session.stop",
            json!({"sessionId": sid, "mode": "terminate"}),
        );
        session_terminal(&mut c, &sid, "stopped", |p| p["processAlive"] == false);
        c.ok(
            "session.archive",
            json!({"sessionId": sid, "archived": true}),
        );
        assert!(listed(&mut c, &sid, true).is_some());
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    // The next start reads the app's index again: its entry says "not archived", and it is the app's word.
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    let back = wait_listed(&mut c, &sid, false, "back from the archives", |_| true);
    assert_eq!(back["title"], "Login page, from the app", "{back}");
}

/// Issue 151, for a conversation taken over from a terminal: the app does not list it, so Shelltown lists it by an entry of its own
/// once it runs it, and that entry is Shelltown's word though the conversation was not started here. Its title never replaces the
/// CLI's own, and its "not archived" never brings the conversation back from the archives at the next start.
#[test]
fn a_conversation_taken_over_from_a_terminal_is_listed_by_shelltowns_own_entry_which_neither_titles_it_nor_brings_it_back(
) {
    let w = world_in(Bench::short("desk151c"), &[]);
    let index =
        w.b.home
            .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    fs::create_dir_all(&index).unwrap();
    let mut human = line_human("u-1", "Fix the login page");
    human["entrypoint"] = json!("cli");
    human["cwd"] = json!(w.repo.to_str().unwrap());
    let mut answer = line_text("m-1", "Fixed.");
    answer["entrypoint"] = json!("cli");
    w.b.append(&w.repo, UUID_B, &[human, answer]);
    let mut gone = Sleeper::new();
    w.b.write_session(
        gone.pid(),
        UUID_B,
        &w.repo,
        "idle",
        &[("entrypoint", json!("cli"))],
    );
    let sid;
    {
        let mut e = w.b.start_with_notch(&w.tui.args());
        let mut n = e.notch();
        notch_greet(&mut n);
        let mut c = e.client();
        let (_, snap) = c.hello();
        sid = session_in(&snap, UUID_B)["id"]
            .as_str()
            .unwrap()
            .to_string();
        let r = c.ok("claude.desktopListing", json!({"on": true}));
        let g = n.wait_for("the listing gesture", Duration::from_secs(5), |v| {
            v["type"] == "gesture.request" && v["gesture"]["kind"] == "managed_write"
        })["gesture"]
            .clone();
        assert_eq!(r["status"], "needs_gesture", "{r}");
        n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                       "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
        c.wait_event("settings.updated", |v| {
            v["data"]["values"]["claude.listInDesktop"] == true
        });
        gone.kill();
        w.b.remove_session(gone.pid());
        let ready = sid.clone();
        c.wait_for(
            "the takeover is offered",
            Duration::from_secs(15),
            move |v| {
                v["type"] == "event"
                    && v["event"] == "session.updated"
                    && v["data"]["sessionId"] == ready.as_str()
                    && v["data"]["patch"]["capabilities"]["canResume"]["allowed"] == true
            },
        );
        c.ok(
            "session.resume",
            json!({"sessionId": sid, "idempotencyKey": "resume-151c"}),
        );
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while desktop_entries(&index, UUID_B) == 0 {
            assert!(std::time::Instant::now() < end, "never listed");
            std::thread::sleep(Duration::from_millis(50));
        }
        // The CLI names its conversation; Shelltown's entry, read again since it was written, does not rename it.
        w.b.append(
            &w.repo,
            UUID_B,
            &[json!({"type": "ai-title", "aiTitle": "Fix the login form", "sessionId": UUID_B})],
        );
        wait_listed(&mut c, &sid, false, "the CLI's title", |s| {
            s["title"] == "Fix the login form"
        });
        std::thread::sleep(Duration::from_millis(1000));
        let kept = listed(&mut c, &sid, false).unwrap();
        assert_eq!(kept["title"], "Fix the login form", "{kept}");

        c.ok(
            "session.stop",
            json!({"sessionId": sid, "mode": "terminate"}),
        );
        session_terminal(&mut c, &sid, "stopped", |p| p["processAlive"] == false);
        c.ok(
            "session.archive",
            json!({"sessionId": sid, "archived": true}),
        );
        assert!(listed(&mut c, &sid, true).is_some());
        e.term();
        e.wait_exit(Duration::from_secs(10));
    }
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    c.hello();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        listed(&mut c, &sid, false).is_none(),
        "back from the archives"
    );
    let archived = listed(&mut c, &sid, true).expect("still in the archives");
    assert_eq!(archived["title"], "Fix the login form", "{archived}");
}

/// Issue 151: a question Codex asks in its terminal (an approval, or its question tool) comes through no hook. The session waits for
/// the person, as a question when it is the question tool; the notch shows it, to be seen like a Claude Code permission, and it is
/// answered in the terminal only: neither button of the notch settles it, and the answer given in the terminal withdraws it.
#[test]
fn a_codex_question_in_its_terminal_waits_for_the_person_and_shows_on_the_notch_to_be_answered_there(
) {
    let w = world_in(Bench::short("cxq151"), &[]);
    // Codex is installed: its folder is watched from the start.
    fs::create_dir_all(w.b.home.join(".codex/sessions")).unwrap();
    let mut e = w.b.start_with_host_and_notch(&w.tui.args());
    let mut host = Client::new(e.host.take().unwrap());
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let r = c.ok(
        "session.create",
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "cxq-1", "prompt": "NEEDS_QUESTION which colour?"}),
    );
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    wait_listed(&mut c, &sid, false, "waiting for an answer", |s| {
        s["state"] == "waiting_answer" && s["waiting"]["kind"] == "question"
    });
    let req = n.wait_for("the question on the notch", Duration::from_secs(15), |v| {
        v["type"] == "decision.request"
    })["request"]
        .clone();
    assert_eq!(req["channel"], "terminal", "{req}");
    assert_eq!(req["analysis"]["action"], "normal_prompt", "{req}");
    assert_eq!(req["session"]["id"], sid.as_str(), "{req}");
    assert_eq!(req["tool"]["name"], "AskUserQuestion", "{req}");
    assert!(req["expiresAt"].is_null(), "{req}");
    let id = req["id"].as_str().unwrap().to_string();
    let fp = req["fingerprint"]["value"].clone();

    // Neither button of the notch settles it.
    n.send(&json!({"type":"decision.ack","permissionId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"queued":false}));
    for behavior in ["allow", "deny"] {
        n.send(&json!({"type":"decision.submit","permissionId":id,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},
                       "behavior":behavior,"evidence":{"input":"hardware","armedMs":900,"fullyDisplayed":true}}));
        let res = n.wait_for("the refusal", SECS5, |v| v["type"] == "decision.result");
        assert_eq!(res["accepted"], false, "{res}");
        assert_eq!(res["refusal"], "accept_blocked", "{res}");
    }

    // The person answers in the terminal: the notch withdraws it, and no second one follows.
    let sub = c.ok(
        "terminal.subscribe",
        json!({"sessionId": sid, "cols": 100, "rows": 30}),
    );
    host.ok("host.input", json!({"kind": "key"}));
    c.ok(
        "terminal.input",
        json!({"subscriptionId": sub["subscriptionId"], "data": "\r"}),
    );
    let gone = n.wait_for("withdrawn", Duration::from_secs(15), |v| {
        v["type"] == "decision.withdrawn"
    });
    assert_eq!(gone["permissionId"], id.as_str(), "{gone}");
    assert_eq!(gone["reason"], "answered_elsewhere", "{gone}");
    wait_listed(&mut c, &sid, false, "the turn goes on", |s| {
        s["waiting"].is_null()
    });
    let again = n.drain(Duration::from_millis(800));
    assert!(
        !again.iter().any(|v| v["type"] == "decision.request"),
        "{again:?}"
    );
}

/// Remote Control. A new Claude Code conversation starts with it, as a setting of its
/// `--settings` file (`remoteControlAtStartup`), never the `--remote-control` option, which pushes a notification to the person's
/// phone at every conversation (16 Nov); turning it off for that conversation relaunches its CLI in place once it is at rest (the
/// same conversation, `--resume`, without it); the choice holds for its next resume; an observed session refuses; the setting off
/// starts new conversations without it.
#[test]
fn remote_control_is_on_by_default_and_a_conversation_at_rest_is_relaunched_with_its_own_choice() {
    let w = world("hosted-remote-control", &[]);
    let mut e = w.b.start(&w.tui.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = project_of(&snap);
    let s = create(&mut c, &pid, "k-rc", Some("first message"));
    let sid = s["id"].as_str().unwrap().to_string();
    let uuid = s["provider"]["sessionId"].as_str().unwrap().to_string();
    assert_eq!(s["remoteControl"], true, "{s}");
    let log = wait_log(&w.tui.claude_log, "first submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let first = argv_of(of_kind(&log, "start")[0]);
    assert!(remote_control_at_startup(&first), "{first:?}");

    // Off for this conversation: refused while it is not at rest, then relaunched in place.
    let end = std::time::Instant::now() + Duration::from_secs(15);
    let r = loop {
        let r = c.request(
            "session.remoteControl",
            json!({"sessionId": sid, "on": false}),
        );
        if r["ok"] == true {
            break r["result"].clone();
        }
        assert_eq!(
            r["error"]["reason"]["code"], "cap.remote_control.busy",
            "{r}"
        );
        assert!(std::time::Instant::now() < end, "never at rest: {r}");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(r["relaunched"], true, "{r}");
    assert_eq!(r["session"]["remoteControl"], false, "{r}");
    let log = wait_log(&w.tui.claude_log, "relaunched", |e| {
        of_kind(e, "start").len() == 2
    });
    let second = argv_of(of_kind(&log, "start")[1]);
    assert!(has_pair(&second, "--resume", &uuid), "{second:?}");
    assert!(!remote_control_at_startup(&second), "{second:?}");
    // The same choice again changes nothing.
    let same = c.ok(
        "session.remoteControl",
        json!({"sessionId": sid, "on": false}),
    );
    assert_eq!(same["relaunched"], false, "{same}");

    // Stopped, the choice is only recorded; the resume takes it.
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    session_terminal(&mut c, &sid, "stopped", |p| p["processAlive"] == false);
    let stopped = c.ok(
        "session.remoteControl",
        json!({"sessionId": sid, "on": true}),
    );
    assert_eq!(stopped["relaunched"], false, "{stopped}");
    assert!(stopped["session"]["remoteControl"].is_null(), "{stopped}");
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "rc-resume-1"}),
    );
    let log = wait_log(&w.tui.claude_log, "resumed", |e| {
        of_kind(e, "start").len() == 3
    });
    let third = argv_of(of_kind(&log, "start")[2]);
    assert!(remote_control_at_startup(&third), "{third:?}");
    assert!(has_pair(&third, "--resume", &uuid), "{third:?}");

    // An observed session is another application's.
    let observed = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = c.request(
        "session.remoteControl",
        json!({"sessionId": observed, "on": true}),
    );
    assert_eq!(r["error"]["code"], "capability_denied", "{r}");
    assert_eq!(r["error"]["reason"]["code"], "cap.remote_control.observed");

    // The setting off: a new conversation starts without it.
    let set = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"claude.remoteControl": false}}),
    );
    assert_eq!(set["rejected"], json!([]), "{set}");
    let s2 = create(&mut c, &pid, "k-rc-2", Some("second conversation"));
    assert_eq!(s2["remoteControl"], false, "{s2}");
    let log = wait_log(&w.tui.claude_log, "second conversation", |e| {
        of_kind(e, "start").len() == 4
    });
    let fourth = argv_of(of_kind(&log, "start")[3]);
    assert!(!remote_control_at_startup(&fourth), "{fourth:?}");
}

/// Whether a `claude` launch starts Remote Control: `remoteControlAtStartup` in its `--settings` file, never the option.
fn remote_control_at_startup(argv: &[String]) -> bool {
    assert!(
        !argv.iter().any(|a| a.starts_with("--remote-control")),
        "{argv:?}"
    );
    settings_of(argv)["remoteControlAtStartup"] == true
}
