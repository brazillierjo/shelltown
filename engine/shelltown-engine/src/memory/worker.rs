//! What the guard's worker threads run, off the engine thread: all the memories of one project for `memory.list` (the answer
//! bounded in size), and the counts of a scan (headers only) with the memory folders opened for watching.
use super::claude::{claude_dirs, claude_provider, read_claude_dir, ClaudeRead};
use super::codex::{codex_provider, load_codex, CodexLoad};
use super::ProjectJob;
use shelltown_core::memory::MAX_ENTRIES;
use shelltown_core::protocol::*;
use shelltown_core::safeio::open_dir;
use std::fs::File;
use std::path::{Path, PathBuf};

/// Largest answer of `memory.list`, in bytes of text: far under the 8 MiB frame limit, whatever the memories hold.
const LIST_BUDGET: usize = 4 * 1024 * 1024;
/// Per entry, on top of its text: title, summary and the JSON around them.
const ENTRY_OVERHEAD: usize = 1024;

fn cut_to(text: &mut String, truncated: &mut bool, left: &mut usize) {
    if text.len() > *left {
        let mut end = *left;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        *truncated = true;
    }
    *left -= text.len();
}

/// Keeps the whole answer under [`LIST_BUDGET`]: texts are cut, then entries dropped (and `truncated` set) once it is spent.
fn bound_total(providers: &mut [MemoryProvider]) {
    let mut left = LIST_BUDGET;
    for p in providers.iter_mut() {
        for ix in &mut p.indexes {
            cut_to(&mut ix.text, &mut ix.truncated, &mut left);
        }
        let mut keep = p.entries.len();
        for (i, e) in p.entries.iter_mut().enumerate() {
            if left < ENTRY_OVERHEAD {
                keep = i;
                break;
            }
            left -= ENTRY_OVERHEAD;
            cut_to(&mut e.text, &mut e.truncated, &mut left);
        }
        if keep < p.entries.len() {
            p.entries.truncate(keep);
            p.truncated = true;
        }
    }
}

/// All the memories of one project, Claude then Codex.
pub(super) fn read_project(
    job: &ProjectJob,
    claude_home: &Path,
    codex_dir: &Path,
) -> Vec<MemoryProvider> {
    let (claude, _) = claude_provider(job, claude_home);
    let load = load_codex(codex_dir, true);
    let (codex, _) = codex_provider(&load, &job.root);
    let mut out = vec![claude, codex];
    bound_total(&mut out);
    out
}

/// The Codex side of a scan, read once for all projects (counts only: no text).
pub(super) fn load_codex_for_scan(codex_dir: &Path) -> CodexLoad {
    load_codex(codex_dir, false)
}

/// What one project's scan found.
pub(super) struct ProjectScan {
    pub(super) summary: Option<MemorySummary>,
    pub(super) watches: Vec<(PathBuf, File)>,
}

/// Count of one project, header reads only, and its memory folders opened for watching. Runs on a guard thread keyed by the
/// project's own root, so a folder that waits for a system permission only holds back its own project.
pub(super) fn scan_project(job: &ProjectJob, claude_home: &Path, load: &CodexLoad) -> ProjectScan {
    let mut count = 0u64;
    let mut latest = 0u64;
    let mut watches = Vec::new();
    if claude_home.is_dir() {
        let mut read = ClaudeRead::default();
        for (dir, label) in claude_dirs(job, claude_home) {
            read_claude_dir(&dir, &label, false, &mut read);
            if let Ok(f) = open_dir(&dir) {
                watches.push((dir, f));
            }
        }
        count += read.counted.min(MAX_ENTRIES as u64);
        latest = latest.max(read.latest);
    }
    let (p, l) = codex_provider(load, &job.root);
    count += p.entries.len() as u64;
    latest = latest.max(l);
    ProjectScan {
        summary: (count > 0).then(|| MemorySummary {
            project_id: job.id.clone(),
            count,
            latest_at: Some(latest).filter(|l| *l > 0),
        }),
        watches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::empty;
    use crate::memory::tests::{tmp, write_memory};
    use shelltown_core::memory::encode_claude_dir;
    use std::fs;

    #[test]
    fn counts_read_headers_only_and_agree_with_the_list() {
        let base = tmp("count");
        let home = base.join("claude");
        let root = base.join("p");
        let dir = home
            .join("projects")
            .join(encode_claude_dir(&root.to_string_lossy()))
            .join("memory");
        write_memory(&dir, "a.md", "a", "d", "user", &"x".repeat(200_000));
        write_memory(&dir, "b.md", "b", "d", "feedback", "short");
        fs::write(dir.join("MEMORY.md"), "- index\n").unwrap();
        fs::write(dir.join("junk.md"), "no header").unwrap();
        let job = ProjectJob {
            id: "p".into(),
            root: root.to_string_lossy().into_owned(),
            cwds: vec![],
        };
        let counted = scan_project(&job, &home, &CodexLoad::NotInstalled);
        assert_eq!(counted.summary.as_ref().unwrap().count, 2);
        assert_eq!(counted.watches.len(), 1);
        assert_eq!(claude_provider(&job, &home).0.entries.len(), 2);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_list_answer_stays_under_the_budget_whatever_the_memories_hold() {
        let big = |i: usize| MemoryEntry {
            id: format!("mem_{i}"),
            provider: MemoryEntryProvider::Claude,
            title: "t".into(),
            summary: "s".into(),
            type_: Some(MemoryEntryType::User),
            text: "é".repeat(16_000),
            truncated: false,
            modified_at: 1,
            origin: MemoryEntryOrigin {
                kind: MemoryEntryOriginKind::ClaudeFile,
                label: ".".into(),
                path: None,
                thread_id: None,
            },
        };
        let mut c = empty(MemoryProviderProvider::Claude, MemoryProviderStatus::Ok);
        c.entries = (0..200).map(big).collect();
        let mut x = empty(MemoryProviderProvider::Codex, MemoryProviderStatus::Ok);
        x.entries = (0..200).map(big).collect();
        let mut all = vec![c, x];
        bound_total(&mut all);
        let size = serde_json::to_vec(&all).unwrap().len();
        assert!(size < 6 * 1024 * 1024, "{size}");
        assert!(all[0].truncated || all[1].truncated);
        assert!(all.iter().all(|p| !p.entries.is_empty() || p.truncated));
    }

    /// Run by hand against real sources (`cargo test -p shelltown-engine --features test-tools --bin shelltown-engine real_sources -- --ignored --nocapture`)
    /// with `SHELLTOWN_PROBE_ROOT` (a project root), `SHELLTOWN_PROBE_CLAUDE` and `SHELLTOWN_PROBE_CODEX`. Prints counts and statuses
    /// only, never a title or a text: memories talk about the user.
    #[test]
    #[ignore = "reads real personal folders; counts only"]
    fn real_sources_counts_only() {
        let (Ok(root), Ok(claude), Ok(codex)) = (
            std::env::var("SHELLTOWN_PROBE_ROOT"),
            std::env::var("SHELLTOWN_PROBE_CLAUDE"),
            std::env::var("SHELLTOWN_PROBE_CODEX"),
        ) else {
            return;
        };
        let job = ProjectJob {
            id: "prj_probe".into(),
            root,
            cwds: vec![],
        };
        for p in read_project(&job, Path::new(&claude), Path::new(&codex)) {
            let types: Vec<_> = p
                .entries
                .iter()
                .map(|e| e.type_.map(MemoryEntryType::as_str))
                .collect();
            println!(
                "{:?}: status={:?} entries={} indexes={} skipped={} truncated_texts={} types={types:?}",
                p.provider,
                p.status,
                p.entries.len(),
                p.indexes.len(),
                p.skipped,
                p.entries.iter().filter(|e| e.truncated).count()
            );
        }
    }
}
