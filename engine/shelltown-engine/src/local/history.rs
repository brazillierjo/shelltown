//! History: the transcripts of past conversations, indexed in the background into sessions filed in the archives. Listed on
//! a dedicated thread (only what grew is read again), read a slice at a time, at most 5% of one core (budgets L7, L8).
use super::{model_label, HistoryJob, StoreLookup, FILE_WAIT, SLICE_BYTES};
use crate::engine::Engine;
use crate::guard::Submit;
use crate::util::{log, now_ms};
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::safeio::open_regular_owned;
use shelltown_core::sessionfile::{is_strict_uuid, EntryKind};
use shelltown_core::transcript::{
    AggConfig, AggState, Aggregator, Batch, ReadOutcome, TailReader, TranscriptEvent,
};
use shelltown_store::Cursor;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Transcripts to index, and all those that exist (`None` when a folder could not be listed).
type HistoryListing = (Vec<(String, PathBuf)>, Option<HashSet<String>>);

impl Engine {
    /// Scan of metadata only: nothing is read here (budget L7). Done on a dedicated thread.
    pub(super) fn history_scan(&mut self) {
        self.local.next_history_scan = now_ms() + 3_600_000;
        if self.local.history_listing {
            return;
        }
        self.reread_untitled();
        let cursors: HashMap<String, u64> = self
            .store
            .cursors()
            .map(|c| c.into_iter().map(|k| (k.key, k.offset)).collect())
            .unwrap_or_default();
        let projects = self.local.projects_path.clone();
        let listed = projects.clone();
        let started = Instant::now();
        let listed_at = now_ms();
        let sent = self.guard.submit(
            "scan:history".into(),
            &projects,
            move || list_history(&listed, &cursors),
            move |e: &mut Engine, found| e.on_history_listed(found, started, listed_at),
        );
        match sent {
            Submit::Accepted | Submit::Joined => self.local.history_listing = true,
            Submit::Rejected => self.local.next_history_scan = now_ms() + 30_000,
        }
    }

    fn on_history_listed(
        &mut self,
        found: Option<Option<HistoryListing>>,
        _started: Instant,
        listed_at: u64,
    ) {
        self.local.history_listing = false;
        let (list, on_disk) = match found {
            Some(Some(listed)) => listed,
            Some(None) => return,
            None => {
                self.local.next_history_scan = now_ms() + 30_000;
                return;
            }
        };
        // An incomplete list proves nothing gone: the previous one stays, with its own time.
        if let Some(on_disk) = on_disk {
            self.local.desktop.on_disk = Some((listed_at, on_disk));
        }
        self.reconcile_visibility();
        // A hidden session (decision 0016) is no longer read.
        let hidden = self.store.hidden_providers().unwrap_or_default();
        for (uuid, path) in list {
            if hidden.contains(&uuid)
                || self.local.tails.contains_key(&uuid)
                || self.local.pending.contains_key(&uuid)
            {
                continue;
            }
            self.local.history_queue.push_back((uuid, path));
        }
        self.local.indexing = !self.local.history_queue.is_empty();
        // Budget L7. Nothing but numbers.
        #[cfg(feature = "test-tools")]
        log(
            "history.scan",
            &format!(
                "{} files in {} ms",
                self.local.history_queue.len(),
                _started.elapsed().as_millis()
            ),
        );
    }

    /// Background indexing: one slice, then a pause nineteen times longer, so 5% of one core at most (budget L8).
    pub(super) fn history_step(&mut self, now: u64) {
        // Loaded machine (three quarters of the cores busy): we wait, the history is not urgent.
        let mut load = [0f64; 1];
        let cores = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as f64;
        if !self.o.history_any_load
            && unsafe { libc::getloadavg(load.as_mut_ptr(), 1) } == 1
            && load[0] > cores * 0.75
        {
            self.local.next_history_at = now + 2_000;
            return;
        }
        let started = Instant::now();
        if self.local.history_job.is_none() {
            let Some((uuid, path)) = self.local.history_queue.pop_front() else {
                self.local.indexing = false;
                return;
            };
            self.local.history_job = self.history_open(&uuid, &path, now);
        }
        if let Some(mut job) = self.local.history_job.take() {
            let outcome = {
                let agg = &mut job.agg;
                let reader = &mut job.reader;
                let file = &job.file;
                let mut lookup = StoreLookup(&self.store);
                reader.read_some(file, SLICE_BYTES, &mut |line: &[u8]| {
                    agg.ingest(line, &mut lookup, now);
                })
            };
            let batch = job.agg.finish_batch();
            self.history_apply(&mut job, batch, now);
            if matches!(outcome, Ok(ReadOutcome::More)) {
                self.local.history_job = Some(job);
            } else {
                match self
                    .store
                    .save_session(&job.session, Some(&job.uuid), job.title_is_custom)
                {
                    // The session is known: we now decide what to show of it.
                    Ok(()) => self.reconcile_one(&job.session.id),
                    Err(e) => log("store.save_session", &e.to_string()),
                }
            }
        }
        self.local.indexing =
            self.local.history_job.is_some() || !self.local.history_queue.is_empty();
        let spent = started.elapsed().as_millis() as u64;
        self.local.next_history_at = now_ms() + (spent.max(1) * 19).max(20);
    }

    fn history_open(&mut self, uuid: &str, path: &Path, now: u64) -> Option<HistoryJob> {
        let (opened, uid) = (path.to_path_buf(), self.local.uid);
        let file = self
            .guard
            .call(format!("history:{uuid}"), path, FILE_WAIT, move || {
                open_regular_owned(&opened, uid).ok()
            })
            .ok()
            .flatten()?;
        let known = self.store.session_for_provider(uuid).ok().flatten();
        let mut title_is_custom = false;
        let session = match known
            .as_ref()
            .and_then(|id| self.store.session(id).ok().flatten())
        {
            Some(row) if self.sessions.contains_key(&row.session.id) => return None,
            Some(row) => {
                title_is_custom = row.title_is_custom;
                row.session
            }
            None => {
                let id = format!("ses_{}", random_hex(12));
                let mut s = self.base_session(&id, uuid, EntryKind::Unknown, None, None, now, now);
                s.room_id = self.hotdesks_room();
                s.state_reason = Some(Label::new("state.history_only"));
                s.state_source = StateSource::Transcript;
                s.archived = true;
                s.archived_at = Some(now);
                s.process_alive = Some(false);
                s
            }
        };
        let cursor = self.store.cursor_get(uuid).ok().flatten();
        let (offset, identity, state) = match cursor {
            Some(c) => (
                c.offset,
                Some((c.dev, c.ino)),
                serde_json::from_str::<AggState>(&c.state).unwrap_or_default(),
            ),
            None => (0, None, AggState::default()),
        };
        let cfg = AggConfig {
            session_id: session.id.clone(),
            provider_session: uuid.to_string(),
            subagent_id: None,
            project_root: None,
            home: self.o.home.clone(),
            keep_content: true,
        };
        Some(HistoryJob {
            uuid: uuid.to_string(),
            session,
            title_is_custom,
            file,
            reader: TailReader::resume(offset, identity),
            agg: Aggregator::new(cfg, state),
            seen_project: false,
        })
    }

    fn history_apply(&mut self, job: &mut HistoryJob, batch: Batch, now: u64) {
        self.stats.lines_parsed += batch.lines_parsed;
        self.stats.lines_ignored += batch.lines_ignored;
        self.stats.lines_broken += batch.lines_broken;
        let mut messages = batch.messages;
        let rev = self.seq;
        for m in &mut messages {
            m.rev = rev;
        }
        let cursor = Cursor {
            key: job.uuid.clone(),
            session_id: job.session.id.clone(),
            offset: job.reader.consumed(),
            dev: job.reader.identity().map_or(0, |i| i.0),
            ino: job.reader.identity().map_or(0, |i| i.1),
            size: job.reader.consumed(),
            mtime: now,
            state: serde_json::to_string(job.agg.state()).unwrap_or_default(),
        };
        let mut first_at: Option<u64> = None;
        for m in &messages {
            first_at = Some(first_at.map_or(m.created_at, |f| f.min(m.created_at)));
        }
        self.store.batch(|s| {
            for m in &mut messages {
                let _ = s.put_message(m);
            }
            let _ = s.cursor_put(&cursor);
        });
        if let Some(first) = first_at {
            if job.session.started_at > first {
                job.session.started_at = first;
            }
        }
        job.session.stats.messages = job.agg.state().messages;
        job.session.stats.turns = Some(job.agg.state().turns);
        for event in batch.events {
            match event {
                TranscriptEvent::Cwd(cwd) if !job.seen_project => {
                    job.seen_project = true;
                    // Project not read yet: the session is filed without a project, and takes it at the read's reply.
                    if let Some((project_id, room, branch, worktree, workdir)) =
                        self.history_placement(&job.session.id, &cwd, now)
                    {
                        job.session.project_id = project_id;
                        job.session.room_id = room;
                        job.session.branch = branch;
                        job.session.worktree = worktree;
                        job.session.workdir = workdir;
                    }
                }
                TranscriptEvent::Title { text, .. } if !job.title_is_custom => {
                    if let Some(title) = self.title_for(&job.uuid, Some(&text)) {
                        job.session.title = Some(title);
                    }
                }
                TranscriptEvent::Usage {
                    at,
                    model,
                    context_tokens,
                    ..
                } => {
                    job.session.context = Some(ContextUsage {
                        used_tokens: context_tokens,
                        max_tokens: None,
                        percent: None,
                        exact: false,
                        source: ContextUsageSource::Usage,
                        as_of: at,
                    });
                    if let Some(model) = model {
                        job.session.model = Some(ModelInfo {
                            label: model_label(&model),
                            id: model,
                        });
                    }
                }
                TranscriptEvent::Cost {
                    at,
                    usd,
                    lines_added,
                    lines_removed,
                    duration_ms,
                } => {
                    job.session.cost = Some(CostInfo {
                        usd,
                        estimated: true,
                        source: CostInfoSource::CostState,
                        as_of: at,
                    });
                    job.session.stats.lines_added = lines_added;
                    job.session.stats.lines_removed = lines_removed;
                    job.session.duration_ms = duration_ms;
                }
                TranscriptEvent::PermissionMode(mode) => job.session.permission_mode = Some(mode),
                TranscriptEvent::MediaInline { media, bytes } => {
                    let _ = self
                        .store
                        .media_put(&media, &job.session.id, Some(&bytes), None);
                }
                TranscriptEvent::PersistedOutput {
                    media, file_name, ..
                } => {
                    let _ = self
                        .store
                        .media_put(&media, &job.session.id, None, Some(&file_name));
                }
                TranscriptEvent::FileTouched(path) => {
                    let _ = self.store.file_touched(&job.session.id, &path);
                }
                _ => {}
            }
        }
    }
}

/// Transcript files to index: those whose size is not the one already read. Dedicated thread.
/// Also returns all the transcripts present, to know which have disappeared, unless a folder could not be listed: then
/// nothing can be said to be gone.
fn list_history(projects: &Path, cursors: &HashMap<String, u64>) -> Option<HistoryListing> {
    let mut out = Vec::new();
    let mut present = HashSet::new();
    let mut complete = true;
    for project in std::fs::read_dir(projects).ok()? {
        let Ok(project) = project else {
            complete = false;
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(project.path()) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(project.path()) else {
            complete = false;
            continue;
        };
        for file in files {
            let Ok(file) = file else {
                complete = false;
                continue;
            };
            let name = file.file_name();
            let Some(uuid) = name.to_str().and_then(|n| n.strip_suffix(".jsonl")) else {
                continue;
            };
            if !is_strict_uuid(uuid) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(file.path()) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            present.insert(uuid.to_string());
            if cursors.get(uuid).copied() == Some(meta.len()) {
                continue;
            }
            out.push((uuid.to_string(), file.path()));
        }
    }
    Some((out, complete.then_some(present)))
}
