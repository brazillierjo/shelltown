//! Native gestures: what only a hardware input on the notch may confirm (a more permissive mode, a permissive Codex policy, a
//! project folder, the approval of a repository's configuration, the hook, a managed file). Also the projects
//! added through a gesture, the periodic re-read of repository configurations and of the hook's protection state.
use crate::conn::ConnId;
use crate::decisions::{helper_text as gt, GestureOutcome};
use crate::engine::{Audience, Engine, Internal};
use crate::repo_scan;
use crate::requests::{bad_request, not_available, not_found, ReqError, Res};
use crate::runs::{GestureCreate, Waiter};
use crate::util::{log, now_ms};
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const GESTURE_WAIT: Duration = Duration::from_secs(300);

pub enum GestureCtx {
    Managed(Box<crate::managed::Change>),
    ImportNote {
        project: String,
    },
    AddProject,
    Trust {
        project_id: String,
        fingerprint: String,
    },
    Protection,
    CreateSession(Box<SessionCreateParams>),
    /// Codex session without approval or outside the sandbox: the policy shown at the gesture is the one that is launched.
    CreateCodex {
        params: Box<SessionCreateParams>,
        approval: String,
        sandbox: String,
    },
    /// Install (issue #29): already validated and resolved paths, shown as they are by the gesture.
    Setup(Box<crate::setup::SetupChange>),
    /// A permissive default for new conversations (issue #73): the value shown by the gesture is the one written and sealed.
    DefaultMode(crate::modes::DefaultChange),
    /// Allow `gh pr view` for a project (issue #38): the folder shown by the gesture is the one the permission is bound to.
    PrRead {
        project_id: String,
        root: String,
    },
    /// Connect Shelltown's MCP server to a CLI, or disconnect it (issue #90): the command line shown is the one that runs.
    Mcp(Box<crate::mcp::McpChange>),
    /// List Shelltown's Claude Code sessions in the Claude app (issue 103): the person's consent, written once confirmed.
    DesktopListing,
    /// A path a terminal printed, outside the project folder (issue #127): the path shown by the gesture is the one that opens.
    OpenPath {
        path: PathBuf,
        is_dir: bool,
    },
}

const PROTECTION_CHECK_MS: u64 = 5_000;
/// Wait for a project folder validation on a dedicated thread, while a person waits for the answer.
const FOLDER_WAIT: Duration = Duration::from_millis(400);
/// The repository's folder, checked, and the report of its configuration.
fn read_repo(root: &str) -> Option<(PathBuf, repo_scan::RepoReport)> {
    repo_scan::validate_folder(root).map(|real| {
        let report = repo_scan::scan(&real);
        (real, report)
    })
}

/// How long a launch or a managed write waits for its repository's configuration to be read.
pub(crate) const SCAN_WAIT: Duration = Duration::from_millis(1500);

/// Why a folder did not validate, read on the guard's thread right after the validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderMiss {
    /// Nothing at that path any more: moved or deleted, a worktree removed.
    Gone,
    /// Under `/Volumes/<name>`, and that disk is not mounted: it may come back.
    DiskAbsent,
    /// There, but not usable (not a folder, not this user's).
    Refused,
}

fn folder_miss(path: &str) -> FolderMiss {
    let gone = |p: &Path| {
        matches!(
            std::fs::symlink_metadata(p).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
        )
    };
    if !gone(Path::new(path)) {
        return FolderMiss::Refused;
    }
    let mut parts = Path::new(path).components().skip(1);
    if let (Some(first), Some(name)) = (parts.next(), parts.next()) {
        if first.as_os_str() == "Volumes" && gone(&Path::new("/Volumes").join(name)) {
            return FolderMiss::DiskAbsent;
        }
    }
    FolderMiss::Gone
}

/// What `folder_checked` answers for the validation's outcome: the folder, or why not, in words the person can act on (never the
/// path, nor the disk's name).
fn folder_answer(
    found: Result<Result<PathBuf, FolderMiss>, crate::guard::CallError>,
) -> Res<PathBuf> {
    let again = |label: &str| ReqError {
        code: ErrorCode::NotAvailable,
        reason: Some(Label::new(label)),
        retry_after_ms: Some(1_000),
    };
    match found {
        Ok(Ok(real)) => Ok(real),
        Ok(Err(FolderMiss::Gone)) => Err(ReqError::because(
            ErrorCode::NotFound,
            Some(Label::new("folder.gone")),
        )),
        Ok(Err(FolderMiss::DiskAbsent)) => Err(again("folder.disk_absent")),
        Ok(Err(FolderMiss::Refused)) => Err(not_found()),
        // A sleeping disk, the macOS prompt for Documents, a silent network volume: it may answer next time.
        Err(_) => Err(again("folder.no_answer")),
    }
}

/// The gestures waiting for the person, and when the repositories and the hook are read again.
#[derive(Default)]
pub struct GestureState {
    pub gestures: HashMap<String, (GestureCtx, GestureStatus)>,
    next_trust_scan: u64,
    pub(crate) next_protection_check: u64,
}

impl Engine {
    // --- Native gestures ------------------------------------------------------------------------------------------

    /// A creation gesture still pending for this idempotency key: a new attempt finds it instead of opening
    /// a second one (confirming both would launch two sessions).
    pub(crate) fn pending_create_gesture(&self, key: &str) -> Option<NeedsGesture> {
        let pending = self.gest.gestures.values().find_map(|(ctx, status)| {
            let params = match ctx {
                GestureCtx::CreateSession(p) => p,
                GestureCtx::CreateCodex { params, .. } => params,
                _ => return None,
            };
            (params.idempotency_key == key && status.state == GestureStatusState::Pending)
                .then(|| status.clone())
        });
        // Confirmed, and its creation waits for a process run (`runs.rs`): still pending for the page, never a second gesture.
        let gesture = pending.or_else(|| {
            self.runs.parked_create(key).map(|mut status| {
                status.state = GestureStatusState::Pending;
                status.resolved_at = None;
                status
            })
        })?;
        Some(NeedsGesture {
            status: Default::default(),
            gesture,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_gesture(
        &mut self,
        conn: ConnId,
        kind: GestureKind,
        title: &str,
        body: &str,
        fields: Vec<DisplayField>,
        folder_pick: bool,
        ctx: GestureCtx,
        project: Option<String>,
    ) -> Res<NeedsGesture> {
        let Some(dec) = self.decisions.clone() else {
            return Err(ReqError::because(
                ErrorCode::NotAvailable,
                Some(Label::new("surface.absent")),
            ));
        };
        let (id, rx) = dec
            .propose_gesture_ext(
                kind,
                title,
                Some(body),
                fields,
                // The confirmation button's verb comes from the helper, depending on the kind of gesture: this text is never shown.
                "",
                &gt("gesture.cancel", &[]),
                GESTURE_WAIT,
                folder_pick,
            )
            .map_err(|_| {
                ReqError::because(ErrorCode::NotAvailable, Some(Label::new("surface.absent")))
            })?;
        let tx = self.internal_tx.clone();
        let gid = id.clone();
        let _ = std::thread::Builder::new()
            .name("shelltown-gesture".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let end = std::time::Instant::now() + GESTURE_WAIT + Duration::from_secs(5);
                let outcome = loop {
                    let left = end.saturating_duration_since(std::time::Instant::now());
                    match rx.recv_timeout(left) {
                        // A refusal (unproven input, fingerprint) leaves the gesture open: we can start again.
                        Ok(GestureOutcome::Refused(_)) => {}
                        Ok(o) => break o,
                        Err(_) => break GestureOutcome::Withdrawn,
                    }
                };
                let _ = tx.send(Internal::Gesture { id: gid, outcome });
            });
        let status = self.register_gesture(conn, id, kind, ctx, project);
        Ok(NeedsGesture {
            status: Default::default(),
            gesture: status,
        })
    }

    /// Registers a gesture already proposed to the helper (by `start_gesture` or by the protection thread).
    pub(crate) fn register_gesture(
        &mut self,
        conn: ConnId,
        id: String,
        kind: GestureKind,
        ctx: GestureCtx,
        project: Option<String>,
    ) -> GestureStatus {
        let now = now_ms();
        let status = GestureStatus {
            id: id.clone(),
            kind,
            state: GestureStatusState::Pending,
            label: Label::new(match kind {
                _ if matches!(ctx, GestureCtx::CreateCodex { .. }) => "gesture.codex_policy",
                GestureKind::RepoTrust => "gesture.repo_trust",
                GestureKind::PrRead => "gesture.pr_read",
                GestureKind::DefaultMode => "gesture.default_mode",
                GestureKind::ManagedWrite => "gx.managed.title",
                GestureKind::FilePick => "gx.import.title",
                GestureKind::HookInstall | GestureKind::HookUninstall => "gesture.hook_install",
                GestureKind::McpConnect => "gesture.mcp_connect",
                GestureKind::McpDisconnect => "gesture.mcp_disconnect",
                GestureKind::OpenPath => "gesture.open_path",
                GestureKind::FolderPick => "gesture.folder_pick",
                _ => "gesture.permission_mode",
            }),
            session_id: None,
            project_id: project,
            requested_by: self.actor_pub(conn),
            created_at: now,
            expires_at: Some(now + GESTURE_WAIT.as_millis() as u64),
            resolved_at: None,
            reason: None,
        };
        self.gest.gestures.insert(id, (ctx, status.clone()));
        self.emit(
            "gesture.updated",
            Audience::All,
            None,
            &GestureUpdatedEvent {
                gesture: status.clone(),
            },
        );
        status
    }

    pub(crate) fn h_gesture_cancel(&mut self, p: GestureCancelParams) -> Res<GestureCancelResult> {
        let Some((_, mut status)) = self.gest.gestures.remove(&p.gesture_id) else {
            return Err(not_found());
        };
        if let Some(dec) = &self.decisions {
            dec.withdraw_gesture(&p.gesture_id, "cancelled");
        }
        status.state = GestureStatusState::Cancelled;
        status.resolved_at = Some(now_ms());
        self.emit(
            "gesture.updated",
            Audience::All,
            None,
            &GestureUpdatedEvent {
                gesture: status.clone(),
            },
        );
        Ok(GestureCancelResult { gesture: status })
    }

    pub(crate) fn on_gesture(&mut self, id: &str, outcome: GestureOutcome) {
        let Some((ctx, mut status)) = self.gest.gestures.remove(id) else {
            return;
        };
        let confirmed = matches!(
            outcome,
            GestureOutcome::Confirmed | GestureOutcome::Folder(_)
        );
        status.state = match &outcome {
            GestureOutcome::Confirmed | GestureOutcome::Folder(_) => GestureStatusState::Confirmed,
            GestureOutcome::Cancelled => GestureStatusState::Cancelled,
            GestureOutcome::Withdrawn => GestureStatusState::Expired,
            GestureOutcome::Refused(_) => GestureStatusState::Failed,
        };
        status.resolved_at = Some(now_ms());
        if confirmed {
            // The creation of a session: it may wait for a process run (`runs.rs`), and a failure says why on the status.
            let create = match ctx {
                GestureCtx::CreateSession(p) => Some(GestureCreate::Claude(p)),
                GestureCtx::CreateCodex {
                    params,
                    approval,
                    sandbox,
                } => Some(GestureCreate::Codex {
                    params,
                    approval,
                    sandbox,
                }),
                other => {
                    self.finish_other_gesture(other, &outcome, &mut status);
                    None
                }
            };
            if let Some(create) = create {
                self.runs.begin(Waiter::Gesture {
                    create: create.clone(),
                    status: Box::new(status.clone()),
                });
                self.gesture_create_again(&create, status);
                return;
            }
        } else if let GestureCtx::Protection = ctx {
            self.protection_refresh();
        }
        self.emit(
            "gesture.updated",
            Audience::All,
            None,
            &GestureUpdatedEvent { gesture: status },
        );
        self.flush_all();
    }

    /// Carries out the creation a confirmed gesture asked for (again, when the process run it waited for is back), then says how
    /// it ended: `confirmed`, or `failed` with the reason (the folder is gone, the CLI cannot be used…). Nothing is said while it
    /// waits for a run: the gesture stays pending for the page (`pending_create_gesture`).
    pub(crate) fn gesture_create_again(
        &mut self,
        create: &GestureCreate,
        mut status: GestureStatus,
    ) {
        let made = match create {
            GestureCreate::Claude(p) => self.create_now(p).map(|s| {
                let _ = self.store.idempotent_put(
                    "session.create",
                    &p.idempotency_key,
                    &s.id,
                    now_ms(),
                );
            }),
            // The gesture was confirmed: the CLI itself, with the permissive flags the person just read.
            GestureCreate::Codex {
                params,
                approval,
                sandbox,
            } => self
                .create_codex_hosted(
                    params,
                    &crate::codex_cli::CodexPolicy::Workspace {
                        approval: approval.clone(),
                        sandbox: sandbox.clone(),
                    },
                )
                .map(|_| ()),
        };
        if self.runs.finish() {
            return;
        }
        if let Err(e) = made {
            log("gesture.create_failed", e.code.as_str());
            status.state = GestureStatusState::Failed;
            status.reason = Some(
                e.reason
                    .unwrap_or_else(|| Label::new(&format!("error.{}", e.code.as_str()))),
            );
        }
        self.emit(
            "gesture.updated",
            Audience::All,
            None,
            &GestureUpdatedEvent { gesture: status },
        );
        self.flush_all();
    }

    /// The other confirmed gestures: their change is applied now; one that cannot be is `failed`.
    fn finish_other_gesture(
        &mut self,
        ctx: GestureCtx,
        outcome: &GestureOutcome,
        status: &mut GestureStatus,
    ) {
        let applied = match ctx {
            GestureCtx::Managed(c) => self.finish_managed(*c),
            GestureCtx::ImportNote { project } => match outcome {
                GestureOutcome::Folder(path) => self.finish_import_note(&project, path),
                _ => false,
            },
            GestureCtx::AddProject => match outcome {
                GestureOutcome::Folder(path) => self.finish_add_project(path),
                _ => false,
            },
            GestureCtx::Trust {
                project_id,
                fingerprint,
            } => self.finish_trust(&project_id, &fingerprint),
            GestureCtx::Protection => {
                self.protection_refresh();
                true
            }
            // Carried out by `gesture_create_again`.
            GestureCtx::CreateSession(_) | GestureCtx::CreateCodex { .. } => false,
            GestureCtx::Setup(change) => self.finish_setup(*change),
            GestureCtx::PrRead { project_id, root } => self.finish_pr_access(&project_id, &root),
            GestureCtx::DefaultMode(change) => self.finish_default_mode(change),
            GestureCtx::Mcp(change) => self.finish_mcp(*change),
            GestureCtx::DesktopListing => self.finish_desktop_listing(),
            GestureCtx::OpenPath { path, is_dir } => self.finish_open_path(&path, is_dir),
        };
        if !applied {
            status.state = GestureStatusState::Failed;
        }
    }

    // --- Projects -----------------------------------------------------------------------------------------------

    pub(crate) fn h_project_add(
        &mut self,
        conn: ConnId,
        p: ProjectAddParams,
    ) -> Res<ProjectAddResult> {
        if p.idempotency_key.is_empty() || p.idempotency_key.len() > 128 {
            return Err(bad_request());
        }
        if let Ok(Some(gid)) =
            self.store
                .idempotent_get("project.add", &p.idempotency_key, now_ms())
        {
            if let Some((_, status)) = self.gest.gestures.get(gid.trim_matches('"')) {
                return Ok(NeedsGesture {
                    status: Default::default(),
                    gesture: status.clone(),
                });
            }
        }
        let fields = vec![DisplayField {
            path: gt("gx.folder.path_action", &[]),
            type_: DisplayFieldType::String,
            value: gt("gx.folder.action", &[]),
            flagged: None,
        }];
        let needs = self.start_gesture(
            conn,
            GestureKind::FolderPick,
            &gt("gx.folder.title", &[]),
            &gt("gx.folder.body", &[]),
            fields,
            true,
            GestureCtx::AddProject,
            None,
        )?;
        let _ = self.store.idempotent_put(
            "project.add",
            &p.idempotency_key,
            &needs.gesture.id,
            now_ms(),
        );
        Ok(needs)
    }

    fn finish_add_project(&mut self, path: &str) -> bool {
        // The chosen folder is validated and read in one go, on a dedicated thread: at most `FOLDER_WAIT` of waiting.
        let read = path.to_string();
        let Ok(Some((root, detected))) = self.guard.call(
            format!("add:{path}"),
            Path::new(path),
            FOLDER_WAIT,
            move || {
                repo_scan::validate_folder(&read).map(|real| {
                    let found = shelltown_core::gitdetect::detect_project(&real);
                    (real, found)
                })
            },
        ) else {
            return false;
        };
        let now = now_ms();
        let text = root.to_string_lossy().into_owned();
        let known = self.store.project_id_for(&text);
        let is_git = detected
            .as_ref()
            .is_some_and(|f| f.kind == shelltown_core::gitdetect::ProjectKind::Git);
        self.seed_detected(&text, detected);
        let project_id = if is_git {
            self.place_for_cwd(Some(&text), now).0
        } else {
            None
        };
        let project_id = match project_id {
            Some(id) => id,
            None => {
                if self.projects.contains_key(&known) {
                    known
                } else {
                    let name = neutralize_line(
                        &root.file_name().map_or_else(
                            || gt("project.default_name", &[]),
                            |n| n.to_string_lossy().into_owned(),
                        ),
                        120,
                    );
                    let room = self.room_for_project(&known, &name);
                    let project = Project {
                        id: known.clone(),
                        name,
                        hint: None,
                        kind: ProjectKind::Folder,
                        room_id: Some(room),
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
                        listed: Some(true),
                        last_active_at: Some(now),
                        created_at: now,
                    };
                    let _ = self.store.save_project(&project, Some(&text));
                    self.projects.insert(
                        known.clone(),
                        crate::engine::ProjectEntry::new(project.clone(), Some(text.clone())),
                    );
                    self.emit(
                        "project.added",
                        Audience::All,
                        None,
                        &ProjectAddedEvent { project },
                    );
                    known
                }
            }
        };
        // The person chose it: offered whatever its location, first in the list (`projects.rs`). Its room appears with its
        // first conversation, like any project room.
        if let Some(entry) = self.projects.get_mut(&project_id) {
            entry.chosen = Some(now);
            entry.exists = Some(true);
        }
        self.offer_projects();
        self.refresh_repo_config(&project_id);
        true
    }

    /// Validates a project folder (links resolved, belongs to this user) on a dedicated thread, at most `FOLDER_WAIT` of waiting:
    /// the folder may wait for a system authorization. A folder that is gone (moved, deleted, a worktree removed) and one that
    /// does not answer in time each say so; never with the path.
    pub(crate) fn folder_checked(&self, path: &str) -> Result<PathBuf, ReqError> {
        let read = path.to_string();
        let found = self.guard.call(
            format!("folder:{path}"),
            Path::new(path),
            FOLDER_WAIT,
            move || match repo_scan::validate_folder(&read) {
                Some(real) => Ok(real),
                None => Err(folder_miss(&read)),
            },
        );
        folder_answer(found)
    }

    /// Reads the repository's configuration now and updates its state: what a launch or a worktree goes by (#86), never the state
    /// the last background read left. Bounded like a write's check; nothing when the folder does not answer in time (the caller
    /// stays cautious). A demo project has no folder to read: its state is its own.
    pub(crate) fn repo_config_now(&mut self, project_id: &str) -> Option<RepoConfigState> {
        let entry = self.projects.get(project_id)?;
        if entry.demo {
            return Some(entry.project.repo_config.state);
        }
        let root = entry.root.clone()?;
        let read = root.clone();
        let report = self
            .guard
            .call(
                // A key of its own per read: the next launch never joins one still in flight (and refused as busy).
                format!("launch-trust:{project_id}:{}", random_hex(4)),
                Path::new(&root),
                SCAN_WAIT,
                move || read_repo(&read),
            )
            .ok()
            .flatten()?;
        self.apply_repo_report(project_id, Some(report));
        self.projects
            .get(project_id)
            .map(|p| p.project.repo_config.state)
    }

    /// Re-reads the repository's configuration and updates its state. A change since the approval goes to `changed`.
    /// The read happens on a dedicated thread: a project's folder may wait for a system authorization.
    pub(crate) fn refresh_repo_config(&mut self, project_id: &str) {
        let Some(root) = self
            .projects
            .get(project_id)
            .filter(|p| !p.demo)
            .and_then(|p| p.root.clone())
        else {
            return;
        };
        let (read, id) = (root.clone(), project_id.to_string());
        // One read per project at a time (the key); a refused read will be redone on the next pass.
        let _ = self.guard.submit(
            format!("repo:{project_id}"),
            Path::new(&root),
            move || read_repo(&read),
            move |e: &mut Engine, read| e.apply_repo_report(&id, read.flatten()),
        );
    }

    fn apply_repo_report(
        &mut self,
        project_id: &str,
        read: Option<(PathBuf, repo_scan::RepoReport)>,
    ) {
        let Some((root, report)) = read else { return };
        let stored = self
            .store
            .meta(&crate::repo_trust::trust_record(project_id))
            .ok()
            .flatten();
        // The key is only requested if there is an approval to check.
        let key = if stored.is_some() {
            self.sealing_key()
        } else {
            None
        };
        let approved =
            stored.and_then(|v| crate::repo_trust::trust_unseal(key.as_ref(), project_id, &v));
        let reviewed_at = self
            .store
            .meta(&format!("repo_trust_at:{project_id}"))
            .ok()
            .flatten()
            .and_then(|t| t.parse::<u64>().ok());
        let state = match approved {
            Some(fp) if fp == report.fingerprint => RepoConfigState::Approved,
            Some(_) => RepoConfigState::Changed,
            None if report.empty => RepoConfigState::NotApplicable,
            None => RepoConfigState::Unreviewed,
        };
        let config = RepoConfig {
            state,
            hooks: report.hooks,
            mcp_servers: report.mcp_servers,
            env_keys: report.env_keys,
            permission_rules: report.permission_rules,
            reviewed_at,
        };
        let Some(entry) = self.projects.get_mut(project_id) else {
            return;
        };
        if entry.project.repo_config != config {
            entry.project.repo_config = config;
            let project = entry.project.clone();
            let _ = self
                .store
                .save_project(&project, Some(&root.to_string_lossy()));
            self.emit(
                "project.updated",
                Audience::All,
                None,
                &ProjectUpdatedEvent { project },
            );
        }
    }

    /// Reads the hook's protection state again every 5 seconds, and every project's repository configuration every 30.
    pub(crate) fn trust_and_protection_tick(&mut self, now: u64) {
        // `settings.json` can be modified by any process of the same user: it is re-read every 5 seconds.
        if now >= self.gest.next_protection_check {
            self.gest.next_protection_check = now + PROTECTION_CHECK_MS;
            self.protection_refresh();
        }
        if now < self.gest.next_trust_scan {
            return;
        }
        self.gest.next_trust_scan = now + 30_000;
        let ids: Vec<String> = self
            .projects
            .iter()
            .filter(|(_, p)| !p.demo && p.root.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.refresh_repo_config(&id);
        }
    }

    pub(crate) fn h_project_trust(
        &mut self,
        conn: ConnId,
        p: ProjectRequestTrustParams,
    ) -> Res<ProjectRequestTrustResult> {
        let root = self
            .projects
            .get(&p.project_id)
            .filter(|x| !x.demo)
            .and_then(|x| x.root.clone())
            .ok_or_else(not_found)?;
        let read = root.clone();
        let (_, report) = match self.guard.call(
            format!("trust:{}", p.project_id),
            Path::new(&root),
            FOLDER_WAIT,
            move || read_repo(&read),
        ) {
            Ok(Some(found)) => found,
            Ok(None) => return Err(not_found()),
            Err(_) => return Err(ReqError::new(ErrorCode::NotAvailable)),
        };
        if report.empty && p.for_file_writes != Some(true) {
            return Ok(ProjectRequestTrustResult::NotNeeded(
                ProjectRequestTrustResultNotNeeded {
                    status: Default::default(),
                },
            ));
        }
        let mut fields: Vec<DisplayField> = report
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| DisplayField {
                path: gt("gx.trust.runs", &[("i", &i.to_string())]),
                type_: DisplayFieldType::String,
                value: item.clone(),
                flagged: None,
            })
            .collect();
        fields.truncate(60);
        if p.for_file_writes == Some(true) {
            fields.push(DisplayField {
                path: gt("gx.managed.file", &[]),
                type_: DisplayFieldType::String,
                value: crate::strict::visible(&root).0,
                flagged: None,
            });
            fields.push(DisplayField {
                path: gt("gx.managed.scope", &[]),
                type_: DisplayFieldType::String,
                value: gt("gx.managed.root_approval", &[]),
                flagged: None,
            });
        }
        fields.push(DisplayField {
            path: gt("gx.trust.path_effect", &[]),
            type_: DisplayFieldType::String,
            value: gt("gx.trust.effect", &[]),
            flagged: Some(Label::new("gesture.repo_trust")),
        });
        let status = self.start_gesture(
            conn,
            GestureKind::RepoTrust,
            &gt("gx.trust.title", &[]),
            &gt("gx.trust.body", &[]),
            fields,
            false,
            GestureCtx::Trust {
                project_id: p.project_id.clone(),
                fingerprint: report.fingerprint,
            },
            Some(p.project_id),
        )?;
        Ok(ProjectRequestTrustResult::NeedsGesture(status))
    }

    fn finish_trust(&mut self, project_id: &str, fingerprint: &str) -> bool {
        let Some(root) = self.projects.get(project_id).and_then(|x| x.root.clone()) else {
            return false;
        };
        let read = root.clone();
        let Ok(Some(current)) = self.guard.call(
            format!("trust:{project_id}"),
            Path::new(&root),
            FOLDER_WAIT,
            move || {
                repo_scan::validate_folder(&read).map(|real| repo_scan::scan(&real).fingerprint)
            },
        ) else {
            return false;
        };
        // The repository may have changed while the window was open: what was shown is no longer what is there.
        if current != fingerprint {
            self.refresh_repo_config(project_id);
            return false;
        }
        // Without a signing key, no approval: the repository stays "not reviewed".
        if !self.put_seal(&crate::repo_trust::trust_record(project_id), |key| {
            crate::repo_trust::trust_seal(key, project_id, fingerprint)
        }) {
            return false;
        }
        let _ = self.store.set_meta(
            &format!("repo_trust_at:{project_id}"),
            &now_ms().to_string(),
        );
        self.refresh_repo_config(project_id);
        true
    }

    // --- Protection --------------------------------------------------------------------------------------------

    fn hook_path() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(
            exe.parent()?
                .join("shelltown-hook")
                .to_string_lossy()
                .into_owned(),
        )
    }

    pub(crate) fn protection_refresh(&mut self) {
        let Some(hook) = Self::hook_path() else {
            return;
        };
        let marker = self.o.data_dir.join("protection.marker");
        // The `~/.claude` settings are read on a dedicated thread: without a timely response, the previous state stays displayed.
        let (home, wanted, mark) = (PathBuf::from(&self.o.home), hook.clone(), marker.clone());
        let settings = crate::hook_install::settings_path(Path::new(&self.o.home));
        let Ok(found) = self.guard.call(
            "protection:status".into(),
            &settings,
            Duration::from_millis(250),
            move || crate::hook_install::status(&home, &wanted, Some(&mark)),
        ) else {
            return;
        };
        let (state, reason) = match found {
            crate::hook_install::Protection::Active => (ProtectionState::Active, None),
            crate::hook_install::Protection::NotInstalled => (
                ProtectionState::NotInstalled,
                Some(Label::new("protection.not_installed")),
            ),
            crate::hook_install::Protection::Tampered(_) => (
                ProtectionState::Tampered,
                Some(Label::new("protection.tampered")),
            ),
            crate::hook_install::Protection::Unreadable(_) => (
                ProtectionState::Inactive,
                Some(Label::new("protection.not_installed")),
            ),
        };
        let protection = Protection {
            state,
            reason,
            checked_at: now_ms(),
        };
        if self.protection.state == protection.state {
            self.protection = protection;
        } else {
            self.protection = protection.clone();
            self.emit(
                "protection.updated",
                Audience::All,
                None,
                &ProtectionUpdatedEvent { protection },
            );
        }
    }

    /// `protection.request`: the exact change is shown on the native surface, and nothing is written without hardware
    /// input. Never automatically, never from content.
    pub(crate) fn h_protection_request(
        &mut self,
        conn: ConnId,
        p: ProtectionRequestParams,
    ) -> Res<ProtectionRequestResult> {
        let dec = self.decisions.clone().ok_or_else(|| {
            ReqError::because(ErrorCode::NotAvailable, Some(Label::new("surface.absent")))
        })?;
        let hook = Self::hook_path().ok_or_else(not_available)?;
        let install = p.action == ProtectionRequestParamsAction::Install;
        let home = PathBuf::from(&self.o.home);
        let marker = self.o.data_dir.join("protection.marker");
        let (idtx, idrx) = std::sync::mpsc::channel::<Result<String, String>>();
        let tx = self.internal_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("shelltown-protection".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let sent = idtx.clone();
                let result = crate::hook_install::change_via_gesture(
                    &dec,
                    &home,
                    &hook,
                    install,
                    Some(&marker),
                    GESTURE_WAIT,
                    &mut |id| {
                        let _ = sent.send(Ok(id.to_string()));
                    },
                );
                match result {
                    Ok(outcome) => {
                        // If no gesture was proposed (nothing to change), the caller is still waiting: we release it.
                        let _ = idtx.send(Err("nothing to change".into()));
                        let _ = tx.send(Internal::ProtectionDone(outcome));
                    }
                    Err(e) => {
                        let _ = idtx.send(Err(e));
                    }
                }
            });
        spawned.map_err(|_| ReqError::new(ErrorCode::Internal))?;
        let Ok(Ok(id)) = idrx.recv_timeout(Duration::from_secs(5)) else {
            return Err(ReqError::because(
                ErrorCode::NotAvailable,
                Some(Label::new("surface.absent")),
            ));
        };
        let status = self.register_gesture(
            conn,
            id,
            if install {
                GestureKind::HookInstall
            } else {
                GestureKind::HookUninstall
            },
            GestureCtx::Protection,
            None,
        );
        Ok(NeedsGesture {
            status: Default::default(),
            gesture: status,
        })
    }

    pub(crate) fn on_protection_done(&mut self, outcome: GestureOutcome) {
        // The matching gesture (the only one of this kind) is closed here, with the thread's result.
        let id = self
            .gest
            .gestures
            .iter()
            .find(|(_, (c, _))| matches!(c, GestureCtx::Protection))
            .map(|(id, _)| id.clone());
        if let Some(id) = id {
            self.on_gesture(&id, outcome);
        } else {
            self.protection_refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #94: a folder that is gone and one that does not answer each say so, in words of their own, never with the path.
    #[test]
    fn a_folder_gone_and_a_folder_that_does_not_answer_each_say_so() {
        let dir = std::env::temp_dir().join(format!("mt-folder-{}", random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let text = dir.to_string_lossy().into_owned();
        assert_eq!(
            folder_miss(&text),
            FolderMiss::Refused,
            "a folder that is there is not gone"
        );
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(folder_miss(&text), FolderMiss::Gone);
        // Bug review, item 7: a project on a disk that is not connected is not "moved or deleted".
        let disk = format!("/Volumes/mt-absent-{}/code/shop", random_hex(6));
        assert_eq!(folder_miss(&disk), FolderMiss::DiskAbsent);
        let absent = folder_answer(Ok(Err(FolderMiss::DiskAbsent))).unwrap_err();
        assert_eq!(
            (absent.code, absent.reason.map(|l| l.code)),
            (
                ErrorCode::NotAvailable,
                Some("folder.disk_absent".to_string())
            )
        );
        let gone = folder_answer(Ok(Err(FolderMiss::Gone))).unwrap_err();
        assert_eq!(
            (gone.code, gone.reason.map(|l| l.code)),
            (ErrorCode::NotFound, Some("folder.gone".to_string()))
        );
        let late = folder_answer(Err(crate::guard::CallError::Timeout)).unwrap_err();
        assert_eq!(
            (late.code, late.reason.map(|l| l.code)),
            (
                ErrorCode::NotAvailable,
                Some("folder.no_answer".to_string())
            )
        );
        assert!(late.retry_after_ms.is_some());
        assert_eq!(
            folder_answer(Ok(Err(FolderMiss::Refused)))
                .unwrap_err()
                .reason
                .map(|l| l.code),
            None,
            "not this user's folder: no reason that would say it is gone"
        );
    }
}
