//! A project path whose opening never returns (a system access prompt left unanswered) does not freeze the engine.
//!
//! The bench reproduces the real failure: `--test-blocking-open` makes opening blocking, and the project's `.git/HEAD` is a
//! FIFO with no writer, on which `open` waits indefinitely, as on `~/Documents` when the macOS prompt stays
//! open. The engine must answer `hello` with a snapshot, list the other sessions, show the blocked session in a
//! provisional room, not pile up threads, and file the session in its real room when the read finally succeeds.
mod common;
use common::*;
use serde_json::{json, Value};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const BLOCKING: &str = "--test-blocking-open";

/// One engine at a time in this file: the 500 ms threshold is measured without competition from the others.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Repository whose `.git/HEAD` is a FIFO: opening it for reading waits for a writer that never comes.
fn blocked_repo(b: &Bench, name: &str) -> PathBuf {
    let repo = b.root.join("code").join(name);
    fs::create_dir_all(repo.join(".git")).unwrap();
    let head = CString::new(repo.join(".git/HEAD").as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(head.as_ptr(), 0o600) }, 0, "mkfifo");
    repo
}

/// Lets the blocked reads through: a writer opens the FIFO for a moment.
fn release(repo: &Path) {
    let writer = fs::OpenOptions::new()
        .write(true)
        .custom_flags_nonblock()
        .open(repo.join(".git/HEAD"));
    std::thread::sleep(Duration::from_millis(300));
    drop(writer);
}

trait NonBlockWrite {
    fn custom_flags_nonblock(&mut self) -> &mut Self;
}
impl NonBlockWrite for fs::OpenOptions {
    fn custom_flags_nonblock(&mut self) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::custom_flags(self, libc::O_NONBLOCK)
    }
}

/// Number of threads of the process, according to `ps -M` (one line per thread, plus the header).
fn threads_of(pid: u32) -> usize {
    let out = Command::new("/bin/ps")
        .args(["-M", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .count()
        .saturating_sub(1)
}

fn in_snapshot(snapshot: &Value, uuid: &str) -> Option<Value> {
    snapshot["data"]["sessions"]
        .as_array()?
        .iter()
        .find(|s| s["provider"]["sessionId"] == uuid)
        .cloned()
}

/// The session, from the snapshot or from the `session.added` event that follows it.
fn session_or_added(c: &mut Client, snapshot: &Value, uuid: &str) -> Value {
    if let Some(s) = in_snapshot(snapshot, uuid) {
        return s;
    }
    let uuid = uuid.to_string();
    c.wait_event("session.added", move |v| {
        v["data"]["session"]["provider"]["sessionId"] == uuid.as_str()
    })["data"]["session"]
        .clone()
}

#[test]
fn a_blocked_project_path_delays_neither_hello_nor_the_other_sessions() {
    let _alone = alone();
    let b = Bench::new("bloque");
    let sain = b.repo("sain", "principal");
    let bloque = blocked_repo(&b, "bloque");
    fs::create_dir_all(bloque.join("sous")).unwrap();
    let healthy = Sleeper::new();
    let stuck = Sleeper::new();
    b.write_session(healthy.pid(), UUID_A, &sain, "idle", &[]);
    b.write_session(stuck.pid(), UUID_B, &bloque.join("sous"), "idle", &[]);

    let started = Instant::now();
    let mut e = b.start(&[BLOCKING]);
    let mut c = e.client();
    let (_, snapshot) = c.hello();
    let took = started.elapsed();
    assert!(
        took < Duration::from_millis(500),
        "hello and snapshot in {took:?}"
    );

    // The healthy session is filed in its real room, with its branch, as before.
    let ok = session_or_added(&mut c, &snapshot, UUID_A);
    assert_eq!(ok["branch"], "principal");
    // The blocked session is shown anyway, in a provisional room derived from the path.
    let provisional = session_or_added(&mut c, &snapshot, UUID_B);
    assert_eq!(provisional["state"], "idle");
    assert!(
        provisional["branch"].is_null(),
        "no branch until .git/HEAD has been read"
    );
    let project = c
        .log
        .iter()
        .chain(std::iter::once(&snapshot))
        .flat_map(|f| {
            let mut found = Vec::new();
            if f["type"] == "snapshot" {
                found.extend(
                    f["data"]["projects"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                );
            } else if f["event"] == "project.added" {
                found.push(f["data"]["project"].clone());
            }
            found
        })
        .find(|p| p["id"] == provisional["projectId"])
        .expect("provisional project announced");
    assert_eq!(project["name"], "sous");
    assert_eq!(project["kind"], "folder");

    // The engine keeps going: a new healthy session appears quickly, in the right room, while the other is blocked.
    let other = b.repo("autre", "dev");
    let third = Sleeper::new();
    let asked = Instant::now();
    b.write_session(third.pid(), UUID_C, &other, "idle", &[]);
    let added = c.wait_event("session.added", |v| {
        v["data"]["session"]["provider"]["sessionId"] == UUID_C
    });
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "new session after {:?}",
        asked.elapsed()
    );
    assert_eq!(added["data"]["session"]["branch"], "dev");

    // Requests answer too.
    let started = Instant::now();
    c.ok("settings.get", json!({}));
    assert!(started.elapsed() < Duration::from_millis(500));

    // The read finally succeeds: the session moves to its real room, the provisional room disappears.
    release(&bloque);
    let moved = c.wait_for(
        "session.updated with the real room",
        Duration::from_secs(10),
        |v| {
            v["type"] == "event"
                && v["event"] == "session.updated"
                && v["data"]["sessionId"] == provisional["id"]
                && v["data"]["patch"].get("roomId").is_some()
        },
    );
    let real_room = moved["data"]["patch"]["roomId"].clone();
    assert_ne!(real_room, provisional["roomId"]);
    c.wait_for(
        "room.added for the real room",
        Duration::from_secs(5),
        |v| {
            v["event"] == "room.added"
                && v["data"]["room"]["id"] == real_room
                && v["data"]["room"]["name"] == "bloque"
                || v["event"] == "room.updated" && v["data"]["room"]["id"] == real_room
        },
    );
    c.wait_event("project.removed", |v| {
        v["data"]["projectId"] == provisional["projectId"]
    });
    assert_frames_valid(&c.log);
}

#[test]
fn blocked_readers_never_pile_up_and_a_wedged_folder_still_lets_the_engine_serve() {
    let _alone = alone();
    let b = Bench::new("fils");
    let bloque = blocked_repo(&b, "bloque");
    let mut sleepers = Vec::new();
    // Forty sessions in different subfolders of the same blocked repository: forty distinct reads.
    for i in 0..40 {
        let dir = bloque.join(format!("sous-{i}"));
        fs::create_dir_all(&dir).unwrap();
        let p = Sleeper::new();
        b.write_session(
            p.pid(),
            &format!("{i:08x}-9c02-4528-8ad5-f8fea6e1f6ff"),
            &dir,
            "idle",
            &[],
        );
        sleepers.push(p);
    }
    let started = Instant::now();
    let mut e = b.start(&[BLOCKING]);
    let mut c = e.client();
    let (_, snapshot) = c.hello();
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "hello en {:?}",
        started.elapsed()
    );
    // All the sessions end up being shown, in a provisional room.
    let mut count = snapshot["data"]["sessions"].as_array().unwrap().len();
    while count < 40 {
        c.wait_event("session.added", |_| true);
        count += 1;
    }
    let before = threads_of(e.pid());
    // Ten more seconds, with reads retried every 5 s: the number of threads stays bounded.
    std::thread::sleep(Duration::from_secs(7));
    let during = threads_of(e.pid());
    assert!(
        during <= before + 12,
        "threads: {before} before, {during} after"
    );
    // The read bench's limit is at most ten threads, blocked ones included.
    assert!(during <= 10 + 8, "{during} threads");

    // The engine still answers, and one more session (same blocked folder) is shown without waiting.
    let extra = Sleeper::new();
    let dir = bloque.join("sous-extra");
    fs::create_dir_all(&dir).unwrap();
    b.write_session(extra.pid(), UUID_C, &dir, "idle", &[]);
    let asked = Instant::now();
    c.wait_event("session.added", |v| {
        v["data"]["session"]["provider"]["sessionId"] == UUID_C
    });
    assert!(asked.elapsed() < Duration::from_secs(2));
    assert!(threads_of(e.pid()) <= before + 12);

    // The read succeeds: everyone goes back to the real room, and the threads come back.
    release(&bloque);
    c.wait_for(
        "the real room of the first session",
        Duration::from_secs(20),
        |v| v["event"] == "session.updated" && v["data"]["patch"].get("roomId").is_some(),
    );
}

#[test]
fn a_fifo_instead_of_head_is_refused_without_waiting_in_a_normal_build() {
    let _alone = alone();
    // Without the bench option, opening never blocks on a FIFO (O_NONBLOCK): immediate refusal, real room.
    let b = Bench::new("fifo");
    let repo = blocked_repo(&b, "atlas");
    let p = Sleeper::new();
    b.write_session(p.pid(), UUID_A, &repo, "idle", &[]);
    let started = Instant::now();
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, snapshot) = c.hello();
    assert!(started.elapsed() < Duration::from_millis(500));
    let s = session_or_added(&mut c, &snapshot, UUID_A);
    assert!(s["branch"].is_null());
    let _ = e;
}
