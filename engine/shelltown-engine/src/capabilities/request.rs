//! The `capabilities.get` request: which places to read for a project or a session, the read on a guard thread (cached), and
//! the answer, which says plainly that no live session reports what it loaded.
use super::cache::read_cached;
use super::demo::demo_result;
use super::merge::{merge, provider_out};
use super::ReadCtx;
use crate::engine::Engine;
use crate::requests::{not_available, not_found, Res};
use shelltown_core::protocol::*;
use std::path::{Component, PathBuf};
use std::time::Duration;

/// Longest the engine thread waits for the files.
const READ_WAIT: Duration = Duration::from_millis(1_500);

fn lexical_clean(p: &str) -> Option<PathBuf> {
    let path = PathBuf::from(p);
    (path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)))
        .then_some(path)
}

impl Engine {
    pub(crate) fn h_capabilities_get(
        &mut self,
        _conn: crate::conn::ConnId,
        p: CapabilitiesGetParams,
    ) -> Res<CapabilitiesGetResult> {
        // The session names its project when the request does not.
        let session = match &p.session_id {
            Some(id) => Some(self.known_session(id)?),
            None => None,
        };
        let mut project_id = p
            .project_id
            .clone()
            .or_else(|| session.as_ref().and_then(|s| s.project_id.clone()));
        // The project of a session may have no folder (a discussion): then only the person's own files are read.
        if p.project_id.is_none()
            && project_id.as_ref().is_some_and(|id| {
                !self
                    .projects
                    .get(id)
                    .is_some_and(|e| e.demo || e.project.kind != ProjectKind::Virtual)
            })
        {
            project_id = None;
        }
        let entry = match &project_id {
            Some(id) => Some(self.projects.get(id).ok_or_else(not_found)?),
            None => None,
        };
        if let Some(e) = entry {
            if e.project.kind == ProjectKind::Virtual && !e.demo {
                return Err(not_found());
            }
        }
        let repo = entry.map(|e| e.project.repo_config.clone());
        let demo = entry.is_some_and(|e| e.demo)
            || p.session_id.as_deref().is_some_and(|s| self.is_demo(s));
        if demo {
            let known = p.session_id.is_some();
            return Ok(demo_result(project_id, p.session_id, repo, known));
        }
        if let Some(id) = &project_id {
            self.refresh_repo_config(id);
        }
        let repo = project_id
            .as_ref()
            .and_then(|id| self.projects.get(id))
            .map(|e| e.project.repo_config.clone());
        let approved = repo.as_ref().is_none_or(|r| {
            matches!(
                r.state,
                RepoConfigState::Approved | RepoConfigState::NotApplicable
            )
        });
        let root = project_id
            .as_ref()
            .and_then(|id| self.projects.get(id))
            .and_then(|e| e.root.as_deref())
            .and_then(lexical_clean);
        let cwd = p
            .session_id
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .and_then(|e| e.cwd.as_deref())
            .and_then(lexical_clean)
            .filter(|c| root.as_ref() != Some(c));
        let home = PathBuf::from(&self.o.home);
        let ctx = ReadCtx {
            claude_json: if self.o.set_config_dir {
                self.o.claude_home.join(".claude.json")
            } else {
                home.join(".claude.json")
            },
            codex_dir: home.join(".codex"),
            claude_home: self.o.claude_home.clone(),
            home,
            root: root.clone(),
            cwd,
            approved,
        };
        // Keyed by the project folder when there is one: a folder that waits for a system permission only refuses its own reads.
        let domain = root.clone().unwrap_or_else(|| ctx.claude_home.clone());
        let key = format!("capabilities:{}", project_id.as_deref().unwrap_or("user"));
        let cache = self.caps.cache.clone();
        let Ok(declared) = self
            .guard
            .call(key, &domain, READ_WAIT, move || read_cached(&cache, &ctx))
        else {
            return Err(not_available());
        };
        // No session says what it loaded: an interactive CLI in a terminal reports nothing of the kind.
        let session_provider_codex = session
            .as_ref()
            .is_some_and(|s| s.source == SessionSource::Codex);
        let known = false;
        let reason = if p.session_id.is_none() {
            Some(CapabilitiesGetResultLiveReason::NoSession)
        } else if session_provider_codex {
            Some(CapabilitiesGetResultLiveReason::Unsupported)
        } else {
            Some(CapabilitiesGetResultLiveReason::NotDriven)
        };
        let merged = merge(declared.cands, None);
        Ok(CapabilitiesGetResult {
            project_id,
            session_id: p.session_id,
            repo_state: repo,
            live: CapabilitiesGetResultLive { known, reason },
            providers: vec![
                provider_out(CapabilityProviderProvider::Claude, declared.claude),
                provider_out(CapabilityProviderProvider::Codex, declared.codex),
            ],
            items: merged.items,
            truncated: merged.truncated,
            other_commands: merged.other_commands,
        })
    }
}
