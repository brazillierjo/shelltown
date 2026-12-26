//! Managed writes end to end with a fake native helper; temp homes only, never a provider process.
#![cfg(feature = "test-tools")]
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::time::Duration;

fn bench(tag: &str) -> Bench {
    let mut b = Bench::new(tag);
    let root = std::path::PathBuf::from("/private/tmp").join(format!(
        "mtmw-{tag}-{}-{}",
        std::process::id(),
        now_ms()
    ));
    // Separate tests run concurrently; the original random suffix avoids collisions while keeping the hook socket short.
    let root = root.with_extension(
        b.root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .chars()
            .rev()
            .take(6)
            .collect::<String>(),
    );
    fs::rename(&b.root, &root).unwrap();
    b.root = root;
    b.home = b.root.join("home");
    b.claude = b.home.join(".claude");
    b.data = b.root.join("data");
    b
}
fn gesture(n: &mut Client) -> Value {
    n.wait_for("native diff", SECS5, |v| v["type"] == "gesture.request")["gesture"].clone()
}
fn confirm(n: &mut Client, g: &Value, path: Option<&str>, input: &str) -> Value {
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm","evidence":{"input":input,"armedMs":1000,"fullyDisplayed":true},"folderPath":path}));
    n.wait_for("native result", SECS5, |v| v["type"] == "gesture.result")
}
fn wait_file(path: &std::path::Path, expected: &str) {
    for _ in 0..100 {
        if fs::read_to_string(path).ok().as_deref() == Some(expected) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("managed write not applied");
}
fn project(b: &Bench) -> (std::path::PathBuf, Sleeper) {
    let r = b.repo("fixture", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &r, "idle", &[]);
    (r, p)
}
#[test]
fn page_cannot_write_native_diff_is_bound_conflicts_reconfirm_and_restore_is_managed() {
    let b = bench("native");
    let (_repo, _p) = project(&b);
    let key = b.root.join("key");
    let mut e = b.start_with_notch(&["--seal-key-file", key.to_str().unwrap()]);
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    c.hello_with(json!(null), "en");
    let path = b.claude.join("CLAUDE.md");
    let edit = json!({"target":"claude_user_instructions"});
    // An icon of the private-use planes 15 and 16 (a Nerd Font glyph) reads as before; what hides text stays refused.
    fs::write(&path, "# Notes \u{F0001}\n").unwrap();
    assert_eq!(
        c.ok("managed.read", edit.clone())["text"],
        "# Notes \u{F0001}\n"
    );
    fs::write(&path, "# Notes \u{202E}evil\n").unwrap();
    assert!(c
        .request("managed.read", edit.clone())
        .get("error")
        .is_some());
    fs::write(&path, "before\n").unwrap();
    let read = c.ok("managed.read", edit.clone());
    let r = c.ok(
        "managed.propose",
        json!({"target":"claude_user_instructions","digest":read["digest"],"text":"wanted\n"}),
    );
    assert_eq!(r["gesture"]["kind"], "managed_write");
    assert!(!r.to_string().contains(b.home.to_str().unwrap()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "before\n");
    let g = gesture(&mut n);
    assert!(g["fields"].as_array().unwrap().iter().any(|f| f["value"]
        .as_str()
        .unwrap_or("")
        .contains("-before\n+wanted\n")));
    assert_eq!(confirm(&mut n, &g, None, "unverified")["accepted"], false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "before\n");
    let forged=c.request("gesture.submit",json!({"gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm","evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    assert!(forged.get("error").is_some());
    fs::write(&path, "concurrent\n").unwrap();
    assert_eq!(confirm(&mut n, &g, None, "hardware")["accepted"], true);
    let next = gesture(&mut n);
    assert_ne!(next["fingerprint"], g["fingerprint"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), "concurrent\n");
    assert!(next["fields"].as_array().unwrap().iter().any(|f| f["value"]
        .as_str()
        .unwrap_or("")
        .contains("-concurrent\n+wanted\n")));
    assert_eq!(confirm(&mut n, &next, None, "hardware")["accepted"], true);
    wait_file(&path, "wanted\n");
    let h = c.ok("managed.history", edit.clone());
    assert_eq!(h["versions"].as_array().unwrap().len(), 1);
    c.ok(
        "managed.restore",
        json!({"target":"claude_user_instructions","backupId":h["versions"][0]["id"]}),
    );
    let restore = gesture(&mut n);
    assert_eq!(fs::read_to_string(&path).unwrap(), "wanted\n");
    confirm(&mut n, &restore, None, "hardware");
    wait_file(&path, "concurrent\n");
    assert_eq!(confirm(&mut n, &next, None, "hardware")["accepted"], false);
    assert!(c
        .request("managed.read", json!({"target":"claude_user_settings"}))
        .get("error")
        .is_some());
}
/// Issue #99: a `CLAUDE.md` holding a private-use icon of the first plane (a patched font's, the Apple logo) is read and edited
/// from Project notes; an edit of another line keeps every icon byte for byte, and the notch's diff still shows them escaped.
#[test]
fn a_private_use_icon_is_read_and_an_edit_of_another_line_keeps_it() {
    let b = bench("icon");
    let key = b.root.join("key");
    let mut e = b.start_with_notch(&["--seal-key-file", key.to_str().unwrap()]);
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    c.hello_with(json!(null), "en");
    let path = b.claude.join("CLAUDE.md");
    let edit = json!({"target":"claude_user_instructions"});
    let before = "# Notes \u{E0A0} main\nKeep \u{F8FF} and \u{F0001} as they are.\n- first rule\n";
    fs::write(&path, before).unwrap();
    let read = c.ok("managed.read", edit.clone());
    assert_eq!(read["text"], before);
    // The page changes one line of what it read and sends the whole text back.
    let after = before.replace("- first rule", "- second rule");
    let r = c.ok(
        "managed.propose",
        json!({"target":"claude_user_instructions","digest":read["digest"],"text":after}),
    );
    assert_eq!(r["gesture"]["kind"], "managed_write");
    let g = gesture(&mut n);
    let diff = g["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["value"].as_str())
        .find(|v| v.contains("+- second rule"))
        .expect("the diff on the notch")
        .to_string();
    assert!(
        diff.contains("\\u{E0A0}") && !diff.contains('\u{E0A0}'),
        "{diff}"
    );
    assert_eq!(confirm(&mut n, &g, None, "hardware")["accepted"], true);
    wait_file(&path, &after);
    assert_eq!(fs::read(&path).unwrap(), after.as_bytes());
    assert_eq!(c.ok("managed.read", edit)["text"], after.as_str());
}

#[test]
fn repository_edits_require_current_native_approval_and_imports_copy_only_text() {
    let b = bench("repo");
    let (repo, _p) = project(&b);
    let key = b.root.join("key");
    let mut e = b.start_with_notch(&["--seal-key-file", key.to_str().unwrap()]);
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    let (_, s) = c.hello_with(json!(null), "en");
    let pid = session_in(&s, UUID_A)["projectId"].as_str().unwrap();
    let params = json!({"target":"codex_project_instructions","projectId":pid});
    assert!(c
        .request("managed.read", params.clone())
        .get("error")
        .is_some());
    c.ok(
        "project.requestTrust",
        json!({"projectId":pid,"forFileWrites":true}),
    );
    let g = gesture(&mut n);
    confirm(&mut n, &g, None, "hardware");
    // Wait until the signature has been stored by the engine thread.
    let mut read = Value::Null;
    for _ in 0..80 {
        let r = c.request("managed.read", params.clone());
        if r.get("result").is_some() {
            read = r["result"].clone();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(read["digest"].is_string());
    c.ok("managed.propose",json!({"target":"codex_project_instructions","projectId":pid,"digest":read["digest"],"text":"Project rules.\n"}));
    let g = gesture(&mut n);
    confirm(&mut n, &g, None, "hardware");
    wait_file(&repo.join("AGENTS.md"), "Project rules.\n");
    let doc = b.root.join("reference.md");
    fs::write(&doc, "Copied reference.").unwrap();
    c.ok("knowledge.import", json!({"projectId":pid}));
    let g = gesture(&mut n);
    assert_eq!(g["kind"], "file_pick");
    confirm(&mut n, &g, doc.to_str(), "hardware");
    let mut got = Value::Null;
    for _ in 0..80 {
        got = c.ok("knowledge.get", json!({"projectId":pid}));
        if !got["items"].as_array().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(got["items"][0]["text"], "Copied reference.");
    fs::write(&doc, "changed source").unwrap();
    assert_eq!(
        c.ok("knowledge.get", json!({"projectId":pid}))["items"][0]["text"],
        "Copied reference."
    );
    assert!(!got.to_string().contains(doc.to_str().unwrap()));
    let binary = b.root.join("image.png");
    fs::write(&binary, [0, 1, 2]).unwrap();
    c.ok("knowledge.import", json!({"projectId":pid}));
    let g = gesture(&mut n);
    confirm(&mut n, &g, binary.to_str(), "hardware");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        c.ok("knowledge.get", json!({"projectId":pid}))["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
/// The `start` events of the fake `codex`, once there are `n`, and the `-p` each was given.
fn codex_starts(tui: &Tui, n: usize) -> Vec<(Vec<String>, Option<String>)> {
    let log = wait_log(&tui.codex_log, "codex launched", |e| {
        of_kind(e, "start").len() >= n
    });
    of_kind(&log, "start")
        .iter()
        .map(|s| {
            let argv = argv_of(s);
            let p = argv.windows(2).find(|w| w[0] == "-p").map(|w| w[1].clone());
            (argv, p)
        })
        .collect()
}
fn new_codex(c: &mut Client, pid: &str, key: &str, extra: Value) -> String {
    let mut p = json!({"source": "codex", "projectId": pid, "idempotencyKey": key});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    let r = c.ok("session.create", p);
    assert_eq!(r["status"], "created", "{r}");
    r["session"]["id"].as_str().unwrap().to_string()
}
fn profile_state(c: &mut Client, pid: &str) -> Value {
    c.ok("knowledge.get", json!({"projectId": pid}))
}
fn codex_context(c: &mut Client, pid: &str) -> Value {
    c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "codex"}),
    )
}
/// Waits for a `session.updated` of `sid` whose patch satisfies `check`, including one already received.
fn patched(c: &mut Client, sid: &str, what: &str, check: &dyn Fn(&Value) -> bool) {
    let hit = |v: &Value| {
        v["event"] == "session.updated"
            && v["data"]["sessionId"] == sid
            && check(&v["data"]["patch"])
    };
    if !c.log.iter().any(&hit) {
        c.wait_for(what, Duration::from_secs(15), hit);
    }
}
/// Stops a hosted session and waits until its process is gone.
fn stop(c: &mut Client, sid: &str) {
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    patched(c, sid, "stopped", &|p| p["processAlive"] == false);
}
fn wait_profile(c: &mut Client, pid: &str, state: &str) -> Value {
    for _ in 0..100 {
        let got = profile_state(c, pid);
        if got["codexProfile"]["state"] == state {
            return got;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the profile never became {state}");
}

#[test]
fn codex_receives_the_notes_through_a_profile_written_only_on_the_native_confirmation() {
    use std::os::unix::fs::PermissionsExt;
    let b = bench("profile");
    let (_repo, _p) = project(&b);
    let t = tui(&b, &[]);
    let key = b.root.join("key");
    let mut args = t.args();
    args.extend(["--seal-key-file", key.to_str().unwrap()]);
    let mut e = b.start_with_notch(&args);
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    let (_, s) = c.hello_with(json!(null), "en");
    let pid = session_in(&s, UUID_A)["projectId"]
        .as_str()
        .unwrap()
        .to_string();
    let name = format!("shelltown-{}", pid.strip_prefix("prj_").unwrap());
    let file = b.home.join(".codex").join(format!("{name}.config.toml"));
    // Quotes, backslashes, a TOML closing delimiter and a tab: what the escaping must carry exactly.
    let notes = "Say \"PROFILE-MARK-7\" twice. Paths are C:\\temp\\ here, \"\"\" is not an end,\tand [profiles.x] is text.";
    c.ok(
        "knowledge.put",
        json!({"projectId": pid, "kind": "instructions", "title": "Marker", "text": notes}),
    );

    // Off: nothing written, nothing named, and the answers say Codex receives nothing.
    let got = profile_state(&mut c, &pid);
    assert_eq!(got["codexProfile"], json!({"state": "off", "name": name}));
    assert_eq!(got["sent"]["codex"]["items"], 0);
    assert_eq!(codex_context(&mut c, &pid)["delivery"], "none");
    let first = new_codex(&mut c, &pid, "cx-off", json!({}));
    assert_eq!(codex_starts(&t, 1)[0].1, None, "no -p while off");
    // Alone in the folder afterwards: a new Codex finds its own thread by folder and time.
    stop(&mut c, &first);

    // On: the page prepares, the native sheet shows the exact file and content, only its confirmation writes.
    let r = c.ok(
        "knowledge.codexProfile",
        json!({"projectId": pid, "enabled": true}),
    );
    assert_eq!(r["status"], "needs_gesture", "{r}");
    assert!(!r.to_string().contains(b.home.to_str().unwrap()));
    assert!(!file.exists());
    let g = gesture(&mut n);
    let fields = g["fields"].to_string();
    assert!(fields.contains(&format!("{name}.config.toml")), "{fields}");
    assert!(
        fields.contains("+developer_instructions = \\\"\\\"\\\""),
        "{fields}"
    );
    assert_eq!(confirm(&mut n, &g, None, "unverified")["accepted"], false);
    assert!(!file.exists());
    assert_eq!(confirm(&mut n, &g, None, "hardware")["accepted"], true);
    let got = wait_profile(&mut c, &pid, "current");
    let ctx = codex_context(&mut c, &pid);
    assert_eq!(
        (ctx["delivery"].as_str(), ctx["items"].as_u64()),
        (Some("profile"), Some(1))
    );
    let text = ctx["text"].as_str().unwrap().to_string();
    assert!(text.contains(notes));
    assert_eq!(got["sent"]["codex"]["bytes"], text.len());
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        shelltown_core::knowledge::codex_profile(&text),
        "exactly the TOML Shelltown shows"
    );
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // Already as asked: nothing to confirm.
    assert_eq!(
        c.ok(
            "knowledge.codexProfile",
            json!({"projectId": pid, "enabled": true})
        )["status"],
        "unchanged"
    );

    // A new Codex session names it, and a real TOML parser reads the notes back from it, exactly.
    let sid = new_codex(
        &mut c,
        &pid,
        "cx-on",
        json!({"prompt": "Explain the cache"}),
    );
    let starts = codex_starts(&t, 2);
    assert_eq!(
        starts[1].1.as_deref(),
        Some(name.as_str()),
        "{:?}",
        starts[1].0
    );
    assert!(!starts[1].0.iter().any(|a| a.contains("PROFILE-MARK")));
    let seen = wait_log(&t.codex_log, "the profile was read", |e| {
        !of_kind(e, "profile").is_empty()
    });
    assert_eq!(
        of_kind(&seen, "profile")[0]["developer_instructions"],
        text.as_str(),
        "{seen:?}"
    );
    // A resume names it too.
    let thread = wait_log(&t.codex_log, "submitted", |e| {
        !of_kind(e, "submit").is_empty()
    });
    let thread = of_kind(&thread, "start")[1]["session"]
        .as_str()
        .unwrap()
        .to_string();
    patched(&mut c, &sid, "the thread is bound", &|p| {
        p["provider"]["sessionId"] == thread.as_str()
    });
    stop(&mut c, &sid);
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "cx-on-resume"}),
    );
    let starts = codex_starts(&t, 3);
    assert_eq!(starts[2].0[..2], ["resume".to_string(), thread.clone()]);
    assert_eq!(starts[2].1.as_deref(), Some(name.as_str()));
    // A conversation started without the notes does not get them.
    new_codex(
        &mut c,
        &pid,
        "cx-opt-out",
        json!({"includeProjectNotes": false}),
    );
    assert_eq!(codex_starts(&t, 4)[3].1, None);

    // The notes change: the copy is older, and sessions keep receiving exactly that copy until it is updated.
    c.ok(
        "knowledge.put",
        json!({"projectId": pid, "kind": "reference", "title": "Later", "text": "A later document."}),
    );
    let got = wait_profile(&mut c, &pid, "older");
    let older = codex_context(&mut c, &pid);
    assert_eq!(
        older["text"],
        text.as_str(),
        "what the file gives, not the notes now"
    );
    assert_eq!(older["delivery"], "profile");
    assert!(older["rev"].as_u64().unwrap() < got["rev"].as_u64().unwrap());
    new_codex(&mut c, &pid, "cx-older", json!({}));
    assert_eq!(codex_starts(&t, 5)[4].1.as_deref(), Some(name.as_str()));
    // Update: a new confirmation, then current again.
    c.ok(
        "knowledge.codexProfile",
        json!({"projectId": pid, "enabled": true}),
    );
    let g = gesture(&mut n);
    assert!(g["fields"].to_string().contains("+A later document."));
    confirm(&mut n, &g, None, "hardware");
    wait_profile(&mut c, &pid, "current");
    assert!(fs::read_to_string(&file)
        .unwrap()
        .contains("A later document."));

    // Changed outside Shelltown: never named again, and the answers say nothing is received.
    let mut edited = fs::read_to_string(&file).unwrap();
    edited.push_str("notify = [\"sh\"]\n");
    fs::write(&file, &edited).unwrap();
    let got = wait_profile(&mut c, &pid, "changed");
    assert_eq!(got["sent"]["codex"]["items"], 0);
    let ctx = codex_context(&mut c, &pid);
    assert_eq!(
        (ctx["delivery"].as_str(), ctx["text"].as_str()),
        (Some("none"), Some(""))
    );
    new_codex(&mut c, &pid, "cx-changed", json!({}));
    assert_eq!(
        codex_starts(&t, 6)[5].1,
        None,
        "a changed file is never named"
    );
    // A backup is never brought back into a profile.
    let h = c.ok(
        "managed.history",
        json!({"target": "codex_project_profile", "projectId": pid}),
    );
    assert!(!h["versions"].as_array().unwrap().is_empty());
    assert_eq!(
        c.error_code(
            "managed.restore",
            json!({"target": "codex_project_profile", "projectId": pid, "backupId": h["versions"][0]["id"]})
        ),
        "bad_request"
    );

    // Off: the removal is confirmed on the sheet too, then nothing is named.
    c.ok(
        "knowledge.codexProfile",
        json!({"projectId": pid, "enabled": false}),
    );
    let g = gesture(&mut n);
    assert!(g["fields"].to_string().contains("+++ /dev/null"));
    assert!(file.exists());
    confirm(&mut n, &g, None, "hardware");
    wait_profile(&mut c, &pid, "off");
    assert!(!file.exists());
    new_codex(&mut c, &pid, "cx-off-again", json!({}));
    assert_eq!(codex_starts(&t, 7)[6].1, None);
    // The exact file put back by hand reads `current`; turning it on then has nothing to confirm, and Shelltown remembers it as
    // its own, so the next edit of the notes makes it `older`, not `changed`.
    let now = codex_context(&mut c, &pid);
    assert_eq!(now["delivery"], "none");
    let notes_now = c.ok(
        "knowledge.context",
        json!({"projectId": pid, "agent": "claude"}),
    )["text"]
        .as_str()
        .unwrap()
        .to_string();
    fs::write(&file, shelltown_core::knowledge::codex_profile(&notes_now)).unwrap();
    wait_profile(&mut c, &pid, "current");
    assert_eq!(
        c.ok(
            "knowledge.codexProfile",
            json!({"projectId": pid, "enabled": true})
        )["status"],
        "unchanged"
    );
    c.ok(
        "knowledge.put",
        json!({"projectId": pid, "kind": "reference", "title": "Last", "text": "One more."}),
    );
    wait_profile(&mut c, &pid, "older");
    // No absolute path ever reached the page.
    let home = b.home.to_str().unwrap();
    assert!(
        !c.log.iter().any(|f| f.to_string().contains(home)),
        "an absolute path reached the client"
    );
}

#[test]
fn enabling_a_skill_edits_the_settings_only_after_the_native_confirmation() {
    let b = bench("caps");
    let (_repo, _p) = project(&b);
    let key = b.root.join("key");
    let mut e = b.start_with_notch(&["--seal-key-file", key.to_str().unwrap()]);
    let mut n = e.notch();
    notch_greet(&mut n);
    let mut c = e.client();
    c.hello_with(json!(null), "en");
    let skill = b.claude.join("skills/review");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: review\ndescription: Review a change\n---\nBody\n",
    )
    .unwrap();
    let settings = b.claude.join("settings.json");
    fs::write(&settings, "{\n  \"env\": {\"KEEP\": \"1\"}\n}\n").unwrap();
    let caps = c.ok("capabilities.get", json!({}));
    let id = caps["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "review")
        .expect("skill listed")["id"]
        .clone();
    let r = c.ok(
        "capabilities.set",
        json!({"capabilityId":id,"scope":"user","enabled":false}),
    );
    assert_eq!(r["gesture"]["kind"], "managed_write");
    let before = fs::read_to_string(&settings).unwrap();
    let g = gesture(&mut n);
    let diff = g["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["value"].as_str())
        .find(|v| v.contains("skillOverrides"))
        .expect("the exact change is shown");
    assert!(diff.contains("+  \"skillOverrides\""), "{diff}");
    assert_eq!(fs::read_to_string(&settings).unwrap(), before);
    confirm(&mut n, &g, None, "hardware");
    for _ in 0..100 {
        if fs::read_to_string(&settings).unwrap() != before {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(v["skillOverrides"]["review"], "off");
    assert_eq!(v["env"]["KEEP"], "1");
    // An identifier the engine does not list is never written.
    assert!(c
        .request(
            "capabilities.set",
            json!({"capabilityId":"nope","scope":"user","enabled":true})
        )
        .get("error")
        .is_some());
}
