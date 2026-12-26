//! Which projects are the person's (`Project.listed`, the rule is in the protocol): the folders Claude Desktop would offer, not
//! every folder a transcript ever named. Every project stays known, to the engine and to the page (rooms, archives, memories
//! and permissions keep it); only the flag and `lastActiveAt` (the last use of its conversations, not when Shelltown read
//! them) are worked out here, a moment after something that decides them changed.
use crate::engine::{Audience, Engine};
use crate::util::{log, now_ms};
use shelltown_core::protocol::*;
use shelltown_core::visibility::{is_app_data_dir, is_temp_location};
use std::collections::HashMap;
use std::path::Path;

const SETTLE_MS: u64 = 200;
/// While the history is read, every transcript changes something: worked out less often.
const SETTLE_INDEXING_MS: u64 = 3_000;

impl Engine {
    /// Something that decides which projects are the person's changed: worked out again shortly.
    pub(crate) fn projects_changed(&mut self) {
        if self.projects_refresh_at == 0 {
            let settle = if self.local.indexing {
                SETTLE_INDEXING_MS
            } else {
                SETTLE_MS
            };
            self.projects_refresh_at = now_ms() + settle;
        }
    }

    pub(crate) fn projects_tick(&mut self, now: u64) {
        if self.projects_refresh_at != 0 && now >= self.projects_refresh_at {
            self.offer_projects();
        }
    }

    /// The location part of the rule: not a temporary folder, not one an application keeps for itself.
    pub(crate) fn folder_is_theirs(&self, root: &str) -> bool {
        !is_temp_location(root, Path::new(&self.o.home)) && !is_app_data_dir(root, &self.o.data_dir)
    }

    /// Works out `listed` and `lastActiveAt` of every real project, and tells the page about those that changed.
    pub(crate) fn offer_projects(&mut self) {
        self.projects_refresh_at = 0;
        let usage = self.store.project_usage().unwrap_or_else(|e| {
            log("store.project_usage", &e.to_string());
            HashMap::new()
        });
        // Conversations in the office, with their last activity.
        let mut in_office: HashMap<String, u64> = HashMap::new();
        for e in self
            .sessions
            .values()
            .filter(|e| !e.demo && !e.session.archived)
        {
            if let Some(p) = &e.session.project_id {
                let at = e
                    .session
                    .last_signal_at
                    .unwrap_or(0)
                    .max(e.session.started_at);
                let best = in_office.entry(p.clone()).or_default();
                *best = (*best).max(at);
            }
        }
        let mut changed = Vec::new();
        let mut to_check = Vec::new();
        for (id, entry) in &self.projects {
            if entry.demo {
                continue;
            }
            let used = usage.get(id);
            let active = in_office.get(id).copied();
            let last = [used.and_then(|u| u.last_used), active, entry.chosen]
                .into_iter()
                .flatten()
                .max()
                .or(entry.project.last_active_at);
            let listed = if entry.project.archived == Some(true) {
                false
            } else if active.is_some() || entry.project.kind == ProjectKind::Virtual {
                true
            } else if let Some(root) = entry.root.as_deref() {
                // A folder whose conversations are all hidden (deleted in Desktop, a bench) is not theirs; one with none
                // yet is, and so is one the person just chose. A folder not read yet counts as there until it is read.
                let candidate = entry.chosen.is_some()
                    || (self.folder_is_theirs(root) && used.is_none_or(|u| u.shown > 0));
                if candidate && entry.exists.is_none() {
                    to_check.push((id.clone(), root.to_string()));
                }
                candidate && entry.exists != Some(false)
            } else {
                // No folder to start a session in.
                false
            };
            let flag = listed.then_some(true);
            if entry.project.listed != flag || entry.project.last_active_at != last {
                changed.push((id.clone(), flag, last));
            }
        }
        for (id, flag, last) in changed {
            let Some(entry) = self.projects.get_mut(&id) else {
                continue;
            };
            let stored = entry.project.last_active_at != last;
            entry.project.listed = flag;
            entry.project.last_active_at = last;
            let (project, root) = (entry.project.clone(), entry.root.clone());
            if stored {
                if let Err(e) = self.store.save_project(&project, root.as_deref()) {
                    log("store.save_project", &e.to_string());
                }
            }
            self.emit(
                "project.updated",
                Audience::All,
                None,
                &ProjectUpdatedEvent { project },
            );
        }
        self.check_project_folders(to_check);
    }

    /// Are the folders still there? One read on a dedicated thread for all of them (a folder in Documents can wait for a
    /// system prompt; the other reads of the engine are not held up). Only "no such folder" counts as gone: a refused access
    /// (a protected folder not granted yet) proves nothing. One batch at a time; what is left unread is asked again at the
    /// next change. Read once per run.
    fn check_project_folders(&mut self, folders: Vec<(String, String)>) {
        let Some(first) = folders.first().map(|(_, root)| root.clone()) else {
            return;
        };
        let (ids, roots): (Vec<String>, Vec<String>) = folders.into_iter().unzip();
        self.guard.submit(
            "exists:projects".into(),
            Path::new(&first),
            move || {
                roots
                    .iter()
                    .map(|root| match std::fs::metadata(root) {
                        Ok(meta) => meta.is_dir(),
                        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
                    })
                    .collect::<Vec<bool>>()
            },
            move |e: &mut Engine, found| {
                let Some(found) = found else { return };
                for (id, exists) in ids.iter().zip(found) {
                    if let Some(entry) = e.projects.get_mut(id) {
                        entry.exists = Some(exists);
                    }
                }
                e.projects_changed();
            },
        );
    }
}
