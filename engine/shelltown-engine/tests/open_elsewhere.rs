//! "Open elsewhere" (issue #13): options, two-writers safeguard, the Terminal `.command` file and the Desktop command.
//! No real Terminal, no real Desktop, no real `claude`: the fake `claude` and the fake `open` write what they receive.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Setup {
    claude_log: PathBuf,
    open_log: PathBuf,
    args: Vec<String>,
}

fn setup(b: &Bench) -> Setup {
    let claude = b.root.join("fake-claude");
    let claude_log = b.root.join("claude.log");
    fs::write(
        &claude,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n",
            claude_log.display()
        ),
    )
    .unwrap();
    let open = b.root.join("fake-open");
    let open_log = b.root.join("open.log");
    fs::write(
        &open,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\ncp \"$3\" '{}.copy'\n",
            open_log.display(),
            open_log.display()
        ),
    )
    .unwrap();
    for f in [&claude, &open] {
        fs::set_permissions(f, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Claude Desktop "installed" in the fake home directory: the test does not depend on the machine.
    fs::create_dir_all(b.home.join("Applications/Claude.app")).unwrap();
    let args = [
        "--no-agents-cli",
        "--claude-bin",
        claude.to_str().unwrap(),
        "--open-bin",
        open.to_str().unwrap(),
    ];
    Setup {
        claude_log,
        open_log,
        args: args.iter().map(std::string::ToString::to_string).collect(),
    }
}

fn options(c: &mut Client, id: &str) -> Vec<(String, String, bool)> {
    let r = c.ok("session.openOptions", json!({"sessionId": id}));
    r["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["target"].as_str().unwrap().to_string(),
                o["way"].as_str().unwrap().to_string(),
                o["stopFirst"].as_bool().unwrap(),
            )
        })
        .collect()
}

fn open_in(c: &mut Client, id: &str, target: &str, way: &str) -> Value {
    c.request(
        "session.openIn",
        json!({"sessionId": id, "target": target, "way": way}),
    )
}

fn t(a: &str, b: &str, c: bool) -> (String, String, bool) {
    (a.to_string(), b.to_string(), c)
}

#[test]
fn a_live_session_elsewhere_refuses_resume_and_opens_a_copy_in_the_terminal() {
    let b = Bench::new("ouvrir-vivante");
    let repo = b.repo("atlas", "main");
    let s = setup(&b);
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let args: Vec<&str> = s.args.iter().map(String::as_str).collect();
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Launched in another terminal: it is not stopped from here, only the copy is offered.
    assert_eq!(options(&mut c, &id), vec![t("terminal", "copy", false)]);
    assert_eq!(
        open_in(&mut c, &id, "terminal", "resume")["error"]["code"],
        "two_writers"
    );
    assert_eq!(
        open_in(&mut c, &id, "desktop", "resume")["error"]["code"],
        "two_writers"
    );
    assert!(!s.open_log.exists(), "nothing must open before the copy");

    let r = open_in(&mut c, &id, "terminal", "copy");
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["result"], json!({"target": "terminal", "way": "copy"}));
    let log = fs::read_to_string(&s.open_log).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(&lines[..2], ["-b", "com.apple.Terminal"]);
    assert!(lines[2].ends_with(".command"));
    let script = fs::read_to_string(format!("{}.copy", s.open_log.display())).unwrap();
    let claude = b.root.join("fake-claude");
    assert!(script.starts_with("#!/bin/zsh\n/bin/rm -f -- \"$0\"\ncd -- '"));
    assert!(
        script.contains(&format!(
            "'{}' '--resume' '{UUID_A}' '--fork-session'",
            claude.display()
        )),
        "{script}"
    );
    assert!(script.contains(repo.to_str().unwrap()));
    // The Terminal file is readable only by its owner.
    let mode = fs::metadata(lines[2]).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    assert_frames_valid(&c.log);
}

#[test]
fn a_stopped_session_resumes_in_the_terminal_and_in_desktop() {
    let b = Bench::new("ouvrir-arretee");
    let repo = b.repo("boreal", "main");
    let s = setup(&b);
    let mut p = Sleeper::new();
    let mut p2 = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    b.write_session(p2.pid(), UUID_B, &repo, "idle", &[]);
    let args: Vec<&str> = s.args.iter().map(String::as_str).collect();
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id_b = session_in(&snap, UUID_B)["id"]
        .as_str()
        .unwrap()
        .to_string();
    p.kill();
    p2.kill();
    let deadline = Instant::now() + Duration::from_secs(10);
    while options(&mut c, &id)
        != vec![
            t("terminal", "resume", false),
            t("desktop", "resume", false),
        ]
    {
        assert!(
            Instant::now() < deadline,
            "the end of the process was not seen"
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    let r = open_in(&mut c, &id, "terminal", "resume");
    assert_eq!(
        r["result"],
        json!({"target": "terminal", "way": "resume"}),
        "{r}"
    );
    let script = fs::read_to_string(format!("{}.copy", s.open_log.display())).unwrap();
    assert!(
        script.contains(&format!("'--resume' '{UUID_A}'\n")),
        "{script}"
    );
    assert!(!script.contains("--fork-session"));

    // Two openings in a row: the second waits (only one at a time).
    assert_eq!(
        open_in(&mut c, &id, "desktop", "resume")["error"]["code"],
        "rate_limited"
    );
    std::thread::sleep(Duration::from_millis(1_700));
    // The Terminal has just resumed this session: resuming it in Desktop too would make two writers.
    assert_eq!(
        open_in(&mut c, &id, "desktop", "resume")["error"]["code"],
        "two_writers"
    );
    assert!(!s.claude_log.exists(), "nothing must open in Desktop");

    // Desktop, on another stopped session: the command built by the engine (the fake `claude` writes it;
    // Claude Desktop is never launched).
    std::thread::sleep(Duration::from_millis(1_700));
    let r = open_in(&mut c, &id_b, "desktop", "resume");
    assert_eq!(
        r["result"],
        json!({"target": "desktop", "way": "resume"}),
        "{r}"
    );
    assert_eq!(
        fs::read_to_string(&s.claude_log).unwrap(),
        format!("--desktop\n--resume\n{UUID_B}\n")
    );
    // Desktop does not accept a copy.
    assert_eq!(
        open_in(&mut c, &id_b, "desktop", "copy")["error"]["code"],
        "bad_request"
    );
    assert_frames_valid(&c.log);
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

/// Round three, items A and B: the open runs off the engine loop and the request is handled again when it is back. By then the
/// `claude` Desktop just launched shows a live process for the conversation, and the person pressed Stop meanwhile: the answer
/// is still the open's own (it did open), never "two writers" nor "cancelled" for something that happened.
#[test]
fn an_open_that_ran_is_answered_from_its_result_even_when_the_conversation_now_looks_open() {
    let b = Bench::new("ouvrir-lance");
    let repo = b.repo("boreal", "main");
    let s = setup(&b);
    // A `claude --desktop` that takes a moment, and says when it starts.
    let started = b.root.join("desktop-started");
    fs::write(
        b.root.join("fake-claude"),
        format!(
            "#!/bin/sh\ntouch '{}'\nsleep 1\nprintf '%s\\n' \"$@\" >> '{}'\n",
            started.display(),
            s.claude_log.display()
        ),
    )
    .unwrap();
    let mut p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let args: Vec<&str> = s.args.iter().map(String::as_str).collect();
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    p.kill();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !options(&mut c, &id).contains(&t("desktop", "resume", false)) {
        assert!(
            Instant::now() < deadline,
            "the end of the process was not seen"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    c.send(
        &json!({"type": "request", "id": "open-desk", "method": "session.openIn",
                   "params": {"sessionId": id, "target": "desktop", "way": "resume"}}),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !started.exists() {
        assert!(
            Instant::now() < deadline,
            "Desktop's `claude` never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // Desktop opened it: its process now shows for this conversation. And the person presses Stop.
    let mut desk = Sleeper::new();
    b.write_session(desk.pid(), UUID_A, &repo, "idle", &[]);
    let _ = c.request(
        "session.stop",
        json!({"sessionId": id, "mode": "interrupt"}),
    );
    let r = response_to(&mut c, "open-desk", Duration::from_secs(5));
    assert_eq!(
        r["result"],
        json!({"target": "desktop", "way": "resume"}),
        "{r}"
    );
    assert_eq!(
        fs::read_to_string(&s.claude_log).unwrap(),
        format!("--desktop\n--resume\n{UUID_A}\n")
    );
    desk.kill();
}

#[test]
fn after_a_restart_a_stopped_session_opens_in_its_own_folder_not_its_projects_root() {
    let b = Bench::new("ouvrir-dossier");
    let repo = b.repo("cedre", "main");
    let wt = b.worktree(&repo, "fix", "fix");
    let s = setup(&b);
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &wt, "idle", &[]);
    let mut line = line_human("u-1", "Hello");
    line["cwd"] = json!(wt.to_str().unwrap());
    b.append(&wt, UUID_A, &[line]);
    let args: Vec<&str> = s.args.iter().map(String::as_str).collect();
    {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, snap) = c.hello();
        let id = session_in(&snap, UUID_A)["id"]
            .as_str()
            .unwrap()
            .to_string();
        // The transcript is read (its folder is known), then the engine stops.
        let deadline = Instant::now() + Duration::from_secs(10);
        while c.ok("session.details", json!({"sessionId": id}))["session"]["stats"]["messages"]
            .as_u64()
            .unwrap_or(0)
            == 0
        {
            assert!(Instant::now() < deadline, "the transcript was not read");
            std::thread::sleep(Duration::from_millis(100));
        }
        e.term();
    }
    // After the restart, the process is gone and no session file says the folder any more.
    let mut p = p;
    p.kill();
    b.remove_session(p.pid());
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, snap) = c.hello();
    let id = session_in(&snap, UUID_A)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !options(&mut c, &id).contains(&t("terminal", "resume", false)) {
        assert!(Instant::now() < deadline, "no resume offered");
        std::thread::sleep(Duration::from_millis(200));
    }
    let r = open_in(&mut c, &id, "terminal", "resume");
    assert_eq!(r["ok"], true, "{r}");
    let script = fs::read_to_string(format!("{}.copy", s.open_log.display())).unwrap();
    let wt = fs::canonicalize(&wt).unwrap();
    assert!(
        script.contains(&format!("cd -- '{}'", wt.display())),
        "{script}"
    );
}

#[test]
fn unknown_sessions_and_bad_params_are_refused() {
    let b = Bench::new("ouvrir-refus");
    let s = setup(&b);
    let args: Vec<&str> = s.args.iter().map(String::as_str).collect();
    let mut e = b.start(&args);
    let mut c = e.client();
    c.hello();
    assert_eq!(
        c.error_code("session.openOptions", json!({"sessionId": "ses_inconnue"})),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "session.openIn",
            json!({"sessionId": "ses_inconnue", "target": "terminal", "way": "resume"})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "session.openIn",
            json!({"sessionId": "ses_inconnue", "target": "browser", "way": "url"})
        ),
        "bad_request"
    );
    assert_eq!(c.error_code("session.openIn", json!({"sessionId": "ses_inconnue", "target": "terminal", "way": "resume", "command": "rm -rf ~"})), "not_found");
}
