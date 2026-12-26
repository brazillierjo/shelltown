//! Project knowledge (issue #43, decision 0027): the instruction files agents read, the person's own items, and what new sessions
//! receive. Temporary homes and projects only, a fake `claude` that records how it was launched, never a real model.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SECRET: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD";

/// Names of the entries of a folder, recursively, to see that nothing was written.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            out.push(p.strip_prefix(base).unwrap().to_string_lossy().into_owned());
            if p.is_dir() && !p.is_symlink() {
                walk(&p, base, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

struct Fake {
    log: PathBuf,
    args: Vec<String>,
}

/// A `claude` that logs its arguments (one line per launch) and exits.
fn fake_claude(b: &Bench) -> Fake {
    let claude = b.root.join("fake-claude");
    let log = b.root.join("claude.log");
    let agents = b.root.join("agents.json");
    fs::write(&agents, "[]").unwrap();
    fs::write(
        &claude,
        format!(
            "#!/bin/sh\necho \"$@\" >> \"{}\"\nif [ \"$1\" = agents ]; then cat \"{}\"; fi\nexit 0\n",
            log.display(),
            agents.display(),
        ),
    )
    .unwrap();
    fs::set_permissions(&claude, PermissionsExt::from_mode(0o755)).unwrap();
    let args = vec![
        "--claude-bin".to_string(),
        claude.to_str().unwrap().to_string(),
        "--agents-every-ms".to_string(),
        "60000".to_string(),
        "--archive-after-ms".to_string(),
        "100000".to_string(),
    ];
    Fake { log, args }
}

impl Fake {
    fn args(&self) -> Vec<&str> {
        self.args.iter().map(String::as_str).collect()
    }
    /// The launches of a conversation, once there are `n`.
    fn launches(&self, n: usize) -> Vec<String> {
        let mut last = Vec::new();
        for _ in 0..200 {
            last = fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains("--session-id") || l.contains("--resume"))
                .map(str::to_string)
                .collect();
            if last.len() >= n {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        last
    }
}

/// The value of `--append-system-prompt-file` in a recorded launch.
fn context_file(launch: &str) -> Option<PathBuf> {
    let mut words = launch.split(' ');
    words.find(|w| *w == "--append-system-prompt-file")?;
    words.next().map(PathBuf::from)
}

fn project_of(c: &mut Client, uuid: &str) -> (String, String) {
    let (_, snap) = c.hello();
    let s = session_in(&snap, uuid);
    (
        s["projectId"].as_str().unwrap().to_string(),
        s["id"].as_str().unwrap().to_string(),
    )
}

fn file<'a>(got: &'a Value, from: &str) -> &'a Value {
    got["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["from"] == from)
        .unwrap_or_else(|| panic!("{from} missing: {}", got["files"]))
}

fn put(c: &mut Client, pid: &str, kind: &str, title: &str, text: &str) -> Value {
    c.ok(
        "knowledge.put",
        json!({"projectId": pid, "kind": kind, "title": title, "text": text}),
    )
}

#[test]
fn instruction_files_are_listed_and_previewed_inertly_and_items_are_kept_by_shelltown() {
    let b = Bench::new("know-files");
    let repo = b.repo("atlas", "main");
    let outside = b.root.join("outside.md");
    fs::write(&outside, "OUTSIDE SECRET").unwrap();
    fs::write(
        repo.join("CLAUDE.md"),
        format!("Rules.\n@docs/style.md @../outside.md @gone.md\ntoken = \"{SECRET}\"\n\u{1b}]52;c;QUJD\u{7}\u{202e}evil\n"),
    )
    .unwrap();
    fs::write(repo.join("AGENTS.md"), "Codex rules.").unwrap();
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("docs/style.md"), "style").unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("CLAUDE.local.md")).unwrap();
    fs::write(b.claude.join("CLAUDE.md"), "my own rules").unwrap();
    fs::create_dir_all(b.home.join(".codex")).unwrap();
    fs::write(b.home.join(".codex/AGENTS.md"), "my codex rules").unwrap();
    let p1 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &repo, "idle", &[]);
    let before = tree(&repo);
    let claude_before = tree(&b.claude);

    let mut e = b.start(&[]);
    let mut c = e.client();
    let (pid, sid) = project_of(&mut c, UUID_A);

    let got = c.ok("knowledge.get", json!({"projectId": pid}));
    assert_eq!(got["items"], json!([]));
    assert_eq!(got["rev"], 0);
    assert_eq!(got["repoState"]["state"], "unreviewed");
    // The repository is not approved: Claude Code would read its CLAUDE.md, sessions Shelltown starts do not.
    let claude = file(&got, "CLAUDE.md");
    assert_eq!(claude["state"], "needs_approval");
    assert_eq!(claude["scope"], "project");
    assert_eq!(claude["agents"], json!(["claude"]));
    assert_eq!(file(&got, "AGENTS.md")["state"], "read");
    assert_eq!(file(&got, "AGENTS.md")["agents"], json!(["codex"]));
    assert_eq!(file(&got, "docs/style.md")["scope"], "import");
    assert_eq!(file(&got, "docs/style.md")["importedBy"], "CLAUDE.md");
    assert_eq!(file(&got, "gone.md")["state"], "missing");
    assert_eq!(file(&got, "CLAUDE.local.md")["state"], "link_refused");
    assert_eq!(file(&got, "CLAUDE.local.md")["previewable"], false);
    let outside_import = got["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "outside.md")
        .unwrap();
    assert_eq!(outside_import["state"], "outside");
    assert_eq!(file(&got, ".claude/CLAUDE.md")["scope"], "user");
    assert_eq!(file(&got, ".codex/AGENTS.md")["agents"], json!(["codex"]));
    let sessions = got["sessions"].as_array().unwrap();
    assert!(
        sessions
            .iter()
            .any(|s| s["sessionId"] == sid.as_str() && s["status"] == "not_driven"),
        "a session Shelltown did not start cannot be given anything: {sessions:?}"
    );

    // Previewed as inert text: controls and bidirectional marks gone, secrets masked, no path.
    let shown = c.ok(
        "knowledge.file",
        json!({"projectId": pid, "fileId": claude["id"]}),
    );
    let text = shown["text"].as_str().unwrap();
    assert!(text.contains("Rules."));
    assert!(!text.contains('\u{1b}') && !text.contains('\u{202e}') && !text.contains(SECRET));
    assert!(shown["redactions"].as_u64().unwrap() >= 1);
    assert_eq!(shown["file"]["state"], "needs_approval");
    // The link, the import that leaves the project and the missing one cannot be previewed, and the client cannot ask for a path.
    for f in ["CLAUDE.local.md", "gone.md"] {
        assert_eq!(
            c.error_code(
                "knowledge.file",
                json!({"projectId": pid, "fileId": file(&got, f)["id"]})
            ),
            "not_found"
        );
    }
    assert_eq!(
        c.error_code(
            "knowledge.file",
            json!({"projectId": pid, "fileId": outside_import["id"]})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "knowledge.file",
            json!({"projectId": pid, "fileId": "kfl_0000000000000000"})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "knowledge.file",
            json!({"projectId": pid, "fileId": "/etc/passwd"})
        ),
        "not_found",
        "an id is looked up, a path is never opened"
    );
    for answer in [&got, &shown] {
        let all = answer.to_string();
        assert!(
            !all.contains("OUTSIDE SECRET") && !all.contains(SECRET),
            "{all}"
        );
        assert!(!all.contains(b.root.to_str().unwrap()), "{all}");
    }

    // The person's items: created, ordered (instructions first), masked, bounded.
    let a = put(
        &mut c,
        &pid,
        "reference",
        "Launch checklist",
        "1. Freeze.\n2. Ship.",
    );
    assert_eq!(a["rev"], 1);
    let i = put(
        &mut c,
        &pid,
        "instructions",
        "House style",
        &format!("Be brief. key {SECRET}"),
    );
    assert_eq!(i["rev"], 2);
    assert!(i["item"]["redactions"].as_u64().unwrap() >= 1);
    assert!(!i["item"]["text"].as_str().unwrap().contains(SECRET));
    assert_eq!(
        i["item"]["delivery"],
        json!({"claude": "sent", "codex": "sent"})
    );
    let got = c.ok("knowledge.get", json!({"projectId": pid}));
    let titles: Vec<&str> = got["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, vec!["House style", "Launch checklist"]);
    assert_eq!(got["sent"]["claude"]["items"], 2);
    // Only for Claude: Codex no longer gets it, and the panel says "not chosen".
    let ref_id = a["item"]["id"].as_str().unwrap().to_string();
    let changed = c.ok(
        "knowledge.put",
        json!({"projectId": pid, "itemId": ref_id, "agents": "claude"}),
    );
    assert_eq!(
        changed["item"]["delivery"],
        json!({"claude": "sent", "codex": "not_chosen"})
    );
    assert_eq!(
        changed["item"]["text"], "1. Freeze.\n2. Ship.",
        "an absent field stays as it is"
    );
    let ctx_claude = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "claude"}),
    );
    let ctx_codex = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "codex"}),
    );
    assert_eq!(ctx_claude["items"], 2);
    assert_eq!(ctx_claude["delivery"], "launch");
    let text = ctx_claude["text"].as_str().unwrap();
    assert!(
        text.contains("## Instructions: House style")
            && text.contains("## Reference: Launch checklist")
    );
    assert!(text.find("House style").unwrap() < text.find("Launch checklist").unwrap());
    // Codex receives nothing until the person turns its profile on (tests/managed_files.rs): the answer says so.
    assert_eq!(got["codexProfile"]["state"], "off");
    assert_eq!(
        (
            ctx_codex["items"].as_u64(),
            ctx_codex["text"].as_str(),
            ctx_codex["delivery"].as_str()
        ),
        (Some(0), Some(""), Some("none"))
    );
    // Switched off: kept, sent to nobody.
    let off = c.ok(
        "knowledge.put",
        json!({"projectId": pid, "itemId": ref_id, "enabled": false}),
    );
    assert_eq!(
        off["item"]["delivery"],
        json!({"claude": "off", "codex": "off"})
    );
    assert_eq!(
        c.ok(
            "knowledge.context",
            json!({"projectId": pid, "agent": "claude"})
        )["items"],
        1
    );

    // Limits and refusals.
    assert_eq!(
        c.error_code("knowledge.put", json!({"projectId": pid, "kind": "reference", "title": "Big", "text": "x".repeat(33 * 1024)})),
        "too_large"
    );
    assert_eq!(
        c.error_code(
            "knowledge.put",
            json!({"projectId": pid, "kind": "reference", "title": "  ", "text": "x"})
        ),
        "bad_request"
    );
    assert_eq!(
        c.error_code(
            "knowledge.put",
            json!({"projectId": pid, "title": "No kind", "text": "x"})
        ),
        "bad_request"
    );
    assert_eq!(
        c.error_code(
            "knowledge.put",
            json!({"projectId": pid, "itemId": "knw_missing", "title": "x"})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "knowledge.put",
            json!({"projectId": "prj_unknown", "kind": "reference", "title": "x", "text": "x"})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code("knowledge.get", json!({"projectId": "prj_unknown"})),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "knowledge.delete",
            json!({"projectId": pid, "itemId": "knw_missing"})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code("knowledge.get", json!({"projectId": 3})),
        "bad_request"
    );
    for n in 0..14 {
        put(&mut c, &pid, "reference", &format!("Doc {n}"), "text");
    }
    assert_eq!(
        c.error_code(
            "knowledge.put",
            json!({"projectId": pid, "kind": "reference", "title": "One too many", "text": "x"})
        ),
        "too_large",
        "16 items per project"
    );
    // It lives in Shelltown's database: another engine on the same data folder finds it; nothing in the repository or Claude's folders.
    drop(c);
    let _ = e.term();
    assert_eq!(e.wait_exit(Duration::from_secs(5)), Some(0));
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (pid, _) = project_of(&mut c, UUID_A);
    let got = c.ok("knowledge.get", json!({"projectId": pid}));
    assert_eq!(got["items"].as_array().unwrap().len(), 16);
    assert!(got["rev"].as_u64().unwrap() >= 16);
    let del = c.ok(
        "knowledge.delete",
        json!({"projectId": pid, "itemId": ref_id}),
    );
    assert!(del["rev"].as_u64().unwrap() > got["rev"].as_u64().unwrap());
    assert_eq!(tree(&repo), before, "nothing was written in the repository");
    assert_eq!(
        tree(&b.claude),
        claude_before,
        "nothing was written in Claude's folder"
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
fn a_document_over_the_budget_is_left_out_whole_and_said() {
    let b = Bench::new("know-budget");
    let repo = b.repo("budget", "main");
    let p1 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (pid, _) = project_of(&mut c, UUID_A);
    let big = "word ".repeat(6_000);
    for n in 0..4 {
        put(&mut c, &pid, "reference", &format!("Big {n}"), &big);
    }
    let got = c.ok("knowledge.get", json!({"projectId": pid}));
    let delivery: Vec<&str> = got["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["delivery"]["claude"].as_str().unwrap())
        .collect();
    assert_eq!(delivery, vec!["sent", "sent", "sent", "too_large"], "{got}");
    assert!(
        got["sent"]["claude"]["bytes"].as_u64().unwrap()
            <= got["limits"]["maxTotalBytes"].as_u64().unwrap()
    );
    let ctx = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "claude"}),
    );
    assert_eq!(ctx["leftOut"], 1);
    assert!(!ctx["text"].as_str().unwrap().contains("Big 3"));
}

#[test]
fn new_and_resumed_sessions_receive_the_notes_and_the_panel_says_which_version() {
    let b = Bench::new("know-launch");
    let repo = b.repo("atlas", "main");
    // The repository's own instruction file must never end up in what a session receives.
    fs::write(repo.join("CLAUDE.md"), "REPO-ONLY-INSTRUCTION").unwrap();
    let fake = fake_claude(&b);
    let p1 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (pid, _) = project_of(&mut c, UUID_A);

    // Nothing chosen yet: nothing is added to the command line.
    let s0 = c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "know-create-0", "prompt": "hello"}),
    );
    let sid0 = s0["session"]["id"].as_str().unwrap().to_string();
    let l = fake.launches(1);
    assert!(!l[0].contains("--append-system-prompt"), "{}", l[0]);

    put(
        &mut c,
        &pid,
        "instructions",
        "House style",
        "Answer in French.",
    );
    put(
        &mut c,
        &pid,
        "reference",
        "Checklist",
        "Freeze the schema first.",
    );
    let s1 = c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "know-create-1", "prompt": "hello"}),
    );
    let sid1 = s1["session"]["id"].as_str().unwrap().to_string();
    let l = fake.launches(2);
    let launch = &l[1];
    assert!(
        !launch.contains("Answer in French"),
        "the text never goes on the command line: {launch}"
    );
    let path = context_file(launch).unwrap_or_else(|| panic!("no context file: {launch}"));
    assert!(
        path.starts_with(&b.data),
        "the file is in Shelltown's own data folder: {path:?}"
    );
    let sent = fs::read_to_string(&path).unwrap();
    assert!(
        sent.contains("Answer in French.") && sent.contains("Freeze the schema first."),
        "{sent}"
    );
    assert!(
        !sent.contains("REPO-ONLY-INSTRUCTION"),
        "a repository's file is never injected: {sent}"
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // Written once per version: a second session at the same version points at the same file.
    c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "know-create-1b", "prompt": "hello"}),
    );
    let l = fake.launches(3);
    assert_eq!(context_file(&l[2]).as_ref(), Some(&path));
    // Exactly what `knowledge.context` showed.
    let shown = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "claude"}),
    );
    assert_eq!(shown["text"], sent.as_str());
    // The size the panel shows is the size of that text, framing included.
    assert_eq!(shown["bytes"].as_u64().unwrap(), sent.len() as u64);
    assert_eq!(
        c.ok("knowledge.get", json!({"projectId": pid}))["sent"]["claude"]["bytes"],
        shown["bytes"]
    );

    let status = |c: &mut Client, sid: &str| -> Value {
        let got = c.ok("knowledge.get", json!({"projectId": pid}));
        got["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["sessionId"] == sid)
            .unwrap_or_else(|| panic!("{sid} missing: {got}"))
            .clone()
    };
    assert_eq!(status(&mut c, &sid1)["status"], "current");
    assert_eq!(
        status(&mut c, &sid0)["status"],
        "none",
        "started before there was anything to send"
    );

    // A change applies to what starts afterwards: the first one keeps what it got, and the panel says so.
    let rev_before = c.ok("knowledge.get", json!({"projectId": pid}))["rev"]
        .as_u64()
        .unwrap();
    put(
        &mut c,
        &pid,
        "reference",
        "Pricing",
        "New plans from March.",
    );
    assert_eq!(status(&mut c, &sid1)["status"], "older");
    assert_eq!(status(&mut c, &sid1)["rev"], rev_before);
    let s2 = c.ok(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "know-create-2", "prompt": "hello"}),
    );
    let sid2 = s2["session"]["id"].as_str().unwrap().to_string();
    let l = fake.launches(4);
    let path2 = context_file(&l[3]).unwrap();
    assert!(fs::read_to_string(&path2)
        .unwrap()
        .contains("New plans from March."));
    assert_ne!(path, path2);
    assert_eq!(status(&mut c, &sid2)["status"], "current");
    assert_eq!(status(&mut c, &sid1)["status"], "older");

    // Resumed by Shelltown, a session gets the notes as they are now.
    // The fake process has exited: the session can be resumed once the engine has noticed.
    let mut resumed = Value::Null;
    for _ in 0..100 {
        resumed = c.request(
            "session.resume",
            json!({"sessionId": sid1, "idempotencyKey": "know-resume-1"}),
        );
        if resumed["ok"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(resumed["ok"], true, "{resumed}");
    // The fake `claude` never writes a transcript: the conversation never got a message, so it starts again under its own
    // identifier (`--session-id`) rather than `--resume` (which would end at once), with the notes as they are now.
    let l = fake.launches(5);
    let again = l
        .get(4)
        .unwrap_or_else(|| panic!("no resume launch: {l:?}"));
    let path3 = context_file(again).unwrap();
    assert!(fs::read_to_string(&path3)
        .unwrap()
        .contains("New plans from March."));
    assert_eq!(status(&mut c, &sid1)["status"], "current");

    // A discussion belongs to no project: it receives nothing.
    let d = c.ok(
        "session.create",
        json!({"source": "discussion", "idempotencyKey": "know-create-3", "prompt": "hello"}),
    );
    assert!(d["session"]["id"].is_string());
    let l = fake.launches(6);
    assert!(
        !l.last().unwrap().contains("--append-system-prompt"),
        "{}",
        l.last().unwrap()
    );
    // No secret and no absolute path in what the panel reads.
    let got = c.ok("knowledge.get", json!({"projectId": pid}));
    assert!(!got.to_string().contains(b.data.to_str().unwrap()));
}

#[test]
fn the_demo_project_has_invented_notes_that_never_touch_the_database() {
    let b = Bench::new("know-demo");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    c.ok(
        "demo.start",
        json!({"scenario": "load-100-30", "seed": 42, "speed": 0.0}),
    );
    let pid = c.ok("memory.summary", json!({}))["projects"][0]["projectId"]
        .as_str()
        .expect("a demo project")
        .to_string();
    let got = c.ok("knowledge.get", json!({"projectId": pid}));
    let states: Vec<&str> = got["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["state"].as_str().unwrap())
        .collect();
    for s in [
        "read",
        "on_demand",
        "needs_approval",
        "missing",
        "too_large",
        "outside",
        "link_refused",
    ] {
        assert!(states.contains(&s), "{s} missing in {states:?}");
    }
    assert!(got["items"].as_array().unwrap().len() >= 3);
    let some = got["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["previewable"] == true)
        .unwrap()
        .clone();
    let shown = c.ok(
        "knowledge.file",
        json!({"projectId": pid, "fileId": some["id"]}),
    );
    assert!(shown["text"].as_str().unwrap().contains("invented"));
    // Edited in memory for the length of the demo.
    let added = put(&mut c, &pid, "instructions", "Demo note", "Only here.");
    assert!(added["rev"].as_u64().unwrap() > got["rev"].as_u64().unwrap());
    // Its Codex profile is in memory too: an older copy to start with, switched without a gesture, never a file.
    assert_eq!(got["codexProfile"]["state"], "older", "{got}");
    let older = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "codex"}),
    );
    assert_eq!(older["delivery"], "profile");
    assert!(older["text"].as_str().unwrap().contains("House rules"));
    assert!(!older["text"].as_str().unwrap().contains("Launch checklist"));
    let on = c.ok(
        "knowledge.codexProfile",
        json!({"projectId": pid, "enabled": true}),
    );
    assert_eq!(
        (on["status"].as_str(), on["codexProfile"]["state"].as_str()),
        (Some("applied"), Some("current"))
    );
    assert!(c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "codex"})
    )["text"]
        .as_str()
        .unwrap()
        .contains("Only here."));
    let off = c.ok(
        "knowledge.codexProfile",
        json!({"projectId": pid, "enabled": false}),
    );
    assert_eq!(off["codexProfile"]["state"], "off");
    let none = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "codex"}),
    );
    assert_eq!(
        (none["delivery"].as_str(), none["items"].as_u64()),
        (Some("none"), Some(0))
    );
    assert_eq!(
        c.ok("knowledge.get", json!({"projectId": pid}))["sent"]["codex"]["items"],
        0
    );
    c.ok("demo.stop", json!({}));
    drop(c);
    let _ = e.term();
    e.wait_exit(Duration::from_secs(5));
    assert!(
        !tree(&b.data).iter().any(|f| f.starts_with("knowledge")),
        "{:?}",
        tree(&b.data)
    );
    assert!(
        !b.home.join(".codex").exists() || tree(&b.home.join(".codex")).is_empty(),
        "nothing written in the Codex folder: {:?}",
        tree(&b.home.join(".codex"))
    );
}

#[test]
fn opting_out_is_per_conversation_and_survives_resume_and_restart() {
    let b = Bench::new("know-optout");
    let repo = b.repo("atlas", "main");
    let fake = fake_claude(&b);
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    let (pid, _) = project_of(&mut c, UUID_A);
    put(
        &mut c,
        &pid,
        "instructions",
        "Rules",
        "Distinct project note.",
    );
    let r=c.ok("session.create",json!({"source":"claude-spawned","projectId":pid,"idempotencyKey":"opt-out-test-1","includeProjectNotes":false}));
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    assert!(!fake.launches(1)[0].contains("--append-system-prompt-file"));
    let status = |c: &mut Client| {
        let r = c.ok("knowledge.get", json!({"projectId":pid}));
        r["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["sessionId"] == sid)
            .unwrap()
            .clone()
    };
    assert_eq!(status(&mut c)["status"], "opted_out");
    drop(e);
    let mut e = b.start(&fake.args());
    let mut c = e.client();
    c.hello();
    assert_eq!(status(&mut c)["status"], "opted_out");
    let mut resumed = Value::Null;
    for _ in 0..100 {
        resumed = c.request(
            "session.resume",
            json!({"sessionId":sid,"idempotencyKey":"opt-out-resume-1"}),
        );
        if resumed["ok"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(resumed["ok"], true, "{resumed}");
    assert!(!fake
        .launches(2)
        .last()
        .unwrap()
        .contains("--append-system-prompt-file"));
    assert_eq!(status(&mut c)["status"], "opted_out");
}
