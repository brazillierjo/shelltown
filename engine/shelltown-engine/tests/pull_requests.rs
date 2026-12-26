//! Pull requests (issue #38, decision 0024). A: the addresses a session printed and "Open in browser" (a fake `open`).
//! B: read-only `gh` per project after a native gesture (a fake `gh`, a fake native helper). Nothing real is opened, run or
//! reached: the fake programs write what they receive.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FIELDS: &str =
    "state,isDraft,title,reviewDecision,statusCheckRollup,reviews,comments,mergeable,url,number";

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Fakes {
    open_log: PathBuf,
    gh_log: PathBuf,
    /// A file whose content `gh` prints on its error output (and fails) when it exists.
    gh_fail: PathBuf,
    /// What `gh` prints on success.
    gh_out: PathBuf,
    /// The engine's data folder: short, because the hook socket lives under it (104 characters at most).
    data: PathBuf,
    args: Vec<String>,
}

fn fakes(b: &Bench) -> Fakes {
    let open = b.root.join("fake-open");
    let gh = b.root.join("fake-gh");
    let open_log = b.root.join("open.log");
    let gh_log = b.root.join("gh.log");
    let gh_fail = b.root.join("gh.fail");
    let gh_out = b.root.join("gh.out");
    script(
        &open,
        &format!("printf '%s\\n' \"$@\" >> '{}'\n", open_log.display()),
    );
    script(
        &gh,
        &format!(
            "{{ echo \"cwd=$(pwd)\"; for a in \"$@\"; do echo \"arg=$a\"; done; env | sort | sed 's/^/env=/'; echo end; }} >> '{log}'\n\
             if [ -f '{fail}' ]; then cat '{fail}' >&2; exit 1; fi\n\
             cat '{out}'\n",
            log = gh_log.display(),
            fail = gh_fail.display(),
            out = gh_out.display()
        ),
    );
    let data = std::env::temp_dir().join(format!("mtpr-{}", shelltown_core_hex()));
    fs::create_dir_all(&data).unwrap();
    let data = fs::canonicalize(data).unwrap();
    let args = [
        "--data-dir",
        data.to_str().unwrap(),
        "--no-agents-cli",
        "--open-bin",
        open.to_str().unwrap(),
        "--gh-bin",
        gh.to_str().unwrap(),
        "--seal-key-file",
        b.root.join("seal.key").to_str().unwrap(),
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect();
    Fakes {
        open_log,
        gh_log,
        gh_fail,
        gh_out,
        data,
        args,
    }
}

fn shelltown_core_hex() -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("{:x}{n}", std::process::id() ^ (now_ms() as u32))
}

fn bash(n: u32, command: &str, output: &str) -> Vec<Value> {
    let tool = format!("toolu_b{n}");
    vec![
        line_tool(&format!("m{n}"), &tool, "Bash", json!({"command": command})),
        line_result(&tool, output),
    ]
}

fn session_lines() -> Vec<Value> {
    let mut lines = vec![line_human("u1", "Ouvre une pull request")];
    lines.extend(bash(
        1,
        "git push -u origin feat/cache",
        "remote: Create a pull request for 'feat/cache' on GitHub by visiting:\nremote:      https://github.com/acme/tools/pull/new/feat/cache\nremote:\n",
    ));
    lines.extend(bash(
        2,
        "gh pr create --fill",
        "Creating pull request for feat/cache into main in acme/widgets\n\nhttps://github.com/acme/widgets/pull/128\n",
    ));
    lines.extend(bash(
        3,
        "gh pr view 129",
        "https://github.com/acme/widgets/pull/129\n",
    ));
    // A file that only quotes a pull request, hostile addresses, a command that is not about GitHub.
    lines.extend(bash(
        4,
        "cat NOTES.md",
        "see https://github.com/x/y/pull/99\n",
    ));
    lines.extend(bash(
        5,
        "gh pr view 7",
        "https://github.com.evil.example/a/b/pull/5 https://github.com/a/b/pull/12abc https://github.com/../b/pull/1 https://github.com/a/b/pull/99999999999\n",
    ));
    lines
}

fn wait_links(c: &mut Client, id: &str, want: usize) -> Value {
    for _ in 0..100 {
        let r = c.ok("session.changes", json!({"sessionId": id}));
        if r["pullRequests"].as_array().unwrap().len() == want {
            return r;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the list never reached {want} address(es)");
}

fn open_args(f: &Fakes) -> Vec<String> {
    fs::read_to_string(&f.open_log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn addresses_come_from_gh_and_git_push_results_and_open_only_when_the_session_printed_them() {
    let b = Bench::new("pr-adresses");
    let repo = b.repo("november", "main");
    let f = fakes(&b);
    let args: Vec<&str> = f.args.iter().map(String::as_str).collect();
    let p = Sleeper::new();
    b.append(&repo, UUID_A, &session_lines());
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();

    let r = wait_links(&mut c, &id, 3);
    let links: Vec<(String, String, Option<u64>, Option<String>)> = r["pullRequests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["kind"].as_str().unwrap().to_string(),
                format!(
                    "{}/{}",
                    l["owner"].as_str().unwrap(),
                    l["repo"].as_str().unwrap()
                ),
                l["number"].as_u64(),
                l["branch"].as_str().map(str::to_string),
            )
        })
        .collect();
    // Most recent first; the "create" address of acme/tools has no pull request of its own; acme/widgets has two.
    assert_eq!(
        links[0],
        ("pull".into(), "acme/widgets".into(), Some(129), None)
    );
    assert_eq!(
        links[1],
        ("pull".into(), "acme/widgets".into(), Some(128), None)
    );
    assert_eq!(
        links[2],
        (
            "new".into(),
            "acme/tools".into(),
            None,
            Some("feat/cache".into())
        )
    );
    let text = r["pullRequests"].to_string();
    assert!(!text.contains("evil") && !text.contains("x/y") && !text.contains("12abc"));
    assert!(
        !r.to_string().contains(b.root.to_str().unwrap()),
        "no absolute path"
    );

    // Opening: the address is rebuilt by the engine; a fake `open` writes what it receives.
    c.ok(
        "pullRequest.open",
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
    );
    assert_eq!(
        open_args(&f),
        vec!["https://github.com/acme/widgets/pull/128"]
    );
    // One open every 1.5 seconds.
    assert_eq!(
        c.error_code(
            "pullRequest.open",
            json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 129})
        ),
        "rate_limited"
    );
    std::thread::sleep(Duration::from_millis(1700));
    c.ok(
        "pullRequest.open",
        json!({"sessionId": id, "owner": "acme", "repo": "tools", "branch": "feat/cache"}),
    );
    assert_eq!(
        open_args(&f),
        vec![
            "https://github.com/acme/widgets/pull/128",
            "https://github.com/acme/tools/pull/new/feat/cache"
        ]
    );
    std::thread::sleep(Duration::from_millis(1700));
    // What the session did not print is not opened, whatever the parts look like; odd parts are refused outright.
    for (owner, repo, number) in [("x", "y", 99), ("acme", "widgets", 130), ("a", "b", 5)] {
        assert_eq!(
            c.error_code(
                "pullRequest.open",
                json!({"sessionId": id, "owner": owner, "repo": repo, "number": number})
            ),
            "not_found",
            "{owner}/{repo}#{number}"
        );
    }
    for params in [
        json!({"sessionId": id, "owner": "a/b", "repo": "widgets", "number": 1}),
        json!({"sessionId": id, "owner": "acme", "repo": "..", "number": 1}),
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 0}),
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 1_000_000_000u64}),
        json!({"sessionId": id, "owner": "acme", "repo": "widgets"}),
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128, "branch": "x"}),
        json!({"sessionId": id, "owner": "acme", "repo": "tools", "branch": "../x"}),
        json!({"sessionId": id, "owner": "https://evil", "repo": "widgets", "number": 1}),
    ] {
        assert_eq!(
            c.error_code("pullRequest.open", params.clone()),
            "bad_request",
            "{params}"
        );
    }
    assert_eq!(
        c.error_code(
            "pullRequest.open",
            json!({"sessionId": "ses_inconnue", "owner": "acme", "repo": "widgets", "number": 128})
        ),
        "not_found"
    );
    assert_eq!(open_args(&f).len(), 2, "nothing else was opened");
    assert!(!f.gh_log.exists(), "A never runs gh");
}

fn gh_view(extra: &str) -> String {
    format!(
        r#"{{"url":"https://github.com/acme/widgets/pull/128","number":128,"state":"OPEN","isDraft":false,"title":"Add a cache","reviewDecision":"CHANGES_REQUESTED","mergeable":"MERGEABLE",{extra}}}"#
    )
}

fn wait_status(c: &mut Client, id: &str, number: u64) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let r = c.ok(
            "pullRequest.status",
            json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": number}),
        );
        if r["pending"] == false {
            return r;
        }
        assert!(Instant::now() < end, "still pending: {r}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn gh_runs(f: &Fakes) -> usize {
    fs::read_to_string(&f.gh_log)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("cwd="))
        .count()
}

/// Asks for the permission and confirms it on the fake helper, with real-looking input.
fn grant(c: &mut Client, notch: &mut Client, project: &str) {
    let res = c.ok(
        "project.requestGhAccess",
        json!({"projectId": project, "enabled": true}),
    );
    assert_eq!(res["status"], "needs_gesture", "{res}");
    assert_eq!(res["gesture"]["kind"], "pr_read");
    let req = notch.wait_for("gesture.request", SECS5, |v| v["type"] == "gesture.request");
    let g = &req["gesture"];
    let shown: Vec<String> = g["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["value"].as_str().unwrap().to_string())
        .collect();
    // The person sees the exact command and that nothing is written.
    assert!(
        shown
            .iter()
            .any(|v| v.contains("gh pr view") && v.contains(FIELDS)),
        "{shown:?}"
    );
    assert!(
        shown.iter().any(|v| v.contains("november")),
        "the project is named: {shown:?}"
    );
    let (gid, fp) = (
        g["id"].as_str().unwrap().to_string(),
        g["fingerprint"]["value"].as_str().unwrap().to_string(),
    );
    let submit = |notch: &mut Client, input: &str| {
        notch.send(&json!({"type":"gesture.submit","gestureId":gid,"fingerprint":{"algo":"sha256-jcs-v1","value":fp},"action":"confirm","evidence":{"input":input,"armedMs":900,"fullyDisplayed":true},"folderPath":null}));
        notch.wait_for("gesture.result", SECS5, |v| v["type"] == "gesture.result")
    };
    // Input that is not a real hand is refused and nothing is granted.
    assert_eq!(submit(notch, "unverified")["refusal"], "input_unverified");
    assert_eq!(
        c.ok(
            "project.requestGhAccess",
            json!({"projectId": project, "enabled": true})
        )["status"],
        "needs_gesture",
        "still not granted"
    );
    assert_eq!(submit(notch, "hardware")["accepted"], true);
}

#[test]
fn gh_is_read_only_per_project_after_a_native_gesture_and_is_bounded() {
    let b = Bench::new("pr-gh");
    let repo = b.repo("november", "main");
    let f = fakes(&b);
    let args: Vec<&str> = f.args.iter().map(String::as_str).collect();
    let p = Sleeper::new();
    b.append(&repo, UUID_A, &session_lines());
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    fs::write(&f.gh_out, gh_view(r#""statusCheckRollup":[{"name":"build","status":"COMPLETED","conclusion":"SUCCESS"},{"name":"unit\u001b[31m","status":"COMPLETED","conclusion":"FAILURE"}],"reviews":[{"author":{"login":"jdoe"},"state":"CHANGES_REQUESTED","body":"Use the user id in the key.\u001b]0;pwn\u0007","submittedAt":"2026-11-08T10:00:00Z"}],"comments":[{"author":{"login":"octocat"},"body":"<script>alert(1)</script> [x](javascript:alert(1)) ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD","createdAt":"2026-11-08T11:00:00Z"}]"#)).unwrap();
    let mut e = b.start_with_notch(&args);
    let mut notch = e.notch();
    let mut c = e.client();
    notch_greet(&mut notch);
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    let id = session["id"].as_str().unwrap().to_string();
    let project = session["projectId"].as_str().unwrap().to_string();
    wait_links(&mut c, &id, 3);

    // Without the permission: nothing is read, and the answer says why.
    let r = c.ok(
        "pullRequest.status",
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
    );
    assert_eq!(r["access"], "not_granted");
    assert!(r["pullRequest"].is_null() && r["pending"] == false);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!f.gh_log.exists(), "gh was not run without the permission");
    // A pull request the session did not print cannot be asked for, permission or not.
    assert_eq!(
        c.error_code(
            "pullRequest.status",
            json!({"sessionId": id, "owner": "x", "repo": "y", "number": 99})
        ),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "pullRequest.status",
            json!({"sessionId": id, "owner": "acme", "repo": "../widgets", "number": 128})
        ),
        "bad_request"
    );
    // Another project, a project that does not exist, a project without a folder: nothing to grant.
    assert_eq!(
        c.error_code(
            "project.requestGhAccess",
            json!({"projectId": "prj_inconnu", "enabled": true})
        ),
        "not_found"
    );

    grant(&mut c, &mut notch, &project);
    let updated = c.wait_event("project.updated", |v| {
        v["data"]["project"]["id"] == project.as_str() && v["data"]["project"]["ghRead"] == true
    });
    assert_eq!(updated["data"]["project"]["ghRead"], true);

    // The first call starts the read and returns at once; the answer comes by asking again.
    let first = c.ok(
        "pullRequest.status",
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
    );
    assert_eq!(first["access"], "granted");
    let done = if first["pending"] == true {
        wait_status(&mut c, &id, 128)
    } else {
        first
    };
    assert!(done["error"].is_null(), "{done}");
    let info = &done["pullRequest"];
    assert_eq!(info["state"], "open");
    assert_eq!(info["reviewDecision"], "changes_requested");
    let checks: Vec<(&str, &str)> = info["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| (k["name"].as_str().unwrap(), k["status"].as_str().unwrap()))
        .collect();
    assert_eq!(checks, vec![("build", "passed"), ("unit", "failed")]);
    let comments = info["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0]["kind"], "review");
    assert_eq!(comments[0]["body"], "Use the user id in the key.");
    // GitHub's text is hostile: controls removed, secrets masked, markup left as text.
    let all = done.to_string();
    assert!(
        !all.contains("pwn") && !all.contains("ghp_abcdef") && !all.contains("\\u001b"),
        "{all}"
    );
    assert!(comments[1]["body"].as_str().unwrap().contains("<script>"));

    // What was run: fixed arguments, the data folder (never the repository), no token, no inherited variable.
    assert_eq!(gh_runs(&f), 1);
    let log = fs::read_to_string(&f.gh_log).unwrap();
    let argv: Vec<&str> = log.lines().filter_map(|l| l.strip_prefix("arg=")).collect();
    assert_eq!(
        argv,
        vec![
            "pr",
            "view",
            "128",
            "--repo",
            "github.com/acme/widgets",
            "--json",
            FIELDS
        ]
    );
    let cwd = log.lines().find_map(|l| l.strip_prefix("cwd=")).unwrap();
    assert_eq!(
        fs::canonicalize(cwd).unwrap(),
        fs::canonicalize(&f.data).unwrap()
    );
    assert!(!log.contains(repo.to_str().unwrap()) || !cwd.contains("november"));
    let names: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("env="))
        .map(|l| l.split('=').next().unwrap())
        .collect();
    for forbidden in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_HOST",
        "GIT_DIR",
        "ANTHROPIC_API_KEY",
        "CLAUDE_CONFIG_DIR",
    ] {
        assert!(!names.contains(&forbidden), "{forbidden} in {names:?}");
    }
    assert!(names.contains(&"HOME"));
    assert!(log.contains(&format!("env=HOME={}", b.home.display())));

    // At most one attempt every 30 seconds per pull request: asking again serves the cache and runs nothing.
    for _ in 0..3 {
        let again = c.ok(
            "pullRequest.status",
            json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
        );
        assert_eq!(again["pending"], false);
        assert_eq!(again["pullRequest"]["title"], "Add a cache");
        assert!(again["nextRefreshAt"].as_u64().unwrap() > now_ms());
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(gh_runs(&f), 1, "cached");

    // Errors are told in plain words, from `gh`'s own words classified, never shown as they came.
    fs::write(
        &f.gh_fail,
        "To get started with GitHub CLI, please run:  gh auth login\nGraphQL: boom\n",
    )
    .unwrap();
    // A pull request the cache has not seen: number 129.
    let r = wait_status(&mut c, &id, 129);
    assert_eq!(r["error"]["code"], "pr.gh_not_logged_in", "{r}");
    assert!(r["error"]["text"].as_str().unwrap().len() > 10);
    assert!(!r.to_string().contains("GraphQL") && !r.to_string().contains("boom"));
    assert!(r["pullRequest"].is_null());
    fs::remove_file(&f.gh_fail).unwrap();

    // Withdrawing is immediate and forgets what was read.
    let mark = c.log.len();
    let off = c.ok(
        "project.requestGhAccess",
        json!({"projectId": project, "enabled": false}),
    );
    assert_eq!(off["status"], "applied");
    assert_eq!(off["enabled"], false);
    let flag = c.log[mark..].iter().find(|v| {
        v["event"] == "project.updated" && v["data"]["project"]["id"] == project.as_str()
    });
    assert!(
        flag.is_some_and(|v| v["data"]["project"].get("ghRead").is_none()),
        "the project says it is no longer allowed"
    );
    let runs = gh_runs(&f);
    let after = c.ok(
        "pullRequest.status",
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
    );
    assert_eq!(after["access"], "not_granted");
    assert!(after["pullRequest"].is_null());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        gh_runs(&f),
        runs,
        "no read after the permission was withdrawn"
    );
}

#[test]
fn a_permission_written_into_the_database_is_not_a_permission_and_the_gesture_needs_the_helper() {
    let b = Bench::new("pr-forge");
    let repo = b.repo("november", "main");
    let f = fakes(&b);
    let args: Vec<&str> = f.args.iter().map(String::as_str).collect();
    let p = Sleeper::new();
    b.append(&repo, UUID_A, &session_lines());
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    fs::write(&f.gh_out, gh_view("")).unwrap();

    let (id, project) = {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, s) = c.hello();
        let session = session_in(&s, UUID_A);
        let id = session["id"].as_str().unwrap().to_string();
        let project = session["projectId"].as_str().unwrap().to_string();
        wait_links(&mut c, &id, 3);
        // No native helper: the permission cannot be asked for at all.
        let r = c.request(
            "project.requestGhAccess",
            json!({"projectId": project, "enabled": true}),
        );
        assert_eq!(r["ok"], false);
        assert_eq!(r["error"]["code"], "not_available");
        (id, project)
    };
    // Another process writes a record into the database: a made-up value, and a seal made with another key.
    let db = f.data.join("shelltown.db");
    for value in ["1", "true", &"ab".repeat(32), &"0".repeat(64)] {
        let sql = format!(
            "INSERT INTO meta(key, value) VALUES('gh_read:{project}', '{value}') ON CONFLICT(key) DO UPDATE SET value=excluded.value;"
        );
        let ok = std::process::Command::new("/usr/bin/sqlite3")
            .arg(&db)
            .arg(&sql)
            .status()
            .unwrap();
        assert!(ok.success());
        let mut e = b.start(&args);
        let mut c = e.client();
        c.hello();
        let r = c.ok(
            "pullRequest.status",
            json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
        );
        assert_eq!(r["access"], "not_granted", "value {value}");
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !f.gh_log.exists(),
            "gh was not run for a forged record ({value})"
        );
    }
}

#[test]
fn a_missing_gh_is_told_in_plain_words() {
    let b = Bench::new("pr-gh-absent");
    let repo = b.repo("november", "main");
    let f = fakes(&b);
    // `--gh-bin` points to a file that does not exist: nothing is found.
    let mut args: Vec<String> = f.args.clone();
    let at = args.iter().position(|a| a == "--gh-bin").unwrap();
    args[at + 1] = b.root.join("no-such-gh").to_str().unwrap().to_string();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let p = Sleeper::new();
    b.append(&repo, UUID_A, &session_lines());
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start_with_notch(&args);
    let mut notch = e.notch();
    let mut c = e.client();
    notch_greet(&mut notch);
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    let id = session["id"].as_str().unwrap().to_string();
    let project = session["projectId"].as_str().unwrap().to_string();
    wait_links(&mut c, &id, 3);
    grant(&mut c, &mut notch, &project);
    c.wait_event("project.updated", |v| {
        v["data"]["project"]["ghRead"] == true
    });
    c.ok(
        "pullRequest.status",
        json!({"sessionId": id, "owner": "acme", "repo": "widgets", "number": 128}),
    );
    let r = wait_status(&mut c, &id, 128);
    assert_eq!(r["error"]["code"], "pr.gh_missing", "{r}");
    assert!(r["error"]["text"].as_str().unwrap().contains("gh"));
}
