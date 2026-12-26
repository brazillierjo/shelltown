//! Codex's rollout files, read-only and bounded: where a thread's rollout is (shown or archived), the newest one of a folder
//! not bound to a session yet, and whether one holds a given user message.
use super::{norm, ROLLOUT_SLACK_MS};
use crate::util::mtime_ms;
use std::path::{Path, PathBuf};

/// The rollout file of a thread, by its identifier at the end of the file name.
pub(crate) fn find_rollout_of(root: &Path, thread: &str) -> Option<PathBuf> {
    for y in sorted_dirs(root).into_iter().rev() {
        for m in sorted_dirs(&y).into_iter().rev() {
            for d in sorted_dirs(&m).into_iter().rev() {
                let Ok(rd) = std::fs::read_dir(&d) else {
                    continue;
                };
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with("rollout-") && name.ends_with(&format!("{thread}.jsonl")) {
                        return Some(e.path());
                    }
                }
            }
        }
    }
    None
}

/// The rollout of a thread that Codex archived: `archived_sessions/rollout-…-<thread>.jsonl`.
pub(super) fn find_rollout_in_archive(home: &Path, thread: &str) -> Option<PathBuf> {
    let dir = home.join(".codex").join("archived_sessions");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("rollout-")
                && shelltown_core::codexlog::thread_id_from_name(&name).as_deref() == Some(thread)
        })
        .map(|e| e.path())
}

/// The rollout of a thread wherever Codex keeps it, shown or archived.
pub(super) fn find_rollout_any(home: &Path, thread: &str) -> Option<PathBuf> {
    find_rollout_of(&home.join(".codex").join("sessions"), thread)
        .or_else(|| find_rollout_in_archive(home, thread))
}

/// The newest Codex rollout of this folder written since `since`, not yet bound to a session: its thread identifier and path.
pub(super) fn find_rollout(
    root: &Path,
    cwd: &Path,
    since: u64,
    known: &[String],
) -> Option<(PathBuf, String)> {
    use std::io::Read;
    let mut best: Option<(u64, PathBuf, String)> = None;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for y in sorted_dirs(root) {
        for m in sorted_dirs(&y) {
            dirs.extend(sorted_dirs(&m));
        }
    }
    dirs.reverse();
    for day in dirs.into_iter().take(2) {
        let Ok(rd) = std::fs::read_dir(&day) else {
            continue;
        };
        for e in rd.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = mtime_ms(&meta);
            if modified + ROLLOUT_SLACK_MS < since {
                continue;
            }
            let Ok(mut f) = std::fs::File::open(&path) else {
                continue;
            };
            // The first line carries the instructions of the thread: 22 KB with Codex 0.167, so the read is bounded by a line, not by 16 KiB.
            let mut first = Vec::new();
            let _ = std::io::BufRead::read_until(
                &mut std::io::BufReader::new((&mut f).take(512 * 1024)),
                b'\n',
                &mut first,
            );
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&first) else {
                continue;
            };
            let p = &v["payload"];
            if !p["cwd"]
                .as_str()
                .is_some_and(|c| same_folder(Path::new(c), cwd))
            {
                continue;
            }
            let Some(id) = p["id"].as_str() else { continue };
            if known.iter().any(|k| k == id) {
                continue;
            }
            if best.as_ref().is_none_or(|(m, _, _)| modified > *m) {
                best = Some((modified, path, id.to_string()));
            }
        }
    }
    best.map(|(_, p, id)| (p, id))
}

/// The same folder, as Codex wrote it and as Shelltown launched it: equal, or equal once links are resolved (Codex writes the
/// resolved folder: `/private/tmp/…` for a launch in `/tmp/…`). Without it a thread is never bound to its hosted session, its
/// messages are never confirmed, and the observer shows it a second time.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    a == b
        || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Does the rollout (its last 256 KiB) hold a user message with this text? Bounded, read-only, no link followed.
pub(super) fn rollout_has_user_text(path: &Path, target: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let len = meta.len();
    let from = len.saturating_sub(256 * 1024);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    if f.take(256 * 1024).read_to_end(&mut buf).is_err() {
        return false;
    }
    String::from_utf8_lossy(&buf)
        .lines()
        .filter(|l| l.contains("user_message") || l.contains("\"role\":\"user\""))
        .any(|line| {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                return false;
            };
            let p = &v["payload"];
            // Older Codex: an `event_msg` `user_message`. Codex 0.167 writes the message as a `response_item` of role `user` instead.
            let event = v["type"] == "event_msg"
                && p["type"] == "user_message"
                && p["message"].as_str().is_some_and(|m| norm(m) == target);
            let item = v["type"] == "response_item"
                && p["type"] == "message"
                && p["role"] == "user"
                && p["content"].as_array().is_some_and(|parts| {
                    parts.iter().any(|c| {
                        c["type"] == "input_text"
                            && c["text"].as_str().is_some_and(|t| norm(t) == target)
                    })
                });
            event || item
        })
}

/// The folders in `dir`, sorted by name: Codex files its rollouts under `YYYY/MM/DD`.
fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelltown_core::ids::random_hex;

    #[test]
    fn a_rollout_user_message_is_evidence() {
        let dir = std::env::temp_dir().join(format!("mt-roll-{}", random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rollout-x.jsonl");
        std::fs::write(
            &p,
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"t\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"hello  there\\n\"}}\n",
        )
        .unwrap();
        assert!(rollout_has_user_text(&p, &norm("hello there")));
        assert!(!rollout_has_user_text(&p, &norm("something else")));
    }

    #[test]
    fn codex_0_167_writes_the_user_message_as_a_response_item() {
        let dir = std::env::temp_dir().join(format!("mt-roll-{}", random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rollout-y.jsonl");
        std::fs::write(
            &p,
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"Reply with  the word ok.\"}]}}\n",
        )
        .unwrap();
        assert!(rollout_has_user_text(&p, &norm("Reply with the word ok.")));
        assert!(!rollout_has_user_text(&p, &norm("another")));
    }

    #[test]
    fn a_folder_reached_through_a_link_is_the_same_folder() {
        let d = std::env::temp_dir().join(format!("st-same-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let link = d.with_extension("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&d, &link).unwrap();
        assert!(same_folder(&link, &d));
        assert!(same_folder(&d, &d));
        assert!(!same_folder(&link, &std::env::temp_dir()));
        std::fs::remove_file(&link).unwrap();
        std::fs::remove_dir(&d).unwrap();
    }
}
