//! Shelltown follows what Claude Desktop shows (decision 0016), on a fake home directory with a fake Desktop index.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const U1: &str = "11111111-2222-4333-8444-555555555551";
const U2: &str = "11111111-2222-4333-8444-555555555552";
const U3: &str = "11111111-2222-4333-8444-555555555553";
const U4: &str = "11111111-2222-4333-8444-555555555554";
const U5: &str = "11111111-2222-4333-8444-555555555555";
const U6: &str = "11111111-2222-4333-8444-555555555556";
const U7: &str = "11111111-2222-4333-8444-555555555557";

fn transcript(b: &Bench, cwd: &str, uuid: &str, entrypoint: &str, prompt: &str, extra: &[Value]) {
    let mut line = line_human(&format!("u-{uuid}"), prompt);
    line["cwd"] = json!(cwd);
    line["entrypoint"] = json!(entrypoint);
    let mut lines = vec![line];
    lines.extend(extra.iter().cloned());
    b.append(Path::new(cwd), uuid, &lines);
}

fn index_dir(b: &Bench) -> PathBuf {
    let dir = b
        .home
        .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn desktop_file(dir: &Path, desktop_id: &str, cli: &str, archived: bool, title: &str) {
    let doc = json!({
        "sessionId": format!("local_{desktop_id}"), "cliSessionId": cli, "isArchived": archived,
        "title": title, "titleSource": "auto", "champInconnu": {"a": [1, 2]},
    });
    let path = dir.join(format!("local_{desktop_id}.json"));
    let tmp = dir.join("tmp.part");
    fs::write(&tmp, doc.to_string()).unwrap();
    fs::rename(&tmp, path).unwrap();
}

fn lists(c: &mut Client) -> (Vec<Value>, Vec<Value>) {
    let active = c.ok("session.list", json!({}))["sessions"]
        .as_array()
        .unwrap()
        .clone();
    let archived = c.ok("session.list", json!({"archived": true, "limit": 200}))["sessions"]
        .as_array()
        .unwrap()
        .clone();
    (active, archived)
}

fn titles(list: &[Value]) -> Vec<String> {
    let mut t: Vec<String> = list
        .iter()
        .map(|s| s["title"].as_str().unwrap_or("").to_string())
        .collect();
    t.sort();
    t
}

/// Waits for the condition to hold on the lists (history is indexed in the background).
fn wait_lists(
    c: &mut Client,
    what: &str,
    ok: impl Fn(&[Value], &[Value]) -> bool,
) -> (Vec<Value>, Vec<Value>) {
    let mut last = (Vec::new(), Vec::new());
    for _ in 0..400 {
        last = lists(c);
        if ok(&last.0, &last.1) {
            return last;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!(
        "{what}: active {:?}, archived {:?}",
        titles(&last.0),
        titles(&last.1)
    );
}

/// A search once the history is read entirely (a search answers `indexing: false`). Before that, a session the rules hide may
/// be on its way into the index: its messages written, its row and its verdict not yet.
fn search_indexed(c: &mut Client, query: &str) -> Value {
    for _ in 0..400 {
        if c.ok("search", json!({"query": query}))["indexing"] == false {
            // Sent after that answer: it reads everything the index holds.
            return c.ok("search", json!({"query": query}));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the history is still being indexed ({query})");
}

fn no_raw_id(list: &[Value]) {
    for s in list {
        let t = s["title"].as_str().unwrap_or("");
        assert!(
            !t.contains("11111111-2222") && !t.contains("-4333-"),
            "identifiant brut en guise de titre : {t}"
        );
    }
}

fn setup_desktop(b: &Bench) -> (PathBuf, PathBuf) {
    let repo = b.repo("atlas", "main");
    let repo_s = repo.to_str().unwrap();
    transcript(
        b,
        repo_s,
        U1,
        "claude-desktop",
        "Première question",
        &[json!({"type": "ai-title", "aiTitle": "Titre de la transcription"})],
    );
    transcript(b, repo_s, U2, "claude-desktop", "Ancienne discussion", &[]);
    transcript(b, repo_s, U3, "claude-desktop", "Discussion supprimée", &[]);
    transcript(b, repo_s, U4, "cli", "Une commande tapée au terminal", &[]);
    let dir = index_dir(b);
    desktop_file(&dir, "d1", U1, false, "Titre de Desktop");
    desktop_file(&dir, "d2", U2, true, "Titre archivé de Desktop");
    fs::write(dir.join(format!("deleted_{}", "d3")), "1762000000000").unwrap();
    fs::write(
        dir.join("archived-sessions.idx"),
        r#"{"v":1,"archived":["local_d2"]}"#,
    )
    .unwrap();
    (repo, dir)
}

#[test]
fn mirrors_the_desktop_index_active_archived_titles_and_deleted() {
    let b = Bench::new("desktop-miroir");
    setup_desktop(&b);
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (active, archived) = wait_lists(&mut c, "miroir", |a, r| a.len() == 1 && r.len() == 2);
    assert_eq!(titles(&active), vec!["Titre de Desktop"]);
    assert_eq!(
        titles(&archived),
        vec!["Titre archivé de Desktop", "Une commande tapée au terminal"],
        "the terminal session stays, with an excerpt of its first message"
    );
    assert_eq!(active[0]["archived"], false);
    no_raw_id(&active);
    no_raw_id(&archived);
    // The session deleted in Desktop is nowhere any more: neither in the archives nor in search.
    let found = search_indexed(&mut c, "supprimée");
    assert!(found["hits"].as_array().unwrap().is_empty(), "{found}");
    assert_frames_valid(&c.log);
}

#[test]
fn live_changes_of_the_index_are_followed() {
    let b = Bench::new("desktop-direct");
    let (_, dir) = setup_desktop(&b);
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    wait_lists(&mut c, "start", |a, r| a.len() == 1 && r.len() == 2);
    // Desktop archives the first, renames the second and unarchives it: in-place write, then write by rename.
    let doc = json!({"sessionId": "local_d1", "cliSessionId": U1, "isArchived": true, "title": "Titre de Desktop"});
    fs::write(dir.join("local_d1.json"), doc.to_string()).unwrap();
    desktop_file(&dir, "d2", U2, false, "Renommée dans Desktop");
    fs::write(
        dir.join("archived-sessions.idx"),
        r#"{"v":1,"archived":["local_d1"]}"#,
    )
    .unwrap();
    let (active, archived) = wait_lists(&mut c, "archive and unarchive", |a, r| {
        a.len() == 1 && a[0]["title"] == "Renommée dans Desktop" && r.len() == 2
    });
    assert!(titles(&archived).contains(&"Titre de Desktop".to_string()));
    no_raw_id(&active);
    // Desktop deletes the first: it disappears from the archives. And the third one is found in the index.
    fs::remove_file(dir.join("local_d1.json")).unwrap();
    desktop_file(&dir, "d3", U3, false, "Revenue");
    let (active, archived) = wait_lists(&mut c, "suppression", |a, r| a.len() == 2 && r.len() == 1);
    assert_eq!(titles(&active), vec!["Renommée dans Desktop", "Revenue"]);
    assert_eq!(titles(&archived), vec!["Une commande tapée au terminal"]);
}

#[test]
fn a_session_renamed_in_shelltown_keeps_its_name() {
    let b = Bench::new("desktop-renommee");
    let (_, dir) = setup_desktop(&b);
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (active, _) = wait_lists(&mut c, "start", |a, r| a.len() == 1 && r.len() == 2);
    let id = active[0]["id"].as_str().unwrap().to_string();
    c.ok(
        "session.rename",
        json!({"sessionId": id, "title": "Mon nom à moi"}),
    );
    desktop_file(&dir, "d1", U1, false, "Desktop change d'avis");
    // Another title changed after it: once that one shows, the index was read again with the first change in it.
    desktop_file(&dir, "d2", U2, true, "Desktop renomme l'autre");
    let (active, _) = wait_lists(&mut c, "the index read again", |_, r| {
        r.iter().any(|s| s["title"] == "Desktop renomme l'autre")
    });
    assert_eq!(titles(&active), vec!["Mon nom à moi"]);
}

#[test]
fn unreadable_or_missing_index_changes_nothing() {
    // Unreadable format: everything stays shown, as before.
    let b = Bench::new("desktop-illisible");
    let (_, dir) = setup_desktop(&b);
    for name in ["local_d1.json", "local_d2.json"] {
        fs::write(dir.join(name), "{ ceci n'est plus du json").unwrap();
    }
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (active, archived) = wait_lists(&mut c, "repli", |a, r| a.len() + r.len() == 4);
    assert!(
        active.is_empty(),
        "everything is in the archives, as before"
    );
    assert!(titles(&archived).contains(&"Discussion supprimée".to_string()));
    no_raw_id(&archived);
    drop(c);
    drop(e);
    // No Desktop folder (the `--home` case): same thing.
    let b = Bench::new("desktop-absent");
    setup_desktop(&b);
    fs::remove_dir_all(b.home.join("Library")).unwrap();
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (active, archived) = wait_lists(&mut c, "absent", |a, r| a.len() + r.len() == 4);
    assert!(active.is_empty());
    assert_eq!(archived.len(), 4);
}

#[test]
fn other_instances_and_temporary_sdk_sessions_are_hidden() {
    let b = Bench::new("desktop-instances");
    let own_discussions = format!("{}/discussions/mine", b.data.display());
    let theirs = "/Users/quelquun/Library/Application Support/Shelltown-test/discussions/abc";
    let temp = "/private/var/folders/1r/abcd/T/shelltown-s4.xyz";
    transcript(
        &b,
        theirs,
        U1,
        "sdk-cli",
        "discussion du build de test",
        &[],
    );
    transcript(&b, temp, U2, "sdk-cli", "banc d'essai", &[]);
    transcript(
        &b,
        "/private/tmp/shelltown-cc-x/p0",
        U3,
        "sdk-cli",
        "autre banc",
        &[],
    );
    transcript(
        &b,
        temp,
        U4,
        "cli",
        "terminal dans un dossier temporaire",
        &[],
    );
    transcript(
        &b,
        "/Users/quelquun/Dev/atlas",
        U5,
        "sdk-cli",
        "script dans un vrai dossier",
        &[],
    );
    transcript(
        &b,
        &own_discussions,
        U6,
        "sdk-cli",
        "discussion de cette instance",
        &[],
    );
    transcript(
        &b,
        "/Users/quelquun/Dev/p",
        U7,
        "cli",
        "session de terminal",
        &[],
    );
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (_, archived) = wait_lists(&mut c, "instances", |_, r| r.len() == 4);
    assert_eq!(
        titles(&archived),
        vec![
            "discussion de cette instance",
            "script dans un vrai dossier",
            "session de terminal",
            "terminal dans un dossier temporaire",
        ]
    );
    let found = search_indexed(&mut c, "banc");
    assert!(found["hits"].as_array().unwrap().is_empty(), "{found}");
}

#[test]
fn a_trial_in_a_temporary_folder_leaves_once_its_transcript_is_deleted() {
    let b = Bench::new("desktop-trial-gone");
    let trial = Path::new("/private/var/folders/1r/abcd/T/tmp.trial/proj");
    let project = Path::new("/Users/quelquun/Dev/p");
    transcript(
        &b,
        trial.to_str().unwrap(),
        U1,
        "cli",
        "essai dans un dossier temporaire",
        &[],
    );
    transcript(
        &b,
        project.to_str().unwrap(),
        U2,
        "cli",
        "session de terminal",
        &[],
    );
    {
        let mut e = b.start(&["--no-agents-cli"]);
        let mut c = e.client();
        c.hello();
        wait_lists(&mut c, "indexed", |a, r| a.len() + r.len() == 2);
        assert_eq!(e.term(), Some(0));
    }
    // The trial cleans up after itself; Claude Code also deletes the project's old transcript.
    fs::remove_file(b.transcript_path(trial, U1)).unwrap();
    fs::remove_file(b.transcript_path(project, U2)).unwrap();
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (active, archived) = wait_lists(&mut c, "after", |a, r| a.len() + r.len() == 1);
    assert!(active.is_empty(), "{:?}", titles(&active));
    // The project's conversation stays in Shelltown: only the trial, with nothing left of it, leaves.
    assert_eq!(titles(&archived), vec!["session de terminal"]);
}

#[test]
fn existing_rows_follow_the_rules_at_start_and_come_back_when_the_index_is_gone() {
    let b = Bench::new("desktop-migration");
    let (_, dir) = setup_desktop(&b);
    let theirs = "/Users/quelquun/Library/Application Support/Shelltown-test/discussions/abc";
    transcript(
        &b,
        theirs,
        U5,
        "sdk-cli",
        "discussion du build de test",
        &[],
    );
    // First life: without a Desktop index, as before decision 0016: everything is in the archives.
    let hidden_index = b.root.join("stash");
    fs::rename(&dir, &hidden_index).unwrap();
    {
        let mut e = b.start(&["--no-agents-cli"]);
        let mut c = e.client();
        c.hello();
        wait_lists(&mut c, "avant", |a, r| a.len() + r.len() == 4);
        // The terminal session is renamed by hand.
        let (_, archived) = lists(&mut c);
        let id = archived
            .iter()
            .find(|s| s["title"] == "Une commande tapée au terminal")
            .unwrap()["id"]
            .clone();
        c.ok(
            "session.rename",
            json!({"sessionId": id, "title": "Nom à moi"}),
        );
        assert_eq!(e.term(), Some(0));
    }
    // A database written before decision 0016 had nothing hidden: put the other instance's row back in view.
    let reset = std::process::Command::new("/usr/bin/sqlite3")
        .arg(b.data.join("shelltown.db"))
        .arg("UPDATE sessions SET hidden=0")
        .status()
        .unwrap();
    assert!(reset.success());
    // Second life: the index exists, the database keeps its rows.
    fs::rename(&hidden_index, &dir).unwrap();
    {
        let mut e = b.start(&["--no-agents-cli"]);
        let mut c = e.client();
        c.hello();
        let (active, archived) = wait_lists(&mut c, "after", |a, r| a.len() == 1 && r.len() == 2);
        assert_eq!(titles(&active), vec!["Titre de Desktop"]);
        assert_eq!(
            titles(&archived),
            vec!["Nom à moi", "Titre archivé de Desktop"]
        );
        assert_eq!(e.term(), Some(0));
    }
    // Third life: the index is gone, the hidden rows go back to the archives (nothing was erased).
    fs::remove_dir_all(b.home.join("Library")).unwrap();
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    let (_, archived) = wait_lists(&mut c, "retour", |a, r| a.len() + r.len() == 4);
    assert!(titles(&archived).contains(&"Discussion supprimée".to_string()));
    assert!(
        !titles(&archived).contains(&"discussion du build de test".to_string()),
        "another instance stays hidden without an index too"
    );
}

#[test]
fn a_live_process_of_a_deleted_or_foreign_session_is_not_shown() {
    let b = Bench::new("desktop-vivante");
    let repo = b.repo("atlas", "main");
    setup_desktop(&b);
    let p = Sleeper::new();
    let mut doc_extra = vec![("entrypoint", json!("claude-desktop"))];
    b.write_session(p.pid(), U3, &repo, "idle", &doc_extra);
    let q = Sleeper::new();
    doc_extra = vec![("entrypoint", json!("claude-desktop"))];
    b.write_session(q.pid(), U1, &repo, "idle", &doc_extra);
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    // The index is read just after startup: the session deleted in Desktop may appear for a moment, then goes away.
    let (active, _) = wait_lists(&mut c, "vivante", |a, _| {
        a.len() == 1 && a[0]["provider"]["sessionId"] == U1 && a[0]["title"] == "Titre de Desktop"
    });
    assert!(
        active.iter().all(|s| s["provider"]["sessionId"] != U3),
        "deleted in Desktop: no character"
    );
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["title"], "Titre de Desktop");
}

const U8: &str = "11111111-2222-4333-8444-555555555558";

fn transcript_at(b: &Bench, cwd: &Path, uuid: &str, entrypoint: &str, at: &str) {
    let mut line = line_human(&format!("u-{uuid}"), "a question");
    line["cwd"] = json!(cwd.to_str().unwrap());
    line["entrypoint"] = json!(entrypoint);
    line["timestamp"] = json!(at);
    b.append(cwd, uuid, &[line]);
}

/// The names of the projects the page lists (the snapshot, then the events), the most recently used first: the New session
/// folder list.
fn page_projects(log: &[Value]) -> Vec<String> {
    let mut model: Vec<Value> = Vec::new();
    for f in log {
        if f["type"] == "snapshot" {
            model.clone_from(f["data"]["projects"].as_array().unwrap());
        } else if f["event"] == "project.added" || f["event"] == "project.updated" {
            let p = f["data"]["project"].clone();
            model.retain(|x| x["id"] != p["id"]);
            model.push(p);
        } else if f["event"] == "project.removed" {
            model.retain(|x| x["id"] != f["data"]["projectId"]);
        }
    }
    model.retain(|p| p["listed"] == true);
    model.sort_by_key(|p| std::cmp::Reverse(p["lastActiveAt"].as_u64().unwrap_or(0)));
    model
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect()
}

fn wait_projects(c: &mut Client, what: &str, want: &[&str]) {
    for _ in 0..200 {
        c.drain(Duration::from_millis(25));
        if page_projects(&c.log) == want {
            return;
        }
    }
    panic!("{what}: {:?}", page_projects(&c.log));
}

#[test]
fn the_folder_list_holds_the_persons_projects_only_most_recently_used_first() {
    let b = Bench::new("folder-list");
    let dev = b.home.join("Dev");
    // The person's own projects: a repository and a plain folder, used at different times.
    let atlas = dev.join("atlas");
    fs::create_dir_all(atlas.join(".git")).unwrap();
    fs::write(atlas.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let notes = dev.join("notes");
    fs::create_dir_all(&notes).unwrap();
    transcript_at(&b, &atlas, U1, "cli", "2026-01-05T10:00:00.000Z");
    transcript_at(&b, &notes, U2, "cli", "2026-03-05T10:00:00.000Z");
    // What Claude Desktop does not offer: a temporary folder (a bench), its own scratch workspace, a data folder of this
    // instance, a folder that no longer exists, and one whose only conversation was deleted in Desktop.
    let bench = b.root.join("bench-claude");
    fs::create_dir_all(&bench).unwrap();
    transcript_at(&b, &bench, U3, "cli", "2026-04-01T10:00:00.000Z");
    let scratch = b.home.join(
        "Library/Application Support/Claude/scratch-workspaces/a1/b2/scratch-2026-11-10-79fcf3",
    );
    fs::create_dir_all(&scratch).unwrap();
    transcript_at(
        &b,
        &scratch,
        U4,
        "claude-desktop",
        "2026-04-02T10:00:00.000Z",
    );
    let own = b.data.join("discussions/d1");
    fs::create_dir_all(&own).unwrap();
    transcript_at(&b, &own, U5, "sdk-cli", "2026-04-03T10:00:00.000Z");
    transcript_at(&b, &dev.join("gone"), U6, "cli", "2026-04-04T10:00:00.000Z");
    let erased = dev.join("erased");
    fs::create_dir_all(&erased).unwrap();
    transcript_at(
        &b,
        &erased,
        U7,
        "claude-desktop",
        "2026-04-05T10:00:00.000Z",
    );
    desktop_file(&index_dir(&b), "d4", U4, true, "Scratch");
    // A conversation in the office in a temporary folder: its project is there while it is (its room needs it).
    let live = b.root.join("live-try");
    fs::create_dir_all(&live).unwrap();
    let p = Sleeper::new();
    b.write_session(p.pid(), U8, &live, "idle", &[]);
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    wait_lists(&mut c, "indexed", |a, r| a.len() == 1 && r.len() == 6);
    wait_projects(&mut c, "first start", &["live-try", "notes", "atlas"]);
    assert!(
        !c.log
            .iter()
            .any(|f| f.to_string().contains(b.root.to_str().unwrap())),
        "no absolute path reaches the page"
    );
    assert_frames_valid(&c.log);
    // The conversation ends and leaves the office: its temporary folder leaves the list.
    b.remove_session(p.pid());
    drop(p);
    assert_eq!(e.term(), Some(0));
    let mut e = b.start(&["--no-agents-cli", "--archive-after-ms", "200"]);
    let mut c = e.client();
    let (_, snap) = c.hello();
    // The others stay known (their rooms, archives and memories keep them), just not listed.
    let bench_project = snap["data"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "bench-claude")
        .expect("still known");
    assert!(bench_project["listed"].is_null(), "{bench_project}");
    wait_projects(&mut c, "after restart", &["notes", "atlas"]);
}

#[test]
fn an_index_that_appears_after_start_is_picked_up() {
    let b = Bench::new("desktop-tardif");
    setup_desktop(&b);
    fs::remove_dir_all(b.home.join("Library")).unwrap();
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    c.hello();
    wait_lists(&mut c, "sans index", |a, r| a.is_empty() && r.len() == 4);
    // Desktop is launched after Shelltown: its folders and index appear.
    let dir = index_dir(&b);
    desktop_file(&dir, "d1", U1, false, "Titre de Desktop");
    desktop_file(&dir, "d2", U2, true, "Archivée");
    wait_lists(&mut c, "with index", |a, r| a.len() == 1 && r.len() == 2);
}
