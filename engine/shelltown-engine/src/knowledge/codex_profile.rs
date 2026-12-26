//! The Codex profile of a project: the notes Shelltown writes, on a native confirmation, into a profile that `codex -p` layers
//! over the person's configuration, and whether the file there now is current, an older copy, or changed.
use crate::engine::Engine;
use crate::requests::{not_available, ReqError, Res};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::knowledge::{
    codex_profile, codex_profile_name, codex_profile_text, plan, Agent, Doc, Item,
};
use shelltown_core::protocol::*;

/// What a Codex profile holds (for the demo, its text too), as remembered in `codex_profile:<project>` once Shelltown wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ProfileCopy {
    /// SHA-256 of the file as written.
    sha: String,
    pub(super) rev: u64,
    pub(super) items: u64,
    pub(super) left_out: u64,
    #[serde(skip)]
    pub(super) text: String,
}

/// What `items` give `agent` at version `rev`.
pub(super) fn copy_of(items: &[Item], rev: u64, agent: Agent) -> ProfileCopy {
    let pl = plan(items, agent);
    ProfileCopy {
        rev,
        items: pl.sent as u64,
        left_out: pl.left_out as u64,
        text: pl.text,
        ..Default::default()
    }
}

/// The Codex profile of a project now, and what it gives a new Codex session.
pub(super) struct ProfileNow {
    pub(super) state: KnowledgeCodexProfileState,
    pub(super) name: String,
    /// What a new session receives: the notes as they are now (`current`), the earlier copy (`older`), nothing otherwise (the
    /// version of the notes now, no text).
    pub(super) gives: ProfileCopy,
}

impl ProfileNow {
    pub(super) fn out(&self) -> KnowledgeCodexProfile {
        KnowledgeCodexProfile {
            state: self.state,
            name: self.name.clone(),
        }
    }
}

fn profile_key(project_id: &str) -> String {
    format!("codex_profile:{project_id}")
}

impl Engine {
    /// The Codex profile of a project now, `doc` being its notes. `current`: the file is exactly what Shelltown would write from
    /// the notes now. `older`: exactly what Shelltown wrote earlier (its digest is remembered, and it reads back as a profile
    /// Shelltown makes). `changed`: anything else, including a file that cannot be read as the person's single, regular file. The
    /// demo's is in memory.
    pub(super) fn codex_profile_now(
        &mut self,
        project_id: &str,
        demo: bool,
        doc: &Doc,
    ) -> Res<ProfileNow> {
        use KnowledgeCodexProfileState::{Changed, Current, Off, Older};
        let name = codex_profile_name(project_id).ok_or_else(not_available)?;
        let now = copy_of(&doc.items, doc.rev, Agent::Codex);
        let nothing = ProfileCopy {
            rev: doc.rev,
            ..Default::default()
        };
        let (state, gives) = if demo {
            // The fixture: Codex holds the first note only, an earlier version, so "older" can be seen.
            let held = self
                .knowledge
                .demo_profile
                .entry(project_id.to_string())
                .or_insert_with(|| {
                    let first = &doc.items[..doc.items.len().min(1)];
                    Some(copy_of(first, doc.rev.saturating_sub(1), Agent::Codex))
                })
                .clone();
            match held {
                None => (Off, nothing),
                Some(c) if c.text == now.text => (Current, now),
                Some(c) => (Older, c),
            }
        } else {
            let location =
                self.managed_location(ManagedTarget::CodexProjectProfile, Some(project_id))?;
            match location.snapshot().map(|s| s.text) {
                Err(_) => (Changed, nothing),
                Ok(None) => (Off, nothing),
                Ok(Some(file)) if file == codex_profile(&now.text) => (Current, now),
                Ok(Some(file)) => {
                    let written: Option<ProfileCopy> = self
                        .store
                        .meta(&profile_key(project_id))
                        .ok()
                        .flatten()
                        .and_then(|s| serde_json::from_str(&s).ok());
                    match (written, codex_profile_text(&file)) {
                        (Some(c), Some(text)) if c.sha == sha256_hex(file.as_bytes()) => {
                            (Older, ProfileCopy { text, ..c })
                        }
                        _ => (Changed, nothing),
                    }
                }
            }
        };
        Ok(ProfileNow { state, name, gives })
    }

    /// The person's switch: prepares the native confirmation that writes the notes as they are now into the profile, or removes
    /// it. The content comes from the notes only; once it is written, the version it holds is remembered (only a remembered
    /// profile can be `older`). The demo's changes in memory and never writes anything.
    pub(crate) fn h_knowledge_codex_profile(
        &mut self,
        conn: crate::conn::ConnId,
        p: KnowledgeCodexProfileParams,
    ) -> Res<KnowledgeCodexProfileResult> {
        use KnowledgeCodexProfileResultV1Status::{Applied, Unchanged};
        let (_, demo) = self.knowledge_project(&p.project_id)?;
        let doc = self.knowledge_doc(&p.project_id, demo);
        let wanted = copy_of(&doc.items, doc.rev, Agent::Codex);
        let done = |this: &mut Engine, status| -> Res<KnowledgeCodexProfileResult> {
            let codex_profile = this.codex_profile_now(&p.project_id, demo, &doc)?.out();
            Ok(KnowledgeCodexProfileResult::V1(
                KnowledgeCodexProfileResultV1 {
                    status,
                    codex_profile,
                },
            ))
        };
        if demo {
            self.knowledge
                .demo_profile
                .insert(p.project_id.clone(), p.enabled.then_some(wanted));
            return done(self, Applied);
        }
        let location =
            self.managed_location(ManagedTarget::CodexProjectProfile, Some(&p.project_id))?;
        let before = location.snapshot().map_err(|_| not_available())?;
        let after = p.enabled.then(|| codex_profile(&wanted.text));
        // Removed: nothing is remembered. Written: the digest of exactly this content, and the version of the notes it holds.
        let remember = match &after {
            Some(a) if a.len() > location.limit() => {
                return Err(ReqError::new(ErrorCode::TooLarge))
            }
            Some(a) => serde_json::to_string(&ProfileCopy {
                sha: sha256_hex(a.as_bytes()),
                text: String::new(),
                ..wanted
            })
            .map_err(|_| ReqError::new(ErrorCode::Internal))?,
            None => String::new(),
        };
        if before.text == after {
            // Already as asked. A file that is exactly what Shelltown makes from the notes now is remembered again as its own (a
            // record lost, or the file put back), so that it reads `older`, not `changed`, after the next edit; no file, nothing
            // is remembered (a copy put back later reads `changed`).
            let _ = self.store.set_meta(&profile_key(&p.project_id), &remember);
            return done(self, Unchanged);
        }
        let gesture = self.managed_gesture(
            conn,
            crate::managed::Change {
                location,
                before,
                after,
                target: ManagedTarget::CodexProjectProfile,
                remember: Some((profile_key(&p.project_id), remember)),
                project: Some(p.project_id),
            },
            false,
        )?;
        Ok(KnowledgeCodexProfileResult::NeedsGesture(gesture))
    }
}
