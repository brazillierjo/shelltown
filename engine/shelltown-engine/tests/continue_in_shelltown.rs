//! "Continue in Shelltown" (issue #37, decision 0025): a conversation started in Claude Desktop or a terminal becomes a session
//! Shelltown hosts in a terminal of its own. No real `claude`: a fake one answers `claude agents` and records how it was launched;
//! the takeover itself is seen on the fake TUI (`fake_tui.py`), which also logs what was pasted into it.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

struct Fake {
    /// Arguments of every launch, one line each.
    log: PathBuf,
    /// What the launched process read on its terminal.
    input: PathBuf,
    /// What `claude agents --json --all` answers.
    agents: PathBuf,
    args: Vec<String>,
}

fn fake_claude(b: &Bench) -> Fake {
    let claude = b.root.join("fake-claude");
    let log = b.root.join("claude.log");
    let input = b.root.join("claude.stdin");
    let agents = b.root.join("agents.json");
    fs::write(&agents, "[]").unwrap();
    fs::write(
        &claude,
        format!(
            "#!/bin/sh\necho \"$@\" >> \"{}\"\nif [ \"$1\" = agents ]; then cat \"{}\"; exit 0; fi\ncat >> \"{}\"\n",
            log.display(),
            agents.display(),
            input.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let args = vec![
        "--claude-bin".to_string(),
        claude.to_str().unwrap().to_string(),
        "--agents-every-ms".to_string(),
        "60000".to_string(),
        "--archive-after-ms".to_string(),
        "100000".to_string(),
    ];
    Fake {
        log,
        input,
        agents,
        args,
    }
}

impl Fake {
    fn args(&self) -> Vec<&str> {
        self.args.iter().map(String::as_str).collect()
    }

    /// The launches of a conversation (`--resume`), not the `agents` calls.
    fn resumes(&self) -> Vec<String> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("--resume"))
            .map(str::to_string)
            .collect()
    }

    /// The launches, once there are `n` (the process starts a moment after the engine says so).
    fn wait_resumes(&self, n: usize) -> Vec<String> {
        for _ in 0..200 {
            if self.resumes().len() >= n {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        self.resumes()
    }

    fn lists(&self, pid: Option<u32>, cwd: &str) {
        write_agents(&self.agents, pid, cwd);
    }
}

/// What `claude agents --json --all` answers from now on: one interactive process holding the conversation, or none.
fn write_agents(agents: &std::path::Path, pid: Option<u32>, cwd: &str) {
    let list = match pid {
        Some(pid) => {
            json!([{"pid": pid, "cwd": cwd, "kind": "interactive", "startedAt": 1794013415103u64,
            "sessionId": UUID_A, "name": "essai", "status": "idle"}])
        }
        None => json!([]),
    };
    fs::write(agents, list.to_string()).unwrap();
}

/// The fake TUI, with a `claude agents` whose answer the test chooses (the file returned).
fn tui_with_agents(b: &Bench) -> (Tui, PathBuf) {
    let t = tui(b, &[]);
    let agents = b.root.join("agents.json");
    fs::write(&agents, "[]").unwrap();
    let bin = b.root.join("fake-claude");
    let script = fs::read_to_string(&bin).unwrap();
    let empty = "echo '[]'";
    assert!(script.contains(empty), "{script}");
    fs::write(
        &bin,
        script.replace(empty, &format!("cat '{}'", agents.display())),
    )
    .unwrap();
    (t, agents)
}

/// A conversation that Claude Desktop (or a terminal) wrote.
fn conversation(b: &Bench, cwd: &std::path::Path, entrypoint: &str, extra: &[Value]) {
    let mut human = line_human("u-1", "Corrige le test instable");
    human["entrypoint"] = json!(entrypoint);
    human["cwd"] = json!(cwd.to_str().unwrap());
    let mut answer = line_text("m-1", "C'est corrigé.");
    answer["entrypoint"] = json!(entrypoint);
    let mut lines = vec![human, answer];
    lines.extend(extra.iter().cloned());
    b.append(cwd, UUID_A, &lines);
}

fn error(c: &mut Client, method: &str, params: Value) -> (String, String) {
    let r = c.request(method, params);
    assert_eq!(r["ok"], false, "{method} should have been refused: {r}");
    (
        r["error"]["code"].as_str().unwrap().to_string(),
        r["error"]["reason"]["code"]
            .as_str()
            .unwrap_or("")
            .to_string(),
    )
}

fn session(c: &mut Client, id: &str) -> Value {
    let list = c.ok("session.list", json!({}));
    list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("session {id} missing: {list}"))
        .clone()
}

/// Waits until `check` holds on the session as `session.list` shows it.
fn wait_session(c: &mut Client, id: &str, what: &str, check: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    for _ in 0..200 {
        last = session(c, id);
        if check(&last) {
            return last;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{what}: {last}");
}

fn notices(c: &mut Client, id: &str) -> Vec<(u64, String)> {
    let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 100}));
    page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| {
            m["blocks"]
                .as_array()?
                .iter()
                .find(|b| b["kind"] == "notice")
                .map(|b| {
                    (
                        m["ordinal"].as_u64().unwrap(),
                        b["label"]["code"].as_str().unwrap().to_string(),
                    )
                })
        })
        .collect()
}

#[test]
fn a_desktop_session_is_refused_while_it_has_a_process_then_taken_over_and_the_message_is_the_persons(
) {
    let b = Bench::new("reprise-desktop");
    let repo = b.repo("atlas", "main");
    let (fake, agents) = tui_with_agents(&b);
    // A repository that has something to review (a hook), never approved: its settings must not apply to the process.
    fs::create_dir_all(repo.join(".claude")).unwrap();
    fs::write(
        repo.join(".claude/settings.json"),
        r#"{"hooks":{"PreToolUse":[{"matcher":"","hooks":[{"type":"command","command":"echo hi"}]}]}}"#,
    )
    .unwrap();
    let mut p = Sleeper::new();
    // It ran without permission prompts in Desktop: the takeover must not keep that.
    conversation(
        &b,
        &repo,
        "claude-desktop",
        &[json!({"type": "permission-mode", "permissionMode": "bypassPermissions"})],
    );
    b.write_session(
        p.pid(),
        UUID_A,
        &repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    write_agents(&agents, Some(p.pid()), repo.to_str().unwrap());
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Desktop keeps its process while the session is open, idle or not: Shelltown says so and does nothing.
    let live = wait_session(
        &mut c,
        &id,
        "the application is read from the transcript",
        |s| s["provider"]["app"] == "claude_desktop",
    );
    assert_eq!(live["source"], "claude-local");
    assert_eq!(live["processAlive"], true);
    assert_eq!(live["capabilities"]["canResume"]["allowed"], false);
    assert_eq!(
        live["capabilities"]["canResume"]["reason"]["code"],
        "cap.resume.elsewhere"
    );
    // No mailbox (decision 0030): while another process holds the conversation, nothing is sent to it.
    assert_eq!(live["capabilities"]["canReply"]["allowed"], false);
    assert_eq!(
        live["capabilities"]["canReply"]["reason"]["code"],
        "cap.reply.elsewhere"
    );
    assert_eq!(
        error(
            &mut c,
            "session.resume",
            json!({"sessionId": id, "idempotencyKey": "resume-001"})
        )
        .0,
        "two_writers"
    );
    assert_eq!(
        error(
            &mut c,
            "session.send",
            json!({"sessionId": id, "clientMessageId": "send-0001", "text": "salut"})
        ),
        (
            "capability_denied".to_string(),
            "cap.reply.elsewhere".to_string()
        ),
        "a send to a live session goes nowhere"
    );
    // The mailbox is gone: an old client that still sends `via` gets the same refusal, nothing is written to a socket.
    assert_eq!(
        error(
            &mut c,
            "session.send",
            json!({"sessionId": id, "clientMessageId": "send-0002", "text": "salut", "via": "mailbox"})
        ),
        (
            "capability_denied".to_string(),
            "cap.reply.elsewhere".to_string()
        ),
    );
    assert!(
        events(&fake.claude_log).is_empty(),
        "nothing was launched or written: {:?}",
        events(&fake.claude_log)
    );
    assert_eq!(session(&mut c, &id)["source"], "claude-local");

    // The person closes it in Desktop: no process any more.
    p.kill();
    b.remove_session(p.pid());
    write_agents(&agents, None, repo.to_str().unwrap());
    let idle = wait_session(&mut c, &id, "no process", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
    assert_eq!(
        idle["capabilities"]["canResume"]["modes"],
        json!(["takeover"])
    );
    assert_eq!(
        idle["capabilities"]["canReply"]["modes"],
        json!(["takeover"])
    );
    assert_eq!(
        idle["capabilities"]["canReply"]["reason"]["code"],
        "cap.reply.takeover"
    );

    // "Continue in Shelltown and send": the same conversation, in a terminal of the engine, and the message is the person's own.
    let sent = c.ok(
        "session.send",
        json!({"sessionId": id, "clientMessageId": "send-0003", "text": "Relance les tests."}),
    );
    // The message waits for the resumed CLI's first empty prompt: queued, never "started" before the evidence.
    assert_eq!(sent["delivery"], "queued");
    let hosted = wait_session(&mut c, &id, "taken over", |s| {
        s["source"] == "claude-spawned"
    });
    assert_eq!(
        hosted["provider"]["app"], "claude_desktop",
        "where it began is kept"
    );
    assert_eq!(hosted["terminal"]["hosted"], true, "{hosted}");
    assert_eq!(
        hosted["capabilities"]["canReply"]["modes"],
        json!(["direct"])
    );
    assert_eq!(hosted["capabilities"]["canResume"]["allowed"], false);

    // The interactive CLI on the same conversation: the text is one paste at its prompt, then one Enter.
    let log = wait_log(
        &fake.claude_log,
        "the message was pasted and submitted",
        |e| !of_kind(e, "submit").is_empty(),
    );
    let starts = of_kind(&log, "start");
    assert_eq!(starts.len(), 1, "{starts:?}");
    let argv = argv_of(starts[0]);
    assert!(has_pair(&argv, "--resume", UUID_A), "{argv:?}");
    assert!(
        !argv.iter().any(|a| a == "-p" || a.contains("stream-json")),
        "{argv:?}"
    );
    assert!(has_pair(&argv, "--permission-mode", "manual"), "{argv:?}");
    assert!(
        has_pair(&argv, "--setting-sources", "user"),
        "a folder that was never approved keeps the user's settings only: {argv:?}"
    );
    assert!(
        !argv
            .iter()
            .any(|a| a.contains("bypass") || a.contains("--dangerously")),
        "{argv:?}"
    );
    assert!(
        !argv.iter().any(|a| a.contains("Relance")),
        "the text is never on the command line: {argv:?}"
    );
    assert_eq!(pastes(&log), vec!["Relance les tests.".to_string()]);
    assert_eq!(of_kind(&log, "enter").len(), 1);
    assert_eq!(of_kind(&log, "typed").len(), 0);
    assert_eq!(of_kind(&log, "submit")[0]["text"], "Relance les tests.");

    // Shelltown's own CLI writes another entrypoint (`cli`) right after the application's last line: expected, not a second writer,
    // and the conversation still began in Desktop.
    for _ in 0..200 {
        let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 100}));
        if page.to_string().contains("Done.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    std::thread::sleep(Duration::from_millis(400));
    let after = session(&mut c, &id);
    assert_eq!(after["warnings"], json!([]), "{after}");
    assert_eq!(after["provider"]["app"], "claude_desktop");
    // The chat says so, after the other application's last line.
    let said = notices(&mut c, &id);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].1, "notice.continued_in_shelltown");
    assert_eq!(said[0].0, 2, "after the two lines Desktop wrote");

    // Idempotent: the same key finds the message already delivered, and asking again changes nothing.
    let again = c.ok(
        "session.send",
        json!({"sessionId": id, "clientMessageId": "send-0003", "text": "Relance les tests."}),
    );
    assert_eq!(again["messageId"], sent["messageId"]);
    // Shelltown already holds it: another request is already done (its own CLI, never "open elsewhere"), not a second launch.
    c.ok(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "resume-002"}),
    );
    std::thread::sleep(Duration::from_millis(150));
    let log = events(&fake.claude_log);
    assert_eq!(of_kind(&log, "start").len(), 1, "one launch in all");
    assert_eq!(pastes(&log).len(), 1, "the message was written once");
    assert_eq!(notices(&mut c, &id).len(), 1);
    assert_frames_valid(&c.log);
}

#[test]
fn a_terminal_session_without_process_is_continued_by_the_button_alone() {
    let b = Bench::new("reprise-terminal");
    let repo = b.repo("atlas", "main");
    let fake = fake_claude(&b);
    let mut p = Sleeper::new();
    // The session was read-only: a resume keeps it that way.
    conversation(
        &b,
        &repo,
        "cli",
        &[json!({"type": "permission-mode", "permissionMode": "plan"})],
    );
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    wait_session(&mut c, &id, "terminal", |s| {
        s["provider"]["app"] == "terminal"
    });
    p.kill();
    b.remove_session(p.pid());
    wait_session(&mut c, &id, "no process", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });

    let r = c.ok(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "resume-003"}),
    );
    assert_eq!(r["createdCopy"], false);
    let taken = wait_session(&mut c, &id, "taken over", |s| {
        s["source"] == "claude-spawned"
    });
    assert_eq!(taken["permissionMode"], "plan");
    let launches = fake.wait_resumes(1);
    assert_eq!(launches.len(), 1, "{launches:?}");
    assert!(
        launches[0].contains("--permission-mode plan"),
        "{launches:?}"
    );
    assert!(launches[0].contains(&format!("--resume {UUID_A}")));
    assert_eq!(notices(&mut c, &id).len(), 1);
    // The same request again (a retry after a cut link): the same answer, nothing launched twice, no second notice.
    c.ok(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "resume-003"}),
    );
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.resumes().len(), 1);
    assert_eq!(notices(&mut c, &id).len(), 1);
    // No message was invented: only the person's gesture started it.
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        !fs::read_to_string(&fake.input)
            .unwrap_or_default()
            .contains("\"type\":\"user\""),
        "no user line was written"
    );
}

#[test]
fn a_claude_desktop_scratch_conversation_resumes_in_its_folder_after_a_restart() {
    // A conversation Claude Desktop started without a folder sits in the discussions (no project): after a restart, with its
    // process gone, nothing but its own transcript says where it ran. Its resume used to fail ("cannot resume this session").
    let b = Bench::new("reprise-scratch");
    let scratch = b.home.join(
        "Library/Application Support/Claude/scratch-workspaces/w1/s1/scratch-2026-11-11-5cfc63",
    );
    fs::create_dir_all(&scratch).unwrap();
    let fake = fake_claude(&b);
    let mut p = Sleeper::new();
    conversation(&b, &scratch, "claude-desktop", &[]);
    b.write_session(p.pid(), UUID_A, &scratch, "idle", &[]);
    let id = {
        let mut e = b.start(&fake.args());
        let mut c = e.client();
        let (_, snap) = c.hello();
        let id = session_in(&snap, UUID_A)["id"]
            .as_str()
            .unwrap()
            .to_string();
        wait_session(&mut c, &id, "a discussion", |s| {
            s["roomId"] == "rom_hotdesks" && s["projectId"].is_null()
        });
        p.kill();
        b.remove_session(p.pid());
        wait_session(&mut c, &id, "no process", |s| {
            s["capabilities"]["canResume"]["allowed"] == true
        });
        assert_eq!(e.term(), Some(0));
        id
    };
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    c.hello();
    wait_session(&mut c, &id, "resumable after the restart", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
    c.ok(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "resume-scratch"}),
    );
    let launches = fake.wait_resumes(1);
    assert_eq!(launches.len(), 1, "{launches:?}");
    assert!(
        launches[0].contains(&format!("--resume {UUID_A}")),
        "{launches:?}"
    );
}

#[test]
fn a_process_that_claude_agents_sees_blocks_the_takeover_and_an_unreadable_list_never_guesses() {
    let b = Bench::new("reprise-agents");
    let repo = b.repo("atlas", "main");
    let fake = fake_claude(&b);
    let mut p = Sleeper::new();
    conversation(&b, &repo, "claude-desktop", &[]);
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    // Another process, which only `claude agents` knows, holds the conversation.
    let other = Sleeper::new();
    fake.lists(Some(other.pid()), repo.to_str().unwrap());
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    // The session file is gone but `claude agents` still lists a live process for it (the file is not the only witness).
    p.kill();
    b.remove_session(p.pid());
    wait_session(&mut c, &id, "no process of its own", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
    assert_eq!(
        error(
            &mut c,
            "session.resume",
            json!({"sessionId": id, "idempotencyKey": "resume-004"})
        )
        .0,
        "two_writers"
    );
    // `claude agents` cannot be read: Shelltown does not guess, it refuses.
    fs::write(
        b.root.join("fake-claude"),
        "#!/bin/sh\necho \"$@\" >> \"/dev/null\"\nexit 1\n",
    )
    .unwrap();
    // A refresh that failed does not renew the cache: once it is stale (its age counted from when it was asked for), the request
    // asks `claude agents` itself, and an answer it cannot read refuses. Until then the fresh list still says "two writers".
    let mut last = String::new();
    for attempt in 0..100 {
        last = error(
            &mut c,
            "session.resume",
            json!({"sessionId": id, "idempotencyKey": format!("resume-005-{attempt}")}),
        )
        .0;
        if last != "two_writers" {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(last, "adapter_unavailable");
    assert!(fake.resumes().is_empty());
}

#[test]
fn what_a_script_or_the_daemon_runs_is_not_a_conversation_to_continue() {
    let b = Bench::new("reprise-script");
    let repo = b.repo("atlas", "main");
    let fake = fake_claude(&b);
    let mut p = Sleeper::new();
    conversation(&b, &repo, "sdk-ts", &[]);
    b.write_session(
        p.pid(),
        UUID_A,
        &repo,
        "idle",
        &[("entrypoint", json!("sdk-ts"))],
    );
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    p.kill();
    b.remove_session(p.pid());
    let gone = wait_session(&mut c, &id, "no process", |s| s["processAlive"] == false);
    assert_eq!(gone["capabilities"]["canResume"]["allowed"], false);
    assert_eq!(gone["capabilities"]["canReply"]["allowed"], false);
    assert_eq!(
        error(
            &mut c,
            "session.resume",
            json!({"sessionId": id, "idempotencyKey": "resume-006"})
        ),
        (
            "capability_denied".to_string(),
            "cap.resume.script".to_string()
        )
    );
    assert_eq!(
        error(
            &mut c,
            "session.send",
            json!({"sessionId": id, "clientMessageId": "send-0006", "text": "salut"})
        ),
        (
            "capability_denied".to_string(),
            "cap.reply.read_only".to_string()
        ),
        "the same reason as the capability, not `archived`"
    );
    assert!(fake.resumes().is_empty());
}

#[test]
fn the_demo_plays_both_outcomes_so_that_they_can_be_seen_without_a_second_application() {
    let b = Bench::new("reprise-demo");
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    c.ok(
        "demo.start",
        json!({"scenario": "all-states", "seed": 1, "speed": 1.0}),
    );
    c.drain(Duration::from_millis(300));
    let sessions = c.ok("session.list", json!({}))["sessions"]
        .as_array()
        .unwrap()
        .clone();
    let observed: Vec<&Value> = sessions
        .iter()
        .filter(|s| s["provider"]["app"].is_string())
        .collect();
    let still_open = observed
        .iter()
        .find(|s| s["capabilities"]["canResume"]["reason"]["code"] == "cap.resume.elsewhere")
        .expect("a simulated session whose application is still open");
    let closed = observed
        .iter()
        .find(|s| s["capabilities"]["canResume"]["modes"] == json!(["takeover"]))
        .expect("a simulated session that can be continued");
    let (open_id, closed_id) = (
        still_open["id"].as_str().unwrap().to_string(),
        closed["id"].as_str().unwrap().to_string(),
    );
    assert!(
        ["claude_desktop", "terminal"].contains(&still_open["provider"]["app"].as_str().unwrap())
    );

    // Still open: the same refusals as the real engine.
    assert_eq!(
        error(
            &mut c,
            "session.resume",
            json!({"sessionId": open_id, "idempotencyKey": "resume-007"})
        )
        .0,
        "two_writers"
    );
    assert_eq!(
        error(
            &mut c,
            "session.send",
            json!({"sessionId": open_id, "clientMessageId": "send-0007", "text": "salut"})
        ),
        (
            "capability_denied".to_string(),
            "cap.reply.elsewhere".to_string()
        )
    );
    // No mailbox any more, even asked for explicitly.
    assert_eq!(
        error(
            &mut c,
            "session.send",
            json!({"sessionId": open_id, "clientMessageId": "send-0008", "text": "salut", "via": "mailbox"})
        )
        .1,
        "cap.reply.elsewhere"
    );

    // Closed: the button, then the chat notice, and the session answers like any simulated one.
    c.ok(
        "session.resume",
        json!({"sessionId": closed_id, "idempotencyKey": "resume-009"}),
    );
    let after = session(&mut c, &closed_id);
    assert_eq!(
        after["capabilities"]["canReply"]["modes"],
        json!(["simulated"])
    );
    assert_eq!(after["provider"]["app"], closed["provider"]["app"]);
    let said = notices(&mut c, &closed_id);
    assert_eq!(said.last().unwrap().1, "notice.continued_in_shelltown");
    c.ok(
        "session.resume",
        json!({"sessionId": closed_id, "idempotencyKey": "resume-010"}),
    );
    assert_eq!(
        notices(&mut c, &closed_id).len(),
        said.len(),
        "asking again adds nothing"
    );
    assert_frames_valid(&c.log);
}

#[test]
fn a_list_that_does_not_show_a_process_is_never_trusted_for_a_launch() {
    let b = Bench::new("reprise-stale-negative");
    let repo = b.repo("atlas", "main");
    let fake = fake_claude(&b);
    let mut p = Sleeper::new();
    conversation(&b, &repo, "claude-desktop", &[]);
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    // The engine's own list, read at start, shows nothing for this session.
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    p.kill();
    b.remove_session(p.pid());
    wait_session(&mut c, &id, "no process", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
    // Another application opens the conversation a moment later: only `claude agents` knows, and it is asked live.
    let other = Sleeper::new();
    fake.lists(Some(other.pid()), repo.to_str().unwrap());
    assert_eq!(
        error(
            &mut c,
            "session.resume",
            json!({"sessionId": id, "idempotencyKey": "resume-011"})
        )
        .0,
        "two_writers"
    );
    assert!(fake.resumes().is_empty());
}

/// A process named `claude` (an ad hoc signed copy of `sleep`), as Claude Desktop's or Homebrew's Claude Code is: what Shelltown
/// agrees to end in another application, unlike any other process a file of `sessions/` may name.
struct FakeClaude(std::process::Child);
impl FakeClaude {
    fn new(b: &Bench, n: u32) -> FakeClaude {
        let dir = b.root.join(format!("other-app-{n}"));
        fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("claude");
        fs::copy("/bin/sleep", &bin).unwrap();
        let signed = std::process::Command::new("/usr/bin/codesign")
            .args(["-f", "-s", "-"])
            .arg(&bin)
            .output()
            .unwrap();
        assert!(signed.status.success(), "{signed:?}");
        FakeClaude(
            std::process::Command::new(&bin)
                .arg("600")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
    fn pid(&self) -> u32 {
        self.0.id()
    }
    /// Ended (by a signal) within a few seconds.
    fn ended(&mut self) -> bool {
        for _ in 0..200 {
            if self.0.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        false
    }
}
impl Drop for FakeClaude {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn continue_here_now_ends_the_other_applications_claude_and_nothing_else() {
    let b = Bench::new("reprise-arret");
    let repo = b.repo("atlas", "main");
    let (fake, agents) = tui_with_agents(&b);
    conversation(&b, &repo, "claude-desktop", &[]);
    // A file of `sessions/` naming a process that is not a Claude Code (anything the person runs can write one).
    let mut p = Sleeper::new();
    b.write_session(
        p.pid(),
        UUID_A,
        &repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    write_agents(&agents, Some(p.pid()), repo.to_str().unwrap());
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    wait_session(&mut c, &id, "open elsewhere", |s| {
        s["capabilities"]["canResume"]["reason"]["code"] == "cap.resume.elsewhere"
    });
    let stop = json!({"sessionId": id, "mode": "terminate", "cancelQueued": false});
    assert_eq!(
        error(&mut c, "session.stop", stop.clone()),
        (
            "capability_denied".to_string(),
            "cap.stop.terminal".to_string()
        ),
        "not a Claude Code: Shelltown does not end it"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(p.0.try_wait().unwrap().is_none(), "the process still runs");
    p.kill();
    b.remove_session(p.pid());

    // The same conversation open in a real Claude Code of this user: ended on request, and the conversation is free here.
    let mut other = FakeClaude::new(&b, 1);
    b.write_session(
        other.pid(),
        UUID_A,
        &repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    write_agents(&agents, Some(other.pid()), repo.to_str().unwrap());
    wait_session(&mut c, &id, "open in the other application", |s| {
        s["processAlive"] == true
            && s["capabilities"]["canResume"]["reason"]["code"] == "cap.resume.elsewhere"
    });
    assert_eq!(c.ok("session.stop", stop)["status"], "requested");
    assert!(other.ended(), "the other application's Claude Code ended");
    // A Claude Code removes its file as it leaves.
    b.remove_session(other.pid());
    write_agents(&agents, None, repo.to_str().unwrap());
    let free = wait_session(&mut c, &id, "free to continue here", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
    assert_eq!(
        free["capabilities"]["canResume"]["modes"],
        json!(["takeover"])
    );
    assert!(
        events(&fake.claude_log).is_empty(),
        "nothing was launched by the stop alone"
    );
}

#[test]
fn shelltown_steps_aside_when_another_application_opens_the_conversation_it_hosts() {
    let b = Bench::new("reprise-ceder");
    let repo = b.repo("atlas", "main");
    let (fake, agents) = tui_with_agents(&b);
    // Started in a terminal, closed there.
    conversation(&b, &repo, "cli", &[]);
    let mut p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    p.kill();
    b.remove_session(p.pid());
    wait_session(&mut c, &id, "no process", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
    c.ok(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "resume-ceder"}),
    );
    wait_session(&mut c, &id, "hosted, at its prompt", |s| {
        s["source"] == "claude-spawned" && s["terminal"]["screen"] == "idle"
    });

    // The person opens it in Claude Desktop: Shelltown's CLI ends at its empty prompt, and the conversation is theirs there.
    let other = FakeClaude::new(&b, 1);
    b.write_session(
        other.pid(),
        UUID_A,
        &repo,
        "idle",
        &[("entrypoint", json!("claude-desktop"))],
    );
    write_agents(&agents, Some(other.pid()), repo.to_str().unwrap());
    let away = wait_session(&mut c, &id, "stepped aside", |s| {
        s["terminal"]["hosted"] == true && s["processAlive"] == false
    });
    assert_eq!(away["capabilities"]["canResume"]["allowed"], false);
    assert_eq!(
        away["capabilities"]["canResume"]["reason"]["code"],
        "cap.resume.elsewhere"
    );
    assert_eq!(
        away["capabilities"]["canReply"]["reason"]["code"],
        "cap.reply.elsewhere"
    );
    assert_eq!(
        error(
            &mut c,
            "session.resume",
            json!({"sessionId": id, "idempotencyKey": "resume-ceder-2"})
        )
        .0,
        "two_writers",
        "never two writers"
    );
    // It ends there: the conversation can come back here.
    let other_pid = other.pid();
    drop(other);
    b.remove_session(other_pid);
    write_agents(&agents, None, repo.to_str().unwrap());
    wait_session(&mut c, &id, "free again", |s| {
        s["capabilities"]["canResume"]["allowed"] == true
    });
}
