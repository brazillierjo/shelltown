//! Images attached in a hosted Claude Code, to a message or pasted on its terminal: each written once, private, in the session's
//! attachments folder, and its path pasted (Claude Code shows it as `[Image #n]`). Apart because it writes files the agent reads.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{bad_request, not_found, ReqError, Res};
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::termio::paste_message;
use shelltown_core::vtscreen::Prompt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

impl Engine {
    /// Images attached to a message for a hosted Claude Code. Each is written once (private, named by its hash) in the session's
    /// attachments folder, and its path is pasted after the text: Claude Code turns a pasted image path into `[Image #n]` and reads
    /// the file (the folder was given to it with `--add-dir`, so it asks nothing). Returns what is pasted (the text the CLI will
    /// record is the caller's own). The path never goes to a client: the transcript's `[Image: source: …]` line is masked (`transcript.rs`).
    /// A file that is not an image is refused (an `@` mention opens a menu that swallows the Enter; Codex takes none from here).
    pub(crate) fn hosted_text_with_images(
        &mut self,
        sid: &str,
        text: &str,
        ids: &[String],
    ) -> Res<String> {
        let paths = self.hosted_stage_images(sid, ids)?.join("\n");
        let body = text.trim_end();
        Ok(if body.is_empty() {
            paths
        } else {
            format!("{body}\n\n{paths}")
        })
    }

    /// Images the person pasted or dropped on the terminal of a hosted Claude Code: written in the session's attachments folder,
    /// their paths pasted into the CLI's input box, with no Enter. Claude Code shows each as `[Image #n]` where the cursor is; the
    /// person adds their words and sends, as in their own terminal. Only while the input box is shown (empty, holding text, or
    /// under a running turn): never at a dialog or a screen the detectors do not recognise.
    pub(crate) fn hosted_attach(
        &mut self,
        conn: ConnId,
        sub: &str,
        ids: &[String],
    ) -> Res<TerminalAttachResult> {
        let sid = match self.terminal.subs.get(sub) {
            Some(s) if s.conn == conn => s.session.clone(),
            _ => return Err(not_found()),
        };
        if ids.is_empty() {
            return Err(bad_request());
        }
        if self.demo_hosted(&sid) {
            return Ok(self.demo_hosted_attach(sub, ids.len()));
        }
        let h = self.hosted.procs.get(&sid).ok_or_else(|| {
            ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.terminal.not_hosted")),
            )
        })?;
        if h.cli != shelltown_core::vtscreen::Cli::Claude {
            return Err(ReqError::because(
                ErrorCode::MediaRefused,
                Some(Label::new("cap.attach.codex_terminal")),
            ));
        }
        if !matches!(h.prompt, Prompt::Idle | Prompt::Typing | Prompt::Busy) {
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.attach.no_prompt")),
            ));
        }
        let paths = self.hosted_stage_images(&sid, ids)?;
        let internal = || ReqError::new(ErrorCode::Internal);
        let bytes = paste_message(&paths.join("\n")).ok_or_else(internal)?;
        self.hosted
            .procs
            .get_mut(&sid)
            .ok_or_else(internal)?
            .write_or_defer(bytes);
        Ok(TerminalAttachResult {
            pasted: paths.len() as u64,
        })
    }

    /// Writes the images a client sent (`media.put`) in the session's attachments folder, each once (private, named by its hash),
    /// and returns their paths, for the engine alone to paste: a path never goes to a client. Only images; everything is checked
    /// before anything is written.
    fn hosted_stage_images(&mut self, sid: &str, ids: &[String]) -> Res<Vec<String>> {
        use std::os::unix::fs::OpenOptionsExt;
        if ids.len() > crate::sessions::MAX_ATTACHMENTS {
            return Err(ReqError::new(ErrorCode::TooLarge));
        }
        let dir = self
            .hosted_attach_dir(sid)
            .ok_or_else(|| ReqError::new(ErrorCode::Internal))?;
        // Everything is checked before anything is written: a refused message leaves no file behind.
        let mut staged: Vec<(&'static str, Vec<u8>, String)> = Vec::new();
        let mut total = 0usize;
        for id in ids {
            // Only media sent by a client (`media.put`, no session): never a medium read from a transcript.
            let row = self
                .store
                .media_get(id)
                .ok()
                .flatten()
                .filter(|r| r.session_id.is_empty())
                .ok_or_else(not_found)?;
            let ext = match row.media.mime.as_str() {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                _ => {
                    return Err(ReqError::because(
                        ErrorCode::MediaRefused,
                        Some(Label::new("cap.attach.images_only")),
                    ))
                }
            };
            let bytes = row.bytes.ok_or_else(not_found)?;
            total += bytes.len();
            if total > crate::sessions::MAX_ATTACHMENT_BYTES {
                return Err(ReqError::new(ErrorCode::TooLarge));
            }
            let hash = shelltown_core::fingerprint::sha256_hex(&bytes);
            staged.push((ext, bytes, hash));
        }
        let mut paths = Vec::new();
        for (ext, bytes, hash) in staged {
            let mut path = dir.join(format!("{}.{ext}", &hash[..16]));
            // The folder is one the agent may write in (`--add-dir`): an entry of that name is reused only if it is a regular
            // file of a single name holding these very bytes. Anything else (a link, another picture) is replaced, never followed.
            if !staged_as(&path, &bytes) {
                if std::fs::remove_file(&path).is_err() && path.symlink_metadata().is_ok() {
                    // What stands there cannot be removed (a folder): the image goes under a name of its own.
                    path = dir.join(format!("{}-{}.{ext}", &hash[..16], random_hex(4)));
                }
                let written = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&path)
                    .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes));
                if written.is_err() {
                    let _ = std::fs::remove_file(&path);
                    return Err(ReqError::new(ErrorCode::Internal));
                }
            }
            paths.push(path.to_string_lossy().into_owned());
        }
        Ok(paths)
    }

    /// Where the images attached to messages of a hosted Claude Code are put, created private (0700): `<data>/hosted/<session>/attachments`.
    /// None when the data folder is not usable (counting mode) or the folder cannot be made.
    pub(super) fn hosted_attach_dir(&self, sid: &str) -> Option<PathBuf> {
        if self.o.count_only {
            return None;
        }
        let dir = self.o.data_dir.join("hosted").join(sid).join("attachments");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .ok()?;
        Some(dir)
    }
}

/// Is the staged attachment at `path` the engine's own (#86): a regular file with a single name, opened without following a
/// link, that holds exactly `bytes`?
fn staged_as(path: &Path, bytes: &[u8]) -> bool {
    let Ok(file) = shelltown_core::safeio::open_regular_single(path) else {
        return false;
    };
    let mut held = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(file, bytes.len() as u64 + 1),
        &mut held,
    )
    .is_ok()
        && held == bytes
}

/// At start: no process survives the engine, so no folder of images attached in a terminal is still needed.
pub(crate) fn prune_attachment_dirs(data_dir: &Path) {
    let Ok(rd) = std::fs::read_dir(data_dir.join("hosted")) else {
        return;
    };
    for e in rd.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}
