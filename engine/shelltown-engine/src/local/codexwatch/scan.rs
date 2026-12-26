//! One pass over `~/.codex`, on a dedicated thread: the threads listed (recent days first, then the archives), their names
//! read from the index, and only the files that changed read again, from where the last pass stopped. No link is followed.
use shelltown_core::codexlog::{self, RolloutState};
use shelltown_core::safeio::{open_dir, open_dir_follow, open_regular, read_regular};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FILES_MAX: usize = 4_000;
const ARCHIVED_MAX: usize = 400;
const HEAD_BYTES: u64 = 2 * 1024 * 1024;
const TAIL_BYTES: u64 = 2 * 1024 * 1024;
/// At most this many bytes read per pass: the rest waits for the next one.
const PASS_BUDGET: u64 = 48 * 1024 * 1024;
const WATCH_FILES_MAX: usize = 32;
const RECENT_MS: u64 = 2 * 3_600_000;
const INDEX_MAX: u64 = 4 * 1024 * 1024;

type Fingerprint = (u64, i64, u64);

#[derive(Clone)]
pub(super) struct Cached {
    fp: Fingerprint,
    archived: bool,
    offset: u64,
    pub(super) state: RolloutState,
}

/// A thread whose file changed since the previous pass.
pub(super) struct Seen {
    pub(super) id: String,
    pub(super) archived: bool,
    pub(super) state: RolloutState,
}

/// What a pass found: the threads read again, all those listed, their names, and the files and folders to watch.
pub(super) struct CodexScan {
    /// `~/.codex` exists.
    pub(super) present: bool,
    pub(super) changed: Vec<Seen>,
    /// All the threads listed, and whether they are archived.
    pub(super) all: HashMap<String, bool>,
    pub(super) names: BTreeMap<String, String>,
    pub(super) handles: Vec<File>,
    /// The walk went to the end (no ceiling reached): only a complete list allows concluding that a thread has disappeared.
    pub(super) complete: bool,
    pub(super) more: bool,
    pub(super) cache: HashMap<String, Cached>,
}

fn fingerprint(meta: &std::fs::Metadata) -> Fingerprint {
    (
        meta.ino(),
        meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
        meta.len(),
    )
}

/// The entries of a folder: name, and whether it is a real folder / a real file (never a link).
fn entries(dir: &Path) -> Vec<(String, bool, bool)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(Result::ok)
        .filter_map(|e| {
            let t = e.file_type().ok()?;
            let name = e.file_name().into_string().ok()?;
            Some((name, t.is_dir(), t.is_file()))
        })
        .collect()
}

fn numbered(dir: &Path, digits: usize) -> Vec<String> {
    let mut v: Vec<String> = entries(dir)
        .into_iter()
        .filter(|(n, d, _)| *d && n.len() == digits && n.bytes().all(|b| b.is_ascii_digit()))
        .map(|(n, _, _)| n)
        .collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    v
}

/// Splits `data` into complete lines; returns the number of bytes consumed (up to after the last line break).
fn feed_complete_lines(state: &mut RolloutState, data: &[u8]) -> usize {
    let Some(end) = data.iter().rposition(|b| *b == b'\n') else {
        return 0;
    };
    for line in data[..end].split(|b| *b == b'\n') {
        state.feed(line);
    }
    end + 1
}

fn read_range(file: &mut File, from: u64, len: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    file.take(len).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Reads a file (from zero, or from `from`) into `state`. Returns the new offset and the bytes read.
fn read_thread(
    file: &mut File,
    size: u64,
    prev: Option<&Cached>,
    ino: u64,
) -> Option<(RolloutState, u64, u64)> {
    // Continuation: same file (same inode), which only grew.
    if let Some(c) = prev
        .filter(|c| c.fp.0 == ino && size >= c.offset && size - c.offset <= HEAD_BYTES + TAIL_BYTES)
    {
        let data = read_range(file, c.offset, size - c.offset)?;
        let mut state = c.state.clone();
        let used = feed_complete_lines(&mut state, &data);
        return Some((state, c.offset + used as u64, data.len() as u64));
    }
    let mut state = RolloutState::default();
    if size <= HEAD_BYTES + TAIL_BYTES {
        let data = read_range(file, 0, size)?;
        let used = feed_complete_lines(&mut state, &data);
        return Some((state, used as u64, data.len() as u64));
    }
    // Large thread: the start (identity, first message) then the end (state). A line cut at each edge is dropped.
    let head = read_range(file, 0, HEAD_BYTES)?;
    feed_complete_lines(&mut state, &head);
    let start = size - TAIL_BYTES;
    let tail = read_range(file, start, TAIL_BYTES)?;
    let first = tail
        .iter()
        .position(|b| *b == b'\n')
        .map_or(tail.len(), |i| i + 1);
    let used = feed_complete_lines(&mut state, &tail[first..]);
    Some((
        state,
        start + (first + used) as u64,
        HEAD_BYTES + TAIL_BYTES,
    ))
}

pub(super) fn scan_codex(root: PathBuf, mut cache: HashMap<String, Cached>, now: u64) -> CodexScan {
    let mut scan = CodexScan {
        present: false,
        changed: Vec::new(),
        all: HashMap::new(),
        names: BTreeMap::new(),
        handles: Vec::new(),
        complete: true,
        more: false,
        cache: HashMap::new(),
    };
    let Ok(root_dir) = open_dir_follow(&root) else {
        return scan;
    };
    scan.present = true;
    scan.handles.push(root_dir);
    if let Ok(bytes) = read_regular(&root.join("session_index.jsonl"), INDEX_MAX) {
        scan.names = codexlog::parse_index(&bytes);
    }
    if let Ok(f) = open_regular(&root.join("session_index.jsonl")) {
        scan.handles.push(f);
    }

    // List: sessions (most recent first), then archives.
    let mut files: Vec<(String, PathBuf, bool)> = Vec::new();
    let sessions = root.join("sessions");
    let mut watched_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(d) = open_dir(&sessions) {
        scan.handles.push(d);
        for (yi, y) in numbered(&sessions, 4).into_iter().enumerate() {
            let ydir = sessions.join(&y);
            for (mi, m) in numbered(&ydir, 2).into_iter().enumerate() {
                let mdir = ydir.join(&m);
                for (di, d) in numbered(&mdir, 2).into_iter().enumerate() {
                    let ddir = mdir.join(&d);
                    if yi == 0 && mi == 0 && di == 0 {
                        watched_dirs.extend([ydir.clone(), mdir.clone(), ddir.clone()]);
                    }
                    for (name, _, is_file) in entries(&ddir) {
                        if !is_file {
                            continue;
                        }
                        if let Some(id) = codexlog::thread_id_from_name(&name) {
                            if files.len() >= FILES_MAX {
                                scan.complete = false;
                            } else {
                                files.push((id, ddir.join(&name), false));
                            }
                        }
                    }
                }
            }
        }
    }
    let archived = root.join("archived_sessions");
    if let Ok(d) = open_dir(&archived) {
        scan.handles.push(d);
        let mut names: Vec<String> = entries(&archived)
            .into_iter()
            .filter(|(_, _, f)| *f)
            .map(|(n, _, _)| n)
            .collect();
        names.sort_unstable_by(|a, b| b.cmp(a));
        for name in names {
            if let Some(id) = codexlog::thread_id_from_name(&name) {
                if files.iter().filter(|f| f.2).count() >= ARCHIVED_MAX {
                    scan.complete = false;
                    break;
                }
                files.push((id, archived.join(&name), true));
            }
        }
    }
    // The same thread in both folders (archiving or unarchiving in progress): the `sessions/` copy, listed first, wins.
    // Without this, it would be read twice and its state would oscillate from one pass to the next.
    let mut ids = HashSet::new();
    files.retain(|(id, _, _)| ids.insert(id.clone()));
    for d in watched_dirs {
        if let Ok(f) = open_dir(&d) {
            scan.handles.push(f);
        }
    }

    let mut budget = PASS_BUDGET;
    let mut recent_files = 0usize;
    for (id, path, is_archived) in files {
        let Ok(mut file) = open_regular(&path) else {
            continue;
        };
        let Ok(meta) = file.metadata() else {
            continue;
        };
        scan.all.insert(id.clone(), is_archived);
        let fp = fingerprint(&meta);
        let prev = cache.remove(&id);
        let mtime_ms = u64::try_from(meta.mtime()).unwrap_or(0) * 1000;
        if now.saturating_sub(mtime_ms) < RECENT_MS
            && !is_archived
            && recent_files < WATCH_FILES_MAX
        {
            if let Ok(w) = file.try_clone() {
                scan.handles.push(w);
                recent_files += 1;
            }
        }
        if let Some(c) = prev.as_ref().filter(|c| c.fp == fp) {
            let mut kept = c.clone();
            let moved = kept.archived != is_archived;
            kept.archived = is_archived;
            if moved {
                scan.changed.push(Seen {
                    id: id.clone(),
                    archived: is_archived,
                    state: kept.state.clone(),
                });
            }
            scan.cache.insert(id, kept);
            continue;
        }
        if budget == 0 {
            scan.more = true;
            scan.complete = false;
            if let Some(c) = prev {
                scan.cache.insert(id, c);
            }
            continue;
        }
        let Some((state, offset, read)) = read_thread(&mut file, fp.2, prev.as_ref(), fp.0) else {
            continue;
        };
        budget = budget.saturating_sub(read);
        scan.changed.push(Seen {
            id: id.clone(),
            archived: is_archived,
            state: state.clone(),
        });
        scan.cache.insert(
            id,
            Cached {
                fp,
                archived: is_archived,
                offset,
                state,
            },
        );
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::codexwatch::fixtures::{done, line, meta, started, temp, write, ID_A, ID_B};
    use shelltown_core::codexlog::{End, Phase};
    use std::io::Write;

    #[test]
    fn a_scan_lists_threads_archives_and_names_without_following_links() {
        let root = temp("scan");
        let name_a = format!("rollout-2026-11-08T12-00-00-{ID_A}.jsonl");
        let name_b = format!("rollout-2026-11-07T12-00-00-{ID_B}.jsonl");
        write(
            &root.join("sessions/2026/11/08").join(&name_a),
            &format!("{}{}", meta(ID_A, "/var/tmp/x", "codex_exec"), started()),
        );
        write(
            &root.join("archived_sessions").join(&name_b),
            &format!(
                "{}{}{}",
                meta(ID_B, "/var/tmp/y", "Codex Desktop"),
                started(),
                done()
            ),
        );
        write(
            &root.join("session_index.jsonl"),
            &format!("{{\"id\":\"{ID_A}\",\"thread_name\":\"Mon fil\"}}\n"),
        );
        // A link to an outside folder, a badly named file: ignored.
        let outside = temp("outside");
        write(
            &outside.join(format!("rollout-2026-11-06T12-00-00-{ID_B}.jsonl")),
            &meta(ID_B, "/a", "x"),
        );
        std::os::unix::fs::symlink(&outside, root.join("sessions/2026/11/06")).unwrap();
        write(&root.join("sessions/2026/11/08/notes.txt"), "x");

        let scan = scan_codex(root.clone(), HashMap::new(), 1_794_140_800_000);
        assert!(scan.present && scan.complete);
        assert_eq!(scan.all.get(ID_A), Some(&false));
        assert_eq!(scan.all.get(ID_B), Some(&true));
        assert_eq!(scan.all.len(), 2);
        assert_eq!(scan.names.get(ID_A).map(String::as_str), Some("Mon fil"));
        let a = scan.changed.iter().find(|s| s.id == ID_A).unwrap();
        assert!(matches!(
            a.state.phase(a.state.last_event_ms.unwrap() + 1000),
            Phase::Working { .. }
        ));
        let b = scan.changed.iter().find(|s| s.id == ID_B).unwrap();
        assert!(b.archived);
        // A second pass with no change re-reads nothing.
        let again = scan_codex(root.clone(), scan.cache, 1_794_140_800_000);
        assert!(again.changed.is_empty());
        assert_eq!(again.all.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn a_thread_in_both_folders_is_read_once_and_stays_put() {
        let root = temp("both");
        let name = format!("rollout-2026-11-08T12-00-00-{ID_A}.jsonl");
        let text = format!(
            "{}{}{}",
            meta(ID_A, "/var/tmp/x", "codex_exec"),
            started(),
            done()
        );
        write(&root.join("sessions/2026/11/08").join(&name), &text);
        write(&root.join("archived_sessions").join(&name), &text);
        let first = scan_codex(root.clone(), HashMap::new(), 1_794_140_800_000);
        assert_eq!(first.all.get(ID_A), Some(&false));
        assert_eq!(first.changed.iter().filter(|s| s.id == ID_A).count(), 1);
        // The next pass sees no change: nothing oscillates between "archived" and "active".
        let second = scan_codex(root.clone(), first.cache, 1_794_140_800_000);
        assert!(second.changed.is_empty());
        assert_eq!(second.all.get(ID_A), Some(&false));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn growth_is_read_from_the_offset_and_a_move_to_the_archives_is_seen() {
        let root = temp("grow");
        let name = format!("rollout-2026-11-08T12-00-00-{ID_A}.jsonl");
        let path = root.join("sessions/2026/11/08").join(&name);
        write(
            &path,
            &format!("{}{}", meta(ID_A, "/var/tmp/x", "codex-tui"), started()),
        );
        let first = scan_codex(root.clone(), HashMap::new(), 1_794_140_800_000);
        assert!(matches!(
            first.changed[0]
                .state
                .phase(first.changed[0].state.last_event_ms.unwrap() + 1),
            Phase::Working { .. }
        ));
        // The file grows, with a cut line at the end that must not be consumed.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(done().as_bytes()).unwrap();
        f.write_all(b"{\"timestamp\":\"2026-11-08T12:00:10")
            .unwrap();
        drop(f);
        let second = scan_codex(root.clone(), first.cache, 1_794_140_800_000);
        assert_eq!(second.changed.len(), 1);
        assert_eq!(
            second.changed[0].state.phase(1_794_140_800_000),
            Phase::Resting {
                ended: Some(End::Completed)
            }
        );
        // Archiving: the file changes folder, the state is kept and the thread is seen as archived.
        let dest = root.join("archived_sessions").join(&name);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::rename(&path, &dest).unwrap();
        let third = scan_codex(root.clone(), second.cache, 1_794_140_800_000);
        assert_eq!(third.all.get(ID_A), Some(&true));
        assert!(third.changed.iter().any(|s| s.id == ID_A && s.archived));
        // Deletion: the thread is no longer listed.
        std::fs::remove_file(&dest).unwrap();
        let fourth = scan_codex(root.clone(), third.cache, 1_794_140_800_000);
        assert!(fourth.all.is_empty() && fourth.complete);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_codex_home_is_quiet() {
        let scan = scan_codex(PathBuf::from("/nonexistent/.codex"), HashMap::new(), 0);
        assert!(!scan.present && scan.changed.is_empty());
    }

    #[test]
    fn a_huge_thread_is_read_by_head_and_tail() {
        let root = temp("huge");
        let name = format!("rollout-2026-11-08T12-00-00-{ID_A}.jsonl");
        let path = root.join("sessions/2026/11/08").join(&name);
        let mut text = meta(ID_A, "/var/tmp/x", "Codex Desktop");
        text.push_str(&started());
        let filler = line(
            "2026-11-08T12:00:02.000Z",
            "response_item",
            &format!(
                "{{\"type\":\"message\",\"role\":\"assistant\",\"content\":\"{}\"}}",
                "a".repeat(900_000)
            ),
        );
        for _ in 0..6 {
            text.push_str(&filler);
        }
        text.push_str(&done());
        write(&path, &text);
        let scan = scan_codex(root.clone(), HashMap::new(), 1_794_140_800_000);
        let s = &scan.changed[0].state;
        assert_eq!(s.meta.as_ref().unwrap().id, ID_A);
        assert_eq!(
            s.phase(1_794_140_800_000),
            Phase::Resting {
                ended: Some(End::Completed)
            }
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
