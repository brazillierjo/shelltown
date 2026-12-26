//! The files of `~/.claude/sessions/`: one per live `claude` process, read on a dedicated thread when they change. Each
//! names its conversation: its session is bound, and the process followed until it exits (its end, clean or not).
use super::{entry_kind, Proc, Target, CLAUDE_RETRY_MS, FILE_WAIT};
use crate::engine::Engine;
use crate::guard::Submit;
use crate::util::{now_ms, process_exists, process_started_at};
use shelltown_core::derive::Signal;
use shelltown_core::protocol::*;
use shelltown_core::safeio::{open_regular, read_regular};
use shelltown_core::sessionfile::{parse_session_file, EntryKind, ProcStatus, SessionFile};
use std::collections::{HashMap, HashSet};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const SESSION_FILE_MAX: u64 = 256 * 1024;
/// A process born more than two minutes after the file's `startedAt` is not the file's process: reused pid.
const PID_REUSE_MARGIN_MS: u64 = 120_000;

impl Engine {
    /// Scans `sessions/` on a dedicated thread: the engine thread neither lists nor reads anything of `~/.claude` that
    /// could block. A scan requested during another is redone as soon as the first hands back control.
    pub(super) fn scan_sessions(&mut self) {
        if self.local.scan_inflight {
            self.local.scan_again = true;
            return;
        }
        let dir = self.local.sessions_path.clone();
        let known: HashMap<i32, (u64, i64, u64)> = self
            .local
            .procs
            .iter()
            .map(|(pid, p)| (*pid, p.fingerprint))
            .collect();
        let before: HashSet<i32> = known.keys().copied().collect();
        let skip: HashSet<i32> = self.local.place.parked.keys().copied().collect();
        let listed = dir.clone();
        let sent = self.guard.submit(
            "scan:sessions".into(),
            &dir,
            move || scan_sessions_dir(&listed, &known, &skip),
            move |e: &mut Engine, found| e.on_sessions_scanned(found, before),
        );
        match sent {
            Submit::Accepted | Submit::Joined => self.local.scan_inflight = true,
            Submit::Rejected => self.local.retry_at = now_ms() + CLAUDE_RETRY_MS,
        }
    }

    fn on_sessions_scanned(
        &mut self,
        found: Option<Option<Vec<ScannedSession>>>,
        before: HashSet<i32>,
    ) {
        self.local.scan_inflight = false;
        let again = std::mem::take(&mut self.local.scan_again);
        match found {
            None => self.local.retry_at = now_ms() + CLAUDE_RETRY_MS,
            // Unreadable or missing folder: nothing changes.
            Some(None) => {}
            Some(Some(list)) => {
                let seen: HashSet<i32> = list.iter().map(|s| s.pid).collect();
                for scanned in list {
                    if let (Some(fingerprint), Some(bytes)) = (scanned.fingerprint, scanned.bytes) {
                        self.ingest_session_file(scanned.pid, fingerprint, &bytes);
                    }
                }
                // Only those already known before the scan can have disappeared while it was reading.
                let gone: Vec<i32> = self
                    .local
                    .procs
                    .iter()
                    .filter(|(pid, p)| before.contains(pid) && !seen.contains(pid) && !p.file_gone)
                    .map(|(pid, _)| *pid)
                    .collect();
                for pid in gone {
                    self.on_session_file_gone(pid);
                }
            }
        }
        if again {
            self.scan_sessions();
        }
    }

    /// Rereads a session file after an event on its descriptor. At most `FILE_WAIT` of waiting.
    pub(super) fn read_session_file(&mut self, pid: i32) {
        let path = self.local.sessions_path.join(format!("{pid}.json"));
        let read = path.clone();
        match self
            .guard
            .call(format!("session:{pid}"), &path, FILE_WAIT, move || {
                read_one_session(&read)
            }) {
            Ok(OneSession::Gone) => {
                if self.local.procs.contains_key(&pid) {
                    self.on_session_file_gone(pid);
                }
            }
            Ok(OneSession::Skip) => {}
            Ok(OneSession::Read(fingerprint, bytes)) => {
                self.ingest_session_file(pid, fingerprint, &bytes);
            }
            // No response in time: a full scan will come back.
            Err(_) => self.local.retry_at = now_ms() + CLAUDE_RETRY_MS,
        }
    }

    fn ingest_session_file(&mut self, pid: i32, fingerprint: (u64, i64, u64), bytes: &[u8]) {
        let path = self.local.sessions_path.join(format!("{pid}.json"));
        let Some(parsed) = parse_session_file(bytes, pid) else {
            // File being written or forged: nothing changes.
            if let Some(p) = self.local.procs.get_mut(&pid) {
                p.fingerprint = fingerprint;
            }
            return;
        };
        // A session that appears waits a moment for its project (read on a dedicated thread), without holding anyone up.
        if self.should_park(&parsed) {
            self.park(parsed, fingerprint);
            return;
        }
        self.on_session_file(parsed, fingerprint);
        self.watch_session_file(pid, &path);
    }

    pub(super) fn watch_session_file(&mut self, pid: i32, path: &Path) {
        let need_open = self.local.procs.get(&pid).is_some_and(|p| p.file.is_none());
        if !need_open {
            return;
        }
        let Ok(file) = open_regular(path) else { return };
        let token = self.local.new_token(Target::SessionFile(pid));
        if self.watcher.watch_file(file.as_raw_fd(), token).is_ok() {
            if let Some(p) = self.local.procs.get_mut(&pid) {
                p.file = Some(file);
                p.token = Some(token);
            }
        } else {
            self.local.targets.remove(&token);
        }
    }

    /// True if this pid really is the process described by the file.
    fn process_matches(pid: i32, started_at: Option<u64>) -> bool {
        if !process_exists(pid) {
            return false;
        }
        match (process_started_at(pid), started_at) {
            (Some(real), Some(file)) => real <= file + PID_REUSE_MARGIN_MS,
            _ => true,
        }
    }

    /// What a file of `sessions/` says, applied: the conversation it names (the same, a new one after `/clear`, or one met for
    /// the first time), its process's status, its title and folder; then its transcript and subagents are followed.
    pub(super) fn on_session_file(&mut self, file: SessionFile, fingerprint: (u64, i64, u64)) {
        // A session that Desktop does not show, or from another Shelltown instance: neither followed nor displayed (decision 0016).
        if self.live_hidden(
            &file.session_id,
            file.entrypoint.as_deref(),
            file.cwd.as_deref(),
        ) {
            return;
        }
        let now = now_ms();
        let pid = file.pid;
        let known = self
            .local
            .procs
            .get(&pid)
            .map(|p| (p.uuid.clone(), p.session_id.clone(), p.alive));
        let session_id = match known {
            Some((uuid, session_id, true)) if uuid != file.session_id => {
                // Same process, other identifier: `/clear`. The character and the room do not move.
                self.on_conversation_reset(
                    &session_id,
                    &uuid,
                    &file.session_id,
                    file.cwd.as_deref(),
                );
                session_id
            }
            Some((uuid, session_id, _)) if uuid == file.session_id => session_id,
            _ => match self.follow_new_proc(&file, fingerprint, now) {
                Some(session_id) => session_id,
                None => return,
            },
        };
        let (alive, previous_status) = match self.local.procs.get_mut(&pid) {
            Some(p) => {
                p.uuid.clone_from(&file.session_id);
                p.entry = file.entry;
                p.fingerprint = fingerprint;
                p.file_gone = false;
                let previous = p.last_status;
                p.last_status = file.status;
                (p.alive, previous)
            }
            None => (false, None),
        };
        let proposed_title = self.title_for(&file.session_id, file.name.as_deref());
        // A title already taken for the name derived from the folder ("shelltown-3f") goes back to the start of the first message.
        let repaired = match (&proposed_title, &file.derived_name) {
            (None, Some(_)) => Some(self.local.tails.get(&file.session_id).and_then(|t| {
                shelltown_core::desktop::fallback_title(None, t.agg.state().first_prompt.as_deref())
            })),
            _ => None,
        };
        if let Some(entry) = self.sessions.get_mut(&session_id) {
            entry.session.provider.version =
                file.version
                    .clone()
                    .or(entry.session.provider.version.take());
            entry.session.provider.entry = entry_kind(file.entry);
            entry.session.provider.session_id = Some(file.session_id.clone());
            entry.provider_id = Some(file.session_id.clone());
            if file.cwd.is_some() {
                entry.cwd.clone_from(&file.cwd);
            }
            if let Some(title) = proposed_title {
                if !entry.title_is_custom && !self.o.count_only {
                    entry.session.title = Some(title);
                }
            } else if let Some(first) = repaired {
                if !entry.title_is_custom && entry.session.title == file.derived_name {
                    entry.session.title = first;
                }
            }
            // At rest since the CLI said so, not since Shelltown read it: an agent idle for an hour before Shelltown started does not
            // walk back to its desk as if its turn had just ended.
            let at = if file.status == Some(ProcStatus::Idle) {
                file.status_updated_at.map_or(now, |t| t.min(now))
            } else {
                now
            };
            entry.facts.apply(
                &Signal::Proc {
                    status: file.status,
                    waiting_for: file.waiting_for.clone(),
                },
                at,
            );
            if !alive {
                entry
                    .facts
                    .apply(&Signal::ProcessGone { clean_exit: false }, at);
            }
        }
        // A conversation of Claude Desktop's scratch folders, seated in a room of its own before they were known as discussions,
        // joins the Hot desks.
        if let Some(cwd) = file
            .cwd
            .as_deref()
            .filter(|c| shelltown_core::visibility::is_desktop_scratch(c))
        {
            if self
                .sessions
                .get(&session_id)
                .is_some_and(|e| e.session.room_id != crate::engine::ROOM_HOTDESKS)
            {
                self.apply_placement(cwd);
            }
        }
        // The branch changes: we reread it when the turn ends, and only then.
        if previous_status != file.status && file.status == Some(ProcStatus::Idle) {
            self.update_project_info(&session_id);
        }
        self.ensure_tail(&session_id, &file.session_id, file.cwd.as_deref(), None);
        self.scan_subagents(&session_id, &file.session_id);
        self.refresh_session(&session_id);
        self.update_local_adapter();
        self.after_registry_change(&session_id);
    }

    /// A process its file names for the first time, or a pid now used by another conversation: the conversation's session is
    /// bound, and the process followed until it exits. `None`: a file left over from a session already in the archives.
    fn follow_new_proc(
        &mut self,
        file: &SessionFile,
        fingerprint: (u64, i64, u64),
        now: u64,
    ) -> Option<String> {
        let pid = file.pid;
        // Pid taken over by another session: the old one no longer has a process.
        if let Some(old) = self.local.procs.get(&pid).map(|p| p.session_id.clone()) {
            self.local.session_proc.remove(&old);
        }
        let alive = Self::process_matches(pid, file.started_at);
        // File left after a SIGKILL, from a session already in the archives: it stays there.
        if !alive {
            if let Ok(Some(id)) = self.store.session_for_provider(&file.session_id) {
                if !self.sessions.contains_key(&id) {
                    return None;
                }
            }
        }
        // The character enters the scene with its real state, not with an "unknown" immediately contradicted.
        let mut first = vec![Signal::Proc {
            status: file.status,
            waiting_for: file.waiting_for.clone(),
        }];
        if !alive {
            first.push(Signal::ProcessGone { clean_exit: false });
        }
        let session_id = self.bind_session(
            &file.session_id,
            file.cwd.as_deref(),
            file.entry,
            file.version.as_deref(),
            file.name.as_deref(),
            file.started_at,
            now,
            &first,
        );
        self.local.procs.insert(
            pid,
            Proc {
                session_id: session_id.clone(),
                uuid: file.session_id.clone(),
                file: None,
                token: None,
                alive,
                file_gone: false,
                entry: file.entry,
                fingerprint,
                last_status: None,
            },
        );
        self.local.session_proc.insert(session_id.clone(), pid);
        if alive {
            let token = self.local.new_token(Target::ProcExit(pid));
            if self.watcher.watch_process(pid, token).is_err() {
                self.local.targets.remove(&token);
                if let Some(p) = self.local.procs.get_mut(&pid) {
                    p.alive = false;
                }
            }
        }
        Some(session_id)
    }

    /// Forgets a process of a session; the session keeps another live one it may have (a conversation that two applications held
    /// for a moment, Shelltown stepping aside for the other).
    fn unmap_proc(&mut self, session_id: &str, pid: i32) {
        if self.local.session_proc.get(session_id) != Some(&pid) {
            return;
        }
        self.local.session_proc.remove(session_id);
        let other = self
            .local
            .procs
            .iter()
            .find(|(&p, x)| p != pid && x.alive && x.session_id == session_id)
            .map(|(&p, _)| p);
        if let Some(other) = other {
            self.local
                .session_proc
                .insert(session_id.to_string(), other);
        }
    }

    /// The live `claude` of this conversation that is not one Shelltown hosts (for it or for any other conversation, whatever a file
    /// of `sessions/` says): the conversation is open in another application.
    pub(crate) fn external_claude_pid(&self, sid: &str) -> Option<i32> {
        self.local
            .procs
            .iter()
            .find(|(&pid, p)| p.alive && p.session_id == sid && !self.is_hosted_pid(pid))
            .map(|(&pid, _)| pid)
    }

    /// Another application opened a conversation Shelltown hosts, with a real Claude Code of this user: Shelltown's CLI steps aside
    /// (`hosted_yield`). A file in `sessions/` alone, naming any process, is not enough to make it leave.
    fn after_registry_change(&mut self, sid: &str) {
        if !self.hosted_has(sid) {
            return;
        }
        if let Some(pid) = self.external_claude_pid(sid) {
            if crate::util::is_own_claude(pid) {
                self.hosted_yield(sid);
            }
        }
    }

    /// The branch changes when the turn ends: the project is reread on a dedicated thread, the session follows at its reply.
    fn update_project_info(&mut self, session_id: &str) {
        let Some(cwd) = self.sessions.get(session_id).and_then(|e| e.cwd.clone()) else {
            return;
        };
        self.request_detect(&cwd, true);
    }

    fn on_session_file_gone(&mut self, pid: i32) {
        let Some(p) = self.local.procs.get_mut(&pid) else {
            return;
        };
        p.file_gone = true;
        p.file = None;
        if let Some(token) = p.token.take() {
            self.local.targets.remove(&token);
        }
        if p.alive && process_exists(pid) {
            // The process removes its file when leaving: its end will follow.
            return;
        }
        let session_id = p.session_id.clone();
        let was_alive = p.alive;
        p.alive = false;
        let entry_is_background = p.entry == EntryKind::Background;
        self.local.procs.remove(&pid);
        self.unmap_proc(&session_id, pid);
        let now = now_ms();
        if let Some(entry) = self.sessions.get_mut(&session_id) {
            // Swept afterwards: it is an end. But a loss already observed stays one: we do not know how it ended.
            let lost = entry.session.state == SessionState::Unknown;
            if !lost && !entry_is_background {
                entry
                    .facts
                    .apply(&Signal::ProcessGone { clean_exit: true }, now);
            } else if was_alive {
                entry
                    .facts
                    .apply(&Signal::ProcessGone { clean_exit: false }, now);
            }
        }
        self.refresh_session(&session_id);
        self.request_agents_soon();
    }

    /// A process Shelltown knows has ended (its own CLI, ended for a relaunch): its end applied now if the process watch has not
    /// said it yet, so the resume that follows does not take it for a second writer.
    pub(crate) fn local_process_gone(&mut self, pid: i32) {
        if self.local.procs.get(&pid).is_some_and(|p| p.alive) && !process_exists(pid) {
            self.on_process_exit(pid);
        }
    }

    pub(super) fn on_process_exit(&mut self, pid: i32) {
        let Some(p) = self.local.procs.get_mut(&pid) else {
            return;
        };
        p.alive = false;
        let session_id = p.session_id.clone();
        let background = p.entry == EntryKind::Background;
        let path = self.local.sessions_path.join(format!("{pid}.json"));
        let file_left = std::fs::symlink_metadata(&path).is_ok();
        let clean = !file_left && !background;
        let now = now_ms();
        if let Some(entry) = self.sessions.get_mut(&session_id) {
            entry
                .facts
                .apply(&Signal::ProcessGone { clean_exit: clean }, now);
        }
        if !file_left {
            self.local.procs.remove(&pid);
            self.unmap_proc(&session_id, pid);
        }
        self.refresh_session(&session_id);
        self.request_agents_soon();
    }
}

/// A file of `sessions/` seen by the scan.
struct ScannedSession {
    pid: i32,
    fingerprint: Option<(u64, i64, u64)>,
    bytes: Option<Vec<u8>>,
}

fn session_fingerprint(meta: &std::fs::Metadata) -> (u64, i64, u64) {
    (
        meta.ino(),
        meta.mtime_nsec() + meta.mtime() * 1_000_000_000,
        meta.size(),
    )
}

/// On a dedicated thread. Reads only what has changed since the last known fingerprint.
fn scan_sessions_dir(
    dir: &Path,
    known: &HashMap<i32, (u64, i64, u64)>,
    skip: &HashSet<i32>,
) -> Option<Vec<ScannedSession>> {
    let listing = std::fs::read_dir(dir).ok()?;
    let mut out = Vec::new();
    for entry in listing.flatten() {
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        let Ok(pid) = stem.parse::<i32>() else {
            continue;
        };
        if pid <= 0 {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            out.push(ScannedSession {
                pid,
                fingerprint: None,
                bytes: None,
            });
            continue;
        };
        let fingerprint = session_fingerprint(&meta);
        let unchanged = known.get(&pid) == Some(&fingerprint) || skip.contains(&pid);
        let bytes = if unchanged || !meta.is_file() {
            None
        } else {
            read_regular(&entry.path(), SESSION_FILE_MAX).ok()
        };
        out.push(ScannedSession {
            pid,
            fingerprint: Some(fingerprint),
            bytes,
        });
    }
    Some(out)
}

/// A session file read again after an event on it: gone, to skip (not a file, or unreadable now), or read.
enum OneSession {
    Gone,
    Skip,
    Read((u64, i64, u64), Vec<u8>),
}

fn read_one_session(path: &Path) -> OneSession {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return OneSession::Gone;
    };
    if !meta.is_file() {
        return OneSession::Skip;
    }
    match read_regular(path, SESSION_FILE_MAX) {
        Ok(bytes) => OneSession::Read(session_fingerprint(&meta), bytes),
        Err(_) => OneSession::Skip,
    }
}
