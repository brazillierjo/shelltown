//! The scan that keeps the rooms' counters fresh once a client asked for them: after a change (a watched folder, the end of a
//! turn) or the safety re-check, Codex is read once for all projects, then each project on a guard thread of its own; what
//! changed is pushed as `memory.updated`, and the memory folders found are watched.
use super::codex::CodexLoad;
use super::worker::{load_codex_for_scan, scan_project, ProjectScan};
use super::SAFETY_MS;
use crate::engine::{Audience, Engine};
use crate::guard::Submit;
use crate::local::Target;
use crate::util::now_ms;
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

/// Quiet time before a change is read: a burst of writes is read once.
const DEBOUNCE_MS: u64 = 2_000;
/// Longest a scan waits for its folders. Past it, what arrived is applied and a folder still being read keeps its last counter:
/// one folder that never answers holds back only itself, never the counters of the other projects.
const SCAN_DEADLINE_MS: u64 = 30_000;

/// A scan under way: one job per project, collected as they come back.
pub(super) struct ScanAcc {
    /// The projects not answered yet.
    pending: HashSet<String>,
    summaries: Vec<MemorySummary>,
    watches: Vec<(PathBuf, File)>,
}

impl ScanAcc {
    fn new(ids: impl IntoIterator<Item = String>) -> ScanAcc {
        ScanAcc {
            pending: ids.into_iter().collect(),
            summaries: Vec::new(),
            watches: Vec::new(),
        }
    }

    /// The read of project `id` was refused, lost or given up: its previous counter stays, nothing is pushed for it.
    fn keep_previous(&mut self, id: &str, last: &HashMap<String, (u64, u64)>) {
        if let Some(&(count, latest)) = last.get(id) {
            self.summaries.push(MemorySummary {
                project_id: id.to_string(),
                count,
                latest_at: Some(latest).filter(|l| *l > 0),
            });
        }
    }

    /// The deadline passed: every project still being read keeps its previous counter.
    fn give_up(&mut self, last: &HashMap<String, (u64, u64)>) {
        let mut late: Vec<String> = self.pending.drain().collect();
        late.sort();
        for id in late {
            self.keep_previous(&id, last);
        }
    }
}

/// The steps of a scan. An answer is never tied to the scan that submitted its read: a scan given up at its deadline leaves its
/// reads running, the next scan's submit of the same key joins them, and their answers, when they come, are that next scan's.
impl super::MemoryState {
    fn scan_started(&mut self, deadline: u64) {
        self.inflight = true;
        self.deadline = deadline;
        self.acc = None;
    }

    /// Is a scan waiting for the Codex stage?
    fn wants_codex(&self) -> bool {
        self.inflight && self.acc.is_none()
    }

    fn projects_started(&mut self, ids: impl IntoIterator<Item = String>) {
        self.acc = Some(ScanAcc::new(ids));
    }

    /// The read of project `id` answered (`None`: refused or lost). True when the scan under way has every answer.
    fn project_answered(&mut self, id: &str, out: Option<ProjectScan>) -> bool {
        if !self.inflight {
            return false;
        }
        let Some(acc) = self.acc.as_mut() else {
            return false;
        };
        if !acc.pending.remove(id) {
            return false;
        }
        match out {
            Some(p) => {
                acc.summaries.extend(p.summary);
                acc.watches.extend(p.watches);
            }
            None => acc.keep_previous(id, &self.last),
        }
        acc.pending.is_empty()
    }

    /// The scan is over (done, given up or failed). True when a change came meanwhile: read again.
    fn scan_over(&mut self) -> bool {
        self.inflight = false;
        self.deadline = 0;
        self.acc = None;
        std::mem::take(&mut self.again)
    }
}

impl Engine {
    /// Something may have changed: read again after a quiet moment. Does nothing until a client asked for the counters.
    pub(crate) fn memory_touch(&mut self) {
        if self.memory.baseline && self.memory.dirty_at == 0 {
            self.memory.dirty_at = now_ms() + DEBOUNCE_MS;
        }
    }

    pub(crate) fn memory_next_wake(&self) -> Option<u64> {
        let m = &self.memory;
        if !m.baseline || self.demo_status.active {
            return None;
        }
        let next = if m.dirty_at != 0 {
            m.dirty_at
        } else {
            m.next_safety
        };
        Some(if m.inflight && m.deadline != 0 {
            next.min(m.deadline)
        } else {
            next
        })
    }

    pub(crate) fn memory_tick(&mut self, now: u64) {
        if !self.memory.baseline || self.demo_status.active {
            return;
        }
        if self.memory.inflight && self.memory.deadline != 0 && now >= self.memory.deadline {
            self.memory_scan_timeout();
        }
        let m = &mut self.memory;
        if m.dirty_at == 0 && now >= m.next_safety {
            m.dirty_at = now;
        }
        if m.dirty_at == 0 || now < m.dirty_at {
            return;
        }
        if m.inflight {
            m.again = true;
            m.dirty_at = 0;
            return;
        }
        m.dirty_at = 0;
        m.next_safety = now + SAFETY_MS;
        // Stage 1: the Codex counters, read once for all projects (domain `~/.codex`). Stage 2: one job per project, keyed by its
        // own root, so a project folder that waits for a permission never holds back `~/.claude` or the other projects.
        let codex = self.codex_memory_dir();
        let dir = codex.clone();
        let sent = self.guard.submit(
            "memory:codex".into(),
            &dir,
            move || load_codex_for_scan(&codex),
            move |e: &mut Engine, load| e.on_memory_codex(load),
        );
        // `Joined`: the read of a scan given up at its deadline still runs; its answer, when it comes, is this scan's.
        if matches!(sent, Submit::Accepted | Submit::Joined) {
            self.memory.scan_started(now + SCAN_DEADLINE_MS);
        }
    }

    fn on_memory_codex(&mut self, load: Option<CodexLoad>) {
        if !self.memory.wants_codex() {
            return;
        }
        let Some(load) = load else {
            self.memory_scan_over();
            return;
        };
        let load = std::sync::Arc::new(load);
        let jobs = self.memory_jobs();
        self.memory
            .projects_started(jobs.iter().map(|j| j.id.clone()));
        if jobs.is_empty() {
            self.memory_scan_done();
            return;
        }
        for job in jobs {
            let (id, root) = (job.id.clone(), PathBuf::from(&job.root));
            let (home, load) = (self.o.claude_home.clone(), load.clone());
            let sent = self.guard.submit(
                format!("memory:scan:{id}"),
                &root,
                move || scan_project(&job, &home, &load),
                {
                    let id = id.clone();
                    move |e: &mut Engine, out| e.on_memory_project(&id, out)
                },
            );
            // `Joined`: an earlier read of this folder (a scan given up at its deadline) still runs: its answer is this scan's.
            if matches!(sent, Submit::Rejected) {
                self.on_memory_project(&id, None);
            }
        }
    }

    fn on_memory_project(&mut self, id: &str, out: Option<ProjectScan>) {
        if self.memory.project_answered(id, out) {
            self.memory_scan_done();
        }
    }

    /// The scan's deadline passed: what arrived is applied, the folders still read keep their counters.
    fn memory_scan_timeout(&mut self) {
        let m = &mut self.memory;
        if let Some(acc) = m.acc.as_mut() {
            acc.give_up(&m.last);
        }
        self.memory_scan_done();
    }

    fn memory_scan_done(&mut self) {
        if let Some(acc) = self.memory.acc.take() {
            if !self.demo_status.active {
                self.memory_apply(acc);
            }
        }
        self.memory_scan_over();
    }

    fn memory_scan_over(&mut self) {
        if self.memory.scan_over() {
            self.memory_touch();
        }
    }

    /// Keeps the counters of a finished scan, pushes what changed, watches the folders found.
    fn memory_apply(&mut self, scan: ScanAcc) {
        let mut now_map: HashMap<String, (u64, u64)> = HashMap::new();
        for s in &scan.summaries {
            now_map.insert(s.project_id.clone(), (s.count, s.latest_at.unwrap_or(0)));
        }
        let mut changed: Vec<MemorySummary> = Vec::new();
        for s in &scan.summaries {
            if self.memory.last.get(&s.project_id) != now_map.get(&s.project_id) {
                changed.push(s.clone());
            }
        }
        for id in self.memory.last.keys() {
            if !now_map.contains_key(id) && self.projects.contains_key(id) {
                changed.push(MemorySummary {
                    project_id: id.clone(),
                    count: 0,
                    latest_at: None,
                });
            }
        }
        for summary in changed {
            self.emit(
                "memory.updated",
                Audience::All,
                None,
                &MemoryUpdatedEvent { summary },
            );
        }
        self.memory.last = now_map;
        for (dir, file) in scan.watches {
            if self.memory.watched.contains(&dir) {
                continue;
            }
            let token = self.local.new_token(Target::MemoryDir);
            if self.watcher.watch_file(file.as_raw_fd(), token).is_ok() {
                self.memory.watched.insert(dir);
                self.memory.files.push(file);
            } else {
                self.local.targets.remove(&token);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_never_answers_keeps_its_counter_and_holds_back_only_itself() {
        let last: HashMap<String, (u64, u64)> = [("prj_stuck".to_string(), (4, 90))].into();
        let mut acc = ScanAcc::new(["prj_ok".to_string(), "prj_stuck".to_string()]);
        // One project answered before the deadline.
        assert!(acc.pending.remove("prj_ok"));
        acc.summaries.push(MemorySummary {
            project_id: "prj_ok".into(),
            count: 2,
            latest_at: Some(10),
        });
        acc.give_up(&last);
        assert!(acc.pending.is_empty());
        let got: Vec<(&str, u64)> = acc
            .summaries
            .iter()
            .map(|s| (s.project_id.as_str(), s.count))
            .collect();
        assert_eq!(got, vec![("prj_ok", 2), ("prj_stuck", 4)]);
        // A project never counted before has nothing to keep.
        let mut acc = ScanAcc::new(["prj_new".to_string()]);
        acc.give_up(&last);
        assert!(acc.summaries.is_empty());
    }

    fn answer(id: &str, count: u64) -> Option<ProjectScan> {
        Some(ProjectScan {
            summary: Some(MemorySummary {
                project_id: id.into(),
                count,
                latest_at: None,
            }),
            watches: Vec::new(),
        })
    }

    #[test]
    fn a_codex_read_that_answers_after_its_scan_gave_up_is_used_by_the_next_scan() {
        let mut m = super::super::MemoryState::default();
        m.scan_started(30_000);
        // The deadline passes before Codex answers.
        assert!(!m.scan_over());
        assert!(
            !m.wants_codex(),
            "no scan under way: the answer waits for none"
        );
        // The next scan's submit joins the read still running: its late answer is this scan's.
        m.scan_started(60_000);
        assert!(m.wants_codex());
        m.projects_started(["prj_a".to_string()]);
        assert!(!m.wants_codex(), "the Codex stage is over");
    }

    #[test]
    fn a_project_read_that_answers_after_its_scan_gave_up_is_used_by_the_next_scan() {
        let mut m = super::super::MemoryState::default();
        m.last.insert("prj_slow".into(), (1, 0));
        m.scan_started(30_000);
        m.projects_started(["prj_a".to_string(), "prj_slow".to_string()]);
        assert!(!m.project_answered("prj_a", answer("prj_a", 2)));
        // The deadline: `prj_slow` keeps its counter, its read runs on.
        m.acc.as_mut().unwrap().give_up(&m.last);
        assert!(!m.scan_over());
        // Next scan: `prj_slow`'s submit joins the read still running, `prj_a` reads afresh.
        m.scan_started(60_000);
        m.projects_started(["prj_a".to_string(), "prj_slow".to_string()]);
        assert!(!m.project_answered("prj_a", answer("prj_a", 2)));
        // The earlier read finally answers: taken, and the scan is complete.
        assert!(m.project_answered("prj_slow", answer("prj_slow", 9)));
        let got: Vec<(&str, u64)> = m
            .acc
            .as_ref()
            .unwrap()
            .summaries
            .iter()
            .map(|s| (s.project_id.as_str(), s.count))
            .collect();
        assert_eq!(got, vec![("prj_a", 2), ("prj_slow", 9)]);
        // A second answer for the same project (or one with no scan under way) changes nothing.
        assert!(!m.project_answered("prj_slow", answer("prj_slow", 10)));
        m.scan_over();
        assert!(!m.project_answered("prj_a", answer("prj_a", 3)));
    }
}
