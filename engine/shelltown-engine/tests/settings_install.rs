//! Settings › Installation, second batch (issue #29, decision 0019): environment variables, terminal and editor of
//! "Open elsewhere", default values, meeting caps. No real terminal or editor: a fake `open` writes what
//! it receives.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;

const SECRET: &str = "s3cr3t-valeur-d-essai";

fn set_engine(c: &mut Client, values: Value) -> Value {
    c.ok("settings.set", json!({"scope": "engine", "values": values}))
}

#[test]
fn environment_values_never_reach_a_client_and_forbidden_names_are_refused_with_a_reason() {
    let b = Bench::new("reglages-env");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, snapshot) = c.hello();
    // A client cannot write the variables: only `setup.propose` followed by a native gesture does.
    let r = set_engine(
        &mut c,
        json!({"setup.env": [{"name": "MCP_TIMEOUT", "value": SECRET}]}),
    );
    assert_eq!(r["applied"], json!({}));
    assert_eq!(r["rejected"][0]["reason"]["code"], "settings.needs_surface");
    // A forbidden name is refused right away, with a readable reason.
    for name in [
        "ANTHROPIC_API_KEY",
        "CLAUDE_CODE_USE_BEDROCK",
        "DYLD_INSERT_LIBRARIES",
        "NODE_OPTIONS",
        "PATH",
    ] {
        let response = c.request(
            "setup.propose",
            json!({"envSet": [{"name": name, "value": SECRET}]}),
        );
        assert_eq!(response["ok"], false, "{name}");
        assert_eq!(response["error"]["code"], "bad_request", "{name}");
        assert_eq!(
            response["error"]["reason"]["code"], "setup.env_not_allowed",
            "{name}"
        );
        assert!(response["error"]["reason"]["text"].is_string());
        assert!(!response.to_string().contains(SECRET));
    }
    // Nothing sent to a client contains the value or the key.
    let get = c.ok("settings.get", json!({}));
    assert!(get["engine"].get("setup.env").is_none());
    let info = c.ok("setup.get", json!({}));
    assert_eq!(info["setup"]["env"], json!([]));
    assert!(!snapshot.to_string().contains(SECRET));
    assert!(!snapshot["data"]["settings"]["engine"]
        .as_object()
        .unwrap()
        .contains_key("setup.env"));
    assert!(!c.log.iter().any(|f| f.to_string().contains(SECRET)));
}

/// Issue #95: a `claude` that is not the signed program (an npm install is a script) is found, but Shelltown never runs it.
/// Settings says so, with why and what to do; a creation and a resume carry that reason instead of a generic refusal; and a path
/// that goes away is not kept.
#[test]
fn a_claude_that_fails_the_signature_check_is_found_but_never_run_and_every_refusal_says_why() {
    let b = Bench::new("reglages-signature");
    let repo = b.repo("atlas", "main");
    let ran = b.root.join("claude-ran");
    let versions = b.home.join(".local/share/claude/versions");
    fs::create_dir_all(&versions).unwrap();
    let script = versions.join("1.0.0");
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexit 0\n", ran.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir_all(b.home.join(".local/bin")).unwrap();
    let link = b.home.join(".local/bin/claude");
    std::os::unix::fs::symlink(&script, &link).unwrap();
    let mut p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    // No `--claude-bin`: the engine looks where Claude Code installs itself, and checks what it finds.
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let pid = session_in(&snap, UUID_A)["projectId"]
        .as_str()
        .unwrap()
        .to_string();
    // The signature is read off the engine loop at start-up: Settings says found, but not usable, and why.
    let mut claude = Value::Null;
    for _ in 0..100 {
        claude = c.ok("setup.get", json!({}))["setup"]["claude"].clone();
        if claude.get("problem").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(claude["found"], true, "{claude}");
    assert_eq!(
        claude["problem"]["code"], "setup.claude_unsigned",
        "{claude}"
    );
    assert!(claude["problem"]["text"].as_str().unwrap().len() > 40);
    assert!(
        !claude.to_string().contains(".local"),
        "never a path: {claude}"
    );
    // A creation and a resume say the same, never "The source rejected the request".
    for (method, params) in [
        (
            "session.create",
            json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "unsigned-1", "prompt": "Bonjour"}),
        ),
        (
            "session.create",
            json!({"source": "discussion", "agent": "claude", "idempotencyKey": "unsigned-2", "prompt": "Bonjour"}),
        ),
    ] {
        let r = c.request(method, params.clone());
        assert_eq!(r["error"]["code"], "adapter_unavailable", "{params}: {r}");
        assert_eq!(
            r["error"]["reason"]["code"], "setup.claude_unsigned",
            "{params}: {r}"
        );
    }
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = c.request(
        "session.resume",
        json!({"sessionId": id, "idempotencyKey": "unsigned-resume"}),
    );
    assert_eq!(r["error"]["reason"]["code"], "setup.claude_unsigned", "{r}");
    assert!(!ran.exists(), "the unsigned claude was run");
    // Claude Code goes away (an update removed that version): it is looked for again at once, never kept.
    fs::remove_file(&link).unwrap();
    let after = c.ok("setup.get", json!({}))["setup"]["claude"].clone();
    assert!(after.get("problem").is_none(), "{after}");
    assert!(!ran.exists());
    p.kill();
}

#[test]
fn settings_have_documented_defaults_and_reject_values_outside_their_limits() {
    let b = Bench::new("reglages-valeurs");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let get = c.ok("settings.get", json!({}));
    let engine = &get["engine"];
    // Empty setting: the previous behaviour.
    assert_eq!(engine["open.terminal"], "terminal");
    assert_eq!(engine["open.editor"], "");
    assert_eq!(engine["defaults.permissionMode"], "auto");
    assert_eq!(engine["defaults.worktree"], false);
    assert_eq!(engine["meetings.maxAgents"], 4);
    assert_eq!(engine["meetings.maxTurns"], 24);
    assert_eq!(engine["meetings.defaultTurns"], 12);
    assert_eq!(engine["visibility.followDesktop"], true);
    assert_eq!(engine["visibility.terminal"], true);
    assert_eq!(engine["visibility.otherInstance"], false);
    assert_eq!(engine["visibility.tempScripts"], false);
    // Accepted values.
    let ok = set_engine(
        &mut c,
        json!({"open.terminal": "ghostty", "open.editor": "zed", "defaults.permissionMode": "plan", "defaults.worktree": true,
               "meetings.maxAgents": 3, "meetings.maxTurns": 6, "meetings.defaultTurns": 4, "visibility.terminal": false}),
    );
    assert_eq!(ok["rejected"], json!([]), "{ok}");
    // Refused values: a bypassed mode, a free application, a path, a cap above the fixed limits.
    let bad = set_engine(
        &mut c,
        json!({"defaults.permissionMode": "bypassPermissions", "open.terminal": "/Applications/Evil.app",
               "open.editor": "vim", "meetings.maxAgents": 5, "meetings.maxTurns": 25, "meetings.defaultTurns": 0,
               "visibility.terminal": "oui"}),
    );
    assert_eq!(bad["applied"], json!({}));
    assert_eq!(bad["rejected"].as_array().unwrap().len(), 7);
    let again = c.ok("settings.get", json!({}));
    assert_eq!(again["engine"]["defaults.permissionMode"], "plan");
    assert_eq!(again["engine"]["open.terminal"], "ghostty");
    // Settings › Notch › Show the notch on: every screen by default, then one of the four choices, nothing else.
    assert_eq!(get["principal"]["notch.screen"], "all");
    let screen = c.ok(
        "settings.set",
        json!({"scope": "principal", "values": {"notch.screen": "builtin"}}),
    );
    assert_eq!(screen["applied"]["notch.screen"], "builtin", "{screen}");
    let elsewhere = c.ok(
        "settings.set",
        json!({"scope": "principal", "values": {"notch.screen": "elsewhere"}}),
    );
    assert_eq!(
        elsewhere["rejected"][0]["key"], "notch.screen",
        "{elsewhere}"
    );
    assert_eq!(
        c.ok("settings.get", json!({}))["principal"]["notch.screen"],
        "builtin"
    );
}

#[test]
fn meeting_ceilings_chosen_in_settings_lower_the_fixed_limits_and_never_raise_them() {
    let b = Bench::new("reglages-reunion");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let params = |agents: usize, turns: Option<u64>| {
        let mut p = json!({"subject": "Un sujet", "agents": vec![json!({}); agents], "idempotencyKey": "cle-un-12345"});
        if let Some(t) = turns {
            p["maxTurns"] = json!(t);
        }
        p
    };
    // Fixed limits: five agents and 25 turns stay refused, whatever the Settings.
    assert_eq!(
        c.error_code("meeting.create", params(5, None)),
        "bad_request"
    );
    assert_eq!(
        c.error_code("meeting.create", params(2, Some(25))),
        "bad_request"
    );
    set_engine(
        &mut c,
        json!({"meetings.maxAgents": 2, "meetings.maxTurns": 6}),
    );
    assert_eq!(
        c.error_code("meeting.create", params(3, None)),
        "bad_request"
    );
    assert_eq!(
        c.error_code("meeting.create", params(2, Some(7))),
        "bad_request"
    );
}

#[test]
fn the_editor_is_offered_only_when_chosen_installed_and_the_project_is_approved() {
    let b = Bench::new("reglages-editeur");
    let repo = b.repo("atlas", "main");
    let open = b.root.join("fake-open");
    let log = b.root.join("open.log");
    fs::write(
        &open,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    let claude = b.root.join("fake-claude");
    fs::write(&claude, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    let mut p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&[
        "--no-agents-cli",
        "--claude-bin",
        claude.to_str().unwrap(),
        "--open-bin",
        open.to_str().unwrap(),
    ]);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let editors = |c: &mut Client| -> Vec<String> {
        c.ok("session.openOptions", json!({"sessionId": id}))["options"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["target"] == "editor")
            .map(|o| o["way"].as_str().unwrap().to_string())
            .collect()
    };
    // No editor chosen: nothing is offered, and the request is refused.
    assert!(editors(&mut c).is_empty());
    assert_eq!(
        c.request(
            "session.openIn",
            json!({"sessionId": id, "target": "editor", "way": "folder"})
        )["error"]["code"],
        "adapter_unavailable"
    );
    // Chosen but not installed: nothing either (unless this machine has Zed in /Applications).
    set_engine(&mut c, json!({"open.editor": "zed"}));
    if !std::path::Path::new("/Applications/Zed.app").exists() {
        assert!(editors(&mut c).is_empty());
        let info = c.ok("setup.get", json!({}));
        assert!(info["setup"]["editors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "zed" && a["installed"] == false));
    }
    // Installed (in the fake home folder) but the project is not approved: an editor can run the folder's tasks
    // on open. Nothing is offered, the request is refused and nothing is launched.
    fs::create_dir_all(b.home.join("Applications/Zed.app")).unwrap();
    assert!(editors(&mut c).is_empty());
    let r = c.request(
        "session.openIn",
        json!({"sessionId": id, "target": "editor", "way": "folder"}),
    );
    assert_eq!(r["error"]["code"], "capability_denied", "{r}");
    assert_eq!(r["error"]["reason"]["code"], "open.editor_untrusted");
    assert!(!log.exists(), "nothing must open");
    // `folder` exists only for the editor, and the editor has no other way.
    assert_eq!(
        c.request(
            "session.openIn",
            json!({"sessionId": id, "target": "terminal", "way": "folder"})
        )["error"]["code"],
        "bad_request"
    );
    assert_eq!(
        c.request(
            "session.openIn",
            json!({"sessionId": id, "target": "editor", "way": "resume"})
        )["error"]["code"],
        "bad_request"
    );
    p.kill();
}

#[test]
fn the_chosen_terminal_opens_the_resume_file_and_falls_back_to_terminal_when_absent() {
    let b = Bench::new("reglages-terminal");
    let repo = b.repo("boreal", "main");
    let open = b.root.join("fake-open");
    let log = b.root.join("open.log");
    fs::write(
        &open,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    let claude = b.root.join("fake-claude");
    fs::write(&claude, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    let mut p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&[
        "--no-agents-cli",
        "--claude-bin",
        claude.to_str().unwrap(),
        "--open-bin",
        open.to_str().unwrap(),
    ]);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let open_copy = |c: &mut Client| {
        c.request(
            "session.openIn",
            json!({"sessionId": id, "target": "terminal", "way": "copy"}),
        )
    };
    // iTerm chosen but absent: Terminal (unless this machine has iTerm in /Applications).
    set_engine(&mut c, json!({"open.terminal": "iterm"}));
    let absent = !std::path::Path::new("/Applications/iTerm.app").exists();
    assert_eq!(open_copy(&mut c)["ok"], true);
    if absent {
        assert_eq!(
            fs::read_to_string(&log).unwrap().lines().nth(1),
            Some("com.apple.Terminal")
        );
    }
    // iTerm installed (in the fake home folder): iTerm, after the minimum delay between two opens.
    fs::create_dir_all(b.home.join("Applications/iTerm.app")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1_700));
    assert_eq!(open_copy(&mut c)["ok"], true);
    let apps: Vec<String> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .enumerate()
        .filter(|(i, _)| i % 3 == 1)
        .map(|(_, l)| l.to_string())
        .collect();
    assert_eq!(
        apps.last().map(String::as_str),
        Some("com.googlecode.iterm2")
    );
    p.kill();
}
