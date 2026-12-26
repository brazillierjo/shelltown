//! Room of a session: the project is read on a dedicated thread, never on the engine thread.
//!
//! Reading `.git` of a folder inside the Documents folder can hang waiting for the answer to a system prompt (macOS). The
//! engine therefore never waits for it:
//! * a folder already read is in `known`: real room, right away;
//! * otherwise the read goes out on a thread (`guard`). A new session waits for its answer for `DETECT_WAIT_MS` at most
//!   ("parked", blocking nobody), then is shown in a provisional room deduced from the path;
//! * the answer, if it comes, moves the session into its real room and updates branch and worktree;
//! * a read refused by `guard` (stuck domain) is retried every `RETRY_MS`, and as soon as another one succeeds.
use super::SessionFile;
use crate::engine::{Audience, Engine, ProjectEntry};
use crate::guard::Submit;
use crate::util::{log, now_ms};
use shelltown_core::gitdetect::{
    detect_project, provisional_project, DetectedProject, ProjectKind as GitKind,
};
use shelltown_core::neutralize::{clip_chars, neutralize_line};
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// How long a new session waits for its project before being shown in a provisional room.
pub const DETECT_WAIT_MS: u64 = 150;
const RETRY_MS: u64 = 5_000;
const KNOWN_MAX: usize = 4_096;
/// An older result is still served right away, and the read is redone in the background.
const FRESH_MS: u64 = 30_000;
/// How long to wait for a project read requested by a person (creating a session), on a dedicated thread.
const DETECT_NOW_WAIT: std::time::Duration = std::time::Duration::from_millis(400);

pub type Placement = (
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Session file read, whose session is waiting to learn its project.
pub struct Parked {
    pub file: SessionFile,
    pub fingerprint: (u64, i64, u64),
    pub deadline: u64,
}

#[derive(Default)]
pub struct PlaceState {
    /// Last result per working folder. `None`: not a project (path refused).
    known: HashMap<String, (Option<DetectedProject>, u64)>,
    inflight: HashSet<String>,
    /// Folders whose read could not start or did not succeed.
    wanting: HashSet<String>,
    retry_at: u64,
    pub parked: HashMap<i32, Parked>,
    /// History sessions filed without a project while waiting for the read, per folder.
    history_fix: HashMap<String, Vec<String>>,
    /// Projects created by path deduction in this run: the real read may contradict them.
    provisional: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detect {
    Cached,
    Pending,
    Refused,
}

enum Spot {
    /// No project: the home folder or above, Shelltown's own discussions folder, a scratch chat.
    Hotdesks,
    Real(DetectedProject),
    Unknown,
}

impl Engine {
    /// The place of a session with no project: the Hot desks room.
    pub(crate) fn hotdesks_placement(&mut self) -> Placement {
        let room = self.hotdesks_room();
        (None, room, None, None, None)
    }

    /// Starts reading the project of this folder on a dedicated thread, unless it is already done or in progress.
    pub(crate) fn request_detect(&mut self, cwd: &str, force: bool) -> Detect {
        if !force
            && self
                .local
                .place
                .known
                .get(cwd)
                .is_some_and(|(_, at)| now_ms().saturating_sub(*at) < FRESH_MS)
        {
            return Detect::Cached;
        }
        if self.local.place.inflight.contains(cwd) {
            return Detect::Pending;
        }
        let (read, back) = (cwd.to_string(), cwd.to_string());
        let sent = self.guard.submit(
            format!("detect:{cwd}"),
            Path::new(cwd),
            move || detect_project(Path::new(&read)),
            move |e: &mut Engine, found| e.on_detected(&back, found),
        );
        match sent {
            Submit::Accepted | Submit::Joined => {
                self.local.place.inflight.insert(cwd.to_string());
                self.local.place.wanting.remove(cwd);
                Detect::Pending
            }
            Submit::Rejected => {
                if self.local.place.wanting.insert(cwd.to_string())
                    && self.local.place.wanting.len() == 1
                {
                    // Numbers only: no path.
                    let stats = self.guard.stats();
                    log(
                        "place.wedged",
                        &format!(
                            "project read refused: {} thread(s) stuck out of {}",
                            stats.stuck, stats.threads
                        ),
                    );
                }
                if self.local.place.retry_at == 0 {
                    self.local.place.retry_at = now_ms() + RETRY_MS;
                }
                Detect::Refused
            }
        }
    }

    /// A read already done elsewhere (chosen folder, validated on a dedicated thread): the real room, without a new read.
    pub(crate) fn seed_detected(&mut self, cwd: &str, found: Option<DetectedProject>) {
        self.local
            .place
            .known
            .insert(cwd.to_string(), (found, now_ms()));
    }

    /// For a session the person has just created: the project read is awaited for `DETECT_NOW_WAIT` at most, on a dedicated
    /// thread. Without an answer in time, the room is provisional and the read continues in the background.
    pub(crate) fn detect_bounded(&mut self, cwd: &str) {
        if self
            .local
            .place
            .known
            .get(cwd)
            .is_some_and(|(_, at)| now_ms().saturating_sub(*at) < FRESH_MS)
        {
            return;
        }
        let read = cwd.to_string();
        match self.guard.call(
            format!("detect-now:{cwd}"),
            Path::new(cwd),
            DETECT_NOW_WAIT,
            move || detect_project(Path::new(&read)),
        ) {
            Ok(found) => self.seed_detected(cwd, found),
            Err(_) => {
                self.request_detect(cwd, false);
            }
        }
    }

    /// Result of a read. `None`: the read was refused in the queue.
    pub(crate) fn on_detected(&mut self, cwd: &str, found: Option<Option<DetectedProject>>) {
        let now = now_ms();
        self.local.place.inflight.remove(cwd);
        match found {
            None => {
                self.local.place.wanting.insert(cwd.to_string());
                if self.local.place.retry_at == 0 {
                    self.local.place.retry_at = now + RETRY_MS;
                }
            }
            Some(found) => {
                self.local.place.wanting.remove(cwd);
                if self.local.place.known.len() >= KNOWN_MAX {
                    self.local.place.known.clear();
                }
                self.local.place.known.insert(cwd.to_string(), (found, now));
                self.apply_placement(cwd);
                self.fix_history(cwd);
            }
        }
        self.release_parked_for(cwd);
        if self.local.place.known.contains_key(cwd) {
            // A read succeeded: the domain may be free, the other waiting folders can start again.
            self.retry_wanting();
        }
    }

    fn retry_wanting(&mut self) {
        let wanting: Vec<String> = self.local.place.wanting.iter().cloned().collect();
        for cwd in wanting {
            self.request_detect(&cwd, false);
        }
    }

    fn spot_for(&mut self, cwd: &str) -> Spot {
        // In the home folder itself, or above it: no project, common space.
        if Path::new(&self.o.home).starts_with(Path::new(cwd)) {
            return Spot::Hotdesks;
        }
        // Shelltown's own folder (a data folder is never a project): a session there is a discussion, wherever it was read
        // from (its CLI's session file, its transcript, a Codex rollout) and whatever a read of the folder finds. Claude Desktop's
        // scratch folders are the same: a conversation started there has no project, and each would get a room of its own
        // named after a folder nobody chose.
        if self.in_discussion_folder(cwd) || shelltown_core::visibility::is_desktop_scratch(cwd) {
            return Spot::Hotdesks;
        }
        match self.local.place.known.get(cwd) {
            Some((found, at)) => {
                let found = found.clone();
                if now_ms().saturating_sub(*at) >= FRESH_MS {
                    self.request_detect(cwd, false);
                }
                found.map_or(Spot::Hotdesks, Spot::Real)
            }
            None => {
                self.request_detect(cwd, false);
                Spot::Unknown
            }
        }
    }

    /// Project deduced from the path alone: an already known root that contains it, otherwise the folder itself.
    fn provisional_for(&self, cwd: &str) -> Option<DetectedProject> {
        let path = Path::new(cwd);
        let best = self
            .projects
            .values()
            .filter(|p| !p.demo)
            .filter_map(|p| p.root.as_deref().map(|r| (p, r)))
            .filter(|(_, r)| path.starts_with(r))
            .max_by_key(|(_, r)| r.len());
        if let Some((entry, root)) = best {
            let workdir = path
                .strip_prefix(root)
                .ok()
                .filter(|x| !x.as_os_str().is_empty())
                .map(|x| clip_chars(&neutralize_line(&x.to_string_lossy(), 400), 400).to_string());
            let kind = if entry.project.kind == ProjectKind::Git {
                GitKind::Git
            } else {
                GitKind::Folder
            };
            return Some(DetectedProject {
                kind,
                root: PathBuf::from(root),
                name: entry.project.name.clone(),
                hint: entry.project.hint.clone(),
                branch: None,
                worktree: None,
                workdir,
            });
        }
        provisional_project(path)
    }

    /// Place of a session in the world: project, room, branch, relative folder. Never touches the disk: a folder not yet
    /// read gets a provisional room, corrected when the read succeeds.
    pub(crate) fn place_for_cwd(&mut self, cwd: Option<&str>, now: u64) -> Placement {
        let Some(cwd) = cwd else {
            return self.hotdesks_placement();
        };
        match self.spot_for(cwd) {
            Spot::Hotdesks => self.hotdesks_placement(),
            Spot::Real(found) => self.place_found(found, now, false),
            Spot::Unknown => match self.provisional_for(cwd) {
                Some(found) => self.place_found(found, now, true),
                None => self.hotdesks_placement(),
            },
        }
    }

    /// Like `place_for_cwd`, but with nothing provisional: `None` until the project is read (the read is started).
    pub(crate) fn place_known(&mut self, cwd: &str, now: u64) -> Option<Placement> {
        match self.spot_for(cwd) {
            Spot::Hotdesks => Some(self.hotdesks_placement()),
            Spot::Real(found) => Some(self.place_found(found, now, false)),
            Spot::Unknown => None,
        }
    }

    fn place_found(&mut self, found: DetectedProject, now: u64, provisional: bool) -> Placement {
        let root = found.root.to_string_lossy().into_owned();
        let project_id = self.store.project_id_for(&root);
        let room = self.room_for_project(&project_id, &found.name);
        let tree_key = found.worktree.clone().unwrap_or_default();
        let kind = if found.kind == GitKind::Git {
            ProjectKind::Git
        } else {
            ProjectKind::Folder
        };
        // Its last use and whether it is offered follow its conversations (`projects.rs`).
        self.projects_changed();
        match self.projects.get_mut(&project_id) {
            Some(p) => {
                let was = p.project.worktrees;
                p.worktrees.insert(tree_key);
                let count = (p
                    .worktrees
                    .iter()
                    .filter(|w| !w.starts_with("connu-"))
                    .count() as u64)
                    .max(was);
                let mut changed = count != was;
                p.project.worktrees = count;
                if !provisional {
                    // The real read has the last word on the kind of project.
                    if p.project.kind != kind {
                        p.project.kind = kind;
                        changed = true;
                    }
                    self.local.place.provisional.remove(&project_id);
                }
                if changed {
                    let project = p.project.clone();
                    let _ = self.store.save_project(&project, Some(&root));
                    self.emit(
                        "project.updated",
                        Audience::All,
                        None,
                        &ProjectUpdatedEvent { project },
                    );
                }
            }
            None => {
                let project = Project {
                    id: project_id.clone(),
                    name: found.name.clone(),
                    hint: found.hint.clone(),
                    kind,
                    room_id: Some(room.clone()),
                    worktrees: 1,
                    repo_config: RepoConfig {
                        state: RepoConfigState::Unreviewed,
                        hooks: 0,
                        mcp_servers: 0,
                        env_keys: 0,
                        permission_rules: 0,
                        reviewed_at: None,
                    },
                    gh_read: None,
                    archived: None,
                    archived_at: None,
                    listed: self.folder_is_theirs(&root).then_some(true),
                    last_active_at: Some(now),
                    created_at: now,
                };
                let _ = self.store.save_project(&project, Some(&root));
                let mut entry = ProjectEntry::new(project.clone(), Some(root));
                entry.worktrees.insert(tree_key);
                self.projects.insert(project_id.clone(), entry);
                if provisional {
                    self.local.place.provisional.insert(project_id.clone());
                }
                self.emit(
                    "project.added",
                    Audience::All,
                    None,
                    &ProjectAddedEvent { project },
                );
            }
        }
        (
            Some(project_id),
            room,
            found.branch,
            found.worktree,
            found.workdir,
        )
    }

    /// The read of a folder succeeded: the sessions in it take their real room and their real branch.
    pub(crate) fn apply_placement(&mut self, cwd: &str) {
        let now = now_ms();
        let ids: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, e)| !e.demo && !e.session.archived && e.cwd.as_deref() == Some(cwd))
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let (project, room, branch, worktree, workdir) = self.place_for_cwd(Some(cwd), now);
            let Some(entry) = self.sessions.get(&id) else {
                continue;
            };
            let (old_room, old_project) = (
                entry.session.room_id.clone(),
                entry.session.project_id.clone(),
            );
            let moved = old_room != room;
            let seat = moved.then(|| self.free_seat(&room));
            if moved {
                self.show_room(&room);
            }
            let Some(entry) = self.sessions.get_mut(&id) else {
                continue;
            };
            let s = &mut entry.session;
            if !moved
                && s.project_id == project
                && s.branch == branch
                && s.worktree == worktree
                && s.workdir == workdir
            {
                continue;
            }
            s.project_id = project;
            s.branch = branch;
            s.worktree = worktree;
            s.workdir = workdir;
            if let Some(seat) = seat {
                s.room_id.clone_from(&room);
                s.seat = seat;
            }
            self.session_changed(&id, true);
            if moved {
                self.recount_room(&old_room);
                self.recount_room(&room);
                self.forget_if_provisional(old_project);
            }
        }
    }

    /// A project deduced from the path that the read contradicted, and that nobody lives in any more, disappears with its room.
    fn forget_if_provisional(&mut self, project: Option<String>) {
        let Some(project_id) = project else { return };
        if !self.local.place.provisional.contains(&project_id)
            || self
                .sessions
                .values()
                .any(|e| e.session.project_id.as_deref() == Some(project_id.as_str()))
        {
            return;
        }
        self.local.place.provisional.remove(&project_id);
        let Some(entry) = self.projects.remove(&project_id) else {
            return;
        };
        if let Some(room_id) = entry.project.room_id {
            if let Some(room) = self.rooms.remove(&room_id) {
                if room.visible {
                    self.emit(
                        "room.removed",
                        Audience::All,
                        None,
                        &RoomRemovedEvent { room_id },
                    );
                }
            }
        }
        self.emit(
            "project.removed",
            Audience::All,
            None,
            &ProjectRemovedEvent {
                project_id: project_id.clone(),
            },
        );
        let _ = self.store.forget_project(&project_id);
    }

    /// History sessions filed without a project: they take the project that was read.
    fn fix_history(&mut self, cwd: &str) {
        let Some(ids) = self.local.place.history_fix.remove(cwd) else {
            return;
        };
        let now = now_ms();
        for id in ids {
            let (project, room, branch, worktree, workdir) = self.place_for_cwd(Some(cwd), now);
            if let Some(job) = self
                .local
                .history_job
                .as_mut()
                .filter(|j| j.session.id == id)
            {
                job.session.project_id = project;
                job.session.room_id = room;
                job.session.branch = branch;
                job.session.worktree = worktree;
                job.session.workdir = workdir;
                continue;
            }
            if self.sessions.contains_key(&id) {
                continue;
            }
            if let Ok(Some(row)) = self.store.session(&id) {
                let mut session = row.session;
                session.project_id = project;
                session.room_id = room;
                session.branch = branch;
                session.worktree = worktree;
                session.workdir = workdir;
                let _ = self.store.save_session(
                    &session,
                    row.provider_id.as_deref(),
                    row.title_is_custom,
                );
            }
        }
    }

    /// The history of a session named its folder: its room if the project is read, otherwise later.
    pub(crate) fn history_placement(
        &mut self,
        session_id: &str,
        cwd: &str,
        now: u64,
    ) -> Option<Placement> {
        let placed = self.place_known(cwd, now);
        if placed.is_none() {
            self.local
                .place
                .history_fix
                .entry(cwd.to_string())
                .or_default()
                .push(session_id.to_string());
        }
        placed
    }

    // --- Parked sessions ---------------------------------------------------------------------------------------------

    /// A session that appears waits a moment for its project, unless the read is already done or refused.
    pub(crate) fn should_park(&mut self, file: &SessionFile) -> bool {
        let Some(cwd) = file.cwd.as_deref() else {
            return false;
        };
        if self.local.procs.contains_key(&file.pid)
            || self
                .local
                .by_provider
                .get(&file.session_id)
                .is_some_and(|id| self.sessions.contains_key(id))
        {
            return false;
        }
        if Path::new(&self.o.home).starts_with(Path::new(cwd)) {
            return false;
        }
        // An already known result, even an old one, is enough: it is refreshed in the background.
        if self.local.place.known.contains_key(cwd) {
            self.request_detect(cwd, false);
            return false;
        }
        self.request_detect(cwd, false) == Detect::Pending
    }

    pub(crate) fn park(&mut self, file: SessionFile, fingerprint: (u64, i64, u64)) {
        let deadline = now_ms() + DETECT_WAIT_MS;
        self.local.place.parked.insert(
            file.pid,
            Parked {
                file,
                fingerprint,
                deadline,
            },
        );
    }

    fn release_parked_for(&mut self, cwd: &str) {
        let pids: Vec<i32> = self
            .local
            .place
            .parked
            .iter()
            .filter(|(_, p)| p.file.cwd.as_deref() == Some(cwd))
            .map(|(pid, _)| *pid)
            .collect();
        for pid in pids {
            self.finish_parked(pid);
        }
    }

    pub(crate) fn release_due_parked(&mut self, now: u64) {
        let pids: Vec<i32> = self
            .local
            .place
            .parked
            .iter()
            .filter(|(_, p)| now >= p.deadline)
            .map(|(pid, _)| *pid)
            .collect();
        for pid in pids {
            self.finish_parked(pid);
        }
    }

    fn finish_parked(&mut self, pid: i32) {
        let Some(parked) = self.local.place.parked.remove(&pid) else {
            return;
        };
        let path = self.local.sessions_path.join(format!("{pid}.json"));
        self.on_session_file(parked.file, parked.fingerprint);
        self.watch_session_file(pid, &path);
    }

    /// Placement deadlines: parked sessions, reads to retry, thread queue.
    pub(crate) fn place_next_wake(&self) -> Option<u64> {
        let p = &self.local.place;
        let mut best: Option<u64> = p.parked.values().map(|x| x.deadline).min();
        let mut consider = |t: u64| best = Some(best.map_or(t, |b| b.min(t)));
        if !p.wanting.is_empty() && p.retry_at != 0 {
            consider(p.retry_at);
        }
        if self.guard.has_backlog() {
            consider(now_ms() + 500);
        }
        best
    }

    pub(crate) fn place_tick(&mut self, now: u64) {
        self.release_due_parked(now);
        if self.guard.has_backlog() {
            self.guard.pump();
        }
        if self.local.place.retry_at != 0 && now >= self.local.place.retry_at {
            self.local.place.retry_at = if self.local.place.wanting.is_empty() {
                0
            } else {
                now + RETRY_MS
            };
            self.retry_wanting();
        }
    }
}
