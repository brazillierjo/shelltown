//! Agent memories (issue #31): what Claude Code and Codex wrote down about a project, shown in the project's room.
//!
//! Read-only, always. No memory, no setting and no data is ever written to `~/.claude` or `~/.codex`, and no SQLite write lock is
//! ever taken. The one thing SQLite itself may do is create empty `-wal`/`-shm` side files when reading a WAL database.
//!
//! * **Claude Code**: `<claude home>/projects/<encoded working dir>/memory/` holds `MEMORY.md` (the index) and one `.md` per
//!   memory with a YAML header. A project (the repository root) gathers the memory folders of every working directory known for
//!   it: the root, the directories its sessions ran in, and its git worktrees. Each memory says which folder it came from.
//!   The folder name is the working directory with every non-alphanumeric UTF-16 unit turned into `-`.
//! * **Codex**: `codex app-server` exposes no memory method (the schema has only a per-thread memory mode), so the engine reads
//!   `~/.codex/memories_1.sqlite` (`stage1_outputs`) opened with `SQLITE_OPEN_READ_ONLY`, and maps each thread to a project
//!   through `state_5.sqlite` (`threads.cwd`). Phase 2 (consolidation) output is global, not tied to a folder: it is left out of
//!   the rooms.
//!
//! A format the engine does not know (new version, missing column, header without fields) is reported, not guessed, and never
//! crashes the engine. Nothing read here goes to the journal: memories talk about the user and their work.
//!
//! Parts: `claude` and `codex` read each provider's memories, `worker` holds what the guard's worker threads run (all the
//! memories of a project for `memory.list`, the counts of a scan), `requests` answers `memory.summary` and `memory.list`,
//! `scan` keeps the counters fresh and pushes `memory.updated`, and `demo` invents the memories of demo mode.
mod claude;
mod codex;
mod demo;
mod requests;
mod scan;
mod worker;

use crate::engine::Engine;
use scan::ScanAcc;
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};

/// Safety re-check, once a baseline exists. Changes normally arrive through the folder watches and the end of a turn.
const SAFETY_MS: u64 = 10 * 60 * 1000;

/// What the engine remembers between two scans.
#[derive(Default)]
pub struct MemoryState {
    /// Last `(count, latest)` per project.
    last: HashMap<String, (u64, u64)>,
    /// A first `memory.summary` was served: from then on, changes are pushed.
    baseline: bool,
    dirty_at: u64,
    next_safety: u64,
    inflight: bool,
    /// When the scan under way gives up on the folders that have not answered (0: none under way).
    deadline: u64,
    again: bool,
    acc: Option<ScanAcc>,
    watched: HashSet<PathBuf>,
    files: Vec<File>,
}

/// A project to read: its repository root and the working directories its sessions ran in.
#[derive(Debug, Clone)]
struct ProjectJob {
    id: String,
    root: String,
    cwds: Vec<String>,
}

/// A provider with no memory in it yet, in the given state.
fn empty(provider: MemoryProviderProvider, status: MemoryProviderStatus) -> MemoryProvider {
    MemoryProvider {
        provider,
        status,
        indexes: Vec::new(),
        entries: Vec::new(),
        truncated: false,
        skipped: 0,
    }
}

impl Engine {
    fn codex_memory_dir(&self) -> PathBuf {
        Path::new(&self.o.home).join(".codex")
    }

    /// Real projects with a folder, and the working directories their sessions ran in.
    fn memory_jobs(&self) -> Vec<ProjectJob> {
        let mut out = Vec::new();
        for (id, p) in &self.projects {
            let Some(root) = p.root.clone() else {
                continue;
            };
            if p.demo || p.project.kind == ProjectKind::Virtual {
                continue;
            }
            let mut cwds: Vec<String> = self
                .sessions
                .values()
                .filter(|s| s.session.project_id.as_deref() == Some(id.as_str()))
                .filter_map(|s| s.cwd.clone())
                .collect();
            cwds.sort();
            cwds.dedup();
            out.push(ProjectJob {
                id: id.clone(),
                root,
                cwds,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// A fresh temporary folder for one test.
    pub(super) fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("shelltown-mem-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A Claude Code memory file with its YAML header.
    pub(super) fn write_memory(
        dir: &Path,
        file: &str,
        name: &str,
        desc: &str,
        kind: &str,
        body: &str,
    ) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join(file),
            format!(
                "---\nname: {name}\ndescription: {desc}\nmetadata:\n  type: {kind}\n---\n{body}\n"
            ),
        )
        .unwrap();
    }
}
