//! Project detection from `.git` files, never launching `git` (F28).
//!
//! Several worktrees of one repository give the same root, hence the same room. Everything comes from a possibly
//! hostile folder: no link followed, bounded reads, and a `.git` that claims another repository must prove it with the
//! back link that `git worktree add` writes in that repository.
use crate::neutralize::{clip_chars, neutralize_line};
use crate::safeio::read_regular;
use std::path::{Component, Path, PathBuf};

const MAX_GIT_FILE: u64 = 64 * 1024;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectKind {
    Git,
    Folder,
}

/// Detection result. `root` stays on the engine side: it is never sent to a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedProject {
    pub kind: ProjectKind,
    pub root: PathBuf,
    /// Neutralised name, last segment of the root.
    pub name: String,
    /// Last two segments, prefixed with `…/`.
    pub hint: Option<String>,
    pub branch: Option<String>,
    /// Worktree name, without a path.
    pub worktree: Option<String>,
    /// Current folder relative to the worktree root. Never absolute.
    pub workdir: Option<String>,
}

fn segment(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn hint_of(root: &Path) -> Option<String> {
    let mut parts: Vec<String> = root
        .components()
        .rev()
        .take(2)
        .filter_map(|c| match c {
            Component::Normal(s) => Some(neutralize_line(&s.to_string_lossy(), 58)),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    parts.reverse();
    Some(format!("…/{}", parts.join("/")))
}

fn read_head_branch(git_dir: &Path) -> Option<String> {
    let raw = read_regular(&git_dir.join("HEAD"), MAX_GIT_FILE).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let line = text.lines().next()?.trim();
    let name = line.strip_prefix("ref: refs/heads/")?;
    let clean = neutralize_line(name, 200);
    (!clean.is_empty()).then_some(clean)
}

/// Normalises without touching the disk: removes `.` and resolves `..` by hand.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// What a `.git` file says: an administration folder.
fn read_gitfile(git_file: &Path, dir: &Path) -> Option<PathBuf> {
    let raw = read_regular(git_file, MAX_GIT_FILE).ok()?;
    let text = String::from_utf8(raw).ok()?;
    let target = text.lines().next()?.trim().strip_prefix("gitdir:")?.trim();
    if target.is_empty() || target.contains('\0') {
        return None;
    }
    let path = Path::new(target);
    Some(if path.is_absolute() {
        lexical(path)
    } else {
        lexical(&dir.join(path))
    })
}

struct WorktreeLink {
    root: PathBuf,
    name: String,
    branch: Option<String>,
}

/// Validates the worktree-to-repository link. The `<admin>/gitdir` file must point to this exact `.git`.
fn resolve_worktree(dir: &Path, admin: &Path) -> Option<WorktreeLink> {
    let common_raw = read_regular(&admin.join("commondir"), MAX_GIT_FILE).ok()?;
    let common_text = String::from_utf8(common_raw).ok()?;
    let common_rel = common_text.lines().next()?.trim();
    if common_rel.is_empty() {
        return None;
    }
    let common = if Path::new(common_rel).is_absolute() {
        lexical(Path::new(common_rel))
    } else {
        lexical(&admin.join(common_rel))
    };

    let back_raw = read_regular(&admin.join("gitdir"), MAX_GIT_FILE).ok()?;
    let back_text = String::from_utf8(back_raw).ok()?;
    let back = back_text.lines().next()?.trim();
    let back_path = if Path::new(back).is_absolute() {
        lexical(Path::new(back))
    } else {
        lexical(&admin.join(back))
    };
    if back_path != lexical(&dir.join(".git")) {
        return None;
    }
    let root = if common.file_name().is_some_and(|n| n == ".git") {
        common.parent()?.to_path_buf()
    } else {
        common.clone()
    };
    Some(WorktreeLink {
        root,
        name: neutralize_line(&segment(admin), 120),
        branch: read_head_branch(admin),
    })
}

/// Finds the project of a current folder. `None` if the path is not absolute or contains `..`.
pub fn detect_project(cwd: &Path) -> Option<DetectedProject> {
    if !cwd.is_absolute() || cwd.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let mut dir = cwd;
    for _ in 0..MAX_DEPTH {
        let git = dir.join(".git");
        if let Ok(meta) = std::fs::symlink_metadata(&git) {
            if meta.is_dir() {
                return Some(project(
                    ProjectKind::Git,
                    dir.to_path_buf(),
                    dir,
                    cwd,
                    read_head_branch(&git),
                    None,
                ));
            }
            if meta.is_file() {
                if let Some(admin) = read_gitfile(&git, dir) {
                    if let Some(link) = resolve_worktree(dir, &admin) {
                        return Some(project(
                            ProjectKind::Git,
                            link.root,
                            dir,
                            cwd,
                            link.branch,
                            Some(link.name),
                        ));
                    }
                    // Submodule, or repository with a separate folder: this folder is its own project. Without a back link,
                    // it never joins another repository's room.
                    return Some(project(
                        ProjectKind::Git,
                        dir.to_path_buf(),
                        dir,
                        cwd,
                        read_head_branch(&admin),
                        None,
                    ));
                }
                return Some(project(
                    ProjectKind::Git,
                    dir.to_path_buf(),
                    dir,
                    cwd,
                    None,
                    None,
                ));
            }
            // Link, FIFO…: ignored, keep climbing.
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => break,
        }
    }
    Some(project(
        ProjectKind::Folder,
        cwd.to_path_buf(),
        cwd,
        cwd,
        None,
        None,
    ))
}

/// Project deduced from the path alone, without touching the disk: a folder, with no branch or worktree. It is the provisional room of a
/// session whose `.git` read has not (yet) succeeded. `None` if the path is not absolute or contains `..`.
pub fn provisional_project(cwd: &Path) -> Option<DetectedProject> {
    if !cwd.is_absolute() || cwd.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let root = lexical(cwd);
    Some(project(
        ProjectKind::Folder,
        root.clone(),
        &root,
        &root,
        None,
        None,
    ))
}

fn project(
    kind: ProjectKind,
    root: PathBuf,
    tree: &Path,
    cwd: &Path,
    branch: Option<String>,
    worktree: Option<String>,
) -> DetectedProject {
    let mut name = neutralize_line(&segment(&root), 120);
    if let Some(stripped) = name.strip_suffix(".git") {
        // Bare repository: `atlas.git` is called `atlas`.
        if !stripped.is_empty() {
            name = stripped.to_string();
        }
    }
    let workdir = cwd
        .strip_prefix(tree)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| clip_chars(&neutralize_line(&p.to_string_lossy(), 400), 400).to_string());
    DetectedProject {
        kind,
        hint: hint_of(&root),
        root,
        name,
        branch,
        worktree,
        workdir,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provisional_project_comes_from_the_path_alone() {
        let p = provisional_project(Path::new("/nulle/part/atlas/./moteur")).unwrap();
        assert_eq!(
            (p.kind, p.name.as_str(), p.branch, p.worktree, p.workdir),
            (ProjectKind::Folder, "moteur", None, None, None)
        );
        assert_eq!(p.root, PathBuf::from("/nulle/part/atlas/moteur"));
        assert_eq!(p.hint.as_deref(), Some("…/atlas/moteur"));
        assert!(provisional_project(Path::new("relatif")).is_none());
        assert!(provisional_project(Path::new("/a/../b")).is_none());
    }
}
