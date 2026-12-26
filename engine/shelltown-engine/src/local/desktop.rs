//! Shelltown follows what Claude Desktop shows (decision 0016), without ever writing to its files. The one exception is
//! `desktop_list.rs` (issue 103): with the person's consent given on the notch, new files of Shelltown's own, never the app's.
//!
//! * Desktop's index (`Application Support/Claude/claude-code-sessions/<account>/<org>/local_*.json`) is read on a
//!   dedicated thread, with caps, without following links, and watched by kqueue (folders and files): nothing is polled
//!   in a loop. If it is unreadable or absent, Shelltown behaves as before and says so once.
//! * `reconcile` applies the rule (`shelltown_core::visibility`) to each known session: hide, show again, active or
//!   archived according to `isArchived`, Desktop's title. It is stateless: it can be replayed at any time.
use super::Target;
use crate::desktop_list::own_entry_key;
use crate::engine::Engine;
use crate::guard::Submit;
use crate::util::{log, now_ms};
use shelltown_core::desktop::{self, DesktopIndex, DesktopSession};
use shelltown_core::protocol::SessionSource;
use shelltown_core::safeio::{open_dir, open_dir_follow, open_regular};
use shelltown_core::visibility::{self, Candidate, Verdict};
use shelltown_store::VisibilityRow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

/// Wait after an event before rereading the index: Desktop writes several files in a row.
const SETTLE_MS: u64 = 300;
const DIRS_MAX: usize = 8;
const WATCHES_MAX: usize = 96;

#[derive(Default)]
pub struct DesktopState {
    pub index: DesktopIndex,
    inflight: bool,
    again: bool,
    /// Time of the next requested read (0: none).
    pub scan_at: u64,
    cache: HashMap<PathBuf, (Fingerprint, Option<DesktopSession>)>,
    /// Files and folders opened for watching. Closing them removes the watch.
    watches: Vec<(u64, File)>,
    /// Last "archived" state of Desktop applied to each session: an archive done by hand in Shelltown holds
    /// until Desktop changes.
    applied_archived: HashMap<String, bool>,
    warned: bool,
    /// Transcripts present on disk according to the last history list, with the time that list began (ms).
    pub on_disk: Option<(u64, HashSet<String>)>,
    /// Untitled sessions whose transcript has already been reread to look for the first message (once per run).
    prompt_retried: HashSet<String>,
}

/// Fingerprint of a file: inode, modification time, size.
type Fingerprint = (u64, i64, u64);

/// What the dedicated thread reports: the already built index, and the files to watch.
pub struct DesktopScan {
    index: DesktopIndex,
    handles: Vec<File>,
    /// Files already read, by path: a file whose fingerprint has not changed is not reread.
    cache: HashMap<PathBuf, (Fingerprint, Option<DesktopSession>)>,
}

/// Reads a file if it fits within the per-file cap and what remains of the pass budget.
fn read_capped(file: &mut File, budget: &mut u64) -> Option<Vec<u8>> {
    let cap = desktop::FILE_MAX.min(*budget);
    let mut buf = Vec::new();
    file.by_ref().take(cap + 1).read_to_end(&mut buf).ok()?;
    let len = buf.len() as u64;
    *budget = budget.saturating_sub(len);
    (len <= cap).then_some(buf)
}

fn real_dirs(parent: &Path) -> Vec<PathBuf> {
    let Ok(listing) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = listing
        .flatten()
        .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs.truncate(DIRS_MAX);
    dirs
}

/// The nearest existing folder above `root`: we watch it for Desktop's arrival.
fn nearest_existing_dir(root: &Path) -> Option<File> {
    let mut at = root.to_path_buf();
    loop {
        if let Ok(dir) = open_dir_follow(&at) {
            return Some(dir);
        }
        if !at.pop() {
            return None;
        }
    }
}

/// Dedicated thread. Without a Desktop folder, the index is empty and we watch the nearest existing folder.
fn scan_desktop(
    root: &Path,
    mut cache: HashMap<PathBuf, (Fingerprint, Option<DesktopSession>)>,
) -> DesktopScan {
    use std::os::unix::fs::MetadataExt;
    let mut budget = desktop::TOTAL_MAX;
    let mut handles = Vec::new();
    let mut files: Vec<(String, Option<DesktopSession>)> = Vec::new();
    let mut archived: HashSet<String> = HashSet::new();
    let mut seen = HashMap::new();
    let root_is_dir = std::fs::symlink_metadata(root).is_ok_and(|m| m.is_dir());
    if root_is_dir {
        handles.extend(open_dir(root).ok());
    } else {
        handles.extend(nearest_existing_dir(root));
    }
    let accounts = if root_is_dir {
        real_dirs(root)
    } else {
        Vec::new()
    };
    for account in accounts {
        handles.extend(open_dir(&account).ok());
        for org in real_dirs(&account) {
            let Ok(dir) = open_dir(&org) else {
                continue;
            };
            handles.push(dir);
            let Ok(listing) = std::fs::read_dir(&org) else {
                continue;
            };
            for entry in listing.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let local = name.starts_with("local_") && name.ends_with(".json");
                if !local && name != "archived-sessions.idx" {
                    continue;
                }
                let path = entry.path();
                // Beyond the cap, a file counts as unreadable: the absence of a session proves nothing any more.
                let over = local && files.len() >= desktop::FILES_MAX;
                let Some(mut file) = (!over).then(|| open_regular(&path).ok()).flatten() else {
                    if local {
                        files.push((name.to_string(), None));
                    }
                    continue;
                };
                let print = file
                    .metadata()
                    .map(|m| {
                        (
                            m.ino(),
                            m.mtime_nsec() + m.mtime() * 1_000_000_000,
                            m.size(),
                        )
                    })
                    .ok();
                if local {
                    let cached = print.and_then(|p| {
                        cache
                            .remove(&path)
                            .filter(|(old, _)| *old == p)
                            .map(|c| c.1)
                    });
                    let parsed = match cached {
                        Some(parsed) => parsed,
                        None => match read_capped(&mut file, &mut budget) {
                            Some(bytes) => {
                                let parsed = desktop::parse_session(&bytes);
                                // Only a successful read is kept: a reached cap must not last.
                                if let Some(p) = print {
                                    seen.insert(path, (p, parsed.clone()));
                                }
                                parsed
                            }
                            None => None,
                        },
                    };
                    files.push((name.to_string(), parsed));
                } else if let Some(set) = read_capped(&mut file, &mut budget)
                    .and_then(|b| desktop::parse_archived_idx(&b))
                {
                    archived.extend(set);
                }
                if handles.len() < WATCHES_MAX {
                    handles.push(file);
                }
            }
        }
    }
    cache = seen;
    DesktopScan {
        index: DesktopIndex::from_parsed(&files, &archived),
        handles,
        cache,
    }
}

impl Engine {
    fn desktop_root(&self) -> PathBuf {
        Path::new(&self.o.home).join("Library/Application Support/Claude/claude-code-sessions")
    }

    pub(super) fn desktop_event(&mut self) {
        if self.local.desktop.scan_at == 0 {
            self.local.desktop.scan_at = now_ms() + SETTLE_MS;
        }
    }

    pub(super) fn desktop_tick(&mut self, now: u64) {
        let at = self.local.desktop.scan_at;
        if at != 0 && now >= at {
            self.local.desktop.scan_at = 0;
            self.desktop_scan();
        }
    }

    pub(super) fn desktop_scan(&mut self) {
        if self.local.desktop.inflight {
            self.local.desktop.again = true;
            return;
        }
        let root = self.desktop_root();
        let listed = root.clone();
        let cache = std::mem::take(&mut self.local.desktop.cache);
        let sent = self.guard.submit(
            "scan:desktop".into(),
            &root,
            move || scan_desktop(&listed, cache),
            move |e: &mut Engine, found| e.on_desktop_scanned(found),
        );
        match sent {
            Submit::Accepted | Submit::Joined => self.local.desktop.inflight = true,
            Submit::Rejected => self.local.desktop.scan_at = now_ms() + 5_000,
        }
    }

    fn on_desktop_scanned(&mut self, found: Option<DesktopScan>) {
        self.local.desktop.inflight = false;
        let again = std::mem::take(&mut self.local.desktop.again);
        match found {
            // No answer in time: we come back later, the known state does not change.
            None => self.local.desktop.scan_at = now_ms() + 5_000,
            Some(scan) => self.apply_desktop_scan(scan),
        }
        if again {
            self.desktop_scan();
        }
    }

    fn apply_desktop_scan(&mut self, scan: DesktopScan) {
        for (token, _) in std::mem::take(&mut self.local.desktop.watches) {
            self.local.targets.remove(&token);
        }
        for handle in scan.handles {
            let token = self.local.new_token(Target::Desktop);
            if self.watcher.watch_file(handle.as_raw_fd(), token).is_ok() {
                self.local.desktop.watches.push((token, handle));
            } else {
                self.local.targets.remove(&token);
            }
        }
        self.local.desktop.cache = scan.cache;
        if scan.index.has_problem() && !self.local.desktop.warned {
            self.local.desktop.warned = true;
            let detail = format!(
                "{} unreadable files out of {}",
                scan.index.unreadable, scan.index.files
            );
            log("desktop.index", &detail);
            self.journal("adapter", "desktop.index_unreadable", &detail);
        }
        let index = scan.index;
        self.local.desktop.index = index;
        self.reconcile_visibility();
    }

    // --- Titles --------------------------------------------------------------------------------------------------

    /// The title to show: Desktop's if it has one, otherwise the proposed title if it is not an identifier.
    pub(super) fn title_for(&self, uuid: &str, proposed: Option<&str>) -> Option<String> {
        let sid = self.local.by_provider.get(uuid);
        self.desktop_title(uuid, || sid.is_some_and(|sid| self.started_here(sid)))
            .or_else(|| proposed.and_then(desktop::clean_title))
    }

    /// Desktop's title of a session. In an entry Shelltown wrote (`desktop_entry_ours`), a title made up there (Shelltown's
    /// placeholder, or the app's own guess) names nothing, and the CLI's own title wins over it; one the person or the model gave in
    /// the app still counts (issue 151).
    fn desktop_title(&self, uuid: &str, started_here: impl FnOnce() -> bool) -> Option<String> {
        let d = self.local.desktop.index.get(uuid)?;
        if d.auto_title && self.desktop_entry_ours(uuid, d, started_here) {
            return None;
        }
        d.title.clone()
    }

    /// Is `d`, the app's entry of a conversation, one Shelltown wrote (`desktop_list.rs`)? Its title and its "not archived" are then
    /// Shelltown's own word, not the app's (issue 151). The store keeps each entry Shelltown writes (`own_entry_key`). An entry of a
    /// conversation Shelltown started (`started_here`) can only be its own too, one written before the store kept them included;
    /// that of a conversation taken over from the app is the app's, though Shelltown runs the conversation now.
    fn desktop_entry_ours(
        &self,
        uuid: &str,
        d: &DesktopSession,
        started_here: impl FnOnce() -> bool,
    ) -> bool {
        (d.entry_id.is_some() && self.store.meta(&own_entry_key(uuid)).ok().flatten() == d.entry_id)
            || started_here()
    }

    /// Did Shelltown start this conversation (a Claude Code conversation or a discussion it launched)? Its row keeps the source it
    /// was first saved with: one taken over from the app or a terminal keeps theirs. A session not saved yet is a new one.
    fn started_here(&self, sid: &str) -> bool {
        match self
            .store
            .visibility_rows(Some(sid))
            .ok()
            .and_then(|rows| rows.into_iter().next())
        {
            Some(row) => self.row_started_here(&row),
            None => self
                .sessions
                .get(sid)
                .is_some_and(|e| crate::sessions::claude_launched_here(e.session.source)),
        }
    }

    /// `started_here` for a row of the store: launched here (`visibility::driven_here`), or a discussion.
    fn row_started_here(&self, row: &VisibilityRow) -> bool {
        let spawned = row.source == SessionSource::ClaudeSpawned.as_str();
        visibility::driven_here(spawned, row.cwd.as_deref(), &self.o.data_dir)
            || row.source == SessionSource::Discussion.as_str()
    }

    /// A session that Desktop shows as not archived is not moved to the archives by Shelltown.
    pub(crate) fn desktop_keeps_active(&self, uuid: Option<&str>) -> bool {
        uuid.and_then(|u| self.local.desktop.index.get(u))
            .is_some_and(|d| !d.archived)
    }

    /// Sessions read before the first message was kept have neither a title nor an excerpt: we reread their transcript once.
    pub(super) fn reread_untitled(&mut self) {
        let Ok(rows) = self.store.visibility_rows(None) else {
            return;
        };
        for row in rows {
            if !row.hidden
                && !row.title_is_custom
                && row
                    .title
                    .as_deref()
                    .and_then(desktop::clean_title)
                    .is_none()
                && row.first_prompt.is_none()
                && row.entrypoint.is_some()
                && self
                    .local
                    .desktop
                    .prompt_retried
                    .insert(row.provider_id.clone())
            {
                if let Err(e) = self.store.cursor_forget(&row.provider_id) {
                    log("store.cursor_forget", &e.to_string());
                }
            }
        }
    }

    // --- Rule ----------------------------------------------------------------------------------------------------

    /// Should a live session (session file, `claude agents`) be ignored?
    pub(super) fn live_hidden(
        &self,
        uuid: &str,
        entrypoint: Option<&str>,
        cwd: Option<&str>,
    ) -> bool {
        let own = &self.o.data_dir;
        let spawned = self
            .local
            .by_provider
            .get(uuid)
            .and_then(|id| self.sessions.get(id))
            .is_some_and(|e| e.session.source == SessionSource::ClaudeSpawned);
        let driven = visibility::driven_here(spawned, cwd, own);
        let candidate = Candidate {
            entrypoint,
            cwd,
            driven_here: driven,
            ..Candidate::default()
        };
        matches!(
            visibility::decide(
                &candidate,
                uuid,
                &self.local.desktop.index,
                own,
                &self.visibility_prefs()
            ),
            Verdict::Hide(_)
        )
    }

    /// The choices from Settings (decision 0019); when absent, the rule of decision 0016.
    pub(crate) fn visibility_prefs(&self) -> visibility::Prefs {
        let d = visibility::Prefs::default();
        let get = |key: &str, default: bool| self.settings.engine_bool(key, default);
        visibility::Prefs {
            follow_desktop: get("visibility.followDesktop", d.follow_desktop),
            terminal: get("visibility.terminal", d.terminal),
            other_instance: get("visibility.otherInstance", d.other_instance),
            temp_scripts: get("visibility.tempScripts", d.temp_scripts),
        }
    }

    /// A visibility choice has changed: the rule is replayed on Claude's sessions and on Codex's threads.
    pub(crate) fn visibility_changed(&mut self) {
        self.reconcile_visibility();
        if self.codex_enabled() {
            self.codex_scan();
        }
    }

    pub(super) fn reconcile_visibility(&mut self) {
        self.reconcile(None);
    }

    pub(super) fn reconcile_one(&mut self, id: &str) {
        self.reconcile(Some(id));
    }

    fn reconcile(&mut self, only: Option<&str>) {
        if !self.o.local {
            return;
        }
        let rows = match self.store.visibility_rows(only) {
            Ok(rows) => rows,
            Err(e) => {
                log("store.visibility_rows", &e.to_string());
                return;
            }
        };
        for row in rows {
            self.reconcile_row(row);
        }
        // A session read or decided on: its project's last use, or whether it is shown at all, may follow.
        self.projects_changed();
    }

    fn reconcile_row(&mut self, mut row: VisibilityRow) {
        // Codex threads have their own rule (`codexwatch`): Desktop's would wrongly hide them.
        if row.source == SessionSource::Codex.as_str() {
            return;
        }
        let own = self.o.data_dir.clone();
        let driven = visibility::driven_here(
            row.source == SessionSource::ClaudeSpawned.as_str(),
            row.cwd.as_deref(),
            &own,
        );
        // A transcript read after the list began may have been written after it too: only a list made since says it is gone.
        let missing = self
            .local
            .desktop
            .on_disk
            .as_ref()
            .is_some_and(|(listed_at, set)| {
                !set.contains(&row.provider_id)
                    && row.transcript_read_at.is_none_or(|at| at < *listed_at)
            });
        let candidate = Candidate {
            entrypoint: row.entrypoint.as_deref(),
            entry_kind: row.entry.as_deref(),
            cwd: row.cwd.as_deref(),
            transcript_missing: missing,
            driven_here: driven,
        };
        let prefs = self.visibility_prefs();
        let verdict = visibility::decide(
            &candidate,
            &row.provider_id,
            &self.local.desktop.index,
            &own,
            &prefs,
        );
        if matches!(verdict, Verdict::Hide(_)) {
            if !row.hidden {
                self.hide_session(&row.id);
            }
            return;
        }
        if row.hidden {
            if let Err(e) = self.store.set_hidden(&row.id, false) {
                log("store.set_hidden", &e.to_string());
                return;
            }
            row.hidden = false;
            // Back from hidden: Desktop's state must be applied again, even if it has not changed in the meantime.
            self.local.desktop.applied_archived.remove(&row.provider_id);
        }
        if let Some((archived, ours)) = self
            .local
            .desktop
            .index
            .get(&row.provider_id)
            .filter(|_| prefs.follow_desktop)
            .map(|d| {
                (
                    d.archived,
                    self.desktop_entry_ours(&row.provider_id, d, || self.row_started_here(&row)),
                )
            })
        {
            self.follow_desktop_archive(&row, archived, ours);
        }
        // What Shelltown holds in memory is authoritative: the database may be one cycle behind.
        let (custom, current) = match self.sessions.get(&row.id) {
            Some(e) => (e.title_is_custom, e.session.title.clone()),
            None => (row.title_is_custom, row.title.clone()),
        };
        if custom {
            return;
        }
        let wanted = self
            .desktop_title(&row.provider_id, || self.row_started_here(&row))
            .or_else(|| desktop::fallback_title(current.as_deref(), row.first_prompt.as_deref()));
        if wanted != current {
            self.set_title(&row.id, wanted);
        }
    }

    /// Active or archived like Desktop, when Desktop has changed since last time (or the first time we see it). An entry Shelltown
    /// wrote (`ours`, `desktop_entry_ours`) says "not archived" as it was written (`desktop_list.rs`): only a change the app makes to
    /// it counts, never its first sight after a start, which brought back a conversation the person had archived (issue 151).
    fn follow_desktop_archive(&mut self, row: &VisibilityRow, archived: bool, ours: bool) {
        let previous = self
            .local
            .desktop
            .applied_archived
            .insert(row.provider_id.clone(), archived)
            .or(ours.then_some(false));
        if previous == Some(archived) {
            return;
        }
        if !archived {
            if self.sessions.contains_key(&row.id) {
                return;
            }
            if let Err(e) = self.unarchive(&row.id) {
                log("desktop.unarchive", &format!("{e:?}"));
            }
        } else if let Some(entry) = self.sessions.get(&row.id) {
            // A session that has a live process stays where it works.
            if !entry.demo && entry.session.process_alive != Some(true) {
                self.archive_session(&row.id, now_ms());
            }
        }
    }

    /// Removes a session from the world and from the archives without touching its messages or the transcript.
    pub(crate) fn hide_session(&mut self, id: &str) {
        if self.sessions.contains_key(id) {
            self.archive_session(id, now_ms());
        }
        if let Err(e) = self.store.set_hidden(id, true) {
            log("store.set_hidden", &e.to_string());
        }
        self.projects_changed();
    }

    pub(super) fn set_title(&mut self, id: &str, title: Option<String>) {
        if let Some(entry) = self.sessions.get_mut(id) {
            entry.session.title = title;
            self.session_changed(id, false);
            return;
        }
        let Ok(Some(row)) = self.store.session(id) else {
            return;
        };
        let mut session = row.session;
        session.title = title;
        if let Err(e) =
            self.store
                .save_session(&session, row.provider_id.as_deref(), row.title_is_custom)
        {
            log("store.save_session", &e.to_string());
        }
    }
}
