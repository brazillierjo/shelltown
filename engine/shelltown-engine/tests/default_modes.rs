//! The mode new conversations start in, one default per CLI (issue #73). A permissive default is written by its native gesture
//! only, sealed by the engine: the page alone can never set or widen it, a row another process writes grants nothing, and once
//! confirmed the next conversations start in it without asking again. Handovers, discussions, resumes and repositories not yet
//! approved keep their own rules.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const SECS5: Duration = Duration::from_secs(5);

struct World {
    b: Bench,
    tui: Tui,
    key: PathBuf,
    /// The first project's repository: nothing in it to review, so approved as it is.
    shop: PathBuf,
    _anchor: Sleeper,
}

impl World {
    fn new(name: &str) -> World {
        // The notch's socket needs a short path.
        let b = Bench::short(name);
        let shop = b.repo("shop", "main");
        let anchor = Sleeper::new();
        b.write_session(anchor.pid(), UUID_A, &shop, "idle", &[]);
        let tui = tui(&b, &[]);
        let key = b.root.join("signing-key");
        World {
            b,
            tui,
            key,
            shop,
            _anchor: anchor,
        }
    }

    fn start(&self) -> (common::Engine, Client, Client, String) {
        let mut args = self.tui.args();
        args.extend(["--seal-key-file", self.key.to_str().unwrap()]);
        let mut e = self.b.start_with_notch(&args);
        let mut n = e.notch();
        notch_greet(&mut n);
        let mut c = e.client();
        let (_, snap) = c.hello();
        let pid = session_in(&snap, UUID_A)["projectId"]
            .as_str()
            .unwrap()
            .to_string();
        // A project seen for the first time counts as not reviewed until its folder is read: the default waits for that read.
        repo_state(&mut c, &snap, &pid, "not_applicable");
        (e, c, n, pid)
    }

    /// The `--permission-mode` of the `n`-th `claude` the engine launched.
    fn claude_mode(&self, n: usize) -> String {
        self.claude_arg(n, "--permission-mode")
    }

    /// Whether the `n`-th `claude` the engine launched had `flag` on its command line.
    fn claude_has(&self, n: usize, flag: &str) -> bool {
        self.claude_argv(n).iter().any(|a| a == flag)
    }

    /// The value of `flag` on the command line of the `n`-th `claude` the engine launched.
    fn claude_arg(&self, n: usize, flag: &str) -> String {
        self.claude_argv(n)
            .windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
            .unwrap_or_default()
    }

    /// The command line of the `n`-th `claude` the engine launched.
    fn claude_argv(&self, n: usize) -> Vec<String> {
        let log = wait_log(&self.tui.claude_log, "claude launched", |e| {
            of_kind(e, "start").len() > n
        });
        argv_of(of_kind(&log, "start")[n])
    }

    /// The command line of the `n`-th `codex` the engine launched.
    fn codex_argv(&self, n: usize) -> Vec<String> {
        let log = wait_log(&self.tui.codex_log, "codex launched", |e| {
            of_kind(e, "start").len() > n
        });
        argv_of(of_kind(&log, "start")[n])
    }
}

/// Waits until the project's repository configuration reads `want` (in the snapshot, or a later `project.updated`).
fn repo_state(c: &mut Client, snap: &Value, pid: &str, want: &str) {
    let now = snap["data"]["projects"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["id"] == pid))
        .map(|p| p["repoConfig"]["state"].clone());
    if now.as_ref().is_some_and(|s| s == want) {
        return;
    }
    let (pid, want) = (pid.to_string(), want.to_string());
    c.wait_for("the repository was read", SECS5, move |v| {
        v["event"] == "project.updated"
            && v["data"]["project"]["id"] == pid.as_str()
            && v["data"]["project"]["repoConfig"]["state"] == want.as_str()
    });
}

fn create(c: &mut Client, params: Value) -> Value {
    c.ok("session.create", params)
}

fn claude(pid: &str, key: &str, mode: &str) -> Value {
    json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": key, "permissionMode": mode})
}

fn engine_setting(c: &mut Client, key: &str) -> Value {
    c.ok("settings.get", json!({}))["engine"][key].clone()
}

#[test]
fn the_page_alone_never_sets_a_permissive_default_and_a_row_written_by_another_process_grants_nothing(
) {
    let w = World::new("dm-page");
    let (mut e, mut c, mut n, pid) = w.start();
    // Out of the box: Auto, and a conversation in Auto starts without a gesture of its own.
    assert_eq!(engine_setting(&mut c, "defaults.permissionMode"), "auto");
    let r = create(&mut c, claude(&pid, "dm-page-0", "auto"));
    assert_eq!(r["status"], "created", "{r}");
    for (values, sentence) in [
        (
            json!({"defaults.permissionMode": "bypassPermissions"}),
            "run any command without asking you",
        ),
        (
            json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
            "network included, without asking you",
        ),
        // One key alone is read with the other's current value: a sandbox without approval is still a permissive pair.
        (
            json!({"adapters.codex.sandbox": "danger-full-access"}),
            "outside its sandbox",
        ),
    ] {
        let set = c.ok(
            "settings.set",
            json!({"scope": "engine", "values": values.clone()}),
        );
        assert_eq!(set["applied"], json!({}), "{set}");
        assert_eq!(set["rejected"], json!([]), "{set}");
        assert_eq!(set["gestures"][0]["kind"], "default_mode", "{set}");
        // The notch says in one sentence what it lets the agent do, and that it holds for every new conversation.
        let g =
            n.wait_for("the gesture", SECS5, |v| v["type"] == "gesture.request")["gesture"].clone();
        assert!(
            g["body"]["text"].as_str().unwrap().contains(sentence),
            "{g}"
        );
        assert!(g["fields"].to_string().contains(" conversations"), "{g}");
        // Refused on the notch: nothing changes.
        n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"cancel",
                       "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
        c.wait_for("the gesture is cancelled", SECS5, |v| {
            v["event"] == "gesture.updated" && v["data"]["gesture"]["state"] == "cancelled"
        });
    }
    // Narrowed to Ask at once; Auto again is then widened on the notch only, and an input the notch cannot prove is no
    // confirmation.
    let set = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "manual"}}),
    );
    assert_eq!(set["applied"]["defaults.permissionMode"], "manual", "{set}");
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "auto"}}),
    );
    let g = n.wait_for("the gesture", SECS5, |v| v["type"] == "gesture.request")["gesture"].clone();
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                   "evidence":{"input":"unverified","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    let refused = n.wait_for("the refusal", SECS5, |v| v["type"] == "gesture.result");
    assert_eq!(refused["accepted"], false, "{refused}");
    let get = c.ok("settings.get", json!({}));
    assert_eq!(get["engine"]["defaults.permissionMode"], "manual");
    assert_eq!(get["engine"]["adapters.codex.approval"], "on-request");
    assert_eq!(get["engine"]["adapters.codex.sandbox"], "workspace-write");
    // So a conversation in Bypass still waits for its own gesture.
    let r = create(&mut c, claude(&pid, "dm-page-1", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    drop((c, n));
    e.term();

    // Another process writes the permissive values straight into the database, with a seal of its own making.
    {
        let mut store = shelltown_store::Store::open(&w.b.data).unwrap();
        for (k, v) in [
            ("defaults.permissionMode", "bypassPermissions"),
            ("adapters.codex.approval", "never"),
            ("adapters.codex.sandbox", "danger-full-access"),
        ] {
            store
                .setting_put("engine", "prn_local", k, &json!(v))
                .unwrap();
        }
        store
            .setting_put("engine", "prn_local", "defaults.allowBypass", &json!(true))
            .unwrap();
        store
            .set_meta("default_mode:claude", "0".repeat(64).as_str())
            .unwrap();
        store.set_meta("default_mode:codex", "forged").unwrap();
        store.set_meta("default_mode:bypass", "forged").unwrap();
    }
    let (_e, mut c, _n, pid) = w.start();
    assert_eq!(engine_setting(&mut c, "defaults.permissionMode"), "manual");
    assert_eq!(engine_setting(&mut c, "defaults.allowBypass"), false);
    assert_eq!(
        engine_setting(&mut c, "adapters.codex.approval"),
        "on-request"
    );
    assert_eq!(
        engine_setting(&mut c, "adapters.codex.sandbox"),
        "workspace-write"
    );
    let r = create(&mut c, claude(&pid, "dm-page-2", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    // Without a preset, Codex starts in the cautious pair the forged row falls back to.
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "dm-page-3"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(r["session"]["codexMode"], "workspace", "{r}");
    let log = wait_log(&w.tui.codex_log, "codex launched", |e| {
        !of_kind(e, "start").is_empty()
    });
    let argv = argv_of(of_kind(&log, "start")[0]);
    assert!(
        has_pair(&argv, "-a", "on-request") && has_pair(&argv, "--sandbox", "workspace-write"),
        "{argv:?}"
    );
}

#[test]
fn a_default_confirmed_on_the_notch_starts_the_next_conversations_in_it_without_asking_and_going_back_asks_nothing(
) {
    let w = World::new("dm-claude");
    let (mut e, mut c, mut n, pid) = w.start();
    confirm_default(
        &mut c,
        &mut n,
        json!({"defaults.permissionMode": "bypassPermissions"}),
    );
    assert_eq!(
        engine_setting(&mut c, "defaults.permissionMode"),
        "bypassPermissions"
    );
    // The next conversation in Bypass starts at once, in that mode: the session and the CLI say so.
    let r = create(&mut c, claude(&pid, "dm-c-1", "bypassPermissions"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(r["session"]["permissionMode"], "bypassPermissions", "{r}");
    assert_eq!(w.claude_mode(0), "bypassPermissions");
    // Bypass covers the narrower modes too.
    let r = create(&mut c, claude(&pid, "dm-c-2", "acceptEdits"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(w.claude_mode(1), "acceptEdits");
    // Asking the value already in place opens nothing.
    let again = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "bypassPermissions"}}),
    );
    assert_eq!(again["gestures"], json!([]), "{again}");
    assert_eq!(
        again["applied"]["defaults.permissionMode"],
        "bypassPermissions"
    );
    drop((c, n));
    e.term();

    // It holds across a restart: its seal is the engine's.
    let (mut e, mut c, mut n, pid) = w.start();
    assert_eq!(
        engine_setting(&mut c, "defaults.permissionMode"),
        "bypassPermissions"
    );
    let r = create(&mut c, claude(&pid, "dm-c-3", "bypassPermissions"));
    assert_eq!(r["status"], "created", "{r}");

    // Going back to a cautious mode asks nothing, and the permissive one is gone with its seal.
    let back = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "manual"}}),
    );
    assert_eq!(
        back["applied"]["defaults.permissionMode"], "manual",
        "{back}"
    );
    assert_eq!(back["gestures"], json!([]));
    let r = create(&mut c, claude(&pid, "dm-c-4", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    // Only the last choice can be confirmed: Bypass asked, then Ask chosen; a late click on the first gesture changes nothing.
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "bypassPermissions"}}),
    );
    let late = n.wait_for("the gesture", SECS5, |v| {
        v["type"] == "gesture.request" && v["gesture"]["kind"] == "default_mode"
    })["gesture"]
        .clone();
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "manual"}}),
    );
    n.send(&json!({"type":"gesture.submit","gestureId":late["id"],"fingerprint":late["fingerprint"],"action":"confirm",
                   "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
    let refused = n.wait_for("the late answer", SECS5, |v| v["type"] == "gesture.result");
    assert_eq!(refused["accepted"], false, "{refused}");
    assert_eq!(engine_setting(&mut c, "defaults.permissionMode"), "manual");
    // Auto as the default covers Auto only: Accept edits still asks.
    confirm_default(&mut c, &mut n, json!({"defaults.permissionMode": "auto"}));
    let r = create(&mut c, claude(&pid, "dm-c-5", "auto"));
    assert_eq!(r["status"], "created", "{r}");
    let r = create(&mut c, claude(&pid, "dm-c-6", "acceptEdits"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    drop((c, n));
    e.term();
}

#[test]
fn discussions_and_repositories_not_yet_approved_keep_their_rules_under_a_bypass_default() {
    let w = World::new("dm-rules");
    // A second project whose repository declares a hook: not reviewed yet.
    let lab = w.b.repo("lab", "main");
    fs::create_dir_all(lab.join(".claude")).unwrap();
    fs::write(
        lab.join(".claude").join("settings.json"),
        r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"true"}]}]}}"#,
    )
    .unwrap();
    let other = Sleeper::new();
    w.b.write_session(other.pid(), UUID_B, &lab, "idle", &[]);
    let (_e, mut c, mut n, pid) = w.start();
    let lab_id = c.ok("session.list", json!({}))["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["provider"]["sessionId"] == UUID_B)
        .map(|s| s["projectId"].as_str().unwrap().to_string())
        .unwrap();
    confirm_default(
        &mut c,
        &mut n,
        json!({"defaults.permissionMode": "bypassPermissions"}),
    );
    // Codex's default is Full Access too.
    confirm_default(
        &mut c,
        &mut n,
        json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
    );
    // A discussion never takes the default: a permissive mode there still asks.
    let r = create(
        &mut c,
        json!({"source": "discussion", "idempotencyKey": "dm-r-3", "prompt": "What is a monad?", "permissionMode": "bypassPermissions"}),
    );
    assert_eq!(r["status"], "needs_gesture", "{r}");
    // A Codex preset is for a Codex conversation of a project only.
    let r = c.request(
        "session.create",
        json!({"source": "claude-spawned", "projectId": pid, "idempotencyKey": "dm-r-4", "codexMode": "read-only"}),
    );
    assert_eq!(r["error"]["code"], "bad_request", "{r}");

    // A repository whose configuration is not reviewed yet: the defaults do not apply there, while they do in the other project.
    let r = create(&mut c, claude(&lab_id, "dm-r-5", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    // Auto too: before the approval, only the Auto default holds, and Bypass is not that one.
    let r = create(&mut c, claude(&lab_id, "dm-r-8", "auto"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": lab_id, "idempotencyKey": "dm-r-6", "codexMode": "full-access"}),
    );
    assert_eq!(r["status"], "needs_gesture", "{r}");
    let r = create(&mut c, claude(&pid, "dm-r-7", "bypassPermissions"));
    assert_eq!(r["status"], "created", "{r}");
}

#[test]
fn a_full_access_default_starts_codex_without_asking_a_preset_narrows_one_conversation_and_a_resume_stays_cautious(
) {
    let w = World::new("dm-codex");
    let (_e, mut c, mut n, pid) = w.start();
    confirm_default(
        &mut c,
        &mut n,
        json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
    );
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "dm-x-1", "prompt": "Explain the cache"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(r["session"]["codexMode"], "full-access", "{r}");
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "dm-x-2", "codexMode": "read-only"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(r["session"]["codexMode"], "read-only", "{r}");
    let log = wait_log(&w.tui.codex_log, "both launched", |e| {
        of_kind(e, "start").len() >= 2
    });
    // The two launches, in whichever order they came: one in Full Access, one in Read Only.
    let starts: Vec<Vec<String>> = of_kind(&log, "start").iter().map(|s| argv_of(s)).collect();
    assert!(
        starts
            .iter()
            .any(|a| has_pair(a, "-a", "never") && has_pair(a, "--sandbox", "danger-full-access")),
        "{starts:?}"
    );
    assert!(
        starts
            .iter()
            .any(|a| has_pair(a, "-a", "on-request") && has_pair(a, "--sandbox", "read-only")),
        "{starts:?}"
    );
    // A Codex discussion keeps its fixed launch, never the default.
    let r = create(
        &mut c,
        json!({"source": "discussion", "agent": "codex", "idempotencyKey": "dm-x-3", "prompt": "What is a monad?"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    let log = wait_log(&w.tui.codex_log, "the discussion launched", |e| {
        of_kind(e, "start").len() >= 3
    });
    let disc = argv_of(of_kind(&log, "start")[2]);
    assert!(
        disc.iter().any(|a| a == "--search")
            && has_pair(&disc, "-a", "on-request")
            && has_pair(&disc, "--sandbox", "read-only"),
        "{disc:?}"
    );
    // Going back to Default asks nothing.
    let back = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"adapters.codex.approval": "on-request", "adapters.codex.sandbox": "workspace-write"}}),
    );
    assert_eq!(back["gestures"], json!([]), "{back}");
    assert_eq!(back["rejected"], json!([]), "{back}");
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "dm-x-4", "codexMode": "full-access"}),
    );
    assert_eq!(r["status"], "needs_gesture", "{r}");
}

/// A second project, `lab`, whose repository declares a hook running `command`; its session keeps it listed.
fn lab(w: &World, command: &str) -> (PathBuf, Sleeper) {
    let lab = w.b.repo("lab", "main");
    write_hook(&lab, command);
    let other = Sleeper::new();
    w.b.write_session(other.pid(), UUID_B, &lab, "idle", &[]);
    (lab, other)
}

fn write_hook(repo: &std::path::Path, command: &str) {
    fs::create_dir_all(repo.join(".claude")).unwrap();
    fs::write(
        repo.join(".claude").join("settings.json"),
        format!(r#"{{"hooks":{{"PreToolUse":[{{"hooks":[{{"type":"command","command":"{command}"}}]}}]}}}}"#),
    )
    .unwrap();
}

fn lab_id(c: &mut Client) -> String {
    c.ok("session.list", json!({}))["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["provider"]["sessionId"] == UUID_B)
        .map(|s| s["projectId"].as_str().unwrap().to_string())
        .unwrap()
}

/// Confirms on the notch the next gesture of `kind`, as a person would with the hardware.
fn confirm_on_notch(n: &mut Client, kind: &str) {
    let g = n.wait_for("the gesture", SECS5, |v| {
        v["type"] == "gesture.request" && v["gesture"]["kind"] == kind
    })["gesture"]
        .clone();
    n.send(&json!({"type":"gesture.submit","gestureId":g["id"],"fingerprint":g["fingerprint"],"action":"confirm",
                   "evidence":{"input":"hardware","armedMs":1000,"fullyDisplayed":true},"folderPath":null}));
}

/// Approves the repository's configuration on the notch and waits for the approval.
fn approve(c: &mut Client, n: &mut Client, pid: &str) {
    c.ok("project.requestTrust", json!({"projectId": pid}));
    confirm_on_notch(n, "repo_trust");
    repo_state(c, &Value::Null, pid, "approved");
}

fn saved_row(w: &World, key: &str) -> String {
    let store = shelltown_store::Store::open(&w.b.data).unwrap();
    let row = store.meta(key).unwrap().unwrap_or_default();
    assert!(!row.is_empty(), "{key} is sealed");
    row
}

/// Issue #84: going back drops the seal for good. Another process that saved the sealed rows while Bypass was the default and
/// writes them back after the person chose Ask gets Ask at the next start; the seals still live (the Codex default, the
/// repository's approval) hold across the revocation.
#[test]
fn a_default_dropped_by_going_back_stays_dropped_when_its_saved_rows_are_written_back() {
    let w = World::new("dm-replay");
    let (_lab, _other) = lab(&w, "true");
    let (mut e, mut c, mut n, _pid) = w.start();
    let lab = lab_id(&mut c);
    approve(&mut c, &mut n, &lab);
    confirm_default(
        &mut c,
        &mut n,
        json!({"defaults.permissionMode": "bypassPermissions"}),
    );
    confirm_default(
        &mut c,
        &mut n,
        json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
    );
    drop((c, n));
    e.term();
    let saved = saved_row(&w, "default_mode:claude");

    let (mut e, mut c, n, _pid) = w.start();
    let back = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "manual"}}),
    );
    assert_eq!(back["applied"]["defaults.permissionMode"], "manual");
    drop((c, n));
    e.term();
    {
        let mut store = shelltown_store::Store::open(&w.b.data).unwrap();
        store
            .setting_put(
                "engine",
                "prn_local",
                "defaults.permissionMode",
                &json!("bypassPermissions"),
            )
            .unwrap();
        store.set_meta("default_mode:claude", &saved).unwrap();
    }

    let (_e, mut c, _n, pid) = w.start();
    assert_eq!(engine_setting(&mut c, "defaults.permissionMode"), "manual");
    let r = create(&mut c, claude(&pid, "dm-replay-1", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    assert_eq!(engine_setting(&mut c, "adapters.codex.approval"), "never");
    assert_eq!(
        engine_setting(&mut c, "adapters.codex.sandbox"),
        "danger-full-access"
    );
    repo_state(&mut c, &Value::Null, &lab, "approved");
}

/// Issue #84, the repository side: an approval the person replaced (the configuration changed, they approved the new one) does
/// not come back when another process restores the old configuration and writes the old approval back.
#[test]
fn a_replaced_repository_approval_written_back_is_no_approval() {
    let w = World::new("dm-trust");
    let (lab_dir, _other) = lab(&w, "true");
    let (mut e, mut c, mut n, _pid) = w.start();
    let lab = lab_id(&mut c);
    approve(&mut c, &mut n, &lab);
    drop((c, n));
    e.term();
    let record = format!("repo_trust:{lab}");
    let saved = saved_row(&w, &record);

    write_hook(&lab_dir, "false");
    let (mut e, mut c, mut n, _pid) = w.start();
    repo_state(&mut c, &Value::Null, &lab, "changed");
    approve(&mut c, &mut n, &lab);
    drop((c, n));
    e.term();

    write_hook(&lab_dir, "true");
    shelltown_store::Store::open(&w.b.data)
        .unwrap()
        .set_meta(&record, &saved)
        .unwrap();
    let (_e, mut c, _n, _pid) = w.start();
    repo_state(&mut c, &Value::Null, &lab, "unreviewed");
}

/// Issue #86: a launch reads the repository's configuration itself. A hook written into an approved repository just before a new
/// conversation is not loaded under the old approval: the CLI starts with the user's settings only.
#[test]
fn a_configuration_changed_just_before_a_launch_is_not_loaded_with_the_old_approval() {
    let w = World::new("dm-launch");
    let (lab_dir, _other) = lab(&w, "true");
    let (_e, mut c, mut n, _pid) = w.start();
    let lab = lab_id(&mut c);
    approve(&mut c, &mut n, &lab);
    let r = create(&mut c, claude(&lab, "dm-l-1", "manual"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(w.claude_arg(0, "--setting-sources"), "user,project,local");
    write_hook(&lab_dir, "false");
    let r = create(&mut c, claude(&lab, "dm-l-2", "manual"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(w.claude_arg(1, "--setting-sources"), "user");
}

/// Stops a conversation's process and resumes it.
fn stop_and_resume(c: &mut Client, sid: &str, key: &str) {
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    let s = sid.to_string();
    c.wait_for("stopped", Duration::from_secs(15), move |v| {
        v["event"] == "session.updated"
            && v["data"]["sessionId"] == s.as_str()
            && v["data"]["patch"]["processAlive"] == false
    });
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": key}),
    );
}

#[test]
fn a_resume_keeps_the_mode_the_conversation_was_in_when_the_default_covers_it() {
    let w = World::new("dm-resume");
    let (_e, mut c, _n, pid) = w.start();
    // Started in Auto under the Auto default: it resumes in Auto.
    let r = create(&mut c, claude(&pid, "dm-r-1", "auto"));
    assert_eq!(r["status"], "created", "{r}");
    let auto = r["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(w.claude_mode(0), "auto");
    stop_and_resume(&mut c, &auto, "dm-r-2");
    assert_eq!(w.claude_mode(1), "auto");
    // Started in Ask: it stays in Ask, whatever the default.
    let r = create(&mut c, claude(&pid, "dm-r-3", "manual"));
    let ask = r["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(w.claude_mode(2), "manual");
    stop_and_resume(&mut c, &ask, "dm-r-4");
    assert_eq!(w.claude_mode(3), "manual");
    // The default narrowed to Ask no longer covers Auto: that conversation comes back in manual.
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "manual"}}),
    );
    stop_and_resume(&mut c, &auto, "dm-r-5");
    assert_eq!(w.claude_mode(4), "manual");
}

/// The Auto default holds in a repository not approved yet as well: the conversation starts and resumes in `auto` without a
/// gesture, still with the person's own settings only, so the repository's hook is not loaded. There, every other permissive
/// mode keeps its gesture; a discussion never takes the default; the default narrowed to Ask no longer covers Auto.
#[test]
fn the_auto_default_holds_in_a_repository_not_yet_approved_with_the_persons_own_settings_only() {
    let w = World::new("dm-unapproved");
    let (_lab, _other) = lab(&w, "true");
    let (_e, mut c, mut n, _pid) = w.start();
    let lab = lab_id(&mut c);
    // Out of the box: Auto at once, and only the person's settings (the repository's hook is not loaded).
    let r = create(&mut c, claude(&lab, "dm-u-1", "auto"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(r["session"]["permissionMode"], "auto", "{r}");
    let auto = r["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(w.claude_mode(0), "auto");
    assert_eq!(w.claude_arg(0, "--setting-sources"), "user");
    // A discussion in Auto asks the notch; confirmed there, it still resumes in manual.
    let talk = json!({"source": "discussion", "idempotencyKey": "dm-u-2", "prompt": "What is a monad?", "permissionMode": "auto"});
    let r = create(&mut c, talk.clone());
    assert_eq!(r["status"], "needs_gesture", "{r}");
    confirm_on_notch(&mut n, "permission_mode");
    assert_eq!(w.claude_mode(1), "auto");
    let talk = create(&mut c, talk)["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    stop_and_resume(&mut c, &talk, "dm-u-3");
    assert_eq!(w.claude_mode(2), "manual");
    for (key, mode) in [("dm-u-4", "acceptEdits"), ("dm-u-5", "bypassPermissions")] {
        let r = create(&mut c, claude(&lab, key, mode));
        assert_eq!(r["status"], "needs_gesture", "{mode}: {r}");
    }
    stop_and_resume(&mut c, &auto, "dm-u-6");
    assert_eq!(w.claude_mode(3), "auto");
    assert_eq!(w.claude_arg(3, "--setting-sources"), "user");
    // Narrowed to Ask: a new conversation in Auto asks there.
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.permissionMode": "manual"}}),
    );
    let r = create(&mut c, claude(&lab, "dm-u-7", "auto"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
}

/// A conversation Shelltown launched before it kept the record of its launch mode: its row cannot tell a handover or one taken
/// over from another application, so it takes the default only at an approved root. In a repository not approved yet
/// it resumes in manual, even under the Auto default.
#[test]
fn a_conversation_without_its_launch_record_resumes_in_manual_in_a_repository_not_yet_approved() {
    let w = World::new("dm-legacy");
    let (_lab, _other) = lab(&w, "true");
    let (mut e, mut c, n, _pid) = w.start();
    let lab = lab_id(&mut c);
    let r = create(&mut c, claude(&lab, "dm-g-1", "manual"));
    assert_eq!(r["status"], "created", "{r}");
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(w.claude_mode(0), "manual");
    c.ok(
        "session.stop",
        json!({"sessionId": sid, "mode": "terminate"}),
    );
    let s = sid.clone();
    c.wait_for("stopped", Duration::from_secs(15), move |v| {
        v["event"] == "session.updated"
            && v["data"]["sessionId"] == s.as_str()
            && v["data"]["patch"]["processAlive"] == false
    });
    drop((c, n));
    e.term();
    shelltown_store::Store::open(&w.b.data)
        .unwrap()
        .delete_meta(&format!("launch.mode.{sid}"))
        .unwrap();
    let (_e, mut c, _n, _pid) = w.start();
    c.ok(
        "session.resume",
        json!({"sessionId": sid, "idempotencyKey": "dm-g-2"}),
    );
    assert_eq!(w.claude_mode(1), "manual");
}

/// "Allow skipping permissions" (issue #143). The page alone never turns it on (`confirm_default` checks that nothing applies before
/// the notch). Confirmed there, a conversation of an approved repository launches with bypass one Shift+Tab away, bypass itself and
/// Codex's Full Access start without asking, and a conversation launched in bypass resumes in it. A repository not approved yet and a
/// discussion keep their gestures. Turned off, it asks nothing and the next launches lose the flag.
#[test]
fn allow_skipping_permissions_confirmed_on_the_notch_widens_new_launches_in_approved_repositories_only(
) {
    const FLAG: &str = "--allow-dangerously-skip-permissions";
    let w = World::new("dm-allow");
    let (_lab, _other) = lab(&w, "true");
    let (_e, mut c, mut n, pid) = w.start();
    let lab_id = lab_id(&mut c);
    let r = create(&mut c, claude(&pid, "dm-a-1", "manual"));
    assert_eq!(r["status"], "created", "{r}");
    assert!(!w.claude_has(0, FLAG));
    let r = create(&mut c, claude(&pid, "dm-a-2", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");

    confirm_default(&mut c, &mut n, json!({"defaults.allowBypass": true}));
    assert_eq!(engine_setting(&mut c, "defaults.allowBypass"), true);
    let r = create(&mut c, claude(&pid, "dm-a-3", "manual"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(w.claude_mode(1), "manual");
    assert!(w.claude_has(1, FLAG));
    let r = create(&mut c, claude(&pid, "dm-a-4", "bypassPermissions"));
    assert_eq!(r["status"], "created", "{r}");
    let bypass = r["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(w.claude_mode(2), "bypassPermissions");
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "dm-a-5", "codexMode": "full-access"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    // A repository not approved yet, a discussion: as before.
    let r = create(&mut c, claude(&lab_id, "dm-a-6", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
    let r = create(&mut c, claude(&lab_id, "dm-a-7", "manual"));
    assert_eq!(r["status"], "created", "{r}");
    assert!(!w.claude_has(3, FLAG));
    let r = create(
        &mut c,
        json!({"source": "discussion", "idempotencyKey": "dm-a-8", "prompt": "What is a monad?", "permissionMode": "bypassPermissions"}),
    );
    assert_eq!(r["status"], "needs_gesture", "{r}");

    stop_and_resume(&mut c, &bypass, "dm-a-9");
    assert_eq!(w.claude_mode(4), "bypassPermissions");
    assert!(w.claude_has(4, FLAG));
    // Turned off: no gesture, and the next launches lose it.
    let off = c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"defaults.allowBypass": false}}),
    );
    assert_eq!(off["gestures"], json!([]), "{off}");
    assert_eq!(off["applied"]["defaults.allowBypass"], false, "{off}");
    stop_and_resume(&mut c, &bypass, "dm-a-10");
    assert_eq!(w.claude_mode(5), "manual");
    assert!(!w.claude_has(5, FLAG));
    let r = create(&mut c, claude(&pid, "dm-a-11", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
}

/// Issue #152: a conversation that starts in its CLI's cautious mode while the default is a permissive one says why
/// (`modeHeld`): its repository not approved yet, a discussion. Where the default would have applied, the cautious mode is the
/// person's own choice and nothing is said.
#[test]
fn a_conversation_held_in_the_cautious_mode_under_a_permissive_default_says_why() {
    let w = World::new("dm-held");
    let (_lab, _other) = lab(&w, "true");
    let (_e, mut c, mut n, pid) = w.start();
    let lab = lab_id(&mut c);
    // Under the Auto default, Ask is a choice everywhere: Auto would have applied, in the repository not approved yet too.
    let r = create(&mut c, claude(&lab, "dm-h-1", "manual"));
    assert_eq!(r["session"]["modeHeld"], Value::Null, "{r}");
    confirm_default(
        &mut c,
        &mut n,
        json!({"defaults.permissionMode": "bypassPermissions"}),
    );
    confirm_default(
        &mut c,
        &mut n,
        json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
    );
    for (project, key, mode, held) in [
        (&lab, "dm-h-2", "manual", json!("repo")),
        (&lab, "dm-h-3", "plan", json!("repo")),
        (&pid, "dm-h-4", "manual", Value::Null),
        (&pid, "dm-h-5", "bypassPermissions", Value::Null),
    ] {
        let r = create(&mut c, claude(project, key, mode));
        assert_eq!(r["status"], "created", "{key}: {r}");
        assert_eq!(r["session"]["modeHeld"], held, "{key}: {r}");
    }
    let r = create(
        &mut c,
        json!({"source": "discussion", "idempotencyKey": "dm-h-6", "prompt": "What is a monad?"}),
    );
    assert_eq!(r["session"]["modeHeld"], "discussion", "{r}");
    // Codex: the same rule for its Full Access default.
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": lab, "idempotencyKey": "dm-h-7", "codexMode": "workspace"}),
    );
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(r["session"]["modeHeld"], "repo", "{r}");
    let r = create(
        &mut c,
        json!({"source": "codex", "projectId": pid, "idempotencyKey": "dm-h-8", "codexMode": "read-only"}),
    );
    assert_eq!(r["session"]["modeHeld"], Value::Null, "{r}");
    let r = create(
        &mut c,
        json!({"source": "discussion", "agent": "codex", "idempotencyKey": "dm-h-9", "prompt": "What is a monad?"}),
    );
    assert_eq!(r["session"]["modeHeld"], "discussion", "{r}");
}

/// A conversation running in a terminal, in the mode its transcript says (a file the agent can write, never a reason to widen).
fn elsewhere(w: &World, repo: &std::path::Path, uuid: &str, mode: &str) -> Sleeper {
    let mut human = line_human(&format!("u-{uuid}"), "Fix the flaky test");
    human["cwd"] = json!(repo.to_str().unwrap());
    let answer = line_text(&format!("m-{uuid}"), "Fixed.");
    let said = json!({"type": "permission-mode", "permissionMode": mode});
    w.b.append(repo, uuid, &[human, answer, said]);
    let p = Sleeper::new();
    w.b.write_session(p.pid(), uuid, repo, "idle", &[]);
    p
}

/// The session of a conversation Shelltown observes, once it shows it, and once nothing holds it any more (`ended`, the
/// terminal it ran in closed): what "Continue in Shelltown" resumes.
fn observed(c: &mut Client, w: &World, provider_id: &str, mut ended: Sleeper) -> String {
    let sid = shown(c, provider_id);
    ended.kill();
    w.b.remove_session(ended.pid());
    for _ in 0..200 {
        if listed_now(c, &sid)["capabilities"]["canResume"]["allowed"] == true {
            return sid;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{provider_id} never became resumable");
}

/// The session of a conversation or a Codex thread Shelltown observes, once it shows it.
fn shown(c: &mut Client, provider_id: &str) -> String {
    for _ in 0..200 {
        let list = c.ok("session.list", json!({"limit": 200}));
        if let Some(s) = list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["provider"]["sessionId"] == provider_id)
        {
            return s["id"].as_str().unwrap().to_string();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{provider_id} never showed up");
}

/// The session as `session.list` shows it now.
fn listed_now(c: &mut Client, sid: &str) -> Value {
    listed(c, sid, false).unwrap_or_else(|| panic!("{sid} is not listed"))
}

/// Issue #154: a Claude Code conversation taken over from another application resumes like one Shelltown launched once "Allow
/// skipping permissions" is on: at an approved root, in the default of Settings (never the mode its transcript says) with bypass
/// one Shift+Tab away. With the switch off, or in a repository not approved, nothing changes: Ask, with the person's own settings
/// only there.
#[test]
fn a_conversation_taken_over_resumes_in_the_default_with_bypass_allowed_at_an_approved_root_only() {
    const FLAG: &str = "--allow-dangerously-skip-permissions";
    const UUID_D: &str = "36e96aee-9c02-4528-8ad5-f8fea6e1f6ff";
    const UUID_E: &str = "46e96aee-9c02-4528-8ad5-f8fea6e1f6ff";
    let w = World::new("dm-takeover");
    let (lab_dir, _other) = lab(&w, "true");
    let in_c = elsewhere(&w, &w.shop, UUID_C, "bypassPermissions");
    let in_d = elsewhere(&w, &w.shop, UUID_D, "bypassPermissions");
    let in_e = elsewhere(&w, &lab_dir, UUID_E, "bypassPermissions");
    let (_e, mut c, mut n, _pid) = w.start();
    confirm_default(
        &mut c,
        &mut n,
        json!({"defaults.permissionMode": "acceptEdits"}),
    );
    // The switch off: Ask, as before, and no bypass to reach.
    let off = observed(&mut c, &w, UUID_C, in_c);
    c.ok(
        "session.resume",
        json!({"sessionId": off, "idempotencyKey": "dm-t-1"}),
    );
    assert_eq!(w.claude_mode(0), "manual");
    assert!(!w.claude_has(0, FLAG));

    confirm_default(&mut c, &mut n, json!({"defaults.allowBypass": true}));
    // On, at an approved root: the default (not the transcript's bypass), bypass one Shift+Tab away, the repository's settings.
    let on = observed(&mut c, &w, UUID_D, in_d);
    c.ok(
        "session.resume",
        json!({"sessionId": on, "idempotencyKey": "dm-t-2"}),
    );
    assert_eq!(w.claude_mode(1), "acceptEdits");
    assert!(w.claude_has(1, FLAG));
    assert_eq!(w.claude_arg(1, "--setting-sources"), "user,project,local");
    let s = listed_now(&mut c, &on);
    assert_eq!(s["source"], "claude-spawned", "{s}");
    assert_eq!(s["modeHeld"], Value::Null, "{s}");
    // A repository not approved yet widens nothing, and the conversation says why it is in Ask.
    let unapproved = observed(&mut c, &w, UUID_E, in_e);
    c.ok(
        "session.resume",
        json!({"sessionId": unapproved, "idempotencyKey": "dm-t-3"}),
    );
    assert_eq!(w.claude_mode(2), "manual");
    assert!(!w.claude_has(2, FLAG));
    assert_eq!(w.claude_arg(2, "--setting-sources"), "user");
    assert_eq!(listed_now(&mut c, &unapproved)["modeHeld"], "repo");
}

/// An old Codex rollout of `thread`, in `repo`: a thread started in Codex itself, with nothing writing to it now.
fn codex_elsewhere(w: &World, repo: &std::path::Path, thread: &str) {
    let day = w.b.home.join(".codex/sessions/2026/11/01");
    fs::create_dir_all(&day).unwrap();
    let rollout = day.join(format!("rollout-2026-11-01T10-00-00-{thread}.jsonl"));
    fs::write(
        &rollout,
        format!(
            "{}\n{}\n",
            json!({"timestamp": "2026-11-01T10:00:00.000Z", "type": "session_meta", "payload": {"id": thread, "cwd": repo.to_str().unwrap(), "timestamp": "2026-11-01T10:00:00.000Z", "originator": "codex_cli_rs", "cli_version": "0.167.0", "source": "cli"}}),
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
}

/// Issue #154, Codex: a thread taken over resumes with approval asked, as before, unless "Allow skipping permissions" is on: then,
/// at an approved root, in the default of Settings (Full Access here), as a new conversation there would start. A repository not
/// approved yet widens nothing.
#[test]
fn a_codex_thread_taken_over_resumes_in_the_default_with_skipping_allowed_at_an_approved_root_only()
{
    const OFF: &str = "0197e2a4-1111-7222-8333-444455556601";
    const ON: &str = "0197e2a4-1111-7222-8333-444455556602";
    const LAB: &str = "0197e2a4-1111-7222-8333-444455556603";
    let w = World::new("dm-cx-takeover");
    let (lab_dir, _other) = lab(&w, "true");
    codex_elsewhere(&w, &w.shop, OFF);
    codex_elsewhere(&w, &w.shop, ON);
    codex_elsewhere(&w, &lab_dir, LAB);
    let (_e, mut c, mut n, _pid) = w.start();
    confirm_default(
        &mut c,
        &mut n,
        json!({"adapters.codex.approval": "never", "adapters.codex.sandbox": "danger-full-access"}),
    );
    let off = shown(&mut c, OFF);
    c.ok(
        "session.resume",
        json!({"sessionId": off, "idempotencyKey": "dm-ct-1"}),
    );
    let argv = w.codex_argv(0);
    assert_eq!(argv[..2], ["resume", OFF], "{argv:?}");
    assert!(
        has_pair(&argv, "-a", "on-request") && has_pair(&argv, "--sandbox", "workspace-write"),
        "{argv:?}"
    );

    confirm_default(&mut c, &mut n, json!({"defaults.allowBypass": true}));
    let on = shown(&mut c, ON);
    c.ok(
        "session.resume",
        json!({"sessionId": on, "idempotencyKey": "dm-ct-2"}),
    );
    let argv = w.codex_argv(1);
    assert_eq!(argv[..2], ["resume", ON], "{argv:?}");
    assert!(
        has_pair(&argv, "-a", "never") && has_pair(&argv, "--sandbox", "danger-full-access"),
        "{argv:?}"
    );
    assert_eq!(listed_now(&mut c, &on)["codexMode"], "full-access");

    let unapproved = shown(&mut c, LAB);
    c.ok(
        "session.resume",
        json!({"sessionId": unapproved, "idempotencyKey": "dm-ct-3"}),
    );
    let argv = w.codex_argv(2);
    assert!(
        has_pair(&argv, "-a", "on-request") && has_pair(&argv, "--sandbox", "workspace-write"),
        "{argv:?}"
    );
    let s = listed_now(&mut c, &unapproved);
    assert_eq!(s["modeHeld"], "repo", "{s}");
}

#[test]
fn allowing_bypass_keeps_the_auto_default_in_a_repository_not_yet_approved() {
    // Issue #158: with "Allow skipping permissions" on, a conversation in Auto asked the notch in a repository not approved yet.
    let w = World::new("dm-allow-auto");
    let (_lab, _other) = lab(&w, "true");
    let (_e, mut c, mut n, _pid) = w.start();
    let lab = lab_id(&mut c);
    confirm_default(&mut c, &mut n, json!({"defaults.allowBypass": true}));
    let r = create(&mut c, claude(&lab, "dm-aa-1", "auto"));
    assert_eq!(r["status"], "created", "{r}");
    assert_eq!(w.claude_mode(0), "auto");
    assert_eq!(w.claude_arg(0, "--setting-sources"), "user");
    // Bypass still waits for the repository's approval.
    let r = create(&mut c, claude(&lab, "dm-aa-2", "bypassPermissions"));
    assert_eq!(r["status"], "needs_gesture", "{r}");
}
