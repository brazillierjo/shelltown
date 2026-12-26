//! Discussions with the agent the person chooses (`session.create` with `source: discussion` and `agent`): Claude Code by default,
//! Codex on request, both in Shelltown's own discussions folder and with no project. A fake TUI (`fake_tui.py`) plays both CLIs and
//! a fake `codex debug models` prints a catalog: never a real model. Needs `python3`.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const MODELS: &str = r#"{"models":[{"slug":"gpt-fake","display_name":"GPT Fake","visibility":"list","default_reasoning_level":"low","supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}]}]}"#;

/// What a Codex discussion runs with, new or resumed: the Web, no shell, no image read from disk, the files read-only, and no
/// update check at start-up (its dialog would stand in front of the first message).
const WEB_ONLY: [&str; 11] = [
    "--search",
    "--disable",
    "shell_tool",
    "--disable",
    "view_image",
    "--sandbox",
    "read-only",
    "-a",
    "on-request",
    "-c",
    "check_for_update_on_startup=false",
];

/// The bench's fake CLIs; the fake `codex` also answers `codex debug models`.
fn bench(name: &str) -> (Bench, Tui) {
    bench_in(Bench::new(name))
}

fn bench_in(b: Bench) -> (Bench, Tui) {
    let t = tui(&b, &[]);
    let models = b.root.join("models.json");
    fs::write(&models, MODELS).unwrap();
    let bin = b.root.join("fake-codex");
    let script = fs::read_to_string(&bin).unwrap().replacen(
        "\nFAKE_CLI=",
        &format!(
            "\nif [ \"$1\" = debug ] && [ \"$2\" = models ]; then cat '{}'; exit 0; fi\nFAKE_CLI=",
            models.display()
        ),
        1,
    );
    fs::write(&bin, script).unwrap();
    (b, t)
}

/// A Codex discussion: `extra` adds to the request.
fn codex_discussion(c: &mut Client, key: &str, extra: Value) -> Value {
    let mut p = json!({"source": "discussion", "agent": "codex", "idempotencyKey": key});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    let r = c.ok("session.create", p);
    assert_eq!(r["status"], "created", "{r}");
    r["session"].clone()
}

fn shared_folder(b: &Bench) -> PathBuf {
    fs::canonicalize(b.data.join("discussions")).unwrap()
}

fn patch_of(c: &mut Client, sid: &str, what: &str, check: impl Fn(&Value) -> bool) {
    let sid = sid.to_string();
    c.wait_for(what, Duration::from_secs(15), move |v| {
        v["type"] == "event"
            && v["event"] == "session.updated"
            && v["data"]["sessionId"] == sid.as_str()
            && check(&v["data"]["patch"])
    });
}

fn stop(c: &mut Client, sid: &str) {
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    patch_of(c, sid, "the CLI ended", |p| p["processAlive"] == false);
}

/// The thread Codex wrote for the n-th launch, from the fake CLI's log.
fn thread_of(start: &Value) -> String {
    start["session"].as_str().unwrap().to_string()
}

fn listed(c: &mut Client, sid: &str) -> Value {
    c.ok("session.details", json!({"sessionId": sid}))["session"].clone()
}

#[test]
fn a_codex_discussion_is_codex_with_the_web_only_in_the_shared_folder_and_resumes_the_same_way() {
    let (b, t) = bench_in(Bench::short("cxd"));
    let key = b.root.join("signing-key");
    let mut args = t.args();
    args.extend(["--seal-key-file", key.to_str().unwrap()]);
    let mut e = b.start_with_notch(&args);
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    c.hello();
    // Full Access as the default of Settings, confirmed on the notch: a discussion never takes it, so it needs no gesture either.
    confirm_default(
        &mut c,
        &mut n,
        json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
    );
    let from = c.cursor_position();
    let s = codex_discussion(&mut c, "cxd-new", json!({"prompt": "What is a monad?"}));
    assert_eq!(s["source"], "codex", "{s}");
    assert_eq!(s["provider"]["kind"], "codex", "{s}");
    assert!(s["projectId"].is_null(), "{s}");
    assert_eq!(s["roomId"], "rom_hotdesks", "{s}");
    assert_eq!(s["terminal"]["hosted"], true, "{s}");
    assert_eq!(s["title"], "What is a monad?", "{s}");
    let sid = s["id"].as_str().unwrap().to_string();
    let log = wait_log(&t.codex_log, "the first message was submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let start = of_kind(&log, "start")[0].clone();
    assert_eq!(argv_of(&start), WEB_ONLY, "{start}");
    assert_eq!(
        start["cwd"].as_str().unwrap(),
        shared_folder(&b).to_str().unwrap()
    );
    assert_eq!(pastes(&log), ["What is a monad?"]);
    assert_eq!(of_kind(&log, "enter").len(), 1);
    assert!(
        of_kind(&events(&t.claude_log), "start").is_empty(),
        "a Codex discussion starts no Claude Code"
    );
    let thread = thread_of(&start);
    patch_of(&mut c, &sid, "the thread is bound", |p| {
        p["provider"]["sessionId"] == thread.as_str()
    });

    // The same key again: the same discussion, nothing launched a second time.
    let again = codex_discussion(&mut c, "cxd-new", json!({"prompt": "What is a monad?"}));
    assert_eq!(again["id"], sid.as_str());
    assert_eq!(of_kind(&events(&t.codex_log), "start").len(), 1);

    // The CLI ends; a message brings the same thread back, as a discussion again, whatever the settings say.
    stop(&mut c, &sid);
    let r = c.ok(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "cxd-again-1", "text": "And a functor?"}),
    );
    assert_eq!(r["delivery"], "queued", "{r}");
    let log = wait_log(&t.codex_log, "resumed and the message pasted", |e| {
        pastes(e).iter().any(|p| p == "And a functor?")
    });
    let resumed = of_kind(&log, "start")[1].clone();
    let argv = argv_of(&resumed);
    assert_eq!(argv[..2], ["resume", thread.as_str()], "{resumed}");
    assert_eq!(argv[2..], WEB_ONLY, "{resumed}");
    assert_eq!(
        resumed["cwd"].as_str().unwrap(),
        shared_folder(&b).to_str().unwrap()
    );

    // A discussion all along: never another room, never a project made of Shelltown's own folder.
    c.drain(Duration::from_millis(1_500));
    for v in &c.log[from..] {
        assert_ne!(v["event"], "project.added", "{v}");
        if v["event"] == "session.updated" && v["data"]["sessionId"] == sid.as_str() {
            let patch = &v["data"]["patch"];
            assert!(
                patch.get("roomId").is_none_or(|r| r == "rom_hotdesks"),
                "{v}"
            );
            assert!(patch.get("projectId").is_none_or(Value::is_null), "{v}");
        }
    }
    let now = listed(&mut c, &sid);
    assert_eq!(now["roomId"], "rom_hotdesks", "{now}");
    assert!(now["projectId"].is_null(), "{now}");

    // What needs a project refuses plainly, and what does not answers for a Codex session without one.
    let refused = c.request(
        "handover.prepare",
        json!({"sessionId": sid, "target": "claude"}),
    );
    assert_eq!(refused["error"]["code"], "capability_denied", "{refused}");
    assert_eq!(refused["error"]["reason"]["code"], "handover.no_project");
    c.ok("session.deliverables", json!({"sessionId": sid}));
    let caps = c.ok("capabilities.get", json!({"sessionId": sid}));
    assert!(caps["projectId"].is_null(), "{caps}");
}

#[test]
fn a_codex_discussion_still_resumes_as_a_discussion_after_the_engine_restarts() {
    let (b, t) = bench("codex-discussion-restart");
    let (sid, thread);
    {
        let mut e = b.start(&t.args());
        let mut c = e.client();
        c.hello();
        let s = codex_discussion(&mut c, "cxd-restart", json!({"prompt": "What is a monad?"}));
        sid = s["id"].as_str().unwrap().to_string();
        let log = wait_log(&t.codex_log, "submitted", |e| {
            !of_kind(e, "submit").is_empty()
        });
        thread = thread_of(of_kind(&log, "start")[0]);
        patch_of(&mut c, &sid, "the thread is bound", |p| {
            p["provider"]["sessionId"] == thread.as_str()
        });
        stop(&mut c, &sid);
        assert_eq!(e.term(), Some(0));
    }
    // What Shelltown remembers of its own last writes to the rollout is gone with the engine: past the two-writers guard.
    let rollout = find_file(&b.home.join(".codex").join("sessions"), &thread).expect("the rollout");
    fs::File::options()
        .write(true)
        .open(&rollout)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    let mut e = b.start(&t.args());
    let mut c = e.client();
    c.hello();
    let s = listed(&mut c, &sid);
    assert_eq!(s["source"], "codex", "{s}");
    assert_eq!(s["roomId"], "rom_hotdesks", "{s}");
    assert!(s["projectId"].is_null(), "{s}");
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "cxd-restart-resume"}),
    );
    let log = wait_log(&t.codex_log, "codex resume after the restart", |e| {
        of_kind(e, "start").len() == 2
    });
    let resumed = of_kind(&log, "start")[1].clone();
    let argv = argv_of(&resumed);
    assert_eq!(argv[..2], ["resume", thread.as_str()], "{resumed}");
    assert_eq!(argv[2..], WEB_ONLY, "{resumed}");
    assert_eq!(
        resumed["cwd"].as_str().unwrap(),
        shared_folder(&b).to_str().unwrap()
    );
}

#[test]
fn the_agent_of_a_discussion_is_claude_code_by_default_codex_on_request_and_nothing_else() {
    let (b, t) = bench("discussion-agent");
    let mut e = b.start(&t.args());
    let mut c = e.client();
    c.hello();
    let claude = |c: &mut Client, key: &str, extra: Value| {
        let mut p = json!({"source": "discussion", "idempotencyKey": key, "prompt": "Hello"});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        let r = c.ok("session.create", p);
        assert_eq!(r["status"], "created", "{r}");
        assert_eq!(r["session"]["source"], "discussion", "{r}");
        assert_eq!(r["session"]["roomId"], "rom_hotdesks", "{r}");
    };
    claude(&mut c, "agent-default", json!({}));
    claude(&mut c, "agent-claude", json!({"agent": "claude"}));
    let log = wait_log(&t.claude_log, "two Claude Code discussions", |e| {
        of_kind(e, "start").len() == 2
    });
    for start in of_kind(&log, "start") {
        assert!(
            has_pair(&argv_of(start), "--tools", "WebSearch,WebFetch,ToolSearch"),
            "{start}"
        );
    }
    // Only a discussion takes an agent: every other source names its own.
    for (key, p) in [
        (
            "agent-spawned",
            json!({"source": "claude-spawned", "agent": "claude", "projectId": "prj_unknown"}),
        ),
        (
            "agent-codex",
            json!({"source": "codex", "agent": "codex", "projectId": "prj_unknown"}),
        ),
        (
            "agent-unknown",
            json!({"source": "discussion", "agent": "gpt"}),
        ),
    ] {
        let mut p = p;
        p["idempotencyKey"] = json!(format!("{key}-key"));
        assert_eq!(
            c.error_code("session.create", p.clone()),
            "bad_request",
            "{p}"
        );
    }
    // A model and an effort of a Codex discussion are what Codex lists, or nothing starts.
    for extra in [
        json!({"model": "gpt-unknown"}),
        json!({"model": "gpt-fake", "effort": "max"}),
        json!({"effort": "high"}),
    ] {
        let mut p =
            json!({"source": "discussion", "agent": "codex", "idempotencyKey": "agent-model-bad"});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        assert_eq!(c.error_code("session.create", p), "bad_request", "{extra}");
    }
    assert!(of_kind(&events(&t.codex_log), "start").is_empty());
    codex_discussion(
        &mut c,
        "agent-model",
        json!({"model": "gpt-fake", "effort": "high"}),
    );
    let log = wait_log(&t.codex_log, "the Codex discussion started", |e| {
        !of_kind(e, "start").is_empty()
    });
    let argv = argv_of(of_kind(&log, "start")[0]);
    assert_eq!(argv[..11], WEB_ONLY);
    assert_eq!(
        argv[11..],
        ["-m", "gpt-fake", "-c", "model_reasoning_effort=\"high\""]
    );
    assert_eq!(
        of_kind(&events(&t.claude_log), "start").len(),
        2,
        "nothing more for Claude Code"
    );
}

#[test]
fn a_codex_discussion_is_unavailable_when_codex_is_turned_off_or_absent() {
    let (b, t) = bench("codex-discussion-off");
    {
        let mut e = b.start(&t.args());
        let mut c = e.client();
        c.hello();
        let set = c.ok(
            "settings.set",
            json!({"scope": "engine", "values": {"adapters.codex.enabled": false}}),
        );
        assert_eq!(set["rejected"], json!([]), "{set}");
        assert_eq!(
            c.error_code(
                "session.create",
                json!({"source": "discussion", "agent": "codex", "idempotencyKey": "cxd-off", "prompt": "Hello"})
            ),
            "adapter_unavailable"
        );
        assert_eq!(e.term(), Some(0));
    }
    // No `codex` at all: the path given to the engine leads nowhere (never the machine's own Codex).
    let mut args = t.args.clone();
    let at = args.iter().position(|a| a == "--codex-bin").unwrap();
    args[at + 1] = b.root.join("no-codex").to_string_lossy().into_owned();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut e = b.start(&args);
    let mut c = e.client();
    c.hello();
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"adapters.codex.enabled": true}}),
    );
    assert_eq!(
        c.error_code(
            "session.create",
            json!({"source": "discussion", "agent": "codex", "idempotencyKey": "cxd-absent", "prompt": "Hello"})
        ),
        "adapter_unavailable"
    );
    assert!(of_kind(&events(&t.codex_log), "start").is_empty());
}

/// Seen with a Claude Code discussion before this change: once its turn ended, its session file named the shared folder, the
/// folder was read like any other, and every discussion in it moved to a project made of Shelltown's own data folder.
#[test]
fn every_discussion_stays_in_the_hot_desks_once_a_cli_reports_the_shared_folder() {
    let (b, t) = bench("discussion-room");
    // The fake Claude Code writes its session file, as the real one does: the folder it names is read when it is at rest.
    let bin = b.root.join("fake-claude");
    fs::write(
        &bin,
        fs::read_to_string(&bin)
            .unwrap()
            .replace("FAKE_CLI=claude", "FAKE_SESSION_FILE=1 FAKE_CLI=claude"),
    )
    .unwrap();
    let mut e = b.start(&t.args());
    let mut c = e.client();
    c.hello();
    let from = c.cursor_position();
    let codex = codex_discussion(&mut c, "room-codex", json!({"prompt": "What is a monad?"}));
    let claude = c.ok(
        "session.create",
        json!({"source": "discussion", "idempotencyKey": "room-claude", "prompt": "And a functor?"}),
    )["session"]
        .clone();
    wait_log(&t.codex_log, "the Codex discussion got its message", |e| {
        !of_kind(e, "submit").is_empty()
    });
    wait_log(
        &t.claude_log,
        "the Claude Code discussion got its message",
        |e| !of_kind(e, "submit").is_empty(),
    );
    // Both turns end; the session file says the Claude Code discussion is at rest, in the shared folder.
    c.drain(Duration::from_millis(3_000));
    for s in [&codex, &claude] {
        let sid = s["id"].as_str().unwrap();
        let now = listed(&mut c, sid);
        assert_eq!(now["roomId"], "rom_hotdesks", "{now}");
        assert!(now["projectId"].is_null(), "{now}");
    }
    let added: Vec<&Value> = c.log[from..]
        .iter()
        .filter(|v| v["event"] == "project.added")
        .collect();
    assert!(added.is_empty(), "{added:#?}");
}

#[test]
fn a_codex_thread_found_in_the_shared_folder_is_a_discussion_and_resumes_as_one() {
    let (b, t) = bench("codex-discussion-observed");
    let folder = b.data.join("discussions");
    fs::create_dir_all(&folder).unwrap();
    let folder = fs::canonicalize(folder).unwrap();
    // A thread of that folder Shelltown does not know (its own launch was never bound to it, or it came from elsewhere).
    let thread = "0197e2a4-2222-7222-8333-444455556666";
    let day = b.home.join(".codex/sessions/2026/11/01");
    fs::create_dir_all(&day).unwrap();
    let rollout = day.join(format!("rollout-2026-11-01T10-00-00-{thread}.jsonl"));
    fs::write(
        &rollout,
        format!(
            "{}\n{}\n",
            json!({"timestamp": "2026-11-01T10:00:00.000Z", "type": "session_meta", "payload": {"id": thread, "cwd": folder.to_str().unwrap(), "timestamp": "2026-11-01T10:00:00.000Z", "originator": "codex_cli_rs", "cli_version": "0.167.0", "source": "cli"}}),
            json!({"timestamp": "2026-11-01T10:00:05.000Z", "type": "event_msg", "payload": {"type": "task_complete"}}),
        ),
    )
    .unwrap();
    fs::File::options()
        .write(true)
        .open(&rollout)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let mut e = b.start(&t.args());
    let mut c = e.client();
    let (_, snap) = c.hello();
    let known = snap["data"]["sessions"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["provider"]["sessionId"] == thread))
        .cloned();
    let s = match known {
        Some(s) => s,
        None => c.wait_for("the thread is observed", Duration::from_secs(15), |v| {
            v["event"] == "session.added" && v["data"]["session"]["provider"]["sessionId"] == thread
        })["data"]["session"]
            .clone(),
    };
    assert_eq!(s["source"], "codex", "{s}");
    assert_eq!(s["roomId"], "rom_hotdesks", "{s}");
    assert!(s["projectId"].is_null(), "{s}");
    let sid = s["id"].as_str().unwrap().to_string();
    c.ok(
        "session.send",
        json!({"sessionId": sid, "clientMessageId": "cxd-observed-1", "text": "Pick this up"}),
    );
    let log = wait_log(&t.codex_log, "resumed and the message pasted", |e| {
        pastes(e).iter().any(|p| p == "Pick this up")
    });
    let start = of_kind(&log, "start")[0].clone();
    let argv = argv_of(&start);
    assert_eq!(argv[..2], ["resume", thread], "{start}");
    assert_eq!(argv[2..], WEB_ONLY, "{start}");
    assert_eq!(start["cwd"].as_str().unwrap(), folder.to_str().unwrap());
}

#[test]
fn no_discussion_starts_when_the_shared_folder_was_turned_into_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let (b, t) = bench("discussion-link");
    // Something replaced Shelltown's folder with a link to one of the person's folders.
    let theirs = b.root.join("code").join("notes");
    fs::create_dir_all(&theirs).unwrap();
    fs::set_permissions(&theirs, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir_all(&b.data).unwrap();
    std::os::unix::fs::symlink(&theirs, b.data.join("discussions")).unwrap();
    let mut e = b.start(&t.args());
    let mut c = e.client();
    c.hello();
    for agent in ["claude", "codex"] {
        assert_eq!(
            c.error_code(
                "session.create",
                json!({"source": "discussion", "agent": agent, "idempotencyKey": format!("link-{agent}"), "prompt": "Hello"})
            ),
            "internal",
            "{agent}"
        );
    }
    c.drain(Duration::from_millis(300));
    assert!(of_kind(&events(&t.claude_log), "start").is_empty());
    assert!(of_kind(&events(&t.codex_log), "start").is_empty());
    // Their folder is left as it was.
    assert_eq!(
        fs::metadata(&theirs).unwrap().permissions().mode() & 0o777,
        0o755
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
