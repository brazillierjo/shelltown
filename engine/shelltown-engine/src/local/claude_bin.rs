//! The `claude` binary: where it is (the launcher's option, the path chosen in Settings, the usual install places), and
//! whether it carries the publisher's signature (F25) before Shelltown runs it. A verified file, and a refused one, is known
//! by its identity, read before and after the check (a file swapped during the check gets no verdict), and read again right
//! before each run (a file rewritten in place since its check is not run).
use crate::engine::Engine;
use crate::requests::{ReqError, Res};
use crate::runs::Outcome;
use crate::spawn::run_capture;
use shelltown_core::label::Label;
use shelltown_core::protocol::ErrorCode;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

impl Engine {
    /// Where `claude` is: the launcher's option, the path chosen in Settings, or the first of the usual install places. Resolved
    /// again at every call, never kept: after Claude Code updated itself the new version is the one launched, and a version its
    /// installer removed is never looked for. A path that leads nowhere (or to something that cannot run) is no `claude`:
    /// nothing is created for a CLI that would end at once. Its signature is verified before it runs (`claude_usable`).
    pub(crate) fn resolve_claude(&self) -> Option<PathBuf> {
        if let Some(path) = &self.o.claude_bin {
            return Some(path.clone()).filter(|p| runnable(p));
        }
        // Path chosen in Settings, confirmed by a gesture (issue #29). The signature is still verified.
        if let Some(path) = self.chosen_tool("setup.claudePath") {
            return Some(path);
        }
        let home = &self.o.home;
        [
            format!("{home}/.local/bin/claude"),
            format!("{home}/.claude/local/claude"),
            "/opt/homebrew/bin/claude".to_string(),
            "/usr/local/bin/claude".to_string(),
        ]
        .into_iter()
        .find_map(|candidate| {
            std::fs::canonicalize(candidate)
                .ok()
                .filter(|p| runnable(p))
        })
    }

    /// The `claude` a new launch would run, or the refusal that says it is missing and what to do, before anything is created,
    /// asked or launched. Its signature is checked by `claude_usable`.
    pub(crate) fn claude_ready(&self) -> Res<PathBuf> {
        self.resolve_claude().ok_or_else(|| {
            ReqError::because(
                ErrorCode::AdapterUnavailable,
                Some(Label::new("setup.claude_missing")),
            )
        })
    }

    /// The `claude` a launch may run: found, and carrying the publisher's signature (F25), checked once per file identity and off
    /// the engine loop (`runs.rs`): what is being handled waits for the check, the interface does not. A file that fails it is
    /// never run, and the refusal says why and what to do (an npm install is a script, not the signed program). A check that
    /// gave no verdict (`codesign` timed out, could not start, or the file changed during it) is made again at the next use.
    pub(crate) fn claude_usable(&mut self) -> Res<PathBuf> {
        let path = self.claude_ready()?;
        // What is being handled launches it: the person's login-shell environment it gets is read first (`login_env.rs`).
        self.login_env_ready()?;
        if self.claude_cached(&path) {
            return Ok(path);
        }
        let id = file_id(&path);
        if id.is_some() && self.local.claude_refused == id {
            return Err(claude_unsigned());
        }
        let checked = path.clone();
        let wait = self.signature_wait();
        self.run_for(&signature_key(&path), None, move || {
            signature_of(&checked, wait)
        })?;
        // The run's answer went to the caches (`claude_signature_known`).
        if self.claude_cached(&path) {
            Ok(path)
        } else if id.is_some() && self.local.claude_refused == id {
            Err(claude_unsigned())
        } else {
            // No verdict (no thread was free, the check did not end, or the file changed meanwhile): checked at the next use.
            Err(crate::runs::busy())
        }
    }

    /// Starts the signature check of the `claude` found now, when it has no verdict yet (the agent list waits for it). `again`: a
    /// refusal is checked once more too (Settings was opened: the person may have fixed the install).
    pub(crate) fn claude_signature_check(&mut self, again: bool) {
        let Some(path) = self.resolve_claude() else {
            return;
        };
        let id = file_id(&path);
        if self.claude_cached(&path) || (!again && id.is_some() && self.local.claude_refused == id)
        {
            return;
        }
        let checked = path.clone();
        let wait = self.signature_wait();
        self.start_run(&signature_key(&path), move || signature_of(&checked, wait));
    }

    /// What a signature check found, for the file it checked. No identity (the file changed during the check) or no verdict
    /// (`codesign` did not run to its end): nothing is recorded, the next use checks again.
    pub(crate) fn claude_signature_known(&mut self, id: Option<FileId>, verdict: Option<bool>) {
        let (Some(id), Some(ok)) = (id, verdict) else {
            return;
        };
        if ok {
            if self.local.claude_refused.as_ref() == Some(&id) {
                self.local.claude_refused = None;
            }
            self.local.claude_verified = Some(id);
        } else {
            if self.local.claude_verified.as_ref() == Some(&id) {
                self.local.claude_verified = None;
            }
            self.local.claude_refused = Some(id);
        }
    }

    /// Why the `claude` found cannot be used, for Settings: it failed the signature check.
    pub(crate) fn claude_problem(&self, path: &Path) -> Option<Label> {
        let id = file_id(path);
        (self.o.claude_bin.is_none() && id.is_some() && self.local.claude_refused == id)
            .then(|| Label::new("setup.claude_unsigned"))
    }

    /// The same for `codex`: found again now (an update may have moved it), and still there.
    pub(crate) fn codex_ready(&mut self) -> Res<PathBuf> {
        self.codex.bin = self.codex_resolve();
        self.codex
            .bin
            .clone()
            .filter(|p| runnable(p))
            .ok_or_else(|| {
                ReqError::because(
                    ErrorCode::AdapterUnavailable,
                    Some(Label::new("setup.codex_missing")),
                )
            })
    }

    /// Has the signature of this exact file already been verified? (`--claude-bin`: launcher option, trusted.)
    pub(crate) fn claude_cached(&self, path: &Path) -> bool {
        (self.o.claude_bin.is_some() && self.o.signature_wait_ms == 0)
            || (self.local.claude_verified.is_some() && self.local.claude_verified == file_id(path))
    }

    /// The identity a verified `claude` must still have when it is run off the engine loop (`still_verified`, read again right
    /// before the run). `None`: nothing to compare (the launcher's own binary, trusted).
    pub(crate) fn claude_identity(&self, path: &Path) -> Option<FileId> {
        if self.o.claude_bin.is_some() && self.o.signature_wait_ms == 0 {
            return None;
        }
        self.local
            .claude_verified
            .clone()
            .filter(|id| id.path == path)
    }

    /// The test build's slow "check" of the launcher's binary (`--test-signature-wait-ms`): never in the build people receive.
    fn signature_wait(&self) -> Option<Duration> {
        (self.o.claude_bin.is_some() && self.o.signature_wait_ms > 0)
            .then(|| Duration::from_millis(self.o.signature_wait_ms))
    }
}

/// Right before a run of `claude` off the engine loop: still the very file that was verified (`claude_identity`). A file rewritten
/// in place since its check (same size, its date put back) has another change time: not run.
pub(crate) fn still_verified(path: &Path, expected: Option<&FileId>) -> bool {
    expected.is_none_or(|id| file_id(path).as_ref() == Some(id))
}

/// The refusal of a `claude` that does not carry the publisher's signature: what it is, and what to do.
fn claude_unsigned() -> ReqError {
    ReqError::because(
        ErrorCode::AdapterUnavailable,
        Some(Label::new("setup.claude_unsigned")),
    )
}

/// The run that checks the signature of one file (`runs.rs`).
fn signature_key(path: &Path) -> String {
    format!("codesign:{}", path.display())
}

/// The signature check of `path`, on a guard thread. The file's identity is read before and after: a verdict counts only for a
/// file that did not change during the check. `wait`: the test build's stand-in for the launcher's own binary.
fn signature_of(path: &Path, wait: Option<Duration>) -> Outcome {
    let before = file_id(path);
    let verdict = match wait {
        Some(d) => {
            std::thread::sleep(d);
            Some(true)
        }
        None if before.is_some() => claude_signature(path),
        None => None,
    };
    let after = file_id(path);
    Outcome::Signature {
        id: before.filter(|b| Some(b) == after.as_ref()),
        verdict,
    }
}

/// An ordinary file that can be executed: what a CLI's path must lead to.
pub(crate) fn runnable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
}

/// Identity of a file: what changes when it is replaced or modified. The change time (`ctime`, with its nanoseconds) moves on
/// every write and every change of its dates, and cannot be set back by its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileId {
    pub path: PathBuf,
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

pub(crate) fn file_id(path: &Path) -> Option<FileId> {
    let m = std::fs::metadata(path).ok()?;
    Some(FileId {
        path: path.to_path_buf(),
        dev: m.dev(),
        ino: m.ino(),
        size: m.size(),
        mtime: (m.mtime(), m.mtime_nsec()),
        ctime: (m.ctime(), m.ctime_nsec()),
    })
}

/// Signature requirement of `claude`, read from the installed binary (F25). `Some(true)`: signed by its publisher (exit 0);
/// `Some(false)`: `codesign` ran and refused it (another exit code); `None`: no verdict (it timed out, could not start, or ended
/// on a signal), the next use checks again. Blocking: on a guard thread only.
pub(crate) fn claude_signature(path: &Path) -> Option<bool> {
    let requirement = "-R=identifier \"com.anthropic.claude-code\" and anchor apple generic and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";
    let text = path.to_str()?;
    let env = [("PATH", "/usr/bin:/bin")];
    let out = run_capture(
        Path::new("/usr/bin/codesign"),
        &["-v", requirement, text],
        &env,
        Duration::from_secs(10),
        4096,
    )
    .ok()?;
    if out.timed_out {
        return None;
    }
    out.status.map(|code| code == 0)
}

/// Only a positive verdict: for the callers that run nothing without it.
pub(crate) fn claude_signature_ok(path: &Path) -> bool {
    claude_signature(path) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Security review, finding 1: a verified file rewritten in place, same size, its modification date put back (`utimes`),
    /// is no longer the verified file.
    #[test]
    fn a_file_rewritten_in_place_with_its_date_put_back_is_another_file() {
        let dir =
            std::env::temp_dir().join(format!("mt-fileid-{}", shelltown_core::ids::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude");
        std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        let checked = file_id(&path).unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&path, b"#!/bin/sh\nexit 1\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let now = file_id(&path).unwrap();
        assert_eq!(now.size, checked.size);
        assert_eq!(now.mtime, checked.mtime, "the date was put back");
        assert_ne!(now, checked, "the change time tells it apart");
        assert!(!still_verified(&path, Some(&checked)));
        assert!(still_verified(&path, Some(&now)));
        assert!(still_verified(&path, None), "the launcher's own binary");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Bug review, item 1: a `codesign` that cannot give a verdict refuses nothing; a file swapped during the check gets none.
    #[test]
    fn only_a_real_verdict_on_an_unchanged_file_counts() {
        let missing = Path::new("/nonexistent/claude");
        assert!(matches!(
            signature_of(missing, None),
            Outcome::Signature {
                id: None,
                verdict: None
            }
        ));
        let dir =
            std::env::temp_dir().join(format!("mt-sig-{}", shelltown_core::ids::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("claude");
        std::fs::write(&script, b"#!/bin/sh\nexit 0\n").unwrap();
        // An unsigned script: `codesign` runs and refuses it, a real verdict.
        assert_eq!(claude_signature(&script), Some(false));
        match signature_of(&script, None) {
            Outcome::Signature { id, verdict } => {
                assert!(id.is_some());
                assert_eq!(verdict, Some(false));
            }
            other => panic!("{other:?}"),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
