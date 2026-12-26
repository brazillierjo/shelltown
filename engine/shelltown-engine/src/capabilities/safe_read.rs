//! Safe reading, shared with the project knowledge reader: bounded JSON, paths walked with no link (a repository) or confined to
//! allowed folders (the person's own, a plugin's), and sorted, bounded folder listings.
use serde_json::Value;
use shelltown_core::safeio::read_regular;
use std::path::{Path, PathBuf};

/// Entries looked at in one folder.
pub(super) const MAX_DIR_ENTRIES: usize = 400;

/// A JSON file as read: absent, unreadable or not JSON, or its value.
pub(super) enum Json {
    Absent,
    Bad,
    Value(Value),
}

pub(super) fn read_json(path: &Path, max: u64) -> Json {
    match read_regular(path, max) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => Json::Value(v),
            Err(_) => Json::Bad,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Json::Absent,
        Err(_) => Json::Bad,
    }
}

/// `root/a/b/c`, but only if each component is a real folder (no link at any level): used inside a repository, where a link could
/// lead anywhere. With `last_is_file` the last component is the file itself and is left to the caller to open. `None` if one is
/// missing or is a link. Shared with the project knowledge reader.
pub(crate) fn walk_real(root: &Path, parts: &[&str], last_is_file: bool) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        p.push(part);
        if last_is_file && i + 1 == parts.len() {
            break;
        }
        if !std::fs::symlink_metadata(&p).ok()?.is_dir() {
            return None;
        }
    }
    Some(p)
}

/// The real path behind `path` (links resolved), only if it is inside one of `allowed`.
pub(crate) fn contained(path: &Path, allowed: &[PathBuf]) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    allowed
        .iter()
        .filter_map(|a| std::fs::canonicalize(a).ok())
        .any(|a| real.starts_with(&a))
        .then_some(real)
}

/// The real folder behind `path` (links resolved), only if it is inside one of `allowed`.
pub(super) fn contained_dir(path: &Path, allowed: &[PathBuf]) -> Option<PathBuf> {
    contained(path, allowed).filter(|r| r.is_dir())
}

pub(crate) struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_file: bool,
    pub is_link: bool,
}

/// Entries of a folder, sorted, bounded. `None` if it cannot be listed.
pub(crate) fn list(dir: &Path) -> Option<Vec<Entry>> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .take(MAX_DIR_ENTRIES)
        .filter_map(|e| {
            let t = e.file_type().ok()?;
            Some(Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                path: e.path(),
                is_dir: t.is_dir(),
                is_file: t.is_file(),
                is_link: t.is_symlink(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Some(out)
}

/// Whether two paths name the same folder, links resolved (or the same text, when one cannot be resolved).
pub(super) fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}
