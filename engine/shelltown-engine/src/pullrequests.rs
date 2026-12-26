//! Pull requests (issue #38, decision 0024).
//!
//! **A. The address** (`session.changes` field `pullRequests`, `pullRequest.open`): found in the results of `gh` and `git push`
//! commands of the transcript the engine already holds, by `shelltown_core::pullrequest`. Opening rebuilds
//! `https://github.com/<owner>/<repo>/pull/<n>` from validated parts and runs `/usr/bin/open <address>` through `run_open`
//! (argument array, allow-listed environment, one open every 1.5 s). A client never supplies an address; it names a pull
//! request that the session printed.
//!
//! **B. The state** (`pullRequest.status`, `project.requestGhAccess`): read-only `gh pr view`, per project, after a native
//! gesture. Nothing is read without the permission, which is a record sealed with the engine's signing key and bound to the
//! project and its folder (a line written to the database by another process is not a permission). The process:
//! - the `gh` binary is found in the usual folders and validated like `claude` and `codex` (absolute, regular executable
//!   file, closed to other users), or given with `--gh-bin` in tests;
//! - an argument array, always `pr view <n> --repo github.com/<owner>/<repo> --json <fixed fields>`; the owner, repository and
//!   number have been validated by their charsets;
//! - the allow-listed environment (the home folder for `gh`'s own configuration, a fixed `PATH`, no prompt, no colour);
//!   **no token is ever passed, read or logged by Shelltown**: `gh` finds its own sign-in;
//! - working folder = the engine's data folder, never the repository: no `git` configuration, no repository hook can run;
//! - 20 seconds, 2 MiB of output, one read at a time, at most one attempt every 30 seconds per pull request;
//! - everything it returns is hostile text and goes through `shelltown_core::pullrequest::parse_view`.
//!
//! Nothing here writes to GitHub: the arguments are fixed and no other `gh` command exists in the engine.
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::{Audience, Engine, Internal};
use crate::gestures::GestureCtx;
use crate::requests::{bad_request, not_found, Res};
use crate::seal::SealKey;
use crate::spawn::{run_capture_in, Place};
use crate::util::{log, now_ms};
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::pullrequest::{
    classify_failure, is_listed, parse_view, valid_number, valid_owner, valid_repo, Parts, Target,
    GH_FIELDS,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Minimum gap between two attempts for the same pull request.
const MIN_GAP_MS: u64 = 30_000;
const GH_WAIT: Duration = Duration::from_secs(20);
const GH_OUT_MAX: usize = 2 * 1024 * 1024;
const GH_ERR_MAX: usize = 8 * 1024;

/// The record of a project's `gh` read grant, in the database's `meta`.
fn gh_record(project_id: &str) -> String {
    format!("gh_read:{project_id}")
}

/// A project's `gh` read grant: a seal bound to the project and to its folder.
fn gh_seal(key: &SealKey, project_id: &str, root: &str) -> String {
    key.seal("gh_read", &[project_id, root])
}

/// Is `stored` this project's `gh` read grant for this folder?
fn gh_holds(key: &SealKey, project_id: &str, root: &str, stored: &str) -> bool {
    key.unseal("gh_read", &[project_id, root], stored)
}
/// Pull requests whose last answer is kept.
const CACHE_MAX: usize = 32;

#[derive(Default)]
pub struct PrState {
    /// Last answer per pull request. One read at a time: at most one entry is `running`.
    cache: HashMap<String, Entry>,
}

struct Entry {
    /// The project whose permission allowed the read (withdrawing it forgets these entries).
    project: String,
    info: Option<PullRequestInfo>,
    fetched_at: Option<u64>,
    attempted_at: u64,
    error: Option<&'static str>,
    running: bool,
}

fn key_of(parts: &Parts) -> Option<String> {
    match parts.target {
        Target::Pull(n) => Some(format!(
            "{}/{}#{n}",
            parts.owner.to_ascii_lowercase(),
            parts.repo.to_ascii_lowercase()
        )),
        Target::New(_) => None,
    }
}

/// Where `gh` is looked for: the folders of the fixed `PATH`, in order.
fn gh_candidates() -> Vec<PathBuf> {
    crate::setup::BASE_PATH
        .iter()
        .map(|d| Path::new(d).join("gh"))
        .collect()
}

/// The `gh` to run: the test option, else the first well-known one that passes `check_tool`.
fn find_gh(forced: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = forced {
        return crate::setup::check_tool(&path.to_string_lossy()).ok();
    }
    gh_candidates()
        .into_iter()
        .find_map(|c| crate::setup::check_tool(&c.to_string_lossy()).ok())
}

/// The environment of `gh`: what it needs to find its own configuration and sign-in, nothing else. Never a token variable,
/// and none is inherited (the engine has no environment of its own to pass on).
fn gh_env(home: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = vec![
        ("HOME".into(), home.to_string()),
        ("PATH".into(), crate::setup::session_path(&[])),
        ("LANG".into(), "en_US.UTF-8".into()),
        ("NO_COLOR".into(), "1".into()),
        ("TERM".into(), "dumb".into()),
        ("GH_PROMPT_DISABLED".into(), "1".into()),
        ("GH_NO_UPDATE_NOTIFIER".into(), "1".into()),
        ("GH_NO_EXTENSION_UPDATE_NOTIFIER".into(), "1".into()),
        ("GH_SPINNER_DISABLED".into(), "1".into()),
    ];
    env.extend(crate::util::user_env());
    env
}

/// The whole read, blocking: find `gh`, run it, understand its answer. Off the engine loop.
fn read_with_gh(
    forced: Option<PathBuf>,
    home: String,
    cwd: PathBuf,
    owner: String,
    repo: String,
    number: u64,
) -> Result<PullRequestInfo, &'static str> {
    let gh = find_gh(forced.as_deref()).ok_or("pr.gh_missing")?;
    let number_text = number.to_string();
    let repo_arg = format!("github.com/{owner}/{repo}");
    let args = [
        "pr",
        "view",
        number_text.as_str(),
        "--repo",
        repo_arg.as_str(),
        "--json",
        GH_FIELDS,
    ];
    let env = gh_env(&home);
    let env_ref: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let out = run_capture_in(
        &gh,
        &args,
        &env_ref,
        GH_WAIT,
        GH_OUT_MAX,
        &Place {
            cwd: Some(&cwd),
            stderr_max: Some(GH_ERR_MAX),
            own_group: false,
        },
    )
    .map_err(|e| {
        log("pr.gh_spawn", &e.to_string());
        "pr.gh_failed"
    })?;
    if out.timed_out {
        return Err("pr.gh_timeout");
    }
    if out.status != Some(0) {
        return Err(classify_failure(
            &String::from_utf8_lossy(&out.stderr),
            out.status,
        ));
    }
    parse_view(&out.stdout, number).ok_or("pr.gh_unreadable")
}

impl Engine {
    // --- Addresses (A) ---------------------------------------------------------------------------------------

    /// The addresses a session printed: one bounded scan. Opening and reading are paced by the person's gestures and by the 30
    /// seconds between two reads, so the result is not kept.
    fn session_pr_links(&mut self, id: &str) -> Res<Vec<PullRequestLink>> {
        Ok(self.review_of(id)?.links)
    }

    /// Owner, repository and number (or branch) as a client gave them: validated, never trusted.
    fn pr_parts(owner: &str, repo: &str, number: Option<u64>, branch: Option<&str>) -> Res<Parts> {
        if !valid_owner(owner) || !valid_repo(repo) {
            return Err(bad_request());
        }
        let target = match (number, branch) {
            (Some(n), None) if valid_number(n) => Target::Pull(n),
            (None, Some(b)) if shelltown_core::pullrequest::valid_branch(b) => {
                Target::New(b.to_string())
            }
            _ => return Err(bad_request()),
        };
        Ok(Parts {
            owner: owner.to_string(),
            repo: repo.to_string(),
            target,
        })
    }

    /// The address is rebuilt from the parts, once the session is known to have printed it.
    pub(crate) fn h_pull_request_open(
        &mut self,
        _conn: ConnId,
        p: PullRequestOpenParams,
    ) -> Res<PullRequestOpenResult> {
        // Handled again once its open ran: that open's answer, not the checks again.
        if let Some(ok) = self.open_ran() {
            return self
                .opened(ok, &format!("pr:{}", p.session_id))
                .map(|()| PullRequestOpenResult { done: true });
        }
        let parts = Self::pr_parts(&p.owner, &p.repo, p.number, p.branch.as_deref())?;
        let links = self.session_pr_links(&p.session_id)?;
        if !is_listed(&links, &parts) {
            return Err(not_found());
        }
        let url = parts.url().ok_or_else(bad_request)?;
        self.run_open(&format!("pr:{}", p.session_id), &[url.as_str()])?;
        Ok(PullRequestOpenResult { done: true })
    }

    // --- Permission (B) --------------------------------------------------------------------------------------

    /// The `gh` grants still live under `now`, made again under `next` (#84).
    pub(crate) fn gh_seals_again(&self, now: &SealKey, next: &SealKey) -> Vec<(String, String)> {
        self.projects
            .iter()
            .filter_map(|(id, entry)| {
                let root = entry.root.as_deref()?;
                let record = gh_record(id);
                let stored = self.store.meta(&record).ok().flatten()?;
                gh_holds(now, id, root, &stored).then(|| (record, gh_seal(next, id, root)))
            })
            .collect()
    }

    /// Is `gh` allowed for this project? The sealed record is read and checked at every use.
    pub(crate) fn pr_granted(&mut self, project_id: &str, root: &str) -> bool {
        let Some(stored) = self
            .store
            .meta(&gh_record(project_id))
            .ok()
            .flatten()
            .filter(|v| !v.is_empty())
        else {
            return false;
        };
        // The key is only asked for when there is a record to check.
        self.sealing_key()
            .is_some_and(|key| gh_holds(&key, project_id, root, &stored))
    }

    /// `Project.ghRead` follows the sealed record: computed when the projects are loaded, and changed here when the permission is
    /// given or withdrawn. Never stored (`save_project` drops it); information for the screens, the engine relies on the record.
    fn set_gh_flag(&mut self, project_id: &str, on: bool) {
        let Some(entry) = self.projects.get_mut(project_id) else {
            return;
        };
        let wanted = on.then_some(true);
        if entry.project.gh_read == wanted {
            return;
        }
        entry.project.gh_read = wanted;
        let project = entry.project.clone();
        self.emit(
            "project.updated",
            Audience::All,
            None,
            &ProjectUpdatedEvent { project },
        );
    }

    pub(crate) fn h_project_gh_access(
        &mut self,
        conn: ConnId,
        p: ProjectRequestGhAccessParams,
    ) -> Res<ProjectRequestGhAccessResult> {
        let (root, name, hint) = self
            .projects
            .get(&p.project_id)
            .filter(|e| !e.demo)
            .and_then(|e| {
                e.root
                    .clone()
                    .map(|r| (r, e.project.name.clone(), e.project.hint.clone()))
            })
            .ok_or_else(not_found)?;
        let applied = |enabled: bool| {
            Ok(ProjectRequestGhAccessResult::Applied(
                ProjectRequestGhAccessResultApplied {
                    status: Default::default(),
                    enabled,
                },
            ))
        };
        if !p.enabled {
            // Withdrawing is immediate, and what was read is forgotten.
            self.drop_seals(&[gh_record(&p.project_id)]);
            self.pr.cache.retain(|_, e| e.project != p.project_id);
            self.set_gh_flag(&p.project_id, false);
            return applied(false);
        }
        if self.pr_granted(&p.project_id, &root) {
            return applied(true);
        }
        let field = |path: &str, value: String, flagged: bool| DisplayField {
            path: gt(path, &[]),
            type_: DisplayFieldType::String,
            value,
            flagged: flagged.then(|| Label::new("gesture.pr_read")),
        };
        let shown = match hint {
            Some(h) => format!("{name} ({h})"),
            None => name,
        };
        let fields = vec![
            field("gx.pr.project", shown, false),
            field(
                "gx.pr.command",
                format!("gh pr view <number> --repo github.com/<owner>/<repo> --json {GH_FIELDS}"),
                false,
            ),
            field("gx.pr.reads", gt("gx.pr.reads_value", &[]), false),
            field("gx.pr.never", gt("gx.pr.never_value", &[]), true),
        ];
        let needs = self.start_gesture(
            conn,
            GestureKind::PrRead,
            &gt("gx.pr.title", &[]),
            &gt("gx.pr.body", &[]),
            fields,
            false,
            GestureCtx::PrRead {
                project_id: p.project_id.clone(),
                root,
            },
            Some(p.project_id),
        )?;
        Ok(ProjectRequestGhAccessResult::NeedsGesture(needs))
    }

    /// After the gesture: the record is written if the project is still the one that was shown.
    pub(crate) fn finish_pr_access(&mut self, project_id: &str, root: &str) -> bool {
        let same = self
            .projects
            .get(project_id)
            .is_some_and(|e| !e.demo && e.root.as_deref() == Some(root));
        if !same {
            return false;
        }
        // Without a signing key, no permission.
        if !self.put_seal(&gh_record(project_id), |key| gh_seal(key, project_id, root)) {
            return false;
        }
        self.set_gh_flag(project_id, true);
        true
    }

    // --- State (B) -------------------------------------------------------------------------------------------

    fn pr_status_result(
        access: PullRequestStatusResultAccess,
        entry: Option<&Entry>,
        pending: bool,
    ) -> PullRequestStatusResult {
        PullRequestStatusResult {
            access,
            pending,
            fetched_at: entry.and_then(|e| e.fetched_at),
            next_refresh_at: entry.map(|e| e.attempted_at + MIN_GAP_MS),
            error: entry.and_then(|e| e.error).map(Label::new),
            pull_request: entry.and_then(|e| e.info.clone()),
        }
    }

    pub(crate) fn h_pull_request_status(
        &mut self,
        _conn: ConnId,
        p: PullRequestStatusParams,
    ) -> Res<PullRequestStatusResult> {
        use PullRequestStatusResultAccess as Access;
        let parts = Self::pr_parts(&p.owner, &p.repo, Some(p.number), None)?;
        let session = self.known_session(&p.session_id)?;
        // What the client names must be something the session printed.
        let links = self.session_pr_links(&p.session_id)?;
        if !is_listed(&links, &parts) {
            return Err(not_found());
        }
        if self.is_demo(&p.session_id) {
            let locale = self.demo.as_ref().map(|d| d.run.locale);
            return Ok(locale.map_or_else(
                || Self::pr_status_result(Access::Unavailable, None, false),
                |l| Self::pr_status_result(Access::Granted, Some(&demo_entry(l)), false),
            ));
        }
        let unavailable = || Self::pr_status_result(Access::Unavailable, None, false);
        let Some(project_id) = session.project_id.clone() else {
            return Ok(unavailable());
        };
        let Some(root) = self
            .projects
            .get(&project_id)
            .filter(|e| !e.demo)
            .and_then(|e| e.root.clone())
        else {
            return Ok(unavailable());
        };
        if !self.pr_granted(&project_id, &root) {
            return Ok(Self::pr_status_result(Access::NotGranted, None, false));
        }
        let key = key_of(&parts).ok_or_else(bad_request)?;
        let now = now_ms();
        let stale = self
            .pr
            .cache
            .get(&key)
            .is_none_or(|e| now >= e.attempted_at + MIN_GAP_MS);
        let busy = self.pr.cache.values().any(|e| e.running);
        if stale && !busy {
            self.start_pr_read(&key, &parts, &project_id);
        }
        // Waiting for its own read, or for the one that holds the single slot.
        let pending = self.pr.cache.get(&key).is_some_and(|e| e.running) || (stale && busy);
        Ok(Self::pr_status_result(
            Access::Granted,
            self.pr.cache.get(&key),
            pending,
        ))
    }

    /// Starts the read on its own thread. The answer comes back through `pr_read_done`.
    fn start_pr_read(&mut self, key: &str, parts: &Parts, project_id: &str) {
        let Target::Pull(number) = parts.target else {
            return;
        };
        if self.pr.cache.len() >= CACHE_MAX && !self.pr.cache.contains_key(key) {
            if let Some(oldest) = self
                .pr
                .cache
                .iter()
                .min_by_key(|(_, e)| e.attempted_at)
                .map(|(k, _)| k.clone())
            {
                self.pr.cache.remove(&oldest);
            }
        }
        let now = now_ms();
        let entry = self.pr.cache.entry(key.to_string()).or_insert(Entry {
            project: project_id.to_string(),
            info: None,
            fetched_at: None,
            attempted_at: now,
            error: None,
            running: false,
        });
        entry.attempted_at = now;
        entry.running = true;
        let (forced, home, cwd) = (
            self.o.gh_bin.clone(),
            self.o.home.clone(),
            self.o.data_dir.clone(),
        );
        let (owner, repo) = (parts.owner.clone(), parts.repo.clone());
        let tx = self.internal_tx.clone();
        let done_key = key.to_string();
        let spawned = std::thread::Builder::new()
            .name("shelltown-gh".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let result = read_with_gh(forced, home, cwd, owner, repo, number);
                let _ = tx.send(Internal::Guarded(Box::new(move |e: &mut Engine| {
                    e.pr_read_done(&done_key, result);
                })));
            });
        if spawned.is_err() {
            self.pr_read_done(key, Err("pr.gh_failed"));
        }
    }

    fn pr_read_done(&mut self, key: &str, result: Result<PullRequestInfo, &'static str>) {
        // Withdrawn while it was running: the entry is gone and the answer is dropped.
        let Some(entry) = self.pr.cache.get_mut(key) else {
            return;
        };
        entry.running = false;
        match result {
            Ok(info) => {
                entry.info = Some(info);
                entry.fetched_at = Some(now_ms());
                entry.error = None;
            }
            Err(code) => entry.error = Some(code),
        }
    }
}

/// The simulated answer of a demo session: drawn by the code, nothing is run or reached.
fn demo_entry(locale: shelltown_core::label::Locale) -> Entry {
    let now = now_ms();
    Entry {
        project: String::new(),
        info: Some(crate::demo::demo_pull_request(locale)),
        fetched_at: Some(now),
        attempted_at: now,
        error: None,
        running: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ProjectEntry;
    use crate::repo_trust::{trust_record, trust_seal, trust_unseal};

    fn project(id: &str) -> Project {
        Project {
            id: id.to_string(),
            name: id.to_string(),
            hint: None,
            kind: ProjectKind::Folder,
            room_id: None,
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
            last_active_at: None,
            created_at: 0,
        }
    }

    /// Issue #84 across the kinds of seal: dropping one project's `gh` grant raises the epoch and makes every other live seal
    /// again under it (another project's grant, a repository's approval); the dropped grant, written back as it was, is no grant.
    #[test]
    fn dropping_a_grant_keeps_the_other_live_seals_and_voids_the_old_one() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let dir =
            std::env::temp_dir().join(format!("st-seals-{}", shelltown_core::ids::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut options = crate::args::Options::for_unit_tests();
        // The key and its epoch in files, never in the keychain.
        options.seal_key_file = Some(dir.join("seal.key"));
        let mut e = Engine::new(options).unwrap();
        for id in ["prj_a", "prj_b"] {
            e.projects.insert(
                id.into(),
                ProjectEntry::new(project(id), Some(format!("/w/{id}"))),
            );
        }
        assert!(e.put_seal(&gh_record("prj_a"), |k| gh_seal(k, "prj_a", "/w/prj_a")));
        assert!(e.put_seal(&gh_record("prj_b"), |k| gh_seal(k, "prj_b", "/w/prj_b")));
        assert!(e.put_seal(&trust_record("prj_b"), |k| trust_seal(k, "prj_b", "aabbcc")));
        let epoch = e.sealing_key().unwrap().epoch;
        let old_grant = e.store.meta(&gh_record("prj_a")).unwrap().unwrap();

        e.drop_seals(&[gh_record("prj_a")]);

        assert_eq!(e.sealing_key().unwrap().epoch, epoch + 1);
        assert!(!e.pr_granted("prj_a", "/w/prj_a"));
        assert!(e.pr_granted("prj_b", "/w/prj_b"));
        let key = e.sealing_key();
        let approval = e.store.meta(&trust_record("prj_b")).unwrap().unwrap();
        assert_eq!(
            trust_unseal(key.as_ref(), "prj_b", &approval).as_deref(),
            Some("aabbcc")
        );
        // Another process writes the dropped grant back: it was sealed under the old epoch.
        e.store.set_meta(&gh_record("prj_a"), &old_grant).unwrap();
        assert!(!e.pr_granted("prj_a", "/w/prj_a"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_environment_of_gh_carries_no_token_and_no_inherited_variable() {
        let env = gh_env("/Users/someone");
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        for forbidden in [
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "GH_ENTERPRISE_TOKEN",
            "GH_HOST",
            "GH_REPO",
            "GIT_DIR",
            "GH_CONFIG_DIR",
        ] {
            assert!(!names.contains(&forbidden), "{forbidden}");
        }
        assert!(names.contains(&"HOME") && names.contains(&"GH_PROMPT_DISABLED"));
    }

    #[test]
    fn client_parts_are_validated_before_anything_else() {
        assert!(Engine::pr_parts("acme", "widgets", Some(5), None).is_ok());
        assert!(Engine::pr_parts("acme", "widgets", None, Some("feat/x")).is_ok());
        for (o, r, n, b) in [
            ("a/b", "r", Some(1), None),
            ("acme", "..", Some(1), None),
            ("acme", "r", Some(0), None),
            ("acme", "r", Some(1_000_000_000), None),
            ("acme", "r", None, None),
            ("acme", "r", Some(1), Some("x")),
            ("acme", "r", None, Some("../x")),
            ("acme", "r", None, Some("x y")),
        ] {
            assert!(Engine::pr_parts(o, r, n, b).is_err(), "{o} {r} {n:?} {b:?}");
        }
    }

    #[test]
    fn gh_is_not_found_in_a_folder_others_can_write_to() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("mt-gh-{}", shelltown_core::ids::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let gh = dir.join("gh");
        std::fs::write(&gh, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(find_gh(Some(&gh)).is_none(), "writable by others");
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(find_gh(Some(&gh)).is_none(), "not executable");
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(find_gh(Some(&gh)).is_some());
        assert!(find_gh(Some(&dir.join("absent"))).is_none());
    }
}
