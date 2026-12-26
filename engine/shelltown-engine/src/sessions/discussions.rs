//! Discussions: conversations that belong to no project, seated in the Hot desks room and run in Shelltown's own folder, where
//! no repository's configuration applies.
use crate::engine::Engine;
use crate::requests::{ReqError, Res};
use shelltown_core::protocol::*;
use shelltown_core::visibility::is_under;
use std::path::PathBuf;

/// Shelltown's own folder for discussions, in its data folder.
const DISCUSSIONS_DIR: &str = "discussions";

/// The store key of the folder of a discussion: after a restart, its resume finds it there.
pub(crate) fn discussion_cwd_key(sid: &str) -> String {
    format!("discussion.cwd.{sid}")
}

impl Engine {
    /// The folder every discussion works in, whatever its agent: owned by Shelltown (mode 0700), empty, with no repository, so no
    /// project configuration applies there. ONE folder for every discussion: an interactive CLI asks whether it trusts a folder
    /// once per folder (Claude Code's default answer is "No, exit"), so a fresh folder per discussion would ask every time. The
    /// path is resolved: the CLIs file what they write under the real path (`/private/var/…` for `/var/…`), where Shelltown looks.
    pub(crate) fn discussion_folder(&self) -> Res<PathBuf> {
        let dir = self.o.data_dir.join(DISCUSSIONS_DIR);
        std::fs::create_dir_all(&dir).map_err(|_| ReqError::new(ErrorCode::Internal))?;
        // A folder of Shelltown's own, never a link that would start a discussion in one of the person's folders.
        if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return Err(ReqError::new(ErrorCode::Internal));
        }
        let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        Ok(std::fs::canonicalize(&dir).unwrap_or(dir))
    }

    /// A folder in Shelltown's own discussions folder: what runs there is a discussion, never a project's conversation. The real
    /// path counts too, unless that folder is a link (then what it points to is someone else's folder).
    pub(crate) fn in_discussion_folder(&self, cwd: &str) -> bool {
        let dir = self.o.data_dir.join(DISCUSSIONS_DIR);
        is_under(cwd, &dir)
            || (std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
                && std::fs::canonicalize(&dir).is_ok_and(|real| is_under(cwd, &real)))
    }
}
