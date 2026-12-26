//! Managed configuration/instruction writes. Only native gesture completion calls `apply`.
//! File names are selected by the engine; every directory is opened with O_NOFOLLOW, using directory descriptors.
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::Engine;
use crate::gestures::GestureCtx;
use crate::requests::{bad_request, not_available, not_found, Res};
use crate::util::now_ms;
use serde::{Deserialize, Serialize};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;
use std::ffi::CString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

pub const MAX_BYTES: usize = 128 * 1024;
/// `~/.claude.json` is Claude Code's own state file and grows with use: a larger, still bounded, limit so it can be toggled.
const STATE_MAX_BYTES: usize = 1024 * 1024;
/// A Codex profile holds at most the notes' budget, each character escaped into two bytes at most (once cleaned, notes hold no
/// control character but the tab), and its two lines of TOML.
const PROFILE_MAX_BYTES: usize = 2 * shelltown_core::knowledge::MAX_TOTAL_BYTES + 1024;
const VERSIONS: usize = 8;
fn is_backup_id(s: &str) -> bool {
    s.len() == 24
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn refused() -> io::Error {
    io::Error::other("managed file refused")
}
fn name(s: &std::ffi::OsStr) -> io::Result<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(s.as_bytes()).map_err(|_| refused())
}
fn child(dir: &File, n: &std::ffi::OsStr, flags: i32, mode: u32) -> io::Result<File> {
    let n = name(n)?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            n.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            mode,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}
/// Walk from the filesystem root, never through a symbolic link, including ancestor directories.
fn directory(path: &Path, create: bool) -> io::Result<File> {
    if !path.is_absolute() {
        return Err(refused());
    }
    let mut dir = shelltown_core::safeio::open_dir(Path::new("/"))?;
    for c in path.components() {
        let Component::Normal(n) = c else {
            if c == Component::RootDir {
                continue;
            }
            return Err(refused());
        };
        match child(&dir, n, libc::O_RDONLY | libc::O_DIRECTORY, 0) {
            Ok(f) => dir = f,
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                let cn = name(n)?;
                let rc = unsafe { libc::mkdirat(dir.as_raw_fd(), cn.as_ptr(), 0o700) };
                if rc != 0 && io::Error::last_os_error().kind() != io::ErrorKind::AlreadyExists {
                    return Err(io::Error::last_os_error());
                }
                dir = child(&dir, n, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(dir)
}
fn unlink(dir: &File, n: &str) -> io::Result<()> {
    let n = CString::new(n).map_err(|_| refused())?;
    if unsafe { libc::unlinkat(dir.as_raw_fd(), n.as_ptr(), 0) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
fn read_at(dir: &File, n: &std::ffi::OsStr, cap: usize) -> io::Result<(String, std::fs::Metadata)> {
    let f = child(dir, n, libc::O_RDONLY, 0)?;
    let m = f.metadata()?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != unsafe { libc::geteuid() }
        || m.len() > cap as u64
    {
        return Err(refused());
    }
    let mut bytes = Vec::new();
    (&f).take(cap as u64 + 1).read_to_end(&mut bytes)?;
    let end = f.metadata()?;
    if m.len() != end.len()
        || m.mtime() != end.mtime()
        || m.mtime_nsec() != end.mtime_nsec()
        || m.mode() != end.mode()
        || end.nlink() != 1
        || end.uid() != m.uid()
    {
        return Err(refused());
    }
    if bytes.len() > cap {
        return Err(refused());
    }
    Ok((String::from_utf8(bytes).map_err(|_| refused())?, m))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub text: Option<String>,
    stamp: Option<(u64, u64, i64, i64, u32)>,
}
impl Snapshot {
    pub fn digest(&self) -> String {
        sha256_hex(&serde_json::to_vec(&(&self.text, &self.stamp)).unwrap_or_default())
    }
}
#[derive(Debug, Clone)]
pub struct Location {
    pub root: PathBuf,
    pub rel: PathBuf,
    limit: usize,
}
impl Location {
    /// A file of at most [`MAX_BYTES`].
    pub fn new(root: PathBuf, rel: PathBuf) -> Location {
        Location {
            root,
            rel,
            limit: MAX_BYTES,
        }
    }
    /// Largest file this location may read or write.
    pub fn limit(&self) -> usize {
        self.limit
    }
    fn path(&self) -> io::Result<PathBuf> {
        if self
            .rel
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
            || self.rel.as_os_str().is_empty()
        {
            return Err(refused());
        }
        Ok(self.root.join(&self.rel))
    }
    pub fn snapshot(&self) -> io::Result<Snapshot> {
        let path = self.path()?;
        let r = directory(path.parent().ok_or_else(refused)?, false)
            .and_then(|dir| read_at(&dir, path.file_name().ok_or_else(refused)?, self.limit()));
        match r {
            Ok((text, m)) => Ok(Snapshot {
                text: Some(text),
                stamp: Some((m.dev(), m.ino(), m.mtime(), m.mtime_nsec(), m.mode())),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Snapshot {
                text: None,
                stamp: None,
            }),
            Err(e) => Err(e),
        }
    }
    fn key(&self) -> io::Result<String> {
        Ok(sha256_hex(self.path()?.as_os_str().as_encoded_bytes()))
    }
}

/// A valid unified diff, deliberately with full context replaced so every changed byte is reviewable.
/// Empty files, file creation/deletion and a missing final newline have distinct representations.
pub fn unified(before: Option<&str>, after: Option<&str>) -> String {
    const CONTEXT: usize = 3;
    if before == after {
        return String::new();
    }
    let mut out = format!(
        "--- {}\n+++ {}\n",
        if before.is_some() {
            "a/file"
        } else {
            "/dev/null"
        },
        if after.is_some() {
            "b/file"
        } else {
            "/dev/null"
        }
    );
    let old: Vec<&str> = before.unwrap_or("").split_inclusive('\n').collect();
    let new: Vec<&str> = after.unwrap_or("").split_inclusive('\n').collect();
    // One hunk: the common head and tail are not repeated, three lines of context on each side. A file created, deleted or
    // emptied is shown whole.
    let (head, tail) = if old.is_empty() || new.is_empty() {
        (0, 0)
    } else {
        let max = old.len().min(new.len());
        let head = (0..max).take_while(|&i| old[i] == new[i]).count();
        let tail = (0..max - head)
            .take_while(|&i| old[old.len() - 1 - i] == new[new.len() - 1 - i])
            .count();
        (head, tail)
    };
    let start = head.saturating_sub(CONTEXT);
    let end_old = old.len() - tail + tail.min(CONTEXT);
    let end_new = new.len() - tail + tail.min(CONTEXT);
    let (a, b) = (end_old - start, end_new - start);
    out.push_str(&format!(
        "@@ -{},{} +{},{} @@\n",
        if a > 0 { start + 1 } else { 0 },
        a,
        if b > 0 { start + 1 } else { 0 },
        b
    ));
    let mut line = |prefix: char, text: &str| {
        out.push(prefix);
        out.push_str(text);
        if !text.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    };
    for text in &old[start..head] {
        line(' ', text);
    }
    for text in &old[head..old.len() - tail] {
        line('-', text);
    }
    for text in &new[head..new.len() - tail] {
        line('+', text);
    }
    for text in &old[old.len() - tail..end_old] {
        line(' ', text);
    }
    out
}

#[derive(Debug, Clone)]
pub struct Change {
    pub location: Location,
    pub before: Snapshot,
    pub after: Option<String>,
    pub target: ManagedTarget,
    pub project: Option<String>,
    /// A store entry (key, value) to set once this exact change is written: what Shelltown must remember about the file it wrote
    /// (the notes version a Codex profile holds). Set by the engine only.
    pub remember: Option<(String, String)>,
}
#[derive(Serialize, Deserialize)]
struct Backup {
    at: u64,
    text: Option<String>,
    mode: u32,
}
fn backup_dir(data: &Path, loc: &Location, create: bool) -> io::Result<(File, PathBuf)> {
    let path = data.join("managed").join(loc.key()?);
    let dir = directory(&path, create)?;
    let m = dir.metadata()?;
    if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
        return Err(refused());
    }
    Ok((dir, path))
}
fn backup_names(dir: &File) -> io::Result<Vec<String>> {
    struct ReadDir(*mut libc::DIR);
    impl Drop for ReadDir {
        fn drop(&mut self) {
            unsafe { libc::closedir(self.0) };
        }
    }
    let fd = dir.try_clone()?.into_raw_fd();
    let ptr = unsafe { libc::fdopendir(fd) };
    if ptr.is_null() {
        unsafe { libc::close(fd) };
        return Err(io::Error::last_os_error());
    }
    let reader = ReadDir(ptr);
    let mut names = Vec::new();
    for _ in 0..1000 {
        let ent = unsafe { libc::readdir(reader.0) };
        if ent.is_null() {
            return Ok(names);
        }
        let n = unsafe { std::ffi::CStr::from_ptr((*ent).d_name.as_ptr()) }.to_string_lossy();
        if is_backup_id(&n) {
            names.push(n.into_owned());
        }
    }
    Err(refused())
}
fn history(data: &Path, loc: &Location) -> io::Result<Vec<ManagedBackup>> {
    let (dir, _path) = match backup_dir(data, loc, false) {
        Ok(x) => x,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut v = Vec::new();
    for id in backup_names(&dir)? {
        let (s, _) = read_at(&dir, id.as_ref(), loc.limit() * 7)?;
        let b: Backup = serde_json::from_str(&s).map_err(|_| refused())?;
        v.push(ManagedBackup { id, at: b.at });
    }
    v.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
    Ok(v)
}
fn save_backup(data: &Path, c: &Change) -> io::Result<()> {
    let (dir, _) = backup_dir(data, &c.location, true)?;
    let b = Backup {
        at: now_ms(),
        text: c.before.text.clone(),
        mode: c.before.stamp.map_or(0o600, |s| s.4 & 0o777),
    };
    let id = random_hex(12);
    let mut f = child(
        &dir,
        id.as_ref(),
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        0o600,
    )?;
    f.write_all(&serde_json::to_vec(&b)?)?;
    f.sync_all()?;
    for b in history(data, &c.location)?.into_iter().skip(VERSIONS) {
        unlink(&dir, &b.id)?;
    }
    Ok(())
}
#[derive(Debug)]
pub enum ApplyError {
    Conflict,
    Io,
}
/// Only call after the native surface confirmed this immutable Change. Always rechecks byte content and file identity.
pub fn apply(data: &Path, c: &Change) -> Result<(), ApplyError> {
    let run = || -> io::Result<bool> {
        if c.location.snapshot()? != c.before {
            return Ok(false);
        }
        let path = c.location.path()?;
        let dir = directory(path.parent().ok_or_else(refused)?, true)?;
        let tmp = format!(".shelltown-{}", random_hex(24));
        let mut f = child(
            &dir,
            tmp.as_ref(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )?;
        let result = (|| -> io::Result<bool> {
            if let Some(after) = &c.after {
                f.write_all(after.as_bytes())?;
            }
            f.set_permissions(std::fs::Permissions::from_mode(
                c.before.stamp.map_or(0o600, |s| s.4 & 0o777),
            ))?;
            f.sync_all()?;
            if c.location.snapshot()? != c.before {
                return Ok(false);
            }
            let current = directory(path.parent().ok_or_else(refused)?, false)?.metadata()?;
            let pinned = dir.metadata()?;
            if current.dev() != pinned.dev() || current.ino() != pinned.ino() {
                return Err(refused());
            }
            let dst = name(path.file_name().ok_or_else(refused)?)?;
            // Only now that the conflict check has passed: a refused write leaves no backup behind.
            save_backup(data, c)?;
            if c.after.is_some() {
                let src = CString::new(tmp.as_str()).map_err(|_| refused())?;
                if unsafe {
                    libc::renameat(dir.as_raw_fd(), src.as_ptr(), dir.as_raw_fd(), dst.as_ptr())
                } != 0
                {
                    return Err(io::Error::last_os_error());
                }
            } else if c.before.text.is_some()
                && unsafe { libc::unlinkat(dir.as_raw_fd(), dst.as_ptr(), 0) } != 0
            {
                return Err(io::Error::last_os_error());
            }
            // Some macOS filesystems reject fsync on directories; the file itself was synced before rename.
            let _ = dir.sync_all();
            Ok(true)
        })();
        let _ = unlink(&dir, &tmp);
        result
    };
    match run() {
        Ok(true) => Ok(()),
        Ok(false) => Err(ApplyError::Conflict),
        Err(_) => Err(ApplyError::Io),
    }
}

pub fn instructions(target: ManagedTarget) -> bool {
    matches!(
        target,
        ManagedTarget::ClaudeUserInstructions
            | ManagedTarget::CodexUserInstructions
            | ManagedTarget::ClaudeProjectInstructions
            | ManagedTarget::CodexProjectInstructions
    )
}
impl Engine {
    pub(crate) fn managed_location(
        &mut self,
        target: ManagedTarget,
        project: Option<&str>,
    ) -> Res<Location> {
        use ManagedTarget::*;
        if target == ClaudeUserState && project.is_some() {
            self.managed_location(ClaudeProjectInstructions, project)?;
        }
        let (root, rel) = match target {
            ClaudeProjectInstructions
            | CodexProjectInstructions
            | ClaudeProjectSettings
            | ClaudeLocalSettings
            | CodexProjectConfig => {
                let id = project.ok_or_else(bad_request)?;
                let e = self.projects.get(id).ok_or_else(not_found)?;
                if e.demo {
                    return Err(not_available());
                }
                let root = PathBuf::from(e.root.as_ref().ok_or_else(not_found)?);
                // Synchronous, bounded revalidation. refresh_repo_config alone queues a read and is not a write authorization.
                let read = root.clone();
                let current = self
                    .guard
                    .call(
                        format!("managed-trust:{id}"),
                        &root,
                        crate::gestures::SCAN_WAIT,
                        move || {
                            directory(&read, false).ok()?;
                            Some(crate::repo_scan::scan(&read).fingerprint)
                        },
                    )
                    .ok()
                    .flatten()
                    .ok_or_else(not_available)?;
                let sealed = self
                    .store
                    .meta(&crate::repo_trust::trust_record(id))
                    .ok()
                    .flatten()
                    .ok_or_else(not_available)?;
                let key = self.sealing_key().ok_or_else(not_available)?;
                if crate::repo_trust::trust_unseal(Some(&key), id, &sealed).as_deref()
                    != Some(&current)
                {
                    return Err(not_available());
                }
                let rel = match target {
                    ClaudeProjectInstructions => "CLAUDE.md",
                    CodexProjectInstructions => "AGENTS.md",
                    ClaudeProjectSettings => ".claude/settings.json",
                    ClaudeLocalSettings => ".claude/settings.local.json",
                    _ => ".codex/config.toml",
                };
                (root, PathBuf::from(rel))
            }
            ClaudeUserInstructions | ClaudeUserSettings => (
                self.o.claude_home.clone(),
                PathBuf::from(if target == ClaudeUserInstructions {
                    "CLAUDE.md"
                } else {
                    "settings.json"
                }),
            ),
            ClaudeUserState if self.o.set_config_dir => {
                (self.o.claude_home.clone(), PathBuf::from(".claude.json"))
            }
            ClaudeUserState => (PathBuf::from(&self.o.home), PathBuf::from(".claude.json")),
            CodexUserInstructions | CodexUserConfig => (
                PathBuf::from(&self.o.home).join(".codex"),
                PathBuf::from(if target == CodexUserInstructions {
                    "AGENTS.md"
                } else {
                    "config.toml"
                }),
            ),
            // The person's own file, written from their notes only: no repository is read, so no approval is needed. The name
            // comes from the project identifier alone. Codex reads `$CODEX_HOME`, which sessions never receive (`envvars`): the
            // home folder's `.codex`.
            CodexProjectProfile => {
                let id = project.ok_or_else(bad_request)?;
                let e = self.projects.get(id).ok_or_else(not_found)?;
                if e.demo || e.project.kind == ProjectKind::Virtual {
                    return Err(not_available());
                }
                let name =
                    shelltown_core::knowledge::codex_profile_name(id).ok_or_else(not_available)?;
                (
                    PathBuf::from(&self.o.home).join(".codex"),
                    PathBuf::from(format!("{name}.config.toml")),
                )
            }
        };
        let limit = match target {
            ClaudeUserState => STATE_MAX_BYTES,
            CodexProjectProfile => PROFILE_MAX_BYTES,
            _ => MAX_BYTES,
        };
        Ok(Location { root, rel, limit })
    }
    pub(crate) fn managed_gesture(
        &mut self,
        conn: ConnId,
        change: Change,
        conflict: bool,
    ) -> Res<NeedsGesture> {
        if self
            .gest
            .gestures
            .values()
            .filter(|(c, _)| matches!(c, GestureCtx::Managed(_)))
            .count()
            >= 4
        {
            return Err(not_available());
        }
        let field = |key: &str, value: &str| DisplayField {
            path: gt(key, &[]),
            type_: DisplayFieldType::String,
            value: crate::strict::visible(value).0,
            flagged: None,
        };
        let fields = vec![
            field(
                "gx.managed.file",
                &change
                    .location
                    .path()
                    .map_err(|_| not_available())?
                    .to_string_lossy(),
            ),
            field(
                "gx.managed.scope",
                &gt(
                    if change.project.is_some() {
                        "gx.managed.project"
                    } else {
                        "gx.managed.user"
                    },
                    &[],
                ),
            ),
            field("gx.managed.before", &change.before.digest()),
            field(
                "gx.managed.after",
                &sha256_hex(&serde_json::to_vec(&change.after).map_err(|_| not_available())?),
            ),
            field(
                "gx.managed.diff",
                &unified(change.before.text.as_deref(), change.after.as_deref()),
            ),
        ];
        let project = change.project.clone();
        self.start_gesture(
            conn,
            GestureKind::ManagedWrite,
            &gt("gx.managed.title", &[]),
            &gt(
                if conflict {
                    "gx.managed.conflict"
                } else {
                    "gx.managed.body"
                },
                &[],
            ),
            fields,
            false,
            GestureCtx::Managed(Box::new(change)),
            project,
        )
    }
    pub(crate) fn finish_managed(&mut self, mut c: Change) -> bool {
        // Approval may have been revoked, or the project root replaced, while the sheet was open.
        let Ok(loc) = self.managed_location(c.target, c.project.as_deref()) else {
            return false;
        };
        if loc.root != c.location.root || loc.rel != c.location.rel {
            return false;
        }
        match apply(&self.o.data_dir, &c) {
            Ok(()) => {
                self.reseal_repo_trust(&c);
                if let Some((key, value)) = &c.remember {
                    if let Err(e) = self.store.set_meta(key, value) {
                        crate::util::log("managed.remember", &e.to_string());
                    }
                }
                true
            }
            Err(ApplyError::Conflict) => {
                if let Ok(now) = c.location.snapshot() {
                    c.before = now;
                    // Never reuse the previous confirmation. A new single-use gesture shows the new exact diff.
                    let conn = self.conns.keys().next().copied().unwrap_or(0);
                    let _ = self.managed_gesture(conn, c, true);
                }
                false
            }
            Err(ApplyError::Io) => false,
        }
    }
    /// The repository fingerprint covers `.claude/settings*.json` and `CLAUDE.md`. A write of one of them that the person just
    /// confirmed on the native sheet, over a repository whose approval was valid right before (`managed_location` checked it),
    /// must not revoke that approval: it is sealed again over what is now there. Nothing else is vouched for: an approval that
    /// was missing or already changed was refused before the write.
    fn reseal_repo_trust(&mut self, c: &Change) {
        use ManagedTarget::*;
        let (Some(id), ClaudeProjectSettings | ClaudeLocalSettings | ClaudeProjectInstructions) =
            (c.project.clone(), c.target)
        else {
            return;
        };
        let root = c.location.root.clone();
        let read = root.clone();
        let Ok(Some(current)) = self.guard.call(
            format!("managed-trust:{id}"),
            &root,
            crate::gestures::SCAN_WAIT,
            move || Some(crate::repo_scan::scan(&read).fingerprint),
        ) else {
            return;
        };
        self.put_seal(&crate::repo_trust::trust_record(&id), |key| {
            crate::repo_trust::trust_seal(key, &id, &current)
        });
        self.refresh_repo_config(&id);
    }
    pub(crate) fn h_managed_read(
        &mut self,
        _conn: ConnId,
        p: ManagedReadParams,
    ) -> Res<ManagedReadResult> {
        if !instructions(p.target) {
            return Err(bad_request());
        }
        let before = self
            .managed_location(p.target, p.project_id.as_deref())?
            .snapshot()
            .map_err(|_| not_available())?;
        let text = before.text.clone().unwrap_or_default();
        if !crate::strict::unchanged_outside_notch(&text)
            || shelltown_core::neutralize::mask_secrets(&text).text != text
        {
            return Err(not_available());
        }
        Ok(ManagedReadResult {
            text,
            digest: before.digest(),
        })
    }
    pub(crate) fn h_managed_propose(
        &mut self,
        conn: ConnId,
        p: ManagedProposeParams,
    ) -> Res<NeedsGesture> {
        if !instructions(p.target) || p.text.len() > MAX_BYTES {
            return Err(bad_request());
        }
        let location = self.managed_location(p.target, p.project_id.as_deref())?;
        let before = location.snapshot().map_err(|_| not_available())?;
        if before.digest() != p.digest {
            return Err(not_available());
        }
        self.managed_gesture(
            conn,
            Change {
                location,
                before,
                after: Some(p.text),
                target: p.target,
                project: p.project_id,
                remember: None,
            },
            false,
        )
    }
    pub(crate) fn h_managed_history(
        &mut self,
        _conn: ConnId,
        p: ManagedHistoryParams,
    ) -> Res<ManagedHistoryResult> {
        let loc = self.managed_location(p.target, p.project_id.as_deref())?;
        let versions = history(&self.o.data_dir, &loc).map_err(|_| not_available())?;
        Ok(ManagedHistoryResult { versions })
    }
    pub(crate) fn h_managed_restore(
        &mut self,
        conn: ConnId,
        p: ManagedRestoreParams,
    ) -> Res<NeedsGesture> {
        // A profile is only ever written from the notes (`knowledge.codexProfile`): an earlier version is not brought back.
        if !is_backup_id(&p.backup_id) || p.target == ManagedTarget::CodexProjectProfile {
            return Err(bad_request());
        }
        let location = self.managed_location(p.target, p.project_id.as_deref())?;
        let (dir, _) = backup_dir(&self.o.data_dir, &location, false).map_err(|_| not_found())?;
        let (text, _) = read_at(&dir, p.backup_id.as_ref(), location.limit() * 7)
            .map_err(|_| not_available())?;
        let backup: Backup = serde_json::from_str(&text).map_err(|_| not_available())?;
        if backup
            .text
            .as_ref()
            .is_some_and(|s| s.len() > location.limit())
        {
            return Err(not_available());
        }
        let before = location.snapshot().map_err(|_| not_available())?;
        self.managed_gesture(
            conn,
            Change {
                location,
                before,
                after: backup.text,
                target: p.target,
                project: p.project_id,
                remember: None,
            },
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;
    use std::os::unix::fs::{symlink, PermissionsExt};
    struct Rig {
        dir: PathBuf,
        data: PathBuf,
        loc: Location,
    }
    impl Rig {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("mt-managed-{}", random_hex(12)));
            std::fs::create_dir_all(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            let data = dir.join("data");
            std::fs::create_dir(&data).unwrap();
            Self {
                loc: Location::new(dir.clone(), "home/settings.json".into()),
                dir,
                data,
            }
        }
        fn change(&self, text: &str) -> Change {
            Change {
                location: self.loc.clone(),
                before: self.loc.snapshot().unwrap(),
                after: Some(text.into()),
                target: ManagedTarget::ClaudeUserSettings,
                project: None,
                remember: None,
            }
        }
    }
    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
    #[test]
    fn diff_is_exact_including_missing_newlines_creation_and_deletion() {
        assert_eq!(unified(Some("a\nb"),Some("c\nd\n")),"--- a/file\n+++ b/file\n@@ -1,2 +1,2 @@\n-a\n-b\n\\ No newline at end of file\n+c\n+d\n");
        assert_eq!(
            unified(None, Some("one\n")),
            "--- /dev/null\n+++ b/file\n@@ -0,0 +1,1 @@\n+one\n"
        );
        assert_eq!(
            unified(Some("one\n"), None),
            "--- a/file\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-one\n"
        );
        assert!(unified(Some(""), Some("")).is_empty());
        // Only the change and three lines around it are shown, and the patch reader still agrees.
        let long = (1..=20).fold(String::new(), |mut s, n| {
            writeln!(s, "line {n}").unwrap();
            s
        });
        let edited = long.replace("line 10\n", "ten\n");
        let d = unified(Some(&long), Some(&edited));
        assert_eq!(
            d,
            "--- a/file\n+++ b/file\n@@ -7,7 +7,7 @@\n line 7\n line 8\n line 9\n-line 10\n+ten\n line 11\n line 12\n line 13\n"
        );
        assert_eq!(
            unified(Some("a\nb\n"), Some("a\nb\nc\n")),
            "--- a/file\n+++ b/file\n@@ -1,2 +1,3 @@\n a\n b\n+c\n"
        );
        // Verify with the system patch reader, independently of the producer, including Unicode and no final newline.
        let r = Rig::new();
        let path = r.dir.join("file");
        std::fs::write(&path, "old\nlast").unwrap();
        let mut child = std::process::Command::new("/usr/bin/patch")
            .args(["-p1", "--batch"])
            .current_dir(&r.dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(unified(Some("old\nlast"), Some("new\n日本語")).as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "new\n日本語");
    }
    #[test]
    fn backup_restore_conflict_identity_and_permissions() {
        let r = Rig::new();
        let c = r.change("one\n");
        apply(&r.data, &c).unwrap();
        let path = r.loc.path().unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let c = r.change("two");
        std::fs::write(&path, "concurrent").unwrap();
        assert!(matches!(apply(&r.data, &c), Err(ApplyError::Conflict)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "concurrent");
        std::fs::write(&path, "one\n").unwrap();
        let c = r.change("two");
        apply(&r.data, &c).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let h = history(&r.data, &r.loc).unwrap();
        let (dir, _) = backup_dir(&r.data, &r.loc, false).unwrap();
        let b = h
            .iter()
            .find_map(|v| {
                let (s, _) = read_at(&dir, v.id.as_ref(), MAX_BYTES * 7).unwrap();
                let b: Backup = serde_json::from_str(&s).unwrap();
                (b.text.as_deref() == Some("one\n")).then_some(b)
            })
            .unwrap();
        let mut restore = r.change("");
        restore.after = b.text;
        apply(&r.data, &restore).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\n");
        let c = r.change("replaced");
        std::fs::rename(&path, r.dir.join("old")).unwrap();
        std::fs::write(&path, "one\n").unwrap();
        assert!(matches!(apply(&r.data, &c), Err(ApplyError::Conflict)));
        for n in 0..15 {
            let c = r.change(&format!("version {n}"));
            apply(&r.data, &c).unwrap();
        }
        assert_eq!(history(&r.data, &r.loc).unwrap().len(), VERSIONS);
    }
    #[test]
    fn symbolic_hard_links_special_files_and_parent_swaps_are_refused() {
        let r = Rig::new();
        std::fs::create_dir_all(r.dir.join("home")).unwrap();
        let path = r.loc.path().unwrap();
        let outside = r.dir.join("outside");
        std::fs::write(&outside, "untouched").unwrap();
        symlink(&outside, &path).unwrap();
        assert!(r.loc.snapshot().is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::hard_link(&outside, &path).unwrap();
        assert!(r.loc.snapshot().is_err());
        std::fs::remove_file(&path).unwrap();
        let c = r.change("wanted");
        std::fs::remove_dir(r.dir.join("home")).unwrap();
        symlink(&r.data, r.dir.join("home")).unwrap();
        assert!(matches!(apply(&r.data, &c), Err(ApplyError::Io)));
        assert!(!r.data.join("settings.json").exists());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "untouched");
        assert!(Location::new(r.dir.clone(), "../outside".into())
            .snapshot()
            .is_err());
    }
}
