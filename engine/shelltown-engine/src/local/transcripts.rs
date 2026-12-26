//! Transcript files: each conversation's `.jsonl` under `projects/`, found from the root and a strict UUID, never from a
//! path read elsewhere (F24), then opened and watched. One that is not there yet waits, its project folder watched.
use super::{Pending, Tail, Target, CLAUDE_RETRY_MS, FILE_WAIT, SLICE_BYTES};
use crate::engine::Engine;
use crate::util::now_ms;
use shelltown_core::safeio::{open_dir, open_regular_owned};
use shelltown_core::sessionfile::is_strict_uuid;
use shelltown_core::transcript::{AggConfig, AggState, Aggregator, TailReader};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

impl Engine {
    /// Path rebuilt from the root and a strict UUID. Never from a payload or a file (F24).
    pub(crate) fn find_transcript(&self, uuid: &str, cwd: Option<&str>) -> Option<PathBuf> {
        find_transcript_in(&self.local.projects_path, uuid, cwd)
    }

    /// Folder of a session: `<projects>/<folder>/<uuid>`. To read its kept outputs, never following a path read elsewhere.
    pub fn session_dir(&self, session_id: &str, uuid: &str) -> Option<PathBuf> {
        let cwd = self.sessions.get(session_id).and_then(|e| e.cwd.as_deref());
        let transcript = self
            .local
            .tails
            .get(uuid)
            .map(|t| t.path.clone())
            .or_else(|| self.find_transcript(uuid, cwd))?;
        Some(transcript.parent()?.join(uuid))
    }

    /// The folder a conversation ran in, as its own transcript says it (followed now, or kept from an earlier read): what is left
    /// of it once no process says it any more (the engine started again, the session's process gone, no project to fall back on,
    /// as for a Claude Desktop scratch conversation). Only a folder Claude Code files this transcript under: `claude --resume` run
    /// there finds this very conversation.
    pub(crate) fn transcript_cwd(&self, uuid: &str) -> Option<String> {
        let cwd = match self.local.tails.get(uuid) {
            Some(t) => t.agg.state().cwd.clone(),
            None => self
                .store
                .cursor_get(uuid)
                .ok()
                .flatten()
                .and_then(|c| serde_json::from_str::<AggState>(&c.state).ok())
                .and_then(|s| s.cwd),
        }?;
        let filed = self
            .local
            .projects_path
            .join(sanitize_dir_name(&cwd))
            .join(format!("{uuid}.jsonl"));
        std::fs::symlink_metadata(&filed)
            .is_ok_and(|m| m.is_file())
            .then_some(cwd)
    }

    /// Follows a conversation's transcript, or awaits it (`pending`, its project folder watched) while it is not there yet.
    pub(crate) fn ensure_tail(
        &mut self,
        session_id: &str,
        uuid: &str,
        cwd: Option<&str>,
        state: Option<AggState>,
    ) {
        if self.local.tails.contains_key(uuid) {
            return;
        }
        let was_pending = self.local.pending.contains_key(uuid);
        // Look up and open the transcript: on a dedicated thread, for at most `FILE_WAIT`. Without a response, the session stays
        // "waiting" and we come back (`retry_at`).
        let (projects, uid) = (self.local.projects_path.clone(), self.local.uid);
        let (searched, wanted, wanted_cwd) =
            (projects.clone(), uuid.to_string(), cwd.map(str::to_string));
        let opened =
            match self
                .guard
                .call(format!("tail:{uuid}"), &projects, FILE_WAIT, move || {
                    find_transcript_in(&searched, &wanted, wanted_cwd.as_deref()).and_then(|path| {
                        open_regular_owned(&path, uid).ok().map(|file| (path, file))
                    })
                }) {
                Ok(found) => found,
                Err(_) => {
                    self.local.retry_at = now_ms() + CLAUDE_RETRY_MS;
                    None
                }
            };
        match opened {
            Some((path, file)) => {
                let pending = self.local.pending.remove(uuid);
                let state = state.or_else(|| pending.and_then(|p| p.state));
                let cursor_exists = matches!(self.store.cursor_get(uuid), Ok(Some(_)));
                self.attach_tail(
                    uuid.to_string(),
                    session_id,
                    uuid,
                    None,
                    path,
                    file,
                    state,
                    was_pending && !cursor_exists,
                );
            }
            None => {
                if !was_pending {
                    if let Some(cwd) = cwd {
                        let dir = self.local.projects_path.join(sanitize_dir_name(cwd));
                        self.watch_project_dir(&dir);
                    }
                    self.local.pending.insert(
                        uuid.to_string(),
                        Pending {
                            session_id: session_id.to_string(),
                            cwd: cwd.map(str::to_string),
                            state,
                        },
                    );
                }
            }
        }
    }

    /// Watches a project folder (opened on a dedicated thread): what is awaited there, a transcript or a `subagents/` folder,
    /// shows up in it.
    fn watch_project_dir(&mut self, dir: &Path) {
        if self.local.project_dirs.contains_key(dir) {
            return;
        }
        let opened = dir.to_path_buf();
        let Ok(Some(file)) = self.guard.call(
            format!("watchdir:{}", dir.display()),
            dir,
            FILE_WAIT,
            move || open_dir(&opened).ok(),
        ) else {
            return;
        };
        self.register_project_dir(dir, file);
    }

    pub(super) fn register_project_dir(&mut self, dir: &Path, file: File) {
        if self.local.project_dirs.contains_key(dir) {
            return;
        }
        let token = self.local.new_token(Target::ProjectDir);
        if self.watcher.watch_file(file.as_raw_fd(), token).is_ok() {
            self.local.project_dirs.insert(dir.to_path_buf(), file);
        } else {
            self.local.targets.remove(&token);
        }
    }

    /// Looks again for the transcripts that are awaited.
    pub(super) fn check_pending(&mut self) {
        let waiting: Vec<(String, String, Option<String>)> = self
            .local
            .pending
            .iter()
            .map(|(uuid, p)| (uuid.clone(), p.session_id.clone(), p.cwd.clone()))
            .collect();
        for (uuid, session, cwd) in waiting {
            if let Some(cwd) = &cwd {
                let dir = self.local.projects_path.join(sanitize_dir_name(cwd));
                self.watch_project_dir(&dir);
            }
            self.ensure_tail(&session, &uuid, cwd.as_deref(), None);
        }
    }

    /// Follows an opened transcript from its stored cursor (or from the start, with `state`), and reads a first slice.
    /// `new_file`: a transcript that appeared while awaited, live from its first line.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn attach_tail(
        &mut self,
        key: String,
        session_id: &str,
        uuid: &str,
        subagent: Option<String>,
        path: PathBuf,
        file: File,
        state: Option<AggState>,
        new_file: bool,
    ) {
        let cursor = self.store.cursor_get(&key).ok().flatten();
        let (offset, identity, agg_state) = match cursor {
            Some(c) => (
                c.offset,
                Some((c.dev, c.ino)),
                serde_json::from_str::<AggState>(&c.state).unwrap_or_default(),
            ),
            None => (0, None, state.unwrap_or_default()),
        };
        let project_root = self
            .sessions
            .get(session_id)
            .and_then(|e| e.session.project_id.as_ref())
            .and_then(|p| self.projects.get(p))
            .and_then(|p| p.root.clone());
        let cfg = AggConfig {
            session_id: session_id.to_string(),
            provider_session: uuid.to_string(),
            subagent_id: subagent.clone(),
            project_root,
            home: self.o.home.clone(),
            keep_content: !self.o.count_only,
        };
        let token = self.local.new_token(Target::Transcript(key.clone()));
        if self.watcher.watch_file(file.as_raw_fd(), token).is_err() {
            self.local.targets.remove(&token);
            return;
        }
        self.local.tails.insert(
            key.clone(),
            Tail {
                key: key.clone(),
                session_id: session_id.to_string(),
                uuid: uuid.to_string(),
                subagent,
                file,
                path,
                reader: TailReader::resume(offset, identity),
                agg: Aggregator::new(cfg, agg_state),
                token,
                live: new_file,
                seen_size: offset,
                counted_read: 0,
            },
        );
        self.stats.files_watched = self.local.tails.len() as u64;
        self.pump_tail(&key, SLICE_BYTES);
    }

    /// The transcript's file is gone or was replaced: the file now at its path is followed instead; with none, the session's
    /// transcript is awaited again, and a subagent's forgotten.
    pub(super) fn reopen_tail(&mut self, key: &str) {
        let Some(tail) = self.local.tails.get(key) else {
            return;
        };
        let path = tail.path.clone();
        let old_token = tail.token;
        let Ok(file) = open_regular_owned(&path, self.local.uid) else {
            // File gone: we keep the cursor, and the folder will warn if it returns. It will restart from zero: another inode.
            let Some(tail) = self.local.tails.remove(key) else {
                return;
            };
            self.local.targets.remove(&tail.token);
            self.stats.files_watched = self.local.tails.len() as u64;
            if tail.subagent.is_none() {
                if let Some(dir) = path.parent() {
                    self.watch_project_dir(dir);
                }
                let cwd = self
                    .sessions
                    .get(&tail.session_id)
                    .and_then(|e| e.cwd.clone());
                self.local.pending.insert(
                    tail.uuid.clone(),
                    Pending {
                        session_id: tail.session_id,
                        cwd,
                        state: None,
                    },
                );
            } else {
                self.local.known_subagents.remove(key);
            }
            return;
        };
        let token = self.local.new_token(Target::Transcript(key.to_string()));
        if self.watcher.watch_file(file.as_raw_fd(), token).is_err() {
            self.local.targets.remove(&token);
            return;
        }
        self.local.targets.remove(&old_token);
        if let Some(tail) = self.local.tails.get_mut(key) {
            tail.file = file;
            tail.token = token;
        }
    }
}

/// Folder name that Claude Code derives from a path: everything that is not alphanumeric becomes `-`.
fn sanitize_dir_name(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Path rebuilt from the root and a strict UUID. On a dedicated thread when the disk may respond slowly.
pub(super) fn find_transcript_in(
    projects: &Path,
    uuid: &str,
    cwd: Option<&str>,
) -> Option<PathBuf> {
    if !is_strict_uuid(uuid) {
        return None;
    }
    let file = format!("{uuid}.jsonl");
    if let Some(cwd) = cwd {
        let direct = projects.join(sanitize_dir_name(cwd)).join(&file);
        if std::fs::symlink_metadata(&direct).is_ok() {
            return Some(direct);
        }
    }
    // The session's folder may have changed name: we look at each project, without opening anything.
    for entry in std::fs::read_dir(projects).ok()?.flatten() {
        let candidate = entry.path().join(&file);
        if std::fs::symlink_metadata(&candidate).is_ok() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_name_matches_what_claude_derives() {
        assert_eq!(
            sanitize_dir_name("/Users/example/projets/demo"),
            "-Users-example-projets-demo"
        );
        assert_eq!(sanitize_dir_name("/a/b.c_d e"), "-a-b-c-d-e");
    }
}
