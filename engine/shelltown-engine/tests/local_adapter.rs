//! The claude-local adapter on a fake `~/.claude`: session files, transcripts, real pids.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::time::Duration;

fn hello_with_session(
    b: &Bench,
    uuid: &str,
    pid: u32,
    cwd: &std::path::Path,
    status: &str,
    extra: &[&str],
) -> (Engine, Client, String) {
    b.write_session(pid, uuid, cwd, status, &[]);
    let mut e = b.start(extra);
    let mut c = e.client();
    let (_, snapshot) = c.hello();
    let id = session_in(&snapshot, uuid)["id"]
        .as_str()
        .unwrap()
        .to_string();
    (e, c, id)
}

#[test]
fn session_appears_in_the_room_of_its_project_without_any_path() {
    let b = Bench::new("apparition");
    let repo = b.repo("atlas", "refonte");
    fs::create_dir_all(repo.join("moteur")).unwrap();
    let mut p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo.join("moteur"), "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    assert_eq!(session["source"], "claude-local");
    assert_eq!(session["state"], "idle");
    assert_eq!(session["processAlive"], true);
    assert_eq!(session["provider"]["entry"], "interactive");
    assert_eq!(session["branch"], "refonte");
    assert_eq!(session["workdir"], "moteur");
    assert_eq!(session["capabilities"]["canRead"]["modes"][0], "transcript");
    assert_eq!(session["capabilities"]["canApprove"]["allowed"], false);
    assert!(session["capabilities"]["canApprove"]["reason"].is_object());
    assert_eq!(session["capabilities"]["canStop"]["allowed"], false);
    let room = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == session["roomId"])
        .unwrap();
    assert_eq!(room["kind"], "project");
    assert_eq!(room["name"], "atlas");
    assert_eq!(room["activeSessions"], 1);
    let theme = room["theme"].as_str().unwrap();
    assert!([
        "bois",
        "studio",
        "bistrot",
        "asie",
        "trattoria",
        "loft",
        "deco",
        "nuit"
    ]
    .contains(&theme));
    let project = s["data"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == session["projectId"])
        .unwrap();
    assert_eq!(project["name"], "atlas");
    assert_eq!(project["kind"], "git");
    assert!(project["hint"].as_str().unwrap().starts_with('…'));
    // No absolute path, no pid, no socket towards a client: the validator checks this too.
    let text = s.to_string();
    assert!(
        !text.contains(b.root.to_str().unwrap()),
        "absolute path sent"
    );
    assert!(!text.contains("do-not-read"));
    assert_frames_valid(&c.log);
    p.kill();
}

#[test]
fn new_session_arrives_as_an_event_and_builds_its_room_first() {
    let b = Bench::new("arrivee");
    let repo = b.repo("boreal", "main");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let added = c.wait_event("session.added", |_| true);
    assert_eq!(added["data"]["session"]["provider"]["sessionId"], UUID_A);
    let frames = &c.log;
    let room_at = frames
        .iter()
        .position(|f| f["event"] == "room.added")
        .expect("room built");
    let project_at = frames
        .iter()
        .position(|f| f["event"] == "project.added")
        .expect("project added");
    let session_at = frames
        .iter()
        .position(|f| f["event"] == "session.added")
        .unwrap();
    assert!(
        project_at < session_at && room_at < session_at,
        "the room exists before the character"
    );
    assert_frames_valid(frames);
}

#[test]
fn a_room_goes_as_soon_as_its_last_conversation_is_archived_and_comes_back_with_undo() {
    // The person archives the last conversation of a room: the room goes at once, not after the linger kept for a conversation
    // that only moves to another room (a minute by default, ten here).
    let b = Bench::new("archive-room");
    let repo = b.repo("quartz", "main");
    let mut p = Sleeper::new();
    let (mut e, mut c, id) = hello_with_session(
        &b,
        UUID_A,
        p.pid(),
        &repo,
        "idle",
        &["--archive-after-ms", "600000", "--room-linger-ms", "600000"],
    );
    let room = c.ok("session.details", json!({"sessionId": id}))["session"]["roomId"]
        .as_str()
        .unwrap()
        .to_string();
    // Its process ends: it stops, and stays in the office (filed automatically only much later here).
    b.remove_session(p.pid());
    p.kill();
    c.wait_state(&id, "stopped");
    let mark = c.log.len();
    c.ok(
        "session.archive",
        json!({"sessionId": id, "archived": true}),
    );
    c.rewind(mark);
    c.wait_event("room.removed", |f| f["data"]["roomId"] == room.as_str());
    // Undo: the conversation comes back to its room, which shows again first, at its place.
    let mark = c.log.len();
    c.ok(
        "session.archive",
        json!({"sessionId": id, "archived": false}),
    );
    c.rewind(mark);
    c.wait_event("room.added", |f| f["data"]["room"]["id"] == room.as_str());
    let _ = e.term();
}

#[test]
fn the_whole_life_of_a_session_follows_the_truth_rule() {
    let b = Bench::new("vie");
    let repo = b.repo("cobalt", "main");
    let mut p = Sleeper::new();
    let (mut e, mut c, id) = hello_with_session(
        &b,
        UUID_A,
        p.pid(),
        &repo,
        "idle",
        &["--archive-after-ms", "100", "--room-linger-ms", "100"],
    );
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"doneHoldMs": 300, "breakAfterMs": 800}}),
    );

    // The agent is working.
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    b.append(&repo, UUID_A, &[line_human("u1", "Fais le ménage")]);
    let working = c.wait_state(&id, "working");
    // The patch carries only what changes: the source may stay the previous one.
    assert!(
        working["data"]["patch"]
            .get("stateSource")
            .is_none_or(|s| s == "process" || s == "transcript"),
        "{working}"
    );

    // It launches a command: tool bubble, terminal icon, tool bar.
    let mark = c.log.len();
    b.append(
        &repo,
        UUID_A,
        &[line_tool(
            "m1",
            "toolu_1",
            "Bash",
            json!({"command": "npm test", "description": "tests"}),
        )],
    );
    let tool = c.wait_state(&id, "tool");
    assert_eq!(tool["data"]["patch"]["currentTool"]["name"], "Bash");
    assert_eq!(tool["data"]["patch"]["currentTool"]["icon"], "terminal");
    assert_eq!(tool["data"]["patch"]["currentTool"]["summary"], "npm test");
    assert_eq!(tool["data"]["patch"]["currentTool"]["toolUseId"], "toolu_1");
    assert_eq!(tool["data"]["patch"]["terminal"]["commandActive"], true);
    let after_tool = c.log.len();
    c.rewind(mark);
    let stat = c.wait_event("toolstat.updated", |f| f["data"]["tool"]["name"] == "Bash");
    c.rewind(after_tool);
    assert_eq!(stat["data"]["tool"]["count"], 1);
    assert_eq!(stat["data"]["tool"]["activeCount"], 1);

    // It asks for a permission: raised hand, priority over everything, and immediately.
    b.write_session(
        p.pid(),
        UUID_A,
        &repo,
        "waiting",
        &[("waitingFor", json!("permission prompt"))],
    );
    let wait = c.wait_state(&id, "waiting_permission");
    assert_eq!(wait["data"]["patch"]["waiting"]["kind"], "permission");
    assert_eq!(wait["data"]["patch"]["stateSource"], "process");
    c.wait_event("usage.updated", |f| {
        f["data"]["usage"]["counters"]["waiting"] == 1
    });

    // Answer at the terminal: it resumes its tool.
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    c.wait_state(&id, "tool");
    b.append(&repo, UUID_A, &[line_result("toolu_1", "ok")]);
    let back = c.wait_state(&id, "working");
    assert_eq!(back["data"]["patch"]["currentTool"], json!(null));
    assert_eq!(back["data"]["patch"]["terminal"]["commandActive"], false);

    // End of turn, proven: small celebration, then rest, then break.
    b.append(&repo, UUID_A, &[line_text("m2", "C'est fait.")]);
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    c.wait_state(&id, "done");
    c.wait_state(&id, "idle");
    c.wait_state(&id, "break");

    // It goes back to work from the break.
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    c.wait_state(&id, "working");
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    c.wait_state(&id, "idle");
    assert_eq!(
        c.ok("session.details", json!({"sessionId": id}))["session"]["stateSource"],
        "process",
        "without proof of end of turn, the process speaks"
    );

    // Clean exit: the process removes its file. It tidies up and goes to the archives.
    let mark = c.log.len();
    b.remove_session(p.pid());
    p.kill();
    let stopped = c.wait_state(&id, "stopped");
    assert_eq!(stopped["data"]["patch"]["processAlive"], false);
    // With these test delays, archiving can fall in the same merge window as the stop.
    c.rewind(mark);
    let archived = c.wait_event("session.updated", |f| {
        f["data"]["sessionId"] == id.as_str() && f["data"]["patch"]["archived"] == true
    });
    assert!(archived["data"]["patch"]["archivedAt"].is_u64());
    let room = c.wait_event("room.removed", |_| true);
    assert!(room["data"]["roomId"].is_string());
    assert_eq!(c.ok("session.list", json!({"archived": true}))["total"], 1);

    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
    let _ = e.term();
}

#[test]
fn process_killed_while_working_is_unknown_with_a_reason() {
    let b = Bench::new("sigkill");
    let repo = b.repo("delta", "main");
    let mut p = Sleeper::new();
    let (_e, mut c, id) = hello_with_session(&b, UUID_A, p.pid(), &repo, "busy", &[]);
    // SIGKILL: the file stays on disk.
    p.kill();
    let lost = c.wait_state(&id, "unknown");
    assert_eq!(
        lost["data"]["patch"]["stateReason"]["code"],
        "state.process_lost"
    );
    assert_eq!(lost["data"]["patch"]["processAlive"], false);
    assert!(
        b.claude
            .join("sessions")
            .join(format!("{}.json", p.pid()))
            .exists(),
        "Shelltown touches nothing"
    );
}

#[test]
fn absent_pid_after_idle_is_not_the_end() {
    let b = Bench::new("pid");
    let repo = b.repo("echo", "main");
    let mut p = Sleeper::new();
    let (_e, mut c, id) = hello_with_session(&b, UUID_A, p.pid(), &repo, "idle", &[]);
    c.ok(
        "settings.set",
        json!({"scope": "engine", "values": {"breakAfterMs": 500}}),
    );
    p.kill();
    let gone = c.wait_event("session.updated", |f| {
        f["data"]["sessionId"] == id.as_str() && f["data"]["patch"]["processAlive"] == false
    });
    assert!(
        gone["data"]["patch"]
            .get("state")
            .is_none_or(|s| s != "stopped" && s != "unknown"),
        "{gone}"
    );
    c.wait_state(&id, "break");
    let seen = c.drain(Duration::from_millis(300));
    assert!(
        !seen
            .iter()
            .any(|f| f["data"]["patch"]["state"] == "stopped"),
        "not finished for all that"
    );
    assert!(!seen.iter().any(|f| f["data"]["patch"]["archived"] == true));
}

#[test]
fn stale_file_of_a_dead_process_at_startup_is_recognized() {
    let b = Bench::new("perime");
    let repo = b.repo("foxtrot", "main");
    let mut p = Sleeper::new();
    let pid = p.pid();
    p.kill();
    b.write_session(pid, UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    assert_eq!(session["state"], "unknown");
    assert_eq!(session["processAlive"], false);
    assert_eq!(session["stateReason"]["code"], "state.process_lost");
}

#[test]
fn reused_pid_is_not_mistaken_for_the_old_session() {
    let b = Bench::new("reutilise");
    let repo = b.repo("golf", "main");
    let p = Sleeper::new();
    // The file says the session started an hour ago, well before this process: the pid was reused.
    b.write_session(
        p.pid(),
        UUID_A,
        &repo,
        "busy",
        &[("startedAt", json!(now_ms() - 3_600_000))],
    );
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    assert_eq!(session_in(&s, UUID_A)["processAlive"], false);
}

#[test]
fn clear_keeps_the_character_and_changes_only_the_provider_id() {
    let b = Bench::new("clear");
    let repo = b.repo("hotel", "main");
    let p = Sleeper::new();
    let (_e, mut c, id) = hello_with_session(&b, UUID_A, p.pid(), &repo, "idle", &[]);
    c.ok("transcript.subscribe", json!({"sessionId": id}));
    b.append(
        &repo,
        UUID_A,
        &[line_human("u1", "Avant"), line_text("m1", "Réponse")],
    );
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["role"] == "assistant"
    });
    // `/clear`: same process, new identifier.
    let mark = c.log.len();
    b.write_session(p.pid(), UUID_B, &repo, "idle", &[]);
    let changed = c.wait_event("session.updated", |f| {
        f["data"]["sessionId"] == id.as_str()
            && f["data"]["patch"]["provider"]["sessionId"] == UUID_B
    });
    assert_eq!(changed["data"]["sessionId"], id.as_str());
    c.rewind(mark);
    let notice = c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["label"]["code"] == "notice.conversation_reset"
    });
    assert_eq!(notice["data"]["message"]["role"], "system");
    b.append(&repo, UUID_B, &[line_human("u2", "Après")]);
    let after = c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Après"
    });
    assert_eq!(
        after["data"]["sessionId"],
        id.as_str(),
        "the conversation continues in the same place"
    );
    // A single session in the world.
    assert_eq!(
        c.ok("session.list", json!({"limit": 50}))["sessions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}));
    assert_eq!(
        page["messages"].as_array().unwrap().len(),
        4,
        "before, answer, marker, after"
    );
}

#[test]
fn worktrees_of_a_repository_share_one_room() {
    let b = Bench::new("worktree");
    let repo = b.repo("india", "main");
    let tree = b.worktree(&repo, "cache", "refonte-cache");
    let other = b.repo("juliet", "main");
    let p1 = Sleeper::new();
    let p2 = Sleeper::new();
    let p3 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &repo, "idle", &[]);
    b.write_session(p2.pid(), UUID_B, &tree, "idle", &[]);
    b.write_session(p3.pid(), UUID_C, &other, "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let a = session_in(&s, UUID_A);
    let t = session_in(&s, UUID_B);
    let o = session_in(&s, UUID_C);
    assert_eq!(a["roomId"], t["roomId"], "same repository, same room");
    assert_ne!(a["roomId"], o["roomId"]);
    assert_eq!(t["worktree"], "cache");
    assert_eq!(t["branch"], "refonte-cache");
    assert_eq!(a["branch"], "main");
    assert_ne!(a["seat"], t["seat"], "each has their own desk");
    let room = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == a["roomId"])
        .unwrap();
    assert_eq!(room["activeSessions"], 2);
    let project = s["data"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == a["projectId"])
        .unwrap();
    assert_eq!(project["worktrees"], 2);
}

#[test]
fn session_in_the_home_folder_goes_to_the_hot_desks() {
    let b = Bench::new("commun");
    fs::create_dir_all(&b.home).unwrap();
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &b.home, "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    assert_eq!(session["projectId"], json!(null));
    let room = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == session["roomId"])
        .unwrap();
    assert_eq!(room["kind"], "hotdesks");
    assert_eq!(room["projectId"], json!(null));
    // Capabilities of a session with no project: the person's own files only, and the answer says it cannot see the session.
    let caps = c.ok(
        "capabilities.get",
        json!({"sessionId": session["id"].as_str().unwrap()}),
    );
    assert_eq!(caps["projectId"], json!(null));
    assert_eq!(caps["repoState"], json!(null));
    assert_eq!(caps["live"]["reason"], "not_driven");
}

#[test]
fn room_keeps_its_place_and_theme_across_restarts_and_new_rooms_go_after() {
    let b = Bench::new("place");
    let r1 = b.repo("kilo", "main");
    let r2 = b.repo("lima", "main");
    let p1 = Sleeper::new();
    let p2 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &r1, "idle", &[]);
    b.write_session(p2.pid(), UUID_B, &r2, "idle", &[]);
    let (place1, place2, theme1, id1) = {
        let mut e = b.start(&[]);
        let mut c = e.client();
        let (_, s) = c.hello();
        let room_of = |uuid: &str| {
            s["data"]["rooms"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == session_in(&s, uuid)["roomId"])
                .unwrap()
                .clone()
        };
        let (a, d) = (room_of(UUID_A), room_of(UUID_B));
        // The theme and name changed by hand survive too.
        c.ok("room.setTheme", json!({"roomId": a["id"], "theme": "nuit"}));
        assert_eq!(
            c.error_code(
                "room.setTheme",
                json!({"roomId": a["id"], "theme": "../evil"})
            ),
            "theme_unknown"
        );
        e.term();
        (
            (a["row"].clone(), a["order"].clone()),
            (d["row"].clone(), d["order"].clone()),
            a["theme"].clone(),
            a["id"].clone(),
        )
    };
    assert_ne!(place1, place2);
    let _ = theme1;
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let room = s["data"]["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id1)
        .unwrap();
    assert_eq!((room["row"].clone(), room["order"].clone()), place1);
    assert_eq!(room["theme"], "nuit");
    assert_eq!(room["themeIsCustom"], true);
    assert_eq!(
        session_in(&s, UUID_A)["roomId"],
        id1,
        "same room, same session"
    );
}

#[test]
fn messages_go_only_to_subscribers_and_rev_equals_seq() {
    let b = Bench::new("abonnes");
    let repo = b.repo("mike", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start_clients(&[], 2);
    let mut reader = e.client();
    let mut world = e.client();
    let (_, s) = reader.hello();
    world.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let sub = reader.ok("transcript.subscribe", json!({"sessionId": id}));
    assert_eq!(sub["resyncRequired"], false);
    b.append(
        &repo,
        UUID_A,
        &[
            line_human("u1", "Bonjour"),
            line_tool(
                "m1",
                "toolu_9",
                "Read",
                json!({"file_path": repo.join("src/a.rs").to_str().unwrap()}),
            ),
        ],
    );
    let human = reader.wait_event("message.upserted", |f| {
        f["data"]["message"]["role"] == "human"
    });
    assert_eq!(
        human["seq"], human["data"]["message"]["rev"],
        "Message.rev equals seq"
    );
    assert_eq!(human["data"]["message"]["origin"], "terminal");
    let tool = reader.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["kind"] == "tool"
    });
    assert_eq!(
        tool["data"]["message"]["blocks"][0]["input"]["summary"], "src/a.rs",
        "path relative to the project"
    );
    assert_eq!(
        tool["data"]["message"]["blocks"][0]["outputTiming"],
        "final_only"
    );
    assert!(!tool.to_string().contains(b.root.to_str().unwrap()));
    // The result joins its block, in the same message.
    b.append(&repo, UUID_A, &[line_result("toolu_9", "contenu")]);
    let joined = reader.wait_event("message.upserted", |f| {
        f["data"]["message"]["id"] == tool["data"]["message"]["id"]
            && f["data"]["message"]["blocks"][0]["status"] == "done"
    });
    assert!(joined["seq"].as_u64().unwrap() > tool["seq"].as_u64().unwrap());
    // The other client saw nothing: 100 sessions do not flood the world.
    world.drain(Duration::from_millis(200));
    assert!(
        !world.log.iter().any(|f| f["event"] == "message.upserted"),
        "message sent to a non-subscriber"
    );
    // Unsubscribing cuts the stream.
    reader.ok("transcript.unsubscribe", json!({"sessionId": id}));
    b.append(&repo, UUID_A, &[line_text("m2", "Encore")]);
    let after = reader.drain(Duration::from_millis(300));
    assert!(!after.iter().any(|f| f["event"] == "message.upserted"));
    // After a reconnection, `sinceRev` gives what was missed.
    let again = reader.ok(
        "transcript.subscribe",
        json!({"sessionId": id, "sinceRev": joined["seq"]}),
    );
    assert_eq!(again["changed"].as_array().unwrap().len(), 1);
    assert_eq!(again["changed"][0]["blocks"][0]["text"], "Encore");
    assert_frames_valid(
        &reader
            .log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

#[test]
fn page_and_search_come_from_the_base_with_secrets_masked() {
    let b = Bench::new("page");
    let repo = b.repo("november", "main");
    let p = Sleeper::new();
    let secret = concat!("ghp", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    b.append(
        &repo,
        UUID_A,
        &[
            line_human(
                "u1",
                &format!("Voici le jeton {secret} pour le déploiement"),
            ),
            line_text("m1", "Le déploiement est parti"),
        ],
    );
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    // Catching up on the transcript may take a moment.
    let mut total = 0;
    for _ in 0..100 {
        total = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}))["total"]
            .as_u64()
            .unwrap();
        if total == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(total, 2);
    let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}));
    assert_eq!(page["olderCursor"], json!(null));
    let human = &page["messages"][0];
    assert_eq!(human["redactions"], 1);
    assert!(human["blocks"][0]["text"]
        .as_str()
        .unwrap()
        .contains("[secret masked]"));
    assert!(
        !page.to_string().contains(secret),
        "secret sent to a client"
    );

    let hits = c.ok("search", json!({"query": "deploiement"}));
    assert_eq!(
        hits["hits"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|h| h["kind"] == "message")
            .count(),
        2
    );
    assert!(hits["hits"][0]["snippet"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["match"] == true));
    let none = c.ok(
        "search",
        json!({"query": "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"}),
    );
    assert_eq!(
        none["hits"].as_array().unwrap().len(),
        0,
        "secret findable in the index"
    );
    assert_eq!(
        c.error_code(
            "transcript.page",
            json!({"sessionId": id, "cursor": "forgé"})
        ),
        "bad_request"
    );
    assert_eq!(
        c.error_code("transcript.page", json!({"sessionId": "ses_inconnue"})),
        "not_found"
    );
    assert_eq!(
        c.error_code(
            "session.send",
            json!({"sessionId": id, "clientMessageId": "client-0001", "text": "x"})
        ),
        "capability_denied"
    );
    assert_eq!(
        c.error_code(
            "session.stop",
            json!({"sessionId": id, "mode": "interrupt"})
        ),
        "capability_denied"
    );
    assert_eq!(
        c.error_code(
            "session.archive",
            json!({"sessionId": id, "archived": true})
        ),
        "session_active"
    );
}

#[test]
fn the_review_follows_the_transcript_and_shows_the_next_edit_of_the_agent() {
    let b = Bench::new("revue");
    let repo = b.repo("november", "main");
    let root = repo.display().to_string();
    let p = Sleeper::new();
    b.append(
        &repo,
        UUID_A,
        &[
            line_human("u1", "Corrige la durée"),
            line_tool("m1", "toolu_1", "Edit", json!({"file_path": format!("{root}/src/ttl.ts"), "old_string": "const TTL = 1800;", "new_string": "const TTL = 30 * 60;"})),
            line_result("toolu_1", "The file has been updated"),
            line_tool("m2", "toolu_2", "Bash", json!({"command": "npm test"})),
            json!({"type": "user", "uuid": "r-toolu_2", "timestamp": "2026-11-07T00:45:00.000Z",
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_2", "content": "Exit code 1\n1 failing", "is_error": true}]}}),
        ],
    );
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let changes = |c: &mut Client, want_files: usize, want_edits: u64| {
        for _ in 0..100 {
            let r = c.ok("session.changes", json!({"sessionId": id}));
            if r["files"].as_array().unwrap().len() == want_files
                && r["files"][0]["edits"].as_u64() == Some(want_edits)
            {
                return r;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the review never reached {want_files} file(s) with {want_edits} edit(s)");
    };
    let r = changes(&mut c, 1, 1);
    assert_eq!(
        r["files"][0]["path"]["display"], "src/ttl.ts",
        "relative to the project, never absolute"
    );
    assert_eq!(
        r["files"][0]["hunks"][0]["lines"],
        json!(["-const TTL = 1800;", "+const TTL = 30 * 60;"])
    );
    assert_eq!(r["checks"][0]["command"], "npm test");
    assert_eq!(r["checks"][0]["outcome"], "failed");
    assert_eq!(r["checks"][0]["exitCode"], 1);
    assert!(
        !r.to_string().contains(&root),
        "no absolute path in the answer"
    );

    // The agent edits again: the same file, one more call, the check now passes.
    b.append(
        &repo,
        UUID_A,
        &[
            line_tool("m3", "toolu_3", "Edit", json!({"file_path": format!("{root}/src/ttl.ts"), "old_string": "30 * 60", "new_string": "SESSION_MINUTES * 60"})),
            line_result("toolu_3", "The file has been updated"),
            line_tool("m4", "toolu_4", "Bash", json!({"command": "npm test"})),
            line_result("toolu_4", "1 passed"),
        ],
    );
    let r = changes(&mut c, 1, 2);
    assert_eq!(r["files"][0]["hunks"].as_array().unwrap().len(), 2);
    assert_eq!(
        r["files"][0]["hunks"][1]["lines"],
        json!(["-30 * 60", "+SESSION_MINUTES * 60"])
    );
    let outcomes: Vec<_> = r["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, vec!["failed", "passed"]);
}

#[test]
fn a_chosen_look_role_and_desk_survive_a_restart() {
    let b = Bench::new("persona");
    let repo = b.repo("oscar", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    b.append(&repo, UUID_A, &[line_human("u1", "Bonjour")]);
    let look = json!({"skin": 2, "hair": 5, "style": "bun", "shirt": 6, "pants": 1, "accessory": "glasses", "tie": 3});
    let id = {
        let mut e = b.start(&[]);
        let mut c = e.client();
        let (_, s) = c.hello();
        let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
        assert!(session_in(&s, UUID_A)["persona"].is_null());
        let r = c.ok(
            "session.customize",
            json!({"sessionId": id, "role": "Architecte", "look": look, "desk": ["plant", "mug"]}),
        );
        assert_eq!(r["session"]["persona"]["role"], "Architecte");
        assert_eq!(
            c.error_code(
                "session.customize",
                json!({"sessionId": id, "look": {"skin": 9, "hair": 0, "style": "bun", "shirt": 0, "pants": 0, "accessory": "none", "tie": 0}})
            ),
            "bad_request"
        );
        assert_eq!(
            c.error_code(
                "session.customize",
                json!({"sessionId": id, "desk": ["plant", "photo", "mug", "lamp"]})
            ),
            "bad_request"
        );
        // The engine flushes its pending changes before stopping.
        assert_eq!(e.term(), Some(0));
        id
    };
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    assert_eq!(session["id"], id.as_str());
    assert_eq!(session["persona"]["role"], "Architecte");
    assert_eq!(session["persona"]["look"], look);
    assert_eq!(session["persona"]["desk"], json!(["plant", "mug"]));
    // Everything off is a choice (issue #79): a bare desk, kept, never replaced by the draw.
    let r = c.ok("session.customize", json!({"sessionId": id, "desk": []}));
    assert_eq!(r["session"]["persona"]["desk"], json!([]));
    assert_eq!(e.term(), Some(0));
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    assert_eq!(session_in(&s, UUID_A)["persona"]["desk"], json!([]));
    // Going back to the origin erases everything: `desk: null` is the draw again.
    let r = c.ok(
        "session.customize",
        json!({"sessionId": id, "role": null, "look": null, "desk": null}),
    );
    assert!(r["session"]["persona"].is_null());
}

#[test]
fn restart_reads_only_what_was_appended_and_keeps_the_same_session() {
    let b = Bench::new("increment");
    let repo = b.repo("oscar", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut lines = Vec::new();
    for i in 0..200 {
        lines.push(line_human(&format!("u{i}"), &format!("Message {i}")));
    }
    b.append(&repo, UUID_A, &lines);
    let size_before = fs::metadata(b.transcript_path(&repo, UUID_A))
        .unwrap()
        .len();
    let id = {
        let mut e = b.start(&[]);
        let mut c = e.client();
        let (_, s) = c.hello();
        let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
        for _ in 0..200 {
            let stats = c.ok("diag.stats", json!({}));
            if stats["stats"]["transcripts"]["bytesRead"].as_u64().unwrap() >= size_before {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            c.ok("transcript.page", json!({"sessionId": id, "limit": 1}))["total"],
            200
        );
        assert_eq!(e.term(), Some(0));
        id
    };
    b.append(
        &repo,
        UUID_A,
        &[line_human("u-apres", "Après le redémarrage")],
    );
    let size_after = fs::metadata(b.transcript_path(&repo, UUID_A))
        .unwrap()
        .len();
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    assert_eq!(
        session_in(&s, UUID_A)["id"],
        id.as_str(),
        "same session after a restart"
    );
    let mut total = 0;
    for _ in 0..100 {
        total = c.ok("transcript.page", json!({"sessionId": id, "limit": 1}))["total"]
            .as_u64()
            .unwrap();
        if total == 201 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(total, 201, "no duplicate, only one more line");
    let stats = c.ok("diag.stats", json!({}))["stats"]["transcripts"].clone();
    let read = stats["bytesRead"].as_u64().unwrap();
    assert!(
        read <= size_after - size_before,
        "reread {read} bytes for {} added",
        size_after - size_before
    );
    assert_eq!(stats["fullRereads"], 0);
}

#[test]
fn appended_lines_are_read_incrementally_with_a_partial_last_line() {
    use std::io::Write;
    let b = Bench::new("partielle");
    let repo = b.repo("papa", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    c.ok("transcript.subscribe", json!({"sessionId": id}));
    let line = line_human("u1", "Une ligne en deux morceaux").to_string();
    let path = b.transcript_path(&repo, UUID_A);
    let (head, tail) = line.split_at(line.len() / 2);
    fs::write(&path, head).unwrap();
    let seen = c.drain(Duration::from_millis(300));
    assert!(
        !seen.iter().any(|f| f["event"] == "message.upserted"),
        "incomplete line read too early"
    );
    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(f, "{tail}").unwrap();
    let got = c.wait_event("message.upserted", |_| true);
    assert_eq!(
        got["data"]["message"]["blocks"][0]["text"],
        "Une ligne en deux morceaux"
    );
    // Broken line, unknown type: counted, never fatal.
    writeln!(f, "{{cassée").unwrap();
    writeln!(f, "{{\"type\":\"type-du-futur\",\"x\":1}}").unwrap();
    writeln!(f, "{}", line_human("u2", "Encore là")).unwrap();
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Encore là"
    });
    let stats = c.ok("diag.stats", json!({}))["stats"]["transcripts"].clone();
    assert_eq!(stats["linesBroken"], 1);
    assert!(stats["linesIgnored"].as_u64().unwrap() >= 1);
    assert!(stats["filesWatched"].as_u64().unwrap() >= 1);
}

#[test]
fn first_run_of_claude_creates_the_folders_and_the_session_is_still_seen() {
    // Nothing exists yet: no `sessions/`, no `projects/`, not even `.claude`. No timer: a short session
    // would be over before it rings.
    let b = Bench::new("premier");
    fs::remove_dir_all(&b.claude).unwrap();
    let repo = b.repo("delta", "main");
    let p = Sleeper::new();
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    c.hello();
    let started = std::time::Instant::now();
    fs::create_dir_all(b.claude.join("sessions")).unwrap();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let added = c.wait_event("session.added", |_| true);
    assert_eq!(added["data"]["session"]["provider"]["sessionId"], UUID_A);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let id = added["data"]["session"]["id"].as_str().unwrap().to_string();
    c.ok("transcript.subscribe", json!({"sessionId": id}));
    b.append(&repo, UUID_A, &[line_human("u1", "Tout premier message")]);
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Tout premier message"
    });
    // `sessions/` disappears and comes back: tracking resumes.
    fs::remove_dir_all(b.claude.join("sessions")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    fs::create_dir_all(b.claude.join("sessions")).unwrap();
    let p2 = Sleeper::new();
    b.write_session(p2.pid(), UUID_B, &repo, "idle", &[]);
    let again = c.wait_event("session.added", |f| {
        f["data"]["session"]["provider"]["sessionId"] == UUID_B
    });
    assert_eq!(again["data"]["session"]["state"], "idle");
}

#[test]
fn truncated_transcript_is_reread_without_duplicates() {
    let b = Bench::new("tronque");
    let repo = b.repo("alpha", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    c.ok("transcript.subscribe", json!({"sessionId": id}));
    b.append(
        &repo,
        UUID_A,
        &[
            line_human("u1", "Un"),
            line_human("u2", "Deux"),
            line_human("u3", "Trois"),
        ],
    );
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Trois"
    });
    // The source rewrites its file, shorter: we start again from zero, without keeping the old one or doubling.
    let path = b.transcript_path(&repo, UUID_A);
    fs::write(&path, format!("{}\n", line_human("v1", "Nouveau"))).unwrap();
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Nouveau"
    });
    let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}));
    assert_eq!(page["total"], 1, "{page}");
    assert_eq!(page["messages"][0]["ordinal"], 0);
    assert_eq!(
        c.ok("diag.stats", json!({}))["stats"]["transcripts"]["fullRereads"],
        1
    );
    // Replaced for good (other inode), it also starts again from zero.
    let other = path.with_extension("tmp");
    fs::write(
        &other,
        format!(
            "{}\n{}\n",
            line_human("w1", "Remplacé 1"),
            line_human("w2", "Remplacé 2")
        ),
    )
    .unwrap();
    fs::rename(&other, &path).unwrap();
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Remplacé 2"
    });
    let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}));
    assert_eq!(page["total"], 2, "{page}");
}

#[test]
fn deleted_transcript_that_comes_back_is_followed_again() {
    let b = Bench::new("revenue");
    let repo = b.repo("foxtrot", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    c.ok("transcript.subscribe", json!({"sessionId": id}));
    b.append(&repo, UUID_A, &[line_human("u1", "Avant")]);
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Avant"
    });
    fs::remove_file(b.transcript_path(&repo, UUID_A)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    b.append(&repo, UUID_A, &[line_human("u2", "Après")]);
    c.wait_event("message.upserted", |f| {
        f["data"]["message"]["blocks"][0]["text"] == "Après"
    });
    assert_eq!(
        c.ok("transcript.page", json!({"sessionId": id, "limit": 10}))["total"],
        1,
        "the source erased everything"
    );
}

#[test]
fn stale_file_of_an_archived_session_does_not_bring_it_back() {
    let b = Bench::new("revenant");
    let repo = b.repo("golf", "main");
    let mut p = Sleeper::new();
    let pid = p.pid();
    b.write_session(pid, UUID_A, &repo, "busy", &[]);
    {
        let mut e = b.start(&["--no-agents-cli", "--no-history"]);
        let mut c = e.client();
        let (_, s) = c.hello();
        let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
        p.kill();
        c.wait_state(&id, "unknown");
        // It goes to the archives by hand: its file stays on disk, as after a SIGKILL.
        c.ok(
            "session.archive",
            json!({"sessionId": id, "archived": true}),
        );
        assert_eq!(e.term(), Some(0));
    }
    assert!(b
        .claude
        .join("sessions")
        .join(format!("{pid}.json"))
        .exists());
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    assert_eq!(
        s["data"]["sessions"].as_array().unwrap().len(),
        0,
        "{}",
        s["data"]["sessions"]
    );
    assert_eq!(c.ok("session.list", json!({"archived": true}))["total"], 1);
}

#[test]
fn count_only_writes_nothing_and_keeps_no_text() {
    let b = Bench::new("comptes");
    let repo = b.repo("bravo", "main");
    let p = Sleeper::new();
    let secret = concat!("PHRASE-PRIVEE-", "A-NE-PAS-GARDER");
    b.append(
        &repo,
        UUID_A,
        &[
            line_human("u1", secret),
            line_text("m1", secret),
            json!({"type": "custom-title", "customTitle": secret, "sessionId": UUID_A}),
        ],
    );
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[("name", json!(secret))]);
    let mut e = b.start(&["--count-only", "--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let mut parsed = 0;
    for _ in 0..200 {
        parsed = c.ok("diag.stats", json!({}))["stats"]["transcripts"]["linesParsed"]
            .as_u64()
            .unwrap();
        if parsed >= 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(parsed >= 3, "{parsed}");
    let page = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}));
    let details = c.ok("session.details", json!({"sessionId": id}));
    let everything = format!(
        "{} {} {}",
        page,
        details,
        c.log.iter().map(Value::to_string).collect::<String>()
    );
    assert!(!everything.contains(secret), "some text was kept");
    assert!(!b.data.exists(), "nothing is written to disk");
    assert_eq!(c.ok("diag.stats", json!({}))["stats"]["agentListCalls"], 0);
    assert_eq!(e.term(), Some(0));
    assert!(!b.data.exists());
}

#[test]
fn old_transcripts_are_indexed_in_the_background_as_archives() {
    let b = Bench::new("historique");
    let repo = b.repo("charlie", "main");
    let mut line = line_human("u1", "Ancienne conversation sur le cadastre");
    line["cwd"] = json!(repo.to_str().unwrap());
    b.append(
        &repo,
        UUID_A,
        &[
            line,
            json!({"type": "ai-title", "aiTitle": "Le cadastre", "sessionId": UUID_A}),
        ],
    );
    let mut e = b.start(&["--no-agents-cli"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    assert_eq!(
        s["data"]["sessions"].as_array().unwrap().len(),
        0,
        "an old session does not come back on stage"
    );
    let mut hits = 0;
    let mut result = json!(null);
    for _ in 0..300 {
        result = c.ok("search", json!({"query": "cadastre"}));
        hits = result["hits"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|h| h["kind"] == "message")
            .count();
        if hits > 0 && result["indexing"] == false {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(hits, 1, "{result}");
    let list = c.ok("session.list", json!({"archived": true}));
    assert_eq!(list["total"], 1);
    let old = &list["sessions"][0];
    assert_eq!(old["archived"], true);
    assert_eq!(old["processAlive"], false);
    assert_eq!(old["title"], "Le cadastre");
    assert!(old["projectId"].is_string(), "filed in its project: {old}");
    assert_eq!(
        c.ok(
            "transcript.page",
            json!({"sessionId": old["id"], "limit": 5})
        )["total"],
        1
    );
    // And if it comes back to life, it comes out of the archives, with its history.
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let added = c.wait_event("session.added", |_| true);
    assert_eq!(added["data"]["session"]["id"], old["id"]);
    assert_eq!(added["data"]["session"]["archived"], false);
}

#[test]
fn sec_web_media_scope() {
    // An output that is too long is kept next to the transcript. The path written in the line is hostile: `media.get`
    // only reads `<session>/tool-results/<name>`, never that path, and follows no link.
    let b = Bench::new("portee");
    let repo = b.repo("echo", "main");
    let p = Sleeper::new();
    let results = b.project_dir(&repo).join(UUID_A).join("tool-results");
    fs::create_dir_all(&results).unwrap();
    let secret = concat!("ghp", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    fs::write(results.join("sortie.txt"), format!("début {secret} fin")).unwrap();
    let outside = b.root.join("passwd.txt");
    fs::write(&outside, "CONTENU-INTERDIT").unwrap();
    let persisted = |id: &str, path: &str| {
        json!({"type": "user", "uuid": format!("r-{id}"), "timestamp": iso_now(), "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "<persisted-output>trop long"}]},
            "toolUseResult": {"stdout": "x", "persistedOutputPath": path, "persistedOutputSize": 10}})
    };
    b.append(
        &repo,
        UUID_A,
        &[
            line_tool("m1", "t1", "Bash", json!({"command": "a"})),
            persisted("t1", "/ailleurs/sortie.txt"),
            line_tool("m2", "t2", "Bash", json!({"command": "b"})),
            persisted("t2", outside.to_str().unwrap()),
            line_tool("m3", "t3", "Bash", json!({"command": "c"})),
            persisted("t3", "/ailleurs/lien.txt"),
        ],
    );
    std::os::unix::fs::symlink(&outside, results.join("lien.txt")).unwrap();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let mut page = json!(null);
    for _ in 0..200 {
        page = c.ok("transcript.page", json!({"sessionId": id, "limit": 50}));
        if page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| !m["blocks"][0]["result"]["fullMedia"].is_null())
            .count()
            == 3
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let media: Vec<String> = page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| {
            m["blocks"][0]["result"]["fullMedia"]["id"]
                .as_str()
                .map(str::to_string)
        })
        .collect();
    assert_eq!(media.len(), 3, "{page}");
    // The right name, in the right place: read, secret masked.
    let good = c.ok("media.get", json!({"mediaId": media[0]}));
    let text = good["data"].as_str().unwrap();
    assert!(!text.is_empty());
    let decoded = String::from_utf8_lossy(&base64_decode(text)).into_owned();
    assert!(decoded.contains("début"), "{decoded}");
    assert!(decoded.contains("[secret masked]"), "{decoded}");
    assert!(!decoded.contains(secret));
    // Hostile absolute path: only its name counts, and that name does not exist in the session folder.
    assert_eq!(
        c.error_code("media.get", json!({"mediaId": media[1]})),
        "media_expired"
    );
    // Link placed in the folder: not followed.
    assert_eq!(
        c.error_code("media.get", json!({"mediaId": media[2]})),
        "media_expired"
    );
    assert!(!c
        .log
        .iter()
        .any(|f| f.to_string().contains("CONTENU-INTERDIT")));
}

#[test]
fn sec_fifo_in_place_of_a_folder_blocks_nothing() {
    // Opening a FIFO without `O_NONBLOCK` waits for a writer forever: the engine would be frozen.
    let b = Bench::new("fifo-dossier");
    let repo = b.repo("hotel", "main");
    let p = Sleeper::new();
    // The project folder expected for this session is a FIFO.
    let name: String = repo
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let fifo =
        std::ffi::CString::new(b.claude.join("projects").join(&name).to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    c.hello();
    c.ok("settings.get", json!({}));
    // `sessions/` itself becomes a FIFO while running, then an event arrives on the parent.
    let sessions = b.claude.join("sessions");
    fs::remove_dir_all(&sessions).unwrap();
    let fifo = std::ffi::CString::new(sessions.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    fs::write(b.claude.join("temoin"), "x").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    c.ok("settings.get", json!({}));
    // The session file, replaced by a FIFO, does not get in the way either: see `sec_transcript_path_outside_root_refused`.
}

#[test]
fn entry_removed_from_the_agent_list_ends_the_session() {
    // `claude rm`: the session leaves the list, and it has no process. The source erased it.
    let b = Bench::new("rm");
    let repo = b.repo("india", "main");
    let list = b.root.join("liste.json");
    fs::write(&list, json!([{"id": "aaaa", "cwd": repo.to_str().unwrap(), "kind": "background", "startedAt": 1794013415103u64, "sessionId": UUID_A, "name": "fond", "state": "done"}]).to_string()).unwrap();
    let script = fake_claude(&b, &format!("cat \"{}\"", list.display()));
    let mut e = b.start(&[
        "--claude-bin",
        script.to_str().unwrap(),
        "--agents-every-ms",
        "100",
        "--archive-after-ms",
        "100000",
        "--no-history",
    ]);
    let mut c = e.client();
    c.hello();
    let added = c.wait_event("session.added", |_| true);
    let id = added["data"]["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(added["data"]["session"]["state"], "idle");
    fs::write(&list, "[]").unwrap();
    c.wait_state(&id, "stopped");
    assert_eq!(
        c.ok("session.details", json!({"sessionId": id}))["session"]["stateSource"],
        "agent_list"
    );
}

#[test]
fn sec_transcript_path_outside_root_refused() {
    let b = Bench::new("chemin");
    let repo = b.repo("quebec", "main");
    // Identifier forged as a path: the session does not exist for the engine.
    let p = Sleeper::new();
    fs::write(b.claude.join("sessions").join(format!("{}.json", p.pid())), json!({"pid": p.pid(), "sessionId": "../../../../etc/passwd", "cwd": repo.to_str().unwrap(), "status": "busy", "transcript_path": "/etc/passwd"}).to_string()).unwrap();
    // File whose name does not match the pid.
    fs::write(
        b.claude.join("sessions").join("1.json"),
        json!({"pid": 2, "sessionId": UUID_C, "status": "busy"}).to_string(),
    )
    .unwrap();
    // Transcript replaced by a link to a secret.
    let secret = b.root.join("secret.txt");
    fs::write(
        &secret,
        format!("{}\n", line_human("u1", "CONTENU-INTERDIT")),
    )
    .unwrap();
    let p2 = Sleeper::new();
    b.write_session(p2.pid(), UUID_A, &repo, "idle", &[]);
    std::os::unix::fs::symlink(&secret, b.transcript_path(&repo, UUID_A)).unwrap();
    // Transcript replaced by a FIFO: nothing must block.
    let p3 = Sleeper::new();
    b.write_session(p3.pid(), UUID_B, &repo, "idle", &[]);
    let fifo = std::ffi::CString::new(b.transcript_path(&repo, UUID_B).to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);

    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let sessions = s["data"]["sessions"].as_array().unwrap();
    assert_eq!(
        sessions.len(),
        2,
        "only the two valid sessions: {sessions:?}"
    );
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        c.ok("transcript.page", json!({"sessionId": id, "limit": 5}))["total"],
        0,
        "link followed"
    );
    assert!(!c
        .log
        .iter()
        .any(|f| f.to_string().contains("CONTENU-INTERDIT")));
    // The engine still answers: the FIFO did not block it.
    c.ok("settings.get", json!({}));
}

#[test]
fn sessions_without_git_and_hostile_names_are_neutralized() {
    let b = Bench::new("noms");
    let dir = b.root.join("code").join("dossier\u{202e}gnp");
    fs::create_dir_all(&dir).unwrap();
    let p = Sleeper::new();
    b.write_session(
        p.pid(),
        UUID_A,
        &dir,
        "idle",
        &[("name", json!("titre\u{1b}]52;c;ZXZpbA==\u{7}\nsuite"))],
    );
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let session = session_in(&s, UUID_A);
    assert_eq!(session["title"], "titre suite");
    let project = s["data"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == session["projectId"])
        .unwrap();
    assert_eq!(project["kind"], "folder");
    assert_eq!(project["name"], "dossiergnp");
    assert_frames_valid(&c.log);
}

#[test]
fn subagents_are_listed_with_their_own_conversation() {
    use std::io::Write;
    let b = Bench::new("sousagent");
    let repo = b.repo("romeo", "main");
    let p = Sleeper::new();
    let dir = b.project_dir(&repo);
    let sub = dir.join(UUID_A).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("agent-a111.meta.json"), json!({"agentType": "general-purpose", "description": "Relit le cache", "toolUseId": "toolu_a", "requestShape": "background"}).to_string()).unwrap();
    let mut sub_file = fs::File::create(sub.join("agent-a111.jsonl")).unwrap();
    writeln!(sub_file, "{}", line_human("su1", "Consigne du sous-agent")).unwrap();
    writeln!(
        sub_file,
        "{}",
        line_tool("sm1", "toolu_s1", "Grep", json!({"pattern": "cache"}))
    )
    .unwrap();
    b.append(&repo, UUID_A, &[line_tool("m1", "toolu_a", "Agent", json!({"description": "Relit le cache", "prompt": "x", "subagent_type": "general-purpose"}))]);
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let mut sub_row = json!(null);
    for _ in 0..200 {
        let d = c.ok("session.details", json!({"sessionId": id}));
        if d["session"]["subagents"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            sub_row = d["session"]["subagents"][0].clone();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(sub_row["id"], "a111");
    assert_eq!(sub_row["type"], "general-purpose");
    assert_eq!(sub_row["description"], "Relit le cache");
    assert_eq!(sub_row["state"], "running");
    assert_eq!(sub_row["background"], true);
    assert_eq!(
        c.ok(
            "transcript.page",
            json!({"sessionId": id, "subagentId": "a111", "limit": 10})
        )["total"],
        2
    );
    // End of the subagent.
    writeln!(sub_file, "{}", line_result("toolu_s1", "trouvé")).unwrap();
    writeln!(sub_file, "{}", line_text("sm2", "Rapport")).unwrap();
    drop(sub_file);
    let done = c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"][0]["state"] == "done"
    });
    assert!(done["data"]["patch"]["subagents"][0]["endedAt"].is_u64());
}

#[test]
fn a_subagent_that_finished_before_shelltown_started_is_over_not_working() {
    // Its report went back through a tool (the transcript ends on a tool call), the notification of its end is history already read:
    // only its card, `finished`, says it is over.
    use std::io::Write;
    let b = Bench::new("sousagent-fini");
    let repo = b.repo("romeo", "main");
    let p = Sleeper::new();
    let dir = b.project_dir(&repo);
    let sub = dir.join(UUID_A).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("agent-a333.meta.json"), json!({"agentType": "general-purpose", "description": "Relit le cache", "toolUseId": "toolu_a", "requestShape": "background", "finished": true}).to_string()).unwrap();
    let mut sub_file = fs::File::create(sub.join("agent-a333.jsonl")).unwrap();
    writeln!(sub_file, "{}", line_human("su1", "Consigne du sous-agent")).unwrap();
    writeln!(
        sub_file,
        "{}",
        line_tool(
            "sm1",
            "toolu_s1",
            "SubagentHandback",
            json!({"report": "fini"})
        )
    )
    .unwrap();
    drop(sub_file);
    b.append(&repo, UUID_A, &[line_tool("m1", "toolu_a", "Agent", json!({"description": "Relit le cache", "prompt": "x", "subagent_type": "general-purpose"}))]);
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let mut sub_row = json!(null);
    for _ in 0..200 {
        let d = c.ok("session.details", json!({"sessionId": id}));
        if d["session"]["subagents"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            sub_row = d["session"]["subagents"][0].clone();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(sub_row["id"], "a333");
    assert_eq!(sub_row["state"], "done", "{sub_row}");
    assert!(sub_row["endedAt"].is_u64(), "{sub_row}");
}

#[test]
fn a_subagent_at_work_is_over_once_its_card_says_so() {
    // Its report goes back through a tool (no end of turn in its transcript) and no notification is read: its card is read again
    // while it works, and says when it is over.
    let b = Bench::new("sousagent-carte");
    let repo = b.repo("romeo", "main");
    let p = Sleeper::new();
    let dir = b.project_dir(&repo);
    let sub = dir.join(UUID_A).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    let meta = |finished: bool| {
        json!({"agentType": "general-purpose", "description": "Relit le cache", "toolUseId": "toolu_a", "requestShape": "background", "finished": finished}).to_string()
    };
    fs::write(sub.join("agent-a444.meta.json"), meta(false)).unwrap();
    fs::write(
        sub.join("agent-a444.jsonl"),
        format!(
            "{}\n{}\n",
            line_human("su1", "Consigne du sous-agent"),
            line_tool(
                "sm1",
                "toolu_s1",
                "SubagentHandback",
                json!({"report": "fini"})
            )
        ),
    )
    .unwrap();
    b.append(&repo, UUID_A, &[line_tool("m1", "toolu_a", "Agent", json!({"description": "Relit le cache", "prompt": "x", "subagent_type": "general-purpose"}))]);
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let mut state = json!(null);
    for _ in 0..200 {
        let d = c.ok("session.details", json!({"sessionId": id}));
        state = d["session"]["subagents"][0]["state"].clone();
        if !state.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(state, "running");
    // Claude Code marks the card (written aside, then put in place), and the session goes idle.
    fs::write(sub.join("agent-a444.meta.json.tmp"), meta(true)).unwrap();
    fs::rename(
        sub.join("agent-a444.meta.json.tmp"),
        sub.join("agent-a444.meta.json"),
    )
    .unwrap();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let done = c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"][0]["state"] == "done"
    });
    assert!(done["data"]["patch"]["subagents"][0]["endedAt"].is_u64());
}

/// The subagents of a session, read with `session.details` until `ready` says they are there.
fn subagents_until(c: &mut Client, id: &str, ready: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let mut rows = Vec::new();
    for _ in 0..250 {
        let d = c.ok("session.details", json!({"sessionId": id}));
        rows = d["session"]["subagents"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if ready(&rows) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    rows
}

/// A session of `UUID_A` with one subagent `agent`: its card, the first lines of its transcript, the `Agent` call that started it and
/// the session's status file. Returns the bench, the session's process and the subagent's transcript.
fn with_subagent(
    name: &str,
    agent: &str,
    card: Value,
    lines: &[Value],
    status: &str,
) -> (Bench, Sleeper, std::path::PathBuf) {
    use std::fmt::Write as _;
    let b = Bench::new(name);
    let repo = b.repo("romeo", "main");
    let p = Sleeper::new();
    let sub = b.project_dir(&repo).join(UUID_A).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(
        sub.join(format!("agent-{agent}.meta.json")),
        card.to_string(),
    )
    .unwrap();
    let transcript = sub.join(format!("agent-{agent}.jsonl"));
    fs::write(
        &transcript,
        lines.iter().fold(String::new(), |mut s, l| {
            writeln!(s, "{l}").unwrap();
            s
        }),
    )
    .unwrap();
    b.append(
        &repo,
        UUID_A,
        &[line_tool(
            "m1",
            "toolu_a",
            "Agent",
            json!({"description": "Relit le cache", "prompt": "x"}),
        )],
    );
    b.write_session(p.pid(), UUID_A, &repo, status, &[]);
    (b, p, transcript)
}

fn append_lines(path: &std::path::Path, lines: &[Value]) {
    use std::io::Write;
    let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
    for l in lines {
        writeln!(f, "{l}").unwrap();
    }
}

/// The identifier of `UUID_A`'s session, from the first snapshot.
fn session_a(c: &mut Client) -> String {
    let (_, s) = c.hello();
    session_in(&s, UUID_A)["id"].as_str().unwrap().to_string()
}

fn line_interrupted(uuid: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "timestamp": iso_now(), "entrypoint": "cli",
        "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
}

fn explore_card() -> Value {
    json!({"agentType": "Explore", "description": "Relit le cache", "requestShape": "background"})
}

#[test]
fn a_subagent_handing_its_report_back_is_over_with_the_result() {
    // Claude Code's subagents end on the result of the tool that hands their report back (a workflow's agents on `StructuredOutput`):
    // their transcript never says `end_turn`, and a foreground one gets no notification.
    let card = json!({"agentType": "workflow-subagent", "description": "judge", "requestShape": "foreground"});
    let lines = [
        line_human("su1", "Consigne du sous-agent"),
        line_tool("sm1", "toolu_s1", "StructuredOutput", json!({"score": 3})),
    ];
    let (b, _p, transcript) = with_subagent("sousagent-rapport", "a555", card, &lines, "busy");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let id = session_a(&mut c);
    let rows = subagents_until(&mut c, &id, |r| !r.is_empty());
    assert_eq!(rows[0]["state"], "running", "{rows:?}");
    append_lines(
        &transcript,
        &[line_result("toolu_s1", "Structured output provided")],
    );
    let done = c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"][0]["state"] == "done"
    });
    assert!(done["data"]["patch"]["subagents"][0]["endedAt"].is_u64());
}

#[test]
fn a_stopped_subagent_stays_stopped_and_single_across_a_restart() {
    // Its card is never marked `finished` and the notification of its end is history once read: each restart used to add a second
    // row for it, "running" for good, and its assistant walked in and out of the office.
    let lines = [
        line_human("su1", "Consigne du sous-agent"),
        line_tool("sm1", "toolu_s1", "Grep", json!({"pattern": "cache"})),
    ];
    let (b, _p, transcript) =
        with_subagent("sousagent-arrete", "a666", explore_card(), &lines, "busy");
    let id = {
        let mut e = b.start(&[]);
        let mut c = e.client();
        let id = session_a(&mut c);
        let rows = subagents_until(&mut c, &id, |r| !r.is_empty());
        assert_eq!(rows[0]["state"], "running", "{rows:?}");
        append_lines(&transcript, &[line_interrupted("su2")]);
        c.wait_event("session.updated", |f| {
            f["data"]["patch"]["subagents"][0]["state"] == "stopped"
        });
        assert_eq!(e.term(), Some(0));
        id
    };
    for _ in 0..2 {
        let mut e = b.start(&[]);
        let mut c = e.client();
        c.hello();
        // Long enough for the scan of its folder to have run.
        std::thread::sleep(Duration::from_millis(600));
        let rows = subagents_until(&mut c, &id, |r| !r.is_empty());
        assert_eq!(rows.len(), 1, "one row per subagent: {rows:?}");
        assert_eq!(rows[0]["id"], "a666");
        assert_eq!(rows[0]["state"], "stopped", "{rows:?}");
        assert_eq!(e.term(), Some(0));
    }
}

#[test]
fn a_subagent_found_with_no_recent_trace_is_not_shown_at_work_until_it_writes() {
    // Its card has no `finished` mark and its files have not moved for an hour: nothing says it still works (it may have been stopped
    // while Shelltown was closed). What it writes next proves it works.
    let lines = [
        line_human("su1", "Consigne du sous-agent"),
        line_tool("sm1", "toolu_s1", "Grep", json!({"pattern": "cache"})),
    ];
    let (b, _p, transcript) =
        with_subagent("sousagent-ancien", "a777", explore_card(), &lines, "idle");
    let an_hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    for f in [
        transcript.clone(),
        transcript.with_file_name("agent-a777.meta.json"),
    ] {
        fs::File::options()
            .write(true)
            .open(f)
            .unwrap()
            .set_modified(an_hour_ago)
            .unwrap();
    }
    let mut e = b.start(&[]);
    let mut c = e.client();
    let id = session_a(&mut c);
    let rows = subagents_until(&mut c, &id, |r| !r.is_empty());
    assert_eq!(rows[0]["state"], "unknown", "{rows:?}");
    // Long enough for its transcript's history to be read: what comes next is written now.
    std::thread::sleep(Duration::from_millis(400));
    append_lines(
        &transcript,
        &[line_tool(
            "sm2",
            "toolu_s2",
            "Read",
            json!({"file_path": "/tmp/x"}),
        )],
    );
    c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"][0]["state"] == "running"
    });
}

#[test]
fn the_subagents_of_a_session_whose_process_ended_are_over() {
    // A subagent runs inside its agent's process: when the process is gone, none of them works any more.
    let lines = [
        line_human("su1", "Consigne du sous-agent"),
        line_tool("sm1", "toolu_s1", "Grep", json!({"pattern": "cache"})),
    ];
    let (b, mut p, _) = with_subagent("sousagent-orphelin", "a888", explore_card(), &lines, "busy");
    let mut e = b.start(&[]);
    let mut c = e.client();
    let id = session_a(&mut c);
    let rows = subagents_until(&mut c, &id, |r| !r.is_empty());
    assert_eq!(rows[0]["state"], "running", "{rows:?}");
    p.kill();
    c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"][0]["state"] == "stopped"
    });
}

#[test]
fn subagents_of_a_workflow_are_listed_too() {
    // Shape seen on real data: `subagents/workflows/<id>/agent-<id>.jsonl`, one level lower than usual.
    let b = Bench::new("flux-agents");
    let repo = b.repo("juliet", "main");
    let p = Sleeper::new();
    let dir = b
        .project_dir(&repo)
        .join(UUID_A)
        .join("subagents")
        .join("workflows")
        .join("wf_123");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("agent-b222.meta.json"),
        json!({"agentType": "workflow-subagent", "description": "Étape du flux"}).to_string(),
    )
    .unwrap();
    fs::write(
        dir.join("agent-b222.jsonl"),
        format!("{}\n", line_human("su1", "Consigne")),
    )
    .unwrap();
    b.append(&repo, UUID_A, &[line_human("u1", "Bonjour")]);
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    let row = c.ok("session.details", json!({"sessionId": id}))["session"]["subagents"][0].clone();
    assert_eq!(row["id"], "b222", "{row}");
    assert_eq!(row["type"], "workflow-subagent");
    assert_eq!(
        c.ok(
            "transcript.page",
            json!({"sessionId": id, "subagentId": "b222", "limit": 5})
        )["total"],
        1
    );
    // Another subagent arrives in a new workflow folder, after the fact.
    let later = b
        .project_dir(&repo)
        .join(UUID_A)
        .join("subagents")
        .join("workflows")
        .join("wf_456");
    fs::create_dir_all(&later).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    fs::write(
        later.join("agent-c333.jsonl"),
        format!("{}\n", line_human("su2", "Autre")),
    )
    .unwrap();
    c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["id"] == "c333"))
    });
}

#[test]
fn subagent_folder_created_after_the_spawn_is_noticed_without_polling() {
    let b = Bench::new("plus-tard");
    let repo = b.repo("kilo", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    let mut e = b.start(&["--no-agents-cli", "--no-history"]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let id = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();
    // The `Agent` tool appears: the session folder does not exist yet.
    b.append(
        &repo,
        UUID_A,
        &[line_tool(
            "m1",
            "toolu_a",
            "Agent",
            json!({"description": "Plus tard", "prompt": "x", "subagent_type": "general-purpose"}),
        )],
    );
    c.wait_state(&id, "tool");
    std::thread::sleep(Duration::from_millis(100));
    let sub = b.project_dir(&repo).join(UUID_A).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    fs::write(
        sub.join("agent-d444.jsonl"),
        format!("{}\n", line_human("su1", "Consigne")),
    )
    .unwrap();
    c.wait_event("session.updated", |f| {
        f["data"]["patch"]["subagents"][0]["id"] == "d444"
    });
}

#[test]
fn low_descriptor_limit_of_a_gui_app_does_not_stop_the_tracking() {
    // An app launched by launchd starts with 256 descriptors. Each session takes several: the engine raises its limit.
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    let b = Bench::new("descripteurs-bas");
    let count = 60;
    let mut sleepers = Vec::new();
    for n in 0..count {
        let repo = b.repo(&format!("r{n}"), "main");
        let uuid = format!("{n:08x}-9c02-4528-8ad5-f8fea6e1f6ff");
        b.append(&repo, &uuid, &[line_human("u1", "Bonjour")]);
        let p = Sleeper::new();
        b.write_session(p.pid(), &uuid, &repo, "idle", &[]);
        sleepers.push(p);
    }
    let (mine, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let fd = theirs.as_raw_fd();
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_shelltown-engine"));
    cmd.arg("--client-fd")
        .arg(fd.to_string())
        .arg("--data-dir")
        .arg(&b.data)
        .arg("--claude-home")
        .arg(&b.claude)
        .arg("--home")
        .arg(&b.home)
        .arg("--no-agents-cli")
        .arg("--no-history");
    unsafe {
        cmd.pre_exec(move || {
            libc::fcntl(fd, libc::F_SETFD, 0);
            let mut limit: libc::rlimit = std::mem::zeroed();
            libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit);
            limit.rlim_cur = 64;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    drop(theirs);
    let mut c = Client::new(mine);
    let (_, s) = c.hello();
    assert_eq!(s["data"]["sessions"].as_array().unwrap().len(), count);
    let mut watched = 0;
    for _ in 0..200 {
        watched = c.ok("diag.stats", json!({}))["stats"]["transcripts"]["filesWatched"]
            .as_u64()
            .unwrap();
        if watched == count as u64 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(watched, count as u64, "transcripts followed");
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn usage_tokens_and_tools_are_counted_once_per_message() {
    let b = Bench::new("usage");
    let repo = b.repo("sierra", "main");
    let p = Sleeper::new();
    let (_e, mut c, _id) = hello_with_session(&b, UUID_A, p.pid(), &repo, "busy", &[]);
    let mark = c.log.len();
    b.append(
        &repo,
        UUID_A,
        &[
            line_tool("m1", "toolu_1", "Bash", json!({"command": "ls"})),
            line_tool("m1", "toolu_2", "mcp__serveur__outil", json!({"x": 1})),
        ],
    );
    let usage = c.wait_event("usage.updated", |f| {
        f["data"]["usage"]["tokens"]["input"].as_u64().unwrap_or(0) > 0
    });
    assert_eq!(
        usage["data"]["usage"]["tokens"]["input"], 100,
        "two lines, a single message"
    );
    assert_eq!(usage["data"]["usage"]["tokens"]["output"], 10);
    assert_eq!(usage["data"]["usage"]["tokens"]["cacheRead"], 1);
    assert_eq!(usage["data"]["usage"]["tokens"]["cacheWrite"], 2);
    c.rewind(mark);
    let mcp = c.wait_event("toolstat.updated", |f| {
        f["data"]["tool"]["name"] == "mcp__serveur__outil"
    });
    assert_eq!(mcp["data"]["tool"]["kind"], "mcp_tool");
    assert_eq!(mcp["data"]["tool"]["mcpServer"], "serveur");
    assert_eq!(mcp["data"]["tool"]["icon"], "mcp");
    let sessions = c.ok(
        "toolstat.sessions",
        json!({"toolId": mcp["data"]["tool"]["id"]}),
    );
    assert_eq!(sessions["active"].as_array().unwrap().len(), 1);
}

// --- Terminal screen ---------------------------------------------------------------------------

#[test]
fn an_observed_session_has_no_screen_and_nothing_of_its_log_is_streamed() {
    // The terminal is the conversation (decision 0030): a session another application runs has a placard, never a screen
    // rebuilt from its transcript.
    let b = Bench::new("terminal");
    let repo = b.repo("tango", "main");
    let p = Sleeper::new();
    let (_e, mut c, id) = hello_with_session(&b, UUID_A, p.pid(), &repo, "busy", &[]);
    b.append(
        &repo,
        UUID_A,
        &[
            line_tool("m0", "toolu_0", "Bash", json!({"command": "echo fini"})),
            line_result("toolu_0", "fini"),
        ],
    );
    std::thread::sleep(Duration::from_millis(200));
    let session = &c.ok("session.list", json!({}))["sessions"][0];
    assert_eq!(session["terminal"]["level"], "none", "{session}");
    assert_eq!(session["terminal"]["available"], false);
    let refused = c.request("terminal.subscribe", json!({"sessionId": id}));
    assert_eq!(refused["error"]["code"], "capability_denied", "{refused}");
    assert_eq!(refused["error"]["reason"]["code"], "term.no_screen");
    assert_eq!(
        c.error_code("terminal.subscribe", json!({"sessionId": "ses_inconnue"})),
        "not_found"
    );
    let seen = c.drain(Duration::from_millis(300));
    assert!(!seen.iter().any(|f| f["stream"] == "terminal.frame"));
}

// --- `claude agents` ------------------------------------------------------------------------------

fn fake_claude(b: &Bench, body: &str) -> std::path::PathBuf {
    let path = b.root.join("faux-claude");
    fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$@\" >> \"{}/appels.log\"\n{body}\n",
            b.root.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    path
}

#[test]
fn agent_list_brings_sessions_without_process_and_state_is_not_trusted() {
    let b = Bench::new("agents");
    let repo = b.repo("whiskey", "main");
    let list = json!([
        {"id": "aaaa", "cwd": repo.to_str().unwrap(), "kind": "background", "startedAt": 1794013415103u64, "sessionId": UUID_A, "name": "fini", "state": "done"},
        {"id": "bbbb", "cwd": repo.to_str().unwrap(), "kind": "background", "startedAt": 1794013415103u64, "sessionId": UUID_B, "name": "arrete", "state": "stopped"},
        {"id": "cccc", "cwd": repo.to_str().unwrap(), "kind": "background", "startedAt": 1794013415103u64, "sessionId": UUID_C, "name": "perdue", "state": "working"},
    ]);
    let script = fake_claude(&b, &format!("cat <<'FIN'\n{list}\nFIN"));
    let mut e = b.start(&[
        "--claude-bin",
        script.to_str().unwrap(),
        "--agents-every-ms",
        "60000",
        "--archive-after-ms",
        "100000",
    ]);
    let mut c = e.client();
    c.hello();
    let mut sessions = Vec::new();
    for _ in 0..250 {
        sessions = c.ok("session.list", json!({"limit": 50}))["sessions"]
            .as_array()
            .unwrap()
            .clone();
        if sessions.len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(sessions.len(), 3);
    let find = |uuid: &str| {
        sessions
            .iter()
            .find(|s| s["provider"]["sessionId"] == uuid)
            .unwrap()
            .clone()
    };
    let done = find(UUID_A);
    assert_eq!(done["processAlive"], false);
    assert_eq!(
        done["state"], "idle",
        "`state: done` without a process: at rest, not finished"
    );
    assert_eq!(done["provider"]["entry"], "background");
    assert_eq!(find(UUID_B)["state"], "stopped");
    assert_eq!(find(UUID_B)["stateSource"], "agent_list");
    // `working` comes from a model, without a process: we do not invent it.
    assert_eq!(find(UUID_C)["state"], "unknown");
    let stats = c.ok("diag.stats", json!({}))["stats"].clone();
    assert_eq!(stats["agentListCalls"], 1);
    let calls = fs::read_to_string(b.root.join("appels.log")).unwrap();
    assert!(calls.contains("agents --json --all"), "{calls}");
}

#[test]
fn absent_or_broken_agent_list_is_tolerated_and_never_invents() {
    let b = Bench::new("agents-absent");
    let repo = b.repo("xray", "main");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "busy", &[]);
    for (args, why) in [
        (
            vec![
                "--claude-bin".to_string(),
                b.root.join("nulle-part").to_str().unwrap().to_string(),
            ],
            "absent",
        ),
        (
            vec![
                "--claude-bin".to_string(),
                fake_claude(&b, "exit 1").to_str().unwrap().to_string(),
            ],
            "disabled",
        ),
        (
            vec![
                "--claude-bin".to_string(),
                fake_claude(&b, "echo pas du json")
                    .to_str()
                    .unwrap()
                    .to_string(),
            ],
            "unreadable",
        ),
        (
            vec![
                "--claude-bin".to_string(),
                fake_claude(&b, "sleep 60").to_str().unwrap().to_string(),
                "--agents-timeout-ms".to_string(),
                "200".to_string(),
            ],
            "blocked",
        ),
    ] {
        let mut full: Vec<&str> = args.iter().map(String::as_str).collect();
        full.extend(["--agents-every-ms", "100"]);
        let mut e = b.start(&full);
        let mut c = e.client();
        let (_, s) = c.hello();
        assert_eq!(session_in(&s, UUID_A)["state"], "working", "{why}");
        std::thread::sleep(Duration::from_millis(500));
        let again = c.ok(
            "session.details",
            json!({"sessionId": session_in(&s, UUID_A)["id"]}),
        );
        assert_eq!(
            again["session"]["state"], "working",
            "{why}: file tracking continues"
        );
        let adapters = c.ok("diag.stats", json!({}));
        let calls = adapters["stats"]["agentListCalls"].as_u64().unwrap();
        if why == "absent" {
            // A path that leads nowhere is no `claude`: nothing is run.
            assert_eq!(calls, 0, "{why}");
        } else {
            assert!(calls >= 1, "{why}");
        }
        assert_eq!(e.term(), Some(0), "{why}");
    }
}

#[test]
fn sec_spawn_agent_inherits_only_stdio() {
    // The fake `claude` lists its descriptors: no engine channel must be among them.
    let b = Bench::new("heritage");
    let report = b.root.join("fds.txt");
    let script = fake_claude(&b, &format!("/usr/sbin/lsof -nP -a -p $$ -d 0-256 > \"{}\" 2>/dev/null\nenv > \"{}/env.txt\"\npwd > \"{}/pwd.txt\"\necho '[]'", report.display(), b.root.display(), b.root.display()));
    let mut e = b.start(&[
        "--claude-bin",
        script.to_str().unwrap(),
        "--agents-every-ms",
        "60000",
    ]);
    let mut c = e.client();
    c.hello();
    for _ in 0..500 {
        if b.root.join("pwd.txt").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    let text = fs::read_to_string(&report).unwrap();
    assert!(
        !text.contains("unix"),
        "an engine socket was inherited:\n{text}"
    );
    assert!(
        !text.contains("KQUEUE"),
        "the kqueue was inherited:\n{text}"
    );
    assert!(
        !text.contains("shelltown.db"),
        "the database was inherited:\n{text}"
    );
    let env = fs::read_to_string(b.root.join("env.txt")).unwrap();
    let names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
    // USER, LOGNAME, SHELL and TMPDIR are not inherited: the engine reads them from the user database and the system,
    // without which claude does not find its credentials in the keychain (issue #1).
    for name in &names {
        assert!(
            [
                "HOME",
                "PATH",
                "LANG",
                "USER",
                "LOGNAME",
                "SHELL",
                "TMPDIR",
                "CLAUDE_CONFIG_DIR",
                "DISABLE_AUTOUPDATER",
                "DISABLE_TELEMETRY",
                "DISABLE_ERROR_REPORTING",
                "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
                "PWD",
                "SHLVL",
                "_",
                "OLDPWD"
            ]
            .contains(name),
            "inherited variable: {name}"
        );
    }
    assert_eq!(
        fs::read_to_string(b.root.join("pwd.txt")).unwrap().trim(),
        "/",
        "neutral current folder"
    );
}

#[test]
fn memories_of_claude_and_codex_reach_the_room_of_the_project_and_changes_are_pushed() {
    let b = Bench::new("memoires-reelles");
    let repo = b.repo("kilo", "main");
    let tree = b.worktree(&repo, "cache", "refonte-cache");
    let p1 = Sleeper::new();
    let p2 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &repo, "idle", &[]);
    b.write_session(p2.pid(), UUID_B, &tree, "idle", &[]);
    let memory = |cwd: &std::path::Path, file: &str, name: &str, kind: &str| {
        let dir = b.project_dir(cwd).join("memory");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(file),
            format!("---\nname: {name}\ndescription: Invented {name}\nmetadata:\n  type: {kind}\n---\nInvented body of {name}.\n"),
        )
        .unwrap();
    };
    memory(&repo, "a.md", "root-memory", "feedback");
    memory(&tree, "b.md", "worktree-memory", "project");
    // Codex: a fictitious database with the real schema, one thread in the worktree.
    let codex = b.home.join(".codex");
    fs::create_dir_all(&codex).unwrap();
    let mem = rusqlite::Connection::open(codex.join("memories_1.sqlite")).unwrap();
    mem.execute_batch("CREATE TABLE stage1_outputs (thread_id TEXT PRIMARY KEY, source_updated_at INTEGER NOT NULL, raw_memory TEXT NOT NULL, rollout_summary TEXT NOT NULL, rollout_slug TEXT, generated_at INTEGER NOT NULL, usage_count INTEGER, last_usage INTEGER, selected_for_phase2 INTEGER NOT NULL DEFAULT 0, selected_for_phase2_source_updated_at INTEGER);").unwrap();
    mem.execute("INSERT INTO stage1_outputs (thread_id, source_updated_at, raw_memory, rollout_summary, rollout_slug, generated_at) VALUES ('thread-1', 1790000000, 'Invented codex text', 'Invented codex summary', 'invented-slug', 1790000000)", []).unwrap();
    let state = rusqlite::Connection::open(codex.join("state_5.sqlite")).unwrap();
    state.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '');").unwrap();
    state
        .execute(
            "INSERT INTO threads (id, cwd, title) VALUES ('thread-1', ?1, 'Invented thread')",
            [tree.to_str().unwrap()],
        )
        .unwrap();
    drop((mem, state));

    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let pid = session_in(&s, UUID_A)["projectId"]
        .as_str()
        .unwrap()
        .to_string();
    // The first request answers with what is known (nothing yet) and starts a scan, whose result is pushed.
    assert_eq!(c.ok("memory.summary", json!({}))["projects"], json!([]));
    let first = c.wait_event("memory.updated", |d| {
        d["data"]["summary"]["projectId"] == pid.as_str()
    });
    assert_eq!(
        first["data"]["summary"]["count"], 3,
        "two Claude folders and one Codex thread"
    );
    // Asked again, the counters are served from memory, with no new read.
    let sum = c.ok("memory.summary", json!({}));
    assert_eq!(sum["projects"][0]["count"], 3);
    let list = c.ok("memory.list", json!({"projectId": pid}));
    let claude = &list["providers"][0];
    let labels: Vec<&str> = claude["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["origin"]["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&".") && labels.contains(&"cache"),
        "{labels:?}"
    );
    assert_eq!(
        list["providers"][1]["entries"][0]["origin"]["label"],
        "Invented thread"
    );
    assert_eq!(
        list["providers"][1]["entries"][0]["origin"]["threadId"],
        "thread-1"
    );
    // No absolute path anywhere in what a client receives.
    let text = list.to_string();
    assert!(!text.contains(b.root.to_str().unwrap()), "{text}");
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );

    // A new memory written by Claude is pushed (folder watch, then a quiet moment).
    memory(&repo, "c.md", "fresh-memory", "user");
    let ev = c.wait_event("memory.updated", |d| {
        d["data"]["summary"]["projectId"] == pid.as_str()
    });
    assert_eq!(ev["data"]["summary"]["count"], 4);
}

#[test]
fn capabilities_are_listed_per_project_with_their_origin_and_no_secret() {
    let b = Bench::new("capacites-reelles");
    let repo = b.repo("kilo", "main");
    let p1 = Sleeper::new();
    b.write_session(p1.pid(), UUID_A, &repo, "idle", &[]);
    // The person's own configuration (a temporary home, never the real one).
    let skill = |dir: &std::path::Path, name: &str| {
        fs::create_dir_all(dir.join(name)).unwrap();
        fs::write(
            dir.join(name).join("SKILL.md"),
            format!("---\nname: {name}\ndescription: Invented {name}\n---\nBody\n"),
        )
        .unwrap();
    };
    skill(&b.claude.join("skills"), "own-skill");
    // Tests pass `--claude-home`, which also sets `CLAUDE_CONFIG_DIR`: `.claude.json` then lives in that folder.
    fs::write(
        b.claude.join(".claude.json"),
        r#"{"mcpServers":{"own-mcp":{"command":"/usr/local/bin/own","env":{"OWN_TOKEN":"SECRET-OWN-VALUE"}}}}"#,
    )
    .unwrap();
    // The repository, not approved.
    skill(&repo.join(".claude/skills"), "repo-skill");
    fs::write(
        repo.join(".mcp.json"),
        r#"{"mcpServers":{"repo-mcp":{"type":"http","url":"https://u:SECRET-REPO-PW@repo.example.com/mcp?key=SECRET-REPO-KEY","headers":{"Authorization":"SECRET-REPO-HDR"}}}}"#,
    )
    .unwrap();
    let codex = b.home.join(".codex");
    fs::create_dir_all(&codex).unwrap();
    fs::write(
        codex.join("config.toml"),
        "[mcp_servers.codex-mcp]\ncommand = \"codex-server\"\nargs = [\"--token\", \"SECRET-CODEX-ARG\"]\n",
    )
    .unwrap();

    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, s) = c.hello();
    let pid = session_in(&s, UUID_A)["projectId"]
        .as_str()
        .unwrap()
        .to_string();
    let sid = session_in(&s, UUID_A)["id"].as_str().unwrap().to_string();

    // Without a project: the person's own configuration only.
    let own = c.ok("capabilities.get", json!({}));
    let names: Vec<&str> = own["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"own-skill") && names.contains(&"own-mcp") && names.contains(&"codex-mcp"),
        "{names:?} {own}"
    );
    assert!(
        !names.contains(&"repo-skill"),
        "a repository is read only when asked for"
    );
    assert_eq!(own["live"], json!({"known": false, "reason": "no_session"}));
    assert_eq!(own["providers"][0]["status"], "ok");

    // With the project: the repository's files are listed, held back until it is approved.
    let all = c.ok("capabilities.get", json!({"projectId": pid}));
    let item = |name: &str| {
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == name)
            .unwrap_or_else(|| panic!("missing {name}: {all}"))
            .clone()
    };
    assert_eq!(item("repo-skill")["state"], "needs_approval");
    assert_eq!(item("repo-skill")["scope"], "project");
    assert_eq!(item("repo-mcp")["state"], "needs_approval");
    assert_eq!(item("repo-mcp")["target"], "https://repo.example.com");
    assert_eq!(item("repo-mcp")["headerNames"], json!(["Authorization"]));
    assert_eq!(item("own-skill")["state"], "available");
    assert_eq!(item("own-mcp")["envNames"], json!(["OWN_TOKEN"]));
    assert_eq!(all["repoState"]["state"], "unreviewed");
    // A session Shelltown does not drive: its list is unknown, and the answer says so.
    let with_session = c.ok("capabilities.get", json!({"sessionId": sid}));
    assert_eq!(with_session["projectId"], pid.as_str());
    assert_eq!(
        with_session["live"],
        json!({"known": false, "reason": "not_driven"})
    );
    assert!(with_session["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["state"] != "loaded" && i["state"] != "not_loaded"));

    // No secret, no absolute path, whatever the request.
    for answer in [&own, &all, &with_session] {
        let text = answer.to_string();
        assert!(!text.contains("SECRET"), "a value leaked: {text}");
        assert!(!text.contains(b.root.to_str().unwrap()), "{text}");
    }
    assert_eq!(
        c.error_code("capabilities.get", json!({"projectId": "prj_inconnu"})),
        "not_found"
    );
    assert_eq!(
        c.error_code("capabilities.get", json!({"sessionId": "ses_inconnue"})),
        "not_found"
    );
    assert_eq!(
        c.error_code("capabilities.get", json!({"projectId": 3})),
        "bad_request"
    );
    // Nothing was written into the personal folders by the read.
    assert!(!repo.join(".claude/settings.json").exists());
    assert_frames_valid(
        &c.log
            .iter()
            .filter(|f| f["type"] != "response")
            .cloned()
            .collect::<Vec<_>>(),
    );
}

// --- Codex threads Codex itself does not list -------------------------------------------------------------------------------

/// A Codex rollout in the fake `~/.codex/sessions`: its first line, then `events` (each `event_msg` payload, at `at`).
fn codex_thread(
    b: &Bench,
    thread: &str,
    cwd: &std::path::Path,
    source: &str,
    at: &str,
    events: &[&str],
) -> std::path::PathBuf {
    let day = b.home.join(".codex/sessions/2026/11/12");
    fs::create_dir_all(&day).unwrap();
    let rollout = day.join(format!("rollout-2026-11-12T10-00-00-{thread}.jsonl"));
    let originator = if source == "exec" {
        "codex_exec"
    } else {
        "codex-tui"
    };
    let mut text = format!(
        "{}\n",
        json!({"timestamp": at, "type": "session_meta", "payload": {"id": thread, "cwd": cwd.to_str().unwrap(), "timestamp": at, "originator": originator, "cli_version": "0.167.1", "source": source}})
    );
    for kind in events {
        text.push_str(&codex_event(at, kind));
    }
    fs::write(&rollout, text).unwrap();
    rollout
}

fn codex_event(at: &str, kind: &str) -> String {
    format!(
        "{}\n",
        json!({"timestamp": at, "type": "event_msg", "payload": {"type": kind}})
    )
}

fn append(path: &std::path::Path, text: &str) {
    use std::io::Write;
    fs::File::options()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

/// The session of a Codex thread in the world (`archived: false`) or in the archives, once the engine has read it.
fn codex_listed(c: &mut Client, thread: &str, archived: bool) -> Option<Value> {
    let list = c.ok("session.list", json!({"archived": archived, "limit": 200}));
    list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["provider"]["sessionId"] == thread)
        .cloned()
}

fn wait_codex(c: &mut Client, thread: &str, archived: bool, what: &str) -> Value {
    for _ in 0..300 {
        if let Some(s) = codex_listed(c, thread, archived) {
            return s;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{what}");
}

#[test]
fn a_codex_exec_run_that_is_over_goes_to_the_archives_and_its_room_with_it() {
    // Codex lists only interactive threads (its app's sidebar, `codex resume`): a `codex exec` run is never there, so it can
    // never be archived there either. Over, it leaves the office like any ended session; a thread of Codex's app stays.
    const DONE: &str = "0197e2a4-3333-7222-8333-444455556661";
    const RUNNING: &str = "0197e2a4-3333-7222-8333-444455556662";
    const APP: &str = "0197e2a4-3333-7222-8333-444455556663";
    let b = Bench::new("codex-exec-over");
    {
        // The bench lives in a temporary folder, where a `codex exec` is a script's and hidden by default: shown here.
        let mut e = b.start(&[]);
        let mut c = e.client();
        c.hello();
        let set = c.ok(
            "settings.set",
            json!({"scope": "engine", "values": {"visibility.tempScripts": true}}),
        );
        assert_eq!(set["rejected"], json!([]), "{set}");
        e.term();
    }
    // The folder of a finished run is gone (a clone deleted after a script), as on the person's Mac.
    let gone = b.root.join("code").join("gone-clone");
    let busy = b.repo("busy", "main");
    let kept = b.repo("kept", "main");
    codex_thread(
        &b,
        DONE,
        &gone,
        "exec",
        "2026-11-12T10:00:00.000Z",
        &["task_started", "task_complete"],
    );
    let now = iso_now();
    let running = codex_thread(&b, RUNNING, &busy, "exec", &now, &["task_started"]);
    codex_thread(
        &b,
        APP,
        &kept,
        "vscode",
        "2026-11-12T10:00:00.000Z",
        &["task_started", "task_complete"],
    );
    let mut e = b.start(&["--room-linger-ms", "300"]);
    let mut c = e.client();
    c.hello();
    let app = wait_codex(&mut c, APP, false, "Codex's app lists it: in the office");
    assert_eq!(app["state"], "break", "resting, in the break room: {app}");
    let run = wait_codex(&mut c, RUNNING, false, "a run at work is in the office");
    assert_eq!(run["state"], "working", "{run}");
    let done = wait_codex(&mut c, DONE, true, "a run over is in the archives");
    assert!(codex_listed(&mut c, DONE, false).is_none(), "{done}");
    // The run ends: it leaves the office, and its room empties and goes.
    let room = run["roomId"].as_str().unwrap().to_string();
    append(&running, &codex_event(&iso_now(), "task_complete"));
    c.wait_for("the room of the run goes", Duration::from_secs(15), |v| {
        v["event"] == "room.removed" && v["data"]["roomId"] == room.as_str()
    });
    assert!(codex_listed(&mut c, RUNNING, true).is_some());
    assert!(codex_listed(&mut c, RUNNING, false).is_none());

    // `codex exec resume`: the same thread works again and comes back to its place.
    append(&running, &codex_event(&iso_now(), "task_started"));
    let back = wait_codex(
        &mut c,
        RUNNING,
        false,
        "a resumed run is back in the office",
    );
    assert_eq!(back["roomId"], room.as_str(), "{back}");
    assert!(
        codex_listed(&mut c, APP, false).is_some(),
        "Codex's app thread stays"
    );
    let gone_project = done["projectId"].as_str().unwrap();
    assert!(
        last_listed(&c, gone_project).is_null(),
        "a gone folder with no conversation in the office is not offered"
    );

    // It ends while Shelltown is closed: at the next start it goes back to the archives, not to the office.
    e.term();
    append(&running, &codex_event(&iso_now(), "task_complete"));
    let mut e = b.start(&["--room-linger-ms", "300"]);
    let mut c = e.client();
    c.hello();
    wait_codex(&mut c, RUNNING, true, "filed again at start-up");
    assert!(codex_listed(&mut c, RUNNING, false).is_none());
    assert!(codex_listed(&mut c, APP, false).is_some());
}

#[test]
fn a_codex_exec_run_brought_back_by_hand_stays_in_the_office_at_the_next_start() {
    // Filing a finished `codex exec` run is Shelltown's own choice (Codex never archives one): the person who brings it back from
    // the archives keeps it in the office across a restart, while a run over that was never filed is filed then.
    const KEPT: &str = "0197e2a4-3333-7222-8333-444455556671";
    const LATER: &str = "0197e2a4-3333-7222-8333-444455556672";
    let b = Bench::new("codex-exec-kept");
    {
        let mut e = b.start(&[]);
        let mut c = e.client();
        c.hello();
        let set = c.ok(
            "settings.set",
            json!({"scope": "engine", "values": {"visibility.tempScripts": true}}),
        );
        assert_eq!(set["rejected"], json!([]), "{set}");
        e.term();
    }
    let repo = b.repo("kept", "main");
    let done = ["task_started", "task_complete"];
    codex_thread(&b, KEPT, &repo, "exec", "2026-11-12T10:00:00.000Z", &done);
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    let filed = wait_codex(&mut c, KEPT, true, "a run over is filed");
    let sid = filed["id"].as_str().unwrap().to_string();
    c.ok(
        "session.archive",
        json!({"sessionId": sid, "archived": false}),
    );
    wait_codex(&mut c, KEPT, false, "brought back by hand");
    e.term();
    // Another run ends while Shelltown is closed: at the start, the pass that files it reads the kept one too.
    codex_thread(&b, LATER, &repo, "exec", "2026-11-12T11:00:00.000Z", &done);
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    wait_codex(
        &mut c,
        LATER,
        true,
        "a run over never filed is filed at start-up",
    );
    assert!(
        codex_listed(&mut c, KEPT, false).is_some(),
        "the run brought back by hand stays in the office"
    );
    assert!(codex_listed(&mut c, KEPT, true).is_none());
}

/// The last `listed` the client was told for a project (snapshot, then `project.added` / `project.updated`).
fn last_listed(c: &Client, project: &str) -> Value {
    let mut listed = Value::Null;
    for f in &c.log {
        let found = match (f["type"].as_str(), f["event"].as_str()) {
            (Some("snapshot"), _) => f["data"]["projects"]
                .as_array()
                .and_then(|a| a.iter().find(|p| p["id"] == project))
                .cloned(),
            (_, Some("project.added" | "project.updated"))
                if f["data"]["project"]["id"] == project =>
            {
                Some(f["data"]["project"].clone())
            }
            _ => None,
        };
        if let Some(p) = found {
            listed = p["listed"].clone();
        }
    }
    listed
}

#[test]
fn archiving_a_project_files_its_conversations_and_restoring_brings_them_back() {
    let b = Bench::new("archive-project");
    let repo = b.repo("onyx", "main");
    let mut p = Sleeper::new();
    let (mut e, mut c, id) = hello_with_session(
        &b,
        UUID_A,
        p.pid(),
        &repo,
        "idle",
        &["--archive-after-ms", "600000", "--room-linger-ms", "600000"],
    );
    let details = c.ok("session.details", json!({"sessionId": id}));
    let room = details["session"]["roomId"].as_str().unwrap().to_string();
    let project = details["session"]["projectId"]
        .as_str()
        .unwrap()
        .to_string();
    // A conversation whose process still runs stays where it is: the project is flagged, the conversation is skipped.
    let r = c.ok(
        "project.archive",
        json!({"projectId": project, "archived": true}),
    );
    assert_eq!(r["moved"], 0);
    assert_eq!(r["skipped"], 1);
    // Its process ends: archiving the project files the conversation and closes the room.
    b.remove_session(p.pid());
    p.kill();
    c.wait_state(&id, "stopped");
    let mark = c.log.len();
    let r = c.ok(
        "project.archive",
        json!({"projectId": project, "archived": true}),
    );
    assert_eq!(r["moved"], 1);
    assert_eq!(r["project"]["archived"], true);
    c.rewind(mark);
    c.wait_event("room.removed", |f| f["data"]["roomId"] == room.as_str());
    // Restoring brings back what the project archive filed, and the room shows again.
    let mark = c.log.len();
    let r = c.ok(
        "project.archive",
        json!({"projectId": project, "archived": false}),
    );
    assert_eq!(r["moved"], 1);
    c.rewind(mark);
    c.wait_event("room.added", |f| f["data"]["room"]["id"] == room.as_str());
    assert_frames_valid(&c.log);
    let _ = e.term();
}

#[test]
fn project_archive_refuses_an_unknown_project() {
    let b = Bench::new("archive-project-unknown");
    let mut e = b.start(&[]);
    let mut c = e.client();
    c.hello();
    assert_eq!(
        c.error_code(
            "project.archive",
            json!({"projectId": "prj_00000000", "archived": true})
        ),
        "not_found"
    );
    let _ = e.term();
}
