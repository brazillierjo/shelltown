//! The room's two requests: `memory.summary` answers with the counters known (never a read on the engine thread; the first
//! request starts the scan), `memory.list` reads one project's memories on a guard thread keyed by the project's root.
use super::demo::{demo_providers, demo_seed, summary_of};
use super::worker::read_project;
use super::{ProjectJob, SAFETY_MS};
use crate::engine::Engine;
use crate::requests::{not_available, not_found, Res};
use crate::util::now_ms;
use shelltown_core::protocol::*;
use std::path::PathBuf;
use std::time::Duration;

/// Longest the engine thread waits for a read it needs to answer a request.
const READ_WAIT: Duration = Duration::from_millis(1_000);

impl Engine {
    pub(crate) fn h_memory_summary(
        &mut self,
        _conn: crate::conn::ConnId,
        _p: MemorySummaryParams,
    ) -> Res<MemorySummaryResult> {
        if self.demo_status.active {
            // Real counters are stale after the demo: the next real request reads again.
            self.memory.baseline = false;
            let now = now_ms();
            let projects = self
                .projects
                .iter()
                .filter(|(_, p)| p.demo)
                .filter_map(|(id, p)| {
                    summary_of(id, &demo_providers(demo_seed(&p.project.id), now))
                })
                .collect();
            return Ok(MemorySummaryResult { projects });
        }
        // Never read on the engine thread: answer with what is known. The first request starts a scan, whose results arrive
        // as `memory.updated` (a first scan has nothing to compare with, so every project with memories is pushed).
        if !self.memory.baseline {
            self.memory.baseline = true;
            self.memory.dirty_at = now_ms();
            self.memory.next_safety = now_ms() + SAFETY_MS;
        }
        let projects = self
            .memory
            .last
            .iter()
            .map(|(id, (count, latest))| MemorySummary {
                project_id: id.clone(),
                count: *count,
                latest_at: Some(*latest).filter(|l| *l > 0),
            })
            .collect();
        Ok(MemorySummaryResult { projects })
    }

    pub(crate) fn h_memory_list(
        &mut self,
        _conn: crate::conn::ConnId,
        p: MemoryListParams,
    ) -> Res<MemoryListResult> {
        let Some(entry) = self.projects.get(&p.project_id) else {
            return Err(not_found());
        };
        if entry.demo {
            return Ok(MemoryListResult {
                project_id: p.project_id,
                providers: demo_providers(demo_seed(&entry.project.id), now_ms()),
            });
        }
        let Some(root) = entry.root.clone() else {
            return Err(not_found());
        };
        if entry.project.kind == ProjectKind::Virtual {
            return Err(not_found());
        }
        let job = self
            .memory_jobs()
            .into_iter()
            .find(|j| j.id == p.project_id)
            .unwrap_or(ProjectJob {
                id: p.project_id.clone(),
                root,
                cwds: Vec::new(),
            });
        let (home, codex) = (self.o.claude_home.clone(), self.codex_memory_dir());
        // Keyed by the project's own root: a folder waiting for a system permission only refuses its own project, never the
        // reads of `~/.claude` (transcripts). The engine thread waits at most `READ_WAIT`, and the guard refuses at once when
        // the domain is stuck.
        let domain = PathBuf::from(&job.root);
        let Ok(providers) = self.guard.call(
            format!("memory:list:{}", p.project_id),
            &domain,
            READ_WAIT,
            move || read_project(&job, &home, &codex),
        ) else {
            return Err(not_available());
        };
        Ok(MemoryListResult {
            project_id: p.project_id,
            providers,
        })
    }
}
