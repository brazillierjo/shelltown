//! Claude Code's memories: the memory folders of a project (its root, the folders its sessions ran in, its git worktrees),
//! each memory a `.md` file with a YAML header and `MEMORY.md` the index. Bounded reads that follow no link.
use super::{empty, ProjectJob};
use crate::util::mtime_ms;
use shelltown_core::memory::{
    claude_dir_matches, claude_kind, clean_body, clean_line, encode_claude_dir, first_line,
    memory_id, parse_claude_memory, MAX_ENTRIES, MAX_FILE_BYTES,
};
use shelltown_core::protocol::*;
use shelltown_core::safeio::read_regular;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Files looked at in one memory folder.
const MAX_FILES_PER_DIR: usize = 400;
/// Worktree administrative folders read per repository.
const MAX_WORKTREES: usize = 64;

/// Where a project's memory folders can be: the root, every known working directory, and the git worktrees.
fn claude_candidates(job: &ProjectJob) -> Vec<String> {
    let mut out = vec![job.root.clone()];
    for c in &job.cwds {
        if !out.contains(c) {
            out.push(c.clone());
        }
    }
    for w in worktree_dirs(Path::new(&job.root)) {
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Working trees linked to a repository. A tree is accepted only when both ends agree: `.git/worktrees/<name>/gitdir` names
/// `<tree>/.git`, and that `<tree>/.git` is a regular file (never a link) saying `gitdir: <this admin folder>`. A repository
/// cannot claim a folder it does not own. `.git` and `worktrees` must be real folders, not links. Plain bounded reads; `git` is
/// never run (`core.fsmonitor` would execute code).
pub(super) fn worktree_dirs(root: &Path) -> Vec<String> {
    let real_dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let git = root.join(".git");
    let admin = git.join("worktrees");
    if !real_dir(&git) || !real_dir(&admin) {
        return Vec::new();
    }
    let Ok(read) = std::fs::read_dir(&admin) else {
        return Vec::new();
    };
    let first_line = |path: &Path| -> Option<String> {
        let raw = read_regular(path, 4096).ok()?;
        String::from_utf8(raw)
            .ok()?
            .lines()
            .next()
            .map(|l| l.trim().to_string())
    };
    let mut out = Vec::new();
    for entry in read.flatten().take(MAX_WORKTREES) {
        let this = entry.path();
        if !real_dir(&this) {
            continue;
        }
        let Some(line) = first_line(&this.join("gitdir")) else {
            continue;
        };
        let tree_git = Path::new(&line);
        if !tree_git.is_absolute() || tree_git.file_name().is_none_or(|n| n != ".git") {
            continue;
        }
        let Some(back) = first_line(tree_git)
            .and_then(|l| l.strip_prefix("gitdir:").map(|r| r.trim().to_string()))
        else {
            continue;
        };
        if Path::new(&back) != this {
            continue;
        }
        if let Some(tree) = tree_git.parent() {
            out.push(tree.to_string_lossy().into_owned());
        }
    }
    out
}

/// Short name of a working directory inside the project: `.` for the root, the relative path under it, or its last segment.
fn dir_label(root: &str, cwd: &str) -> String {
    if cwd == root {
        return ".".into();
    }
    let rel = cwd
        .strip_prefix(root)
        .and_then(|r| r.strip_prefix('/'))
        .map(str::to_string)
        .or_else(|| {
            Path::new(cwd)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| ".".into());
    clean_line(&rel, 120)
}

/// The memory folders of a project that exist, with the label of the working directory each one belongs to.
pub(super) fn claude_dirs(job: &ProjectJob, claude_home: &Path) -> Vec<(PathBuf, String)> {
    let projects = claude_home.join("projects");
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut listing: Option<Vec<String>> = None;
    for cwd in claude_candidates(job) {
        let enc = encode_claude_dir(&cwd);
        let name = if enc.len() > 200 {
            // A very long path: Claude Code cuts it and appends a digest, so the folder is found by its prefix.
            let names = listing.get_or_insert_with(|| {
                std::fs::read_dir(&projects)
                    .map(|r| {
                        r.flatten()
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            });
            // An ambiguous prefix (two folders share it) is refused: better no memory than another project's.
            let mut found = names.iter().filter(|n| claude_dir_matches(n, &cwd));
            match (found.next(), found.next()) {
                (Some(n), None) => n.clone(),
                _ => continue,
            }
        } else {
            enc
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        let parent = projects.join(&name);
        let dir = parent.join("memory");
        // Neither the project folder nor the memory folder may be a link.
        let real = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
        if real(&parent) && real(&dir) {
            out.push((dir, dir_label(&job.root, &cwd)));
        }
    }
    out
}

/// `…/memory/<file>`: the two last segments, never an absolute path.
pub(super) fn external_ref(file: &str) -> PathRef {
    PathRef {
        display: format!("…/memory/{}", clean_line(file, 120)),
        scope: PathRefScope::External,
        ref_: None,
    }
}

/// What the memory folders of a project hold, gathered folder after folder.
#[derive(Default)]
pub(super) struct ClaudeRead {
    indexes: Vec<MemoryIndex>,
    entries: Vec<MemoryEntry>,
    skipped: u64,
    unreadable: bool,
    /// Latest modification among memories and indexes.
    pub(super) latest: u64,
    /// Count-only reads (`with_text` false): memories whose header parsed.
    pub(super) counted: u64,
}

/// Reads one memory folder into `out`: every memory with its text, or (`with_text` false) only the headers, to count them.
pub(super) fn read_claude_dir(dir: &Path, label: &str, with_text: bool, out: &mut ClaudeRead) {
    let Ok(read) = std::fs::read_dir(dir) else {
        out.unreadable = true;
        return;
    };
    for entry in read.flatten().take(MAX_FILES_PER_DIR) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".md") || name.len() > 200 {
            continue;
        }
        // `file_type` does not follow a link: a link, a FIFO or a folder is not a memory.
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > MAX_FILE_BYTES {
            out.skipped += 1;
            continue;
        }
        let modified = mtime_ms(&meta);
        if !with_text {
            // A count needs the header only: the first few KB, no cleaning, no entry built.
            out.latest = out.latest.max(modified);
            if name == "MEMORY.md" {
                continue;
            }
            match shelltown_core::safeio::read_head(&entry.path(), 8 * 1024) {
                Some(head) if parse_claude_memory(&head).is_some() => out.counted += 1,
                Some(_) => out.skipped += 1,
                None => out.unreadable = true,
            }
            continue;
        }
        let Ok(bytes) = read_regular(&entry.path(), MAX_FILE_BYTES) else {
            out.unreadable = true;
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            out.skipped += 1;
            continue;
        };
        out.latest = out.latest.max(modified);
        if name == "MEMORY.md" {
            let (text, truncated) = clean_body(&text);
            out.indexes.push(MemoryIndex {
                label: label.to_string(),
                text,
                truncated,
                modified_at: modified,
            });
            continue;
        }
        let Some(parsed) = parse_claude_memory(&text) else {
            out.skipped += 1;
            continue;
        };
        let stem = name.trim_end_matches(".md");
        let title = clean_line(parsed.name.as_deref().unwrap_or(stem), 200);
        let summary_src = parsed
            .description
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| first_line(&parsed.body));
        let (body, truncated) = clean_body(&parsed.body);
        out.entries.push(MemoryEntry {
            id: memory_id("claude", &format!("{}\n{name}", dir.display())),
            provider: MemoryEntryProvider::Claude,
            title: if title.is_empty() {
                clean_line(stem, 200)
            } else {
                title
            },
            summary: clean_line(summary_src, 400),
            type_: Some(match claude_kind(parsed.kind.as_deref()) {
                "user" => MemoryEntryType::User,
                "feedback" => MemoryEntryType::Feedback,
                "project" => MemoryEntryType::Project,
                "reference" => MemoryEntryType::Reference,
                _ => MemoryEntryType::Other,
            }),
            text: body,
            truncated,
            modified_at: modified,
            origin: MemoryEntryOrigin {
                kind: MemoryEntryOriginKind::ClaudeFile,
                label: label.to_string(),
                path: Some(external_ref(&name)),
                thread_id: None,
            },
        });
    }
}

/// The Claude Code memories of a project, and the latest modification among them.
pub(super) fn claude_provider(job: &ProjectJob, claude_home: &Path) -> (MemoryProvider, u64) {
    if !claude_home.is_dir() {
        return (
            empty(
                MemoryProviderProvider::Claude,
                MemoryProviderStatus::NotInstalled,
            ),
            0,
        );
    }
    let mut read = ClaudeRead::default();
    for (dir, label) in claude_dirs(job, claude_home) {
        read_claude_dir(&dir, &label, true, &mut read);
    }
    finish_claude(read)
}

fn finish_claude(mut read: ClaudeRead) -> (MemoryProvider, u64) {
    let latest = read.latest;
    read.entries.sort_by(|a, b| {
        b.modified_at
            .cmp(&a.modified_at)
            .then(a.title.cmp(&b.title))
    });
    let truncated = read.entries.len() > MAX_ENTRIES;
    read.entries.truncate(MAX_ENTRIES);
    let status = if read.entries.is_empty() && read.indexes.is_empty() && read.skipped > 0 {
        MemoryProviderStatus::UnsupportedFormat
    } else if read.unreadable && read.entries.is_empty() {
        MemoryProviderStatus::Unreadable
    } else {
        MemoryProviderStatus::Ok
    };
    (
        MemoryProvider {
            provider: MemoryProviderProvider::Claude,
            status,
            indexes: read.indexes,
            entries: read.entries,
            truncated,
            skipped: read.skipped,
        },
        latest,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::{tmp, write_memory};
    use std::fs;

    #[test]
    fn claude_memories_of_several_worktrees_are_gathered() {
        let base = tmp("claude");
        let home = base.join("claude");
        let root = base.join("work/atlas");
        let wt = base.join("work/atlas-feature");
        fs::create_dir_all(root.join(".git/worktrees/feature")).unwrap();
        fs::create_dir_all(&wt).unwrap();
        // Both ends agree: the tree's `.git` file points back to the administrative folder.
        fs::write(
            wt.join(".git"),
            format!(
                "gitdir: {}\n",
                root.join(".git/worktrees/feature").display()
            ),
        )
        .unwrap();
        fs::write(
            root.join(".git/worktrees/feature/gitdir"),
            format!("{}/.git\n", wt.display()),
        )
        .unwrap();
        let mem = |cwd: &Path| {
            home.join("projects")
                .join(encode_claude_dir(&cwd.to_string_lossy()))
                .join("memory")
        };
        write_memory(
            &mem(&root),
            "a.md",
            "tests-first",
            "Run tests first",
            "feedback",
            "Body A",
        );
        fs::write(
            mem(&root).join("MEMORY.md"),
            "- [tests-first](a.md): Run tests first\n",
        )
        .unwrap();
        write_memory(
            &mem(&wt),
            "b.md",
            "api-docs",
            "Where the API docs are",
            "reference",
            "Body B",
        );
        // A neighbour with a similar name never joins.
        let other = base.join("work/atlas-other");
        write_memory(&mem(&other), "c.md", "x", "y", "user", "Body C");
        // Not a memory: no header, a link, a folder.
        fs::write(mem(&root).join("notes.md"), "plain notes, no header").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", mem(&root).join("link.md")).unwrap();
        fs::create_dir_all(mem(&root).join("dir.md")).unwrap();

        let job = ProjectJob {
            id: "prj_x".into(),
            root: root.to_string_lossy().into_owned(),
            cwds: vec![],
        };
        let (p, latest) = claude_provider(&job, &home);
        assert_eq!(p.status, MemoryProviderStatus::Ok);
        assert_eq!(p.entries.len(), 2);
        assert_eq!(
            p.skipped, 1,
            "the file without header is counted, not hidden"
        );
        assert!(latest > 0);
        let a = p.entries.iter().find(|e| e.title == "tests-first").unwrap();
        assert_eq!(a.type_, Some(MemoryEntryType::Feedback));
        assert_eq!(a.origin.label, ".");
        assert_eq!(a.origin.path.as_ref().unwrap().display, "…/memory/a.md");
        let b = p.entries.iter().find(|e| e.title == "api-docs").unwrap();
        assert_eq!(b.origin.label, "atlas-feature");
        assert_eq!(p.indexes.len(), 1);
        assert!(p.indexes[0].text.contains("tests-first"));
        // No absolute path anywhere in what goes to a client.
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains(&base.to_string_lossy().into_owned()));
        // A session directory the engine knows about joins as well.
        let sub = root.join("engine");
        write_memory(
            &mem(&sub),
            "d.md",
            "engine",
            "Engine notes",
            "project",
            "Body D",
        );
        let job2 = ProjectJob {
            cwds: vec![sub.to_string_lossy().into_owned()],
            ..job
        };
        let (p2, _) = claude_provider(&job2, &home);
        assert_eq!(p2.entries.len(), 3);
        assert!(p2.entries.iter().any(|e| e.origin.label == "engine"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unknown_claude_formats_and_missing_homes_are_reported() {
        let base = tmp("claude-bad");
        let home = base.join("claude");
        let root = base.join("p");
        let dir = home
            .join("projects")
            .join(encode_claude_dir(&root.to_string_lossy()))
            .join("memory");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("x.md"), "no header at all").unwrap();
        let job = ProjectJob {
            id: "prj_y".into(),
            root: root.to_string_lossy().into_owned(),
            cwds: vec![],
        };
        assert_eq!(
            claude_provider(&job, &home).0.status,
            MemoryProviderStatus::UnsupportedFormat
        );
        assert_eq!(
            claude_provider(&job, &base.join("absent")).0.status,
            MemoryProviderStatus::NotInstalled
        );
        // A project without any memory folder is simply empty.
        let job3 = ProjectJob {
            root: base.join("elsewhere").to_string_lossy().into_owned(),
            ..job
        };
        let (p, latest) = claude_provider(&job3, &home);
        assert_eq!(
            (p.status, p.entries.len(), latest),
            (MemoryProviderStatus::Ok, 0, 0)
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_forged_worktree_claim_never_adds_another_projects_memories() {
        let base = tmp("forged");
        let home = base.join("claude");
        let root = base.join("work/atlas");
        let victim = base.join("work/victim");
        let mem = |cwd: &Path| {
            home.join("projects")
                .join(encode_claude_dir(&cwd.to_string_lossy()))
                .join("memory")
        };
        write_memory(
            &mem(&victim),
            "v.md",
            "secret-plan",
            "Not yours",
            "user",
            "Body",
        );
        let admin = root.join(".git/worktrees/evil");
        fs::create_dir_all(&admin).unwrap();
        fs::create_dir_all(victim.join(".git")).unwrap();
        // The repository claims the victim's folder, which does not point back (its `.git` is a directory).
        fs::write(admin.join("gitdir"), format!("{}/.git\n", victim.display())).unwrap();
        assert!(worktree_dirs(&root).is_empty());
        // A `.git` file that points elsewhere does not agree either.
        let other = base.join("work/other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join(".git"), "gitdir: /somewhere/else\n").unwrap();
        fs::write(admin.join("gitdir"), format!("{}/.git\n", other.display())).unwrap();
        assert!(worktree_dirs(&root).is_empty());
        // A link as `.git` is refused even if its target agrees.
        let linked = base.join("work/linked");
        fs::create_dir_all(&linked).unwrap();
        let real = base.join("real-gitfile");
        fs::write(&real, format!("gitdir: {}\n", admin.display())).unwrap();
        std::os::unix::fs::symlink(&real, linked.join(".git")).unwrap();
        fs::write(admin.join("gitdir"), format!("{}/.git\n", linked.display())).unwrap();
        assert!(worktree_dirs(&root).is_empty());
        // The honest case agrees on both ends.
        let tree = base.join("work/tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        fs::write(admin.join("gitdir"), format!("{}/.git\n", tree.display())).unwrap();
        assert_eq!(
            worktree_dirs(&root),
            vec![tree.to_string_lossy().into_owned()]
        );
        // A `worktrees` folder that is a link is not followed.
        let root2 = base.join("work/atlas2");
        fs::create_dir_all(root2.join(".git")).unwrap();
        std::os::unix::fs::symlink(root.join(".git/worktrees"), root2.join(".git/worktrees"))
            .unwrap();
        assert!(worktree_dirs(&root2).is_empty());
        let job = ProjectJob {
            id: "p".into(),
            root: root.to_string_lossy().into_owned(),
            cwds: vec![],
        };
        let (p, _) = claude_provider(&job, &home);
        assert!(p.entries.iter().all(|e| e.title != "secret-plan"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn an_ambiguous_long_path_prefix_matches_nothing() {
        let base = tmp("long");
        let home = base.join("claude");
        let root = format!("/{}", "a".repeat(260));
        let prefix = encode_claude_dir(&root)[..200].to_string();
        let write = |suffix: &str| {
            write_memory(
                &home
                    .join("projects")
                    .join(format!("{prefix}-{suffix}"))
                    .join("memory"),
                "m.md",
                "n",
                "d",
                "user",
                "Body",
            );
        };
        let job = ProjectJob {
            id: "p".into(),
            root,
            cwds: vec![],
        };
        write("aaaa");
        assert_eq!(
            claude_provider(&job, &home).0.entries.len(),
            1,
            "one candidate: accepted"
        );
        write("bbbb");
        assert_eq!(
            claude_provider(&job, &home).0.entries.len(),
            0,
            "two candidates: refused"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
