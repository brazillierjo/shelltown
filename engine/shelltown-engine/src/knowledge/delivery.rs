//! Giving the project's notes to a new or resumed session: Claude Code reads them from a context file in Shelltown's own data
//! folder (`--append-system-prompt-file`), Codex from its profile; the version each session received is kept with it.
use super::Delivered;
use crate::engine::Engine;
use shelltown_core::ids::random_hex;
use shelltown_core::knowledge::{plan, Agent};
use shelltown_core::protocol::KnowledgeCodexProfileState;
use std::path::{Path, PathBuf};

/// Context files older than this are removed when a new one is written, and at start.
const CONTEXT_FILE_TTL_MS: u64 = 14 * 24 * 3600 * 1000;
/// Context files looked at when cleaning.
const MAX_CONTEXT_FILES: usize = 400;

impl Engine {
    /// What a session of `agent` in this project receives when it starts or is resumed, or `None` when nothing is sent (no notes,
    /// a discussion, the demo). For Claude Code the text is in a file of Shelltown's own data folder (0700 folder, 0600 file, named
    /// after its content) that `claude` reads with `--append-system-prompt-file`: written once per version, never an argument. A
    /// failure to write is logged and the session starts without. The three launch sites use this, then [`Self::knowledge_delivered`]
    /// (or [`Self::knowledge_discard`] when the launch failed).
    pub(crate) fn knowledge_deliver(
        &mut self,
        project_id: Option<&str>,
        agent: Agent,
    ) -> Option<Delivered> {
        let id = project_id?;
        if self.projects.get(id).is_none_or(|e| e.demo) {
            return None;
        }
        let doc = self.knowledge_doc(id, false);
        if agent == Agent::Codex {
            // Codex reads its profile itself: named while it gives something, never while it is off or changed.
            let now = self.codex_profile_now(id, false, &doc).ok()?;
            let gives = matches!(
                now.state,
                KnowledgeCodexProfileState::Current | KnowledgeCodexProfileState::Older
            ) && !now.gives.text.is_empty();
            return gives.then_some(Delivered {
                rev: now.gives.rev,
                file: None,
                profile: Some(now.name),
            });
        }
        let text = plan(&doc.items, agent).text;
        if text.is_empty() {
            return None;
        }
        let file = match self.knowledge.context.get(id) {
            Some((rev, path)) if *rev == doc.rev && path.is_file() => Some((path.clone(), false)),
            _ => match write_context_file(&self.o.data_dir, &text) {
                Ok(f) => {
                    self.knowledge
                        .context
                        .insert(id.to_string(), (doc.rev, f.0.clone()));
                    Some(f)
                }
                Err(e) => {
                    crate::util::log("knowledge.context_file", &e.to_string());
                    return None;
                }
            },
        };
        Some(Delivered {
            rev: doc.rev,
            file,
            profile: None,
        })
    }

    pub(crate) fn knowledge_choice(&mut self, sid: &str, include: Option<bool>) {
        if include == Some(false) {
            let _ = self
                .store
                .set_meta(&format!("knowledge_opt_out:{sid}"), "true");
        }
    }

    pub(crate) fn knowledge_opted_out(&self, sid: &str) -> bool {
        self.store
            .meta(&format!("knowledge_opt_out:{sid}"))
            .ok()
            .flatten()
            .as_deref()
            == Some("true")
    }

    pub(crate) fn knowledge_for_session(&mut self, sid: &str, agent: Agent) -> Option<Delivered> {
        if self.knowledge_opted_out(sid) {
            return None;
        }
        let project = self.sessions.get(sid)?.session.project_id.clone();
        self.knowledge_deliver(project.as_deref(), agent)
    }

    /// The project's notes for `agent` as text (the demo's included), or `None` when there are none: what a handover note can carry.
    pub(crate) fn knowledge_text_for(&mut self, project_id: &str, agent: Agent) -> Option<String> {
        let demo = self.projects.get(project_id)?.demo;
        let doc = self.knowledge_doc(project_id, demo);
        let text = plan(&doc.items, agent).text;
        (!text.is_empty()).then_some(text)
    }

    /// Remembers, with the session, which version it received (`None`: it receives none now). Call once the session is saved.
    pub(crate) fn knowledge_delivered(&mut self, session_id: &str, d: Option<&Delivered>) {
        if let Err(e) = self
            .store
            .set_session_knowledge(session_id, d.map(|d| d.rev))
        {
            crate::util::log("knowledge.delivered", &e.to_string());
        }
    }

    /// The launch failed: a context file this launch created is not left behind.
    pub(crate) fn knowledge_discard(&mut self, d: Option<Delivered>) {
        if let Some((path, true)) = d.and_then(|d| d.file) {
            let _ = std::fs::remove_file(&path);
            self.knowledge.context.retain(|_, (_, p)| *p != path);
        }
    }
}

/// Writes `text` to `<data>/knowledge/<digest>.md` unless that file is already there, and returns its path and whether it was created.
/// The file is named after its content: the same text is the same file, so concurrent sessions never overwrite each other. Old files
/// are removed only when a new one is created.
fn write_context_file(data_dir: &Path, text: &str) -> std::io::Result<(PathBuf, bool)> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = data_dir.join("knowledge");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let digest = shelltown_core::fingerprint::sha256_hex(text.as_bytes());
    let path = dir.join(format!("{}.md", &digest[..24]));
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == text.len() as u64) {
        return Ok((path, false));
    }
    let tmp = dir.join(format!(".{}.{}.tmp", &digest[..24], random_hex(6)));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, &path)?;
    prune_context_files(data_dir, &path);
    Ok((path, true))
}

/// Removes the context files nobody used for two weeks (never `keep`). Called when a new file is created and when the engine starts.
pub(crate) fn prune_context_files(data_dir: &Path, keep: &Path) {
    let now = std::time::SystemTime::now();
    let Ok(read) = std::fs::read_dir(data_dir.join("knowledge")) else {
        return;
    };
    for e in read.flatten().take(MAX_CONTEXT_FILES) {
        let path = e.path();
        let old = path != keep
            && e.metadata()
                .ok()
                .filter(std::fs::Metadata::is_file)
                .and_then(|m| m.modified().ok())
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age.as_millis() as u64 > CONTEXT_FILE_TTL_MS);
        if old {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mt-know-{name}-{}-{}",
            std::process::id(),
            random_hex(6)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn context_file_is_private_named_after_its_content_written_once_and_pruned_when_a_new_one_is_made(
    ) {
        use std::os::unix::fs::PermissionsExt;
        let base = temp("ctxfile");
        let (a, created) = write_context_file(&base, "hello").unwrap();
        assert!(created);
        let (again, created_again) = write_context_file(&base, "hello").unwrap();
        assert_eq!(
            (a.clone(), created_again),
            (again, false),
            "the same text is the same file, not written again"
        );
        assert_eq!(fs::read_to_string(&a).unwrap(), "hello");
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(base.join("knowledge"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert!(a.is_absolute());
        // An old file stays while nothing new is created, and goes when one is (or when the engine starts).
        let old = base.join("knowledge/old.md");
        fs::write(&old, "old").unwrap();
        fs::File::open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(30 * 24 * 3600))
            .unwrap();
        write_context_file(&base, "hello").unwrap();
        assert!(old.exists(), "no cleaning when nothing is created");
        let (other, created_other) = write_context_file(&base, "other").unwrap();
        assert!(created_other && !old.exists() && a.exists() && other.exists());
        fs::write(&old, "old").unwrap();
        fs::File::open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(30 * 24 * 3600))
            .unwrap();
        prune_context_files(&base, &other);
        assert!(!old.exists());
    }
}
