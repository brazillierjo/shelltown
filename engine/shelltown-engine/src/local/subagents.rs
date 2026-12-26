//! Subagents of a session: their transcripts (`<uuid>/subagents/agent-<id>.jsonl`, deeper for a workflow's) and their cards
//! (`.meta.json`), found on a dedicated thread and followed like any transcript; and the rules of a subagent's row.
use super::transcripts::find_transcript_in;
use super::{Target, CLAUDE_RETRY_MS};
use crate::engine::Engine;
use crate::guard::Submit;
use crate::util::{mtime_ms, now_ms};
use serde_json::Value;
use shelltown_core::fingerprint::appearance_seed;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use shelltown_core::safeio::{open_dir, open_regular_owned, read_regular};
use std::collections::HashSet;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

const META_FILE_MAX: u64 = 64 * 1024;
const MAX_SUBAGENTS_SHOWN: usize = 16;
/// A subagent found on disk without its card's `finished` mark is at work only if its card or its transcript moved within this
/// delay: past it, nothing says whether it still works (see `apply_subagent_scan`).
const SUBAGENT_FRESH_MS: u64 = 120_000;

impl Engine {
    fn register_subagent_dir(&mut self, uuid: &str, dir: &Path, handle: File) {
        if self.local.subagent_dirs.contains_key(dir) {
            return;
        }
        let token = self.local.new_token(Target::SubagentsDir(uuid.to_string()));
        if self.watcher.watch_file(handle.as_raw_fd(), token).is_ok() {
            self.local
                .subagent_dirs
                .insert(dir.to_path_buf(), (uuid.to_string(), handle));
        } else {
            self.local.targets.remove(&token);
        }
    }

    /// Looks for the subagents of a session: `<uuid>/subagents/agent-<id>.jsonl`, and a bit deeper for those of a
    /// workflow (`subagents/workflows/<workflow>/`, a shape seen in real data). These folders appear after the `Agent` tool:
    /// each is watched as soon as it exists, and the project folder warns of their creation. No timer.
    /// The scan (folders, cards, opens) is done on a dedicated thread; the engine thread only applies the result.
    pub(crate) fn scan_subagents(&mut self, session_id: &str, uuid: &str) {
        if !self.local.subscan_inflight.insert(uuid.to_string()) {
            self.local.subscan_again.insert(uuid.to_string());
            return;
        }
        let cwd = self.sessions.get(session_id).and_then(|e| e.cwd.clone());
        let job = SubScanJob {
            projects: self.local.projects_path.clone(),
            transcript: self.local.tails.get(uuid).map(|t| t.path.clone()),
            uuid: uuid.to_string(),
            cwd,
            uid: self.local.uid,
            known: self.local.known_subagents.clone(),
            reread: self
                .sessions
                .get(session_id)
                .map(|e| {
                    e.session
                        .subagents
                        .iter()
                        .filter(|s| s.type_.is_none() || s.state == SubagentState::Running)
                        .map(|s| s.id.clone())
                        .collect()
                })
                .unwrap_or_default(),
            watched_projects: self.local.project_dirs.keys().cloned().collect(),
            watched_subagents: self.local.subagent_dirs.keys().cloned().collect(),
        };
        let (sid, id, path) = (
            session_id.to_string(),
            uuid.to_string(),
            self.local.projects_path.clone(),
        );
        match self.guard.submit(
            format!("subagents:{uuid}"),
            &path,
            move || scan_subagent_dirs(job),
            move |e: &mut Engine, found| e.on_subagents_scanned(&sid, &id, found),
        ) {
            Submit::Accepted | Submit::Joined => {}
            Submit::Rejected => {
                self.local.subscan_inflight.remove(uuid);
                self.local.retry_at = now_ms() + CLAUDE_RETRY_MS;
            }
        }
    }

    fn on_subagents_scanned(
        &mut self,
        session_id: &str,
        uuid: &str,
        found: Option<Option<SubScan>>,
    ) {
        self.local.subscan_inflight.remove(uuid);
        let again = self.local.subscan_again.remove(uuid);
        match found {
            None => self.local.retry_at = now_ms() + CLAUDE_RETRY_MS,
            Some(None) => {}
            Some(Some(scan)) => self.apply_subagent_scan(session_id, uuid, scan),
        }
        if again && self.sessions.contains_key(session_id) {
            self.scan_subagents(session_id, uuid);
        }
    }

    /// A scan applied: its folders watched, each new subagent given a row (its transcript followed), a known one completed
    /// or ended by what its card says now.
    fn apply_subagent_scan(&mut self, session_id: &str, uuid: &str, scan: SubScan) {
        if !self.sessions.contains_key(session_id) {
            return;
        }
        if let Some((dir, handle)) = scan.parent {
            self.register_project_dir(&dir, handle);
        }
        for (dir, handle) in scan.dirs {
            self.register_subagent_dir(uuid, &dir, handle);
        }
        if scan.root_exists {
            self.local.awaiting_subagents.remove(uuid);
        } else {
            self.local.awaiting_subagents.insert(uuid.to_string());
        }
        let keep = !self.o.count_only;
        for item in scan.found {
            let SubFound {
                agent,
                dir,
                meta,
                file,
                recent,
            } = item;
            let key = format!("{uuid}:{agent}");
            // Claude Code marks a subagent's card `finished` once it is over. Without it, a subagent found on disk after it ended (Shelltown
            // started again, the notification of its end already read) sat at its desk "working" for good.
            let finished = meta
                .get("finished")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let first_seen = self.local.known_subagents.insert(key.clone());
            // A row the engine restored from its database (it started again) is that same subagent: never a second row for it. Each
            // restart used to add one, still "running", for every subagent whose card is not marked `finished` (a stopped one).
            let restored = first_seen
                && self
                    .sessions
                    .get(session_id)
                    .is_some_and(|e| e.session.subagents.iter().any(|s| s.id == agent));
            if !first_seen || restored {
                if finished {
                    if let Some(row) = self
                        .sessions
                        .get_mut(session_id)
                        .and_then(|e| e.session.subagents.iter_mut().find(|s| s.id == agent))
                    {
                        end_if_at_work(row, SubagentState::Done, now_ms());
                    }
                }
                // Its transcript is followed again, so that what it writes from now on is seen.
                if let Some(file) = file.filter(|_| restored) {
                    let path = dir.join(format!("agent-{agent}.jsonl"));
                    self.attach_tail(
                        key,
                        session_id,
                        uuid,
                        Some(agent.clone()),
                        path,
                        file,
                        None,
                        false,
                    );
                }
                // Its card may have been written after its transcript.
                let incomplete = self.sessions.get(session_id).is_some_and(|e| {
                    e.session
                        .subagents
                        .iter()
                        .any(|s| s.id == agent && s.type_.is_none())
                });
                if incomplete {
                    if let Some(row) = self
                        .sessions
                        .get_mut(session_id)
                        .and_then(|e| e.session.subagents.iter_mut().find(|s| s.id == agent))
                    {
                        row.type_ = meta
                            .get("agentType")
                            .and_then(Value::as_str)
                            .map(|s| neutralize_line(s, 80));
                        if keep {
                            row.description = meta
                                .get("description")
                                .and_then(Value::as_str)
                                .map(|s| neutralize_line(s, 200));
                        }
                    }
                }
                continue;
            }
            let row = Subagent {
                id: agent.clone(),
                type_: meta
                    .get("agentType")
                    .and_then(Value::as_str)
                    .map(|s| neutralize_line(s, 80)),
                description: if keep {
                    meta.get("description")
                        .and_then(Value::as_str)
                        .map(|s| neutralize_line(s, 200))
                } else {
                    None
                },
                // Running only on evidence: a card without the `finished` mark whose files have not moved lately belongs to a subagent
                // that may have ended while Shelltown was not looking (stopped, interrupted, its agent's process gone). What it
                // writes from now on brings it back to work.
                state: if finished {
                    SubagentState::Done
                } else if recent {
                    SubagentState::Running
                } else {
                    SubagentState::Unknown
                },
                background: meta
                    .get("requestShape")
                    .and_then(Value::as_str)
                    .is_none_or(|s| s == "background"),
                started_at: now_ms(),
                ended_at: finished.then(now_ms),
                current_tool: None,
                appearance_seed: appearance_seed(&agent),
            };
            if let Some(entry) = self.sessions.get_mut(session_id) {
                entry.session.subagents.push(row);
                // Never an endless list: the oldest of those that have finished makes room.
                if entry.session.subagents.len() > MAX_SUBAGENTS_SHOWN {
                    if let Some(pos) = entry
                        .session
                        .subagents
                        .iter()
                        .position(|s| s.state != SubagentState::Running)
                    {
                        entry.session.subagents.remove(pos);
                    }
                }
            }
            if let Some(file) = file {
                let path = dir.join(format!("agent-{agent}.jsonl"));
                self.attach_tail(key, session_id, uuid, Some(agent), path, file, None, false);
            }
        }
        self.refresh_session(session_id);
    }
}

/// A subagent is over: its last state, when it ended, and no tool in hand any more.
pub(super) fn end_subagent(row: &mut Subagent, state: SubagentState, at: u64) {
    row.state = state;
    row.ended_at = Some(at);
    row.current_tool = None;
}

/// A subagent that may still be working: at work, or found without proof either way.
pub(crate) fn is_at_work(state: SubagentState) -> bool {
    matches!(state, SubagentState::Running | SubagentState::Unknown)
}

/// The tool a subagent's run ends with: the structured result of a workflow's agent, the report a subagent hands back. Its
/// transcript ends on that tool's result, never on an `end_turn`.
pub(super) fn is_final_tool(name: &str) -> bool {
    matches!(name, "StructuredOutput" | "SubagentHandback")
}

/// Marks a subagent at work again: what its transcript says now is the proof (a subagent resumed by a message comes back too).
pub(super) fn revive_subagent(row: &mut Subagent) {
    row.state = SubagentState::Running;
    row.ended_at = None;
}

/// Ends a subagent that may still be working; one already over keeps the end it had.
pub(crate) fn end_if_at_work(row: &mut Subagent, state: SubagentState, at: u64) {
    if is_at_work(row.state) {
        end_subagent(row, state, at);
    }
}

/// What the scan of a session's subagents needs to know, copied for the dedicated thread.
struct SubScanJob {
    projects: PathBuf,
    transcript: Option<PathBuf>,
    uuid: String,
    cwd: Option<String>,
    uid: u32,
    known: HashSet<String>,
    /// Known subagents whose card is read again: those still without a type (the card may come after the transcript), and those
    /// at work (their card says when they are over).
    reread: HashSet<String>,
    watched_projects: HashSet<PathBuf>,
    watched_subagents: HashSet<PathBuf>,
}

struct SubFound {
    agent: String,
    dir: PathBuf,
    meta: Value,
    file: Option<File>,
    /// Its card or its transcript changed within `SUBAGENT_FRESH_MS` (read only for a subagent not known yet).
    recent: bool,
}

/// Result of the scan: folders to watch (already open) and subagents found.
struct SubScan {
    parent: Option<(PathBuf, File)>,
    dirs: Vec<(PathBuf, File)>,
    root_exists: bool,
    found: Vec<SubFound>,
}

/// On a dedicated thread. `None`: no transcript, nothing to scan.
fn scan_subagent_dirs(job: SubScanJob) -> Option<SubScan> {
    const MAX_DEPTH: usize = 3;
    let transcript = job
        .transcript
        .or_else(|| find_transcript_in(&job.projects, &job.uuid, job.cwd.as_deref()))?;
    let parent = transcript.parent()?.to_path_buf();
    let session_dir = parent.join(&job.uuid);
    let root = session_dir.join("subagents");
    let parent_handle = if job.watched_projects.contains(&parent) {
        None
    } else {
        open_dir(&parent).ok().map(|h| (parent.clone(), h))
    };
    let mut dirs: Vec<(PathBuf, File)> = Vec::new();
    if !job.watched_subagents.contains(&session_dir) {
        if let Ok(h) = open_dir(&session_dir) {
            dirs.push((session_dir.clone(), h));
        }
    }
    let root_exists = std::fs::symlink_metadata(&root).is_ok();
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let mut stack = vec![(root, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        if !job.watched_subagents.contains(&dir) && !dirs.iter().any(|(d, _)| *d == dir) {
            if let Ok(h) = open_dir(&dir) {
                dirs.push((dir.clone(), h));
            }
        }
        for entry in listing.flatten() {
            // `file_type` does not follow links: a link is neither a folder nor a file here.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((entry.path(), depth + 1));
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(agent) = name
                .strip_prefix("agent-")
                .and_then(|n| n.strip_suffix(".jsonl"))
            else {
                continue;
            };
            if agent.is_empty()
                || agent.len() > 120
                || !agent
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            {
                continue;
            }
            found.push((agent.to_string(), dir.clone()));
        }
    }
    found.sort();
    let read_meta = |dir: &Path, agent: &str| -> Value {
        read_regular(&dir.join(format!("agent-{agent}.meta.json")), META_FILE_MAX)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(Value::Null)
    };
    let mut out = Vec::new();
    let now = now_ms();
    for (agent, dir) in found {
        let key = format!("{}:{agent}", job.uuid);
        let known = job.known.contains(&key);
        if known && !job.reread.contains(&agent) {
            // Already known, complete and over: nothing to read again.
            out.push(SubFound {
                agent,
                dir,
                meta: Value::Null,
                file: None,
                recent: false,
            });
            continue;
        }
        let meta = read_meta(&dir, &agent);
        let file = if known {
            None
        } else {
            open_regular_owned(&dir.join(format!("agent-{agent}.jsonl")), job.uid).ok()
        };
        let recent = !known
            && [
                file.as_ref().and_then(|f| f.metadata().ok()),
                std::fs::symlink_metadata(dir.join(format!("agent-{agent}.meta.json"))).ok(),
            ]
            .into_iter()
            .flatten()
            .any(|m| now.saturating_sub(mtime_ms(&m)) < SUBAGENT_FRESH_MS);
        out.push(SubFound {
            agent,
            dir,
            meta,
            file,
            recent,
        });
    }
    Some(SubScan {
        parent: parent_handle,
        dirs,
        root_exists,
        found: out,
    })
}
