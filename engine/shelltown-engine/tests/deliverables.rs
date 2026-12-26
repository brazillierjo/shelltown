//! Deliverables (issue #40): listed from the transcript, versioned, and opened only inside the project folder.
//! The fake `open` writes the arguments it receives; nothing real is opened.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::time::Duration;

fn fake_open(b: &Bench) -> (PathBuf, Vec<String>) {
    let open = b.root.join("fake-open");
    let log = b.root.join("open.log");
    fs::write(
        &open,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    let args = ["--no-agents-cli", "--open-bin"]
        .iter()
        .map(std::string::ToString::to_string)
        .chain([open.to_str().unwrap().to_string()])
        .collect();
    (log, args)
}

fn write_call(n: u32, path: &str, content: &str, created: bool) -> Vec<Value> {
    let tool = format!("toolu_w{n}");
    vec![
        line_tool(
            &format!("m{n}"),
            &tool,
            "Write",
            json!({"file_path": path, "content": content}),
        ),
        line_result(
            &tool,
            &if created {
                format!("File created successfully at: {path}")
            } else {
                format!("The file {path} has been updated successfully.")
            },
        ),
    ]
}

fn paths(r: &Value) -> Vec<String> {
    r["deliverables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["path"]["display"].as_str().unwrap().to_string())
        .collect()
}

fn item<'a>(r: &'a Value, path: &str) -> &'a Value {
    r["deliverables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["path"]["display"] == path)
        .unwrap_or_else(|| panic!("{path} is not listed: {r}"))
}

fn wait_deliverables(c: &mut Client, id: &str, want: usize) -> Value {
    for _ in 0..100 {
        let r = c.ok("session.deliverables", json!({"sessionId": id}));
        if r["deliverables"].as_array().unwrap().len() == want {
            return r;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the list never reached {want} deliverable(s)");
}

#[test]
fn deliverables_are_listed_versioned_survive_a_restart_and_open_only_inside_the_project() {
    let b = Bench::new("livrables");
    let repo = b.repo("november", "main");
    let root = repo.display().to_string();
    let (log, args) = fake_open(&b);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let p = Sleeper::new();

    // Real files for what can be opened; a secret outside the project; a link inside the project that leads to it.
    fs::create_dir_all(repo.join("reports")).unwrap();
    fs::create_dir_all(repo.join("site")).unwrap();
    fs::write(repo.join("reports/summary.md"), "# v2").unwrap();
    fs::write(repo.join("site/page.html"), "<h1>x</h1>").unwrap();
    let elsewhere = b.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("secret.md"), "secret").unwrap();
    fs::write(elsewhere.join("note.md"), "note").unwrap();
    symlink(elsewhere.join("secret.md"), repo.join("reports/leak.md")).unwrap();
    // Two images: a real PNG, and text named `.png`.
    fs::create_dir_all(repo.join("images")).unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&[1u8; 40]);
    fs::write(repo.join("images/chart.png"), &png).unwrap();
    fs::write(repo.join("images/fake.png"), "<script>alert(1)</script>").unwrap();
    // A file that names the application to open it (anyone who writes in the project can set that).
    fs::write(repo.join("reports/chosen.md"), "chosen").unwrap();
    let set = std::process::Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.LaunchServices.OpenWith", "x"])
        .arg(repo.join("reports/chosen.md"))
        .status()
        .unwrap();
    assert!(set.success());

    let mut lines = vec![line_human("u1", "Prépare le rapport")];
    for (n, path, content, created) in [
        (1, "reports/summary.md", "# v1\n\nfirst", true),
        (2, "reports/summary.md", "# v2", false),
        (
            3,
            "site/page.html",
            "<h1>x</h1><script>alert(1)</script>",
            true,
        ),
        (4, "reports/leak.md", "leak", true),
        (5, "reports/gone.md", "gone", true),
        (6, "src/main.rs", "fn main() {}", true),
        (7, "package.json", "{}", true),
        (10, "reports/chosen.md", "chosen", true),
        (11, "images/chart.png", "PNG", true),
        (12, "images/fake.png", "PNG", true),
    ] {
        lines.extend(write_call(n, &format!("{root}/{path}"), content, created));
    }
    lines.extend(write_call(
        8,
        elsewhere.join("note.md").to_str().unwrap(),
        "note",
        true,
    ));
    b.append(&repo, UUID_A, &lines);
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);

    let (id, project) = {
        let mut e = b.start(&args);
        let mut c = e.client();
        let (_, s) = c.hello();
        let session = session_in(&s, UUID_A);
        let id = session["id"].as_str().unwrap().to_string();
        let project = session["projectId"].as_str().unwrap().to_string();
        let r = wait_deliverables(&mut c, &id, 8);
        let mut got = paths(&r);
        got.sort();
        assert_eq!(
            got,
            vec![
                "images/chart.png",
                "images/fake.png",
                "reports/chosen.md",
                "reports/gone.md",
                "reports/leak.md",
                "reports/summary.md",
                "site/page.html",
                "…/elsewhere/note.md"
            ],
            "source files and manifests are not deliverables"
        );
        let summary = item(&r, "reports/summary.md");
        assert_eq!(summary["kind"], "document");
        assert_eq!(summary["preview"], "markdown");
        let versions = summary["versions"].as_array().unwrap();
        assert_eq!(
            versions
                .iter()
                .map(|v| v["how"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["create", "rewrite"]
        );
        assert_eq!(versions[0]["text"], "# v1\n\nfirst");
        assert_eq!(versions[1]["text"], "# v2");
        assert_eq!(item(&r, "site/page.html")["preview"], "source");
        assert_eq!(item(&r, "…/elsewhere/note.md")["openable"], false);
        assert_eq!(item(&r, "…/elsewhere/note.md")["path"]["scope"], "external");
        let text = r.to_string();
        assert!(
            !text.contains(&root) && !text.contains(b.root.to_str().unwrap()),
            "no absolute path in the answer"
        );

        // The project list: every session, no text.
        let pl = c.ok("project.deliverables", json!({"projectId": project}));
        assert_eq!(pl["items"].as_array().unwrap().len(), 8);
        assert_eq!(pl["sessionsRead"], 1);
        for i in pl["items"].as_array().unwrap() {
            assert_eq!(i["sessionId"], id.as_str());
            for v in i["deliverable"]["versions"].as_array().unwrap() {
                assert!(v["text"].is_null());
            }
        }
        assert_eq!(
            c.error_code("project.deliverables", json!({"projectId": "prj_inconnu"})),
            "not_found"
        );

        // Opening: the client names a deliverable, never a path.
        let open = |c: &mut Client, d: &str, action: &str| {
            c.request(
                "deliverable.open",
                json!({"sessionId": id, "deliverableId": d, "action": action}),
            )
        };
        let code = |v: &Value| v["error"]["code"].as_str().unwrap_or("ok").to_string();
        let md = item(&r, "reports/summary.md")["id"]
            .as_str()
            .unwrap()
            .to_string();
        let html = item(&r, "site/page.html")["id"]
            .as_str()
            .unwrap()
            .to_string();
        let leak = item(&r, "reports/leak.md")["id"]
            .as_str()
            .unwrap()
            .to_string();
        let chosen = item(&r, "reports/chosen.md")["id"]
            .as_str()
            .unwrap()
            .to_string();
        let gone = item(&r, "reports/gone.md")["id"]
            .as_str()
            .unwrap()
            .to_string();
        let note = item(&r, "…/elsewhere/note.md")["id"]
            .as_str()
            .unwrap()
            .to_string();

        assert_eq!(code(&open(&mut c, &md, "reveal")), "ok");
        assert_eq!(
            code(&open(&mut c, &md, "open")),
            "rate_limited",
            "one open at a time"
        );
        std::thread::sleep(Duration::from_millis(1700));
        assert_eq!(code(&open(&mut c, &md, "open")), "ok");
        let logged = fs::read_to_string(&log).unwrap();
        let real = fs::canonicalize(repo.join("reports/summary.md")).unwrap();
        assert_eq!(
            logged.lines().collect::<Vec<_>>(),
            vec!["-R", real.to_str().unwrap(), real.to_str().unwrap()],
            "reveal is `open -R <file>`, open is `open <file>`"
        );

        // A web page is shown in Finder, never opened (it would run its scripts).
        let refused = open(&mut c, &html, "open");
        assert_eq!(code(&refused), "capability_denied");
        std::thread::sleep(Duration::from_millis(1700));
        assert_eq!(code(&open(&mut c, &html, "reveal")), "ok");

        // Refused without ever calling the opener.
        let before = fs::read_to_string(&log).unwrap();
        std::thread::sleep(Duration::from_millis(1700));
        assert_eq!(
            code(&open(&mut c, &leak, "reveal")),
            "not_found",
            "a link to a file outside the project"
        );
        // Reading an image: only a real image of its format, never a document.
        let id_of = |p: &str| item(&r, p)["id"].as_str().unwrap().to_string();
        let read = c.ok(
            "deliverable.read",
            json!({"sessionId": id, "deliverableId": id_of("images/chart.png")}),
        );
        assert_eq!(read["mime"], "image/png");
        assert_eq!(read["size"], 48);
        assert_eq!(read["eof"], true);
        assert!(read["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));
        let fake = c.request(
            "deliverable.read",
            json!({"sessionId": id, "deliverableId": id_of("images/fake.png")}),
        );
        assert_eq!(code(&fake), "capability_denied", "text named .png");
        assert_eq!(fake["error"]["reason"]["code"], "deliverable.not_an_image");
        let doc = c.request(
            "deliverable.read",
            json!({"sessionId": id, "deliverableId": md}),
        );
        assert_eq!(code(&doc), "capability_denied", "a document is not read");
        let chose = open(&mut c, &chosen, "open");
        assert_eq!(
            code(&chose),
            "capability_denied",
            "a file that chooses its application is not opened"
        );
        assert_eq!(
            chose["error"]["reason"]["code"],
            "deliverable.open_override"
        );
        assert_eq!(
            code(&open(&mut c, &gone, "reveal")),
            "not_found",
            "the file is no longer there"
        );
        assert_eq!(
            code(&open(&mut c, &note, "reveal")),
            "not_found",
            "a file outside the project folder"
        );
        assert_eq!(
            code(&open(&mut c, "dlv_0000000000000000", "reveal")),
            "not_found",
            "an identifier the engine never gave"
        );
        assert_eq!(
            code(&open(&mut c, "../../etc/passwd", "reveal")),
            "not_found",
            "an identifier is matched, never used as a path"
        );
        assert_eq!(fs::read_to_string(&log).unwrap(), before);
        assert_frames_valid(&c.log);
        assert_eq!(e.term(), Some(0));
        (id, project)
    };

    // Reopening Shelltown: the list is derived from the transcript, it is still there, with the same identifiers.
    let mut e = b.start(&args);
    let mut c = e.client();
    c.hello();
    let r = wait_deliverables(&mut c, &id, 8);
    assert_eq!(
        item(&r, "reports/summary.md")["versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let pl = c.ok("project.deliverables", json!({"projectId": project}));
    assert_eq!(pl["items"].as_array().unwrap().len(), 8);

    // The agent rewrites the report: a new version appears and the previous one is kept.
    b.append(
        &repo,
        UUID_A,
        &write_call(9, &format!("{root}/reports/summary.md"), "# v3", false),
    );
    for _ in 0..100 {
        let r = c.ok("session.deliverables", json!({"sessionId": id}));
        if item(&r, "reports/summary.md")["versions"]
            .as_array()
            .unwrap()
            .len()
            == 3
        {
            let v = item(&r, "reports/summary.md")["versions"]
                .as_array()
                .unwrap()
                .clone();
            assert_eq!(v[2]["text"], "# v3");
            assert_eq!(v[1]["text"], "# v2");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the third version never appeared");
}

/// An `Artifact` call and its result as Claude Code writes them: the link is only in the text of the result.
fn artifact_call(n: u32, input: Value, result: &str) -> Vec<Value> {
    let tool = format!("toolu_a{n}");
    vec![
        line_tool(&format!("m{n}"), &tool, "Artifact", input),
        json!({"type": "user", "uuid": format!("r-{tool}"), "timestamp": iso_now(), "entrypoint": "cli",
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool, "content": result}]},
            "toolUseResult": {"version": n}}),
    ]
}

#[test]
fn claude_artifacts_are_listed_and_open_in_the_browser_only_by_their_checked_link() {
    let b = Bench::new("artefacts");
    let repo = b.repo("artifacts", "main");
    let root = repo.display().to_string();
    let (log, args) = fake_open(&b);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let p = Sleeper::new();
    let link = "https://claude.ai/artifact/Ab3dEf6hIj9kLm2nOp5qRs";
    let code_link = "https://claude.ai/code/artifact/0f8e1c2a-4b6d-4e9f-8a1b-2c3d4e5f6a7b";
    let page = format!("{root}/page.html");
    let mut lines = vec![line_human("u1", "Publish the report")];
    lines.extend(artifact_call(
        1,
        json!({"file_path": page, "title": "Weekly report"}),
        &format!(
            "Published {page} at {link} (Version 1, version id 1-a)\n\nLive subscription: arming."
        ),
    ));
    lines.extend(artifact_call(
        2,
        json!({"url": link, "file_path": page}),
        &format!("Published {page} at {link} (Version 2, version id 2-b)"),
    ));
    lines.extend(artifact_call(
        3,
        json!({"file_path": page}),
        &format!("Published {page} at {code_link} (Version 1)"),
    ));
    // Not artifacts: a hostile host, what another action prints, a failed call.
    lines.extend(artifact_call(
        4,
        json!({"file_path": page}),
        "Published at https://claude.ai.evil.example/artifact/Ab3dEf6hIj9kLm2nOp5qRs",
    ));
    lines.extend(artifact_call(
        5,
        json!({"action": "list"}),
        "https://claude.ai/artifact/SomeoneElsesPage01 https://claude.ai/artifact/AnotherPage000002",
    ));
    b.append(&repo, UUID_A, &lines);
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);

    let mut e = b.start(&args);
    let mut c = e.client();
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    let id = session["id"].as_str().unwrap().to_string();
    let project = session["projectId"].as_str().unwrap().to_string();
    let r = wait_deliverables(&mut c, &id, 2);
    let by_url = |url: &str| {
        r["deliverables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["artifact"]["url"] == url)
            .unwrap_or_else(|| panic!("{url} is not listed: {r}"))
            .clone()
    };
    let report = by_url(link);
    assert_eq!(report["kind"], "artifact");
    assert!(report["path"].is_null());
    assert_eq!(report["artifact"]["title"], "Weekly report");
    assert_eq!(report["openable"], true);
    let how: Vec<&str> = report["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["how"].as_str().unwrap())
        .collect();
    assert_eq!(how, ["create", "rewrite"], "one entry per link");
    assert!(by_url(code_link)["artifact"]["title"].is_null());
    assert!(
        !r.to_string().contains(&root),
        "the local file the page came from never goes out"
    );
    let pl = c.ok("project.deliverables", json!({"projectId": project}));
    assert_eq!(pl["items"].as_array().unwrap().len(), 2);

    // Opening: the client names the deliverable; the engine opens the link it found again, as one argument.
    let open = |c: &mut Client, d: &Value, action: &str| {
        let v = c.request(
            "deliverable.open",
            json!({"sessionId": id, "deliverableId": d["id"], "action": action}),
        );
        v["error"]["code"].as_str().unwrap_or("ok").to_string()
    };
    assert_eq!(
        open(&mut c, &report, "reveal"),
        "bad_request",
        "nothing to show in Finder"
    );
    assert_eq!(open(&mut c, &report, "open"), "ok");
    assert_eq!(
        open(&mut c, &report, "open"),
        "rate_limited",
        "one open at a time"
    );
    std::thread::sleep(Duration::from_millis(1700));
    assert_eq!(open(&mut c, &by_url(code_link), "open"), "ok");
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [link, code_link],
        "`open <link>`, nothing else"
    );
    assert_frames_valid(&c.log);
    assert_eq!(e.term(), Some(0));
}
