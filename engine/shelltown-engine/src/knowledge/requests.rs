//! The panel's requests: a project's instruction files and the person's items, which version of the items each conversation
//! holds, and adding, editing, importing and removing items.
use super::codex_profile::copy_of;
use super::demo::{demo_doc, demo_file_text, demo_files};
use super::files::{preview, read_cached, Files, ReadCtx, Rec};
use crate::engine::Engine;
use crate::requests::{bad_request, not_available, not_found, ReqError, Res};
use crate::util::now_ms;
use shelltown_core::ids::random_hex;
use shelltown_core::knowledge::{
    clean_preview, clean_text, clean_title, item_id, plan, Agent, Agents, Doc, Item, Kind, Plan,
    Refused, MAX_ITEMS, MAX_ITEM_BYTES, MAX_TOTAL_BYTES,
};
use shelltown_core::memory::clean_line;
use shelltown_core::protocol::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Longest the engine thread waits for the files.
const READ_WAIT: Duration = Duration::from_millis(1_500);
/// Sessions listed.
const MAX_SESSIONS: usize = 60;

/// The items as the person reads them (instructions first, then in the order added: the order that is sent), with what each agent
/// gets of each, and Claude Code's plan.
fn items_out(doc: &Doc) -> (Vec<KnowledgeItem>, Plan) {
    let (c, x) = (
        plan(&doc.items, Agent::Claude),
        plan(&doc.items, Agent::Codex),
    );
    let mut order: Vec<usize> = (0..doc.items.len()).collect();
    order.sort_by_key(|&i| (doc.items[i].kind == Kind::Reference, i));
    let items = order
        .into_iter()
        .map(|i| {
            let item = &doc.items[i];
            KnowledgeItem {
                id: item.id.clone(),
                kind: item.kind,
                title: item.title.clone(),
                text: item.text.clone(),
                bytes: item.text.len() as u64,
                enabled: item.enabled,
                agents: item.agents,
                redactions: item.redactions,
                created_at: item.created_at,
                updated_at: item.updated_at,
                delivery: KnowledgeItemDelivery {
                    claude: c.delivery[i],
                    codex: x.delivery[i],
                },
            }
        })
        .collect();
    (items, c)
}

fn refused(r: Refused) -> ReqError {
    match r {
        Refused::Empty => bad_request(),
        Refused::TooLarge => ReqError::new(ErrorCode::TooLarge),
    }
}

fn meta_key(project_id: &str) -> String {
    format!("knowledge:{project_id}")
}

impl Engine {
    /// The project a request names: its root for a real one, `None` for the demo's. Refuses an unknown project and one without a
    /// folder (a discussion).
    pub(super) fn knowledge_project(&self, project_id: &str) -> Res<(Option<String>, bool)> {
        let entry = self.projects.get(project_id).ok_or_else(not_found)?;
        if entry.demo {
            return Ok((None, true));
        }
        if entry.project.kind == ProjectKind::Virtual {
            return Err(not_found());
        }
        let root = entry.root.clone().ok_or_else(not_found)?;
        Ok((Some(root), false))
    }

    pub(super) fn knowledge_doc(&mut self, project_id: &str, demo: bool) -> Doc {
        if demo {
            return self
                .knowledge
                .demo
                .entry(project_id.to_string())
                .or_insert_with(|| demo_doc(now_ms()))
                .clone();
        }
        let stored = self.store.meta(&meta_key(project_id)).ok().flatten();
        Doc::parse(stored.as_deref())
    }

    fn knowledge_save(&mut self, project_id: &str, demo: bool, doc: &Doc) -> Res<()> {
        if demo {
            self.knowledge
                .demo
                .insert(project_id.to_string(), doc.clone());
            return Ok(());
        }
        self.store
            .set_meta(&meta_key(project_id), &doc.to_json())
            .map_err(|_| ReqError::new(ErrorCode::Internal))
    }

    /// The instruction files of a project (cached for a few seconds, shared by the list and the previews).
    fn knowledge_files(&mut self, project_id: &str, root: &str) -> Res<Files> {
        self.refresh_repo_config(project_id);
        let approved = self
            .projects
            .get(project_id)
            .map(|e| &e.project.repo_config)
            .is_none_or(|r| {
                matches!(
                    r.state,
                    RepoConfigState::Approved | RepoConfigState::NotApplicable
                )
            });
        let home = PathBuf::from(&self.o.home);
        let ctx = ReadCtx {
            codex_dir: home.join(".codex"),
            claude_home: self.o.claude_home.clone(),
            home,
            root: Some(PathBuf::from(root)).filter(|p| p.is_absolute()),
            approved,
        };
        let cache = self.knowledge.cache.clone();
        self.guard
            .call(
                format!("knowledge:files:{project_id}"),
                &PathBuf::from(root),
                READ_WAIT,
                move || read_cached(&cache, &ctx),
            )
            .map_err(|_| not_available())
    }

    /// What each session of the project got, most recent first.
    fn knowledge_sessions(
        &mut self,
        project_id: &str,
        rev: u64,
        demo: bool,
    ) -> Vec<KnowledgeSession> {
        let mut rows: Vec<(u64, String, KnowledgeSessionProvider, bool)> = Vec::new();
        for (sid, e) in &self.sessions {
            let s = &e.session;
            if s.project_id.as_deref() != Some(project_id) || s.archived {
                continue;
            }
            let driven = match s.source {
                SessionSource::ClaudeSpawned => true,
                SessionSource::Codex => e
                    .provider_id
                    .as_deref()
                    .is_some_and(|p| p.starts_with("codex-ses_")),
                SessionSource::Demo => true,
                SessionSource::ClaudeLocal => false,
                _ => continue,
            };
            let provider = if s.source == SessionSource::Codex {
                Agent::Codex
            } else {
                Agent::Claude
            };
            rows.push((s.state_since, sid.clone(), provider, driven));
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        rows.truncate(MAX_SESSIONS);
        if demo && self.knowledge.demo_revs.is_empty() {
            // Fixtures: the first conversation holds the current notes, the second an older version, the rest none.
            for (n, row) in rows.iter().enumerate().take(2) {
                self.knowledge
                    .demo_revs
                    .insert(row.1.clone(), rev - n as u64);
            }
        }
        let held: HashMap<String, u64> = if demo {
            self.knowledge.demo_revs.clone()
        } else {
            self.store
                .knowledge_revs(project_id)
                .unwrap_or_default()
                .into_iter()
                .collect()
        };
        rows.into_iter()
            .map(|(_, sid, provider, driven)| {
                let (status, held) = if self.knowledge_opted_out(&sid) {
                    (KnowledgeSessionStatus::OptedOut, None)
                } else {
                    match held.get(&sid) {
                        Some(&r) if r == rev => (KnowledgeSessionStatus::Current, Some(r)),
                        Some(&r) => (KnowledgeSessionStatus::Older, Some(r)),
                        None if driven => (KnowledgeSessionStatus::None, None),
                        None => (KnowledgeSessionStatus::NotDriven, None),
                    }
                };
                KnowledgeSession {
                    session_id: sid,
                    provider,
                    status,
                    rev: held,
                }
            })
            .collect()
    }

    pub(crate) fn h_knowledge_get(
        &mut self,
        _conn: crate::conn::ConnId,
        p: KnowledgeGetParams,
    ) -> Res<KnowledgeGetResult> {
        let (root, demo) = self.knowledge_project(&p.project_id)?;
        let files = match &root {
            Some(root) => self.knowledge_files(&p.project_id, root)?,
            None => demo_files(),
        };
        let doc = self.knowledge_doc(&p.project_id, demo);
        let (items, claude) = items_out(&doc);
        let codex = self.codex_profile_now(&p.project_id, demo, &doc)?;
        let repo_state = self
            .projects
            .get(&p.project_id)
            .map(|e| e.project.repo_config.clone());
        let sessions = self.knowledge_sessions(&p.project_id, doc.rev, demo);
        Ok(KnowledgeGetResult {
            project_id: p.project_id,
            rev: doc.rev,
            repo_state,
            files: files.recs.iter().map(Rec::out).collect(),
            files_truncated: files.truncated,
            items,
            limits: KnowledgeGetResultLimits {
                max_items: MAX_ITEMS as u64,
                max_item_bytes: MAX_ITEM_BYTES as u64,
                max_total_bytes: MAX_TOTAL_BYTES as u64,
            },
            sent: KnowledgeGetResultSent {
                claude: KnowledgeGetResultSentClaude {
                    items: claude.sent as u64,
                    bytes: claude.text.len() as u64,
                },
                codex: KnowledgeGetResultSentCodex {
                    items: codex.gives.items,
                    bytes: codex.gives.text.len() as u64,
                },
            },
            codex_profile: codex.out(),
            sessions,
        })
    }

    pub(crate) fn h_knowledge_file(
        &mut self,
        _conn: crate::conn::ConnId,
        p: KnowledgeFileParams,
    ) -> Res<KnowledgeFileResult> {
        let (root, _demo) = self.knowledge_project(&p.project_id)?;
        let Some(root) = root else {
            // The demo: invented text, found by the same id.
            let files = demo_files();
            let rec = files
                .recs
                .iter()
                .find(|r| r.id() == p.file_id)
                .filter(|r| r.previewable())
                .ok_or_else(not_found)?;
            let (text, _) = clean_preview(&demo_file_text(rec));
            return Ok(KnowledgeFileResult {
                file: rec.out(),
                text,
                truncated: false,
                redactions: 0,
            });
        };
        let rec = self
            .knowledge_files(&p.project_id, &root)?
            .recs
            .into_iter()
            .find(|r| r.id() == p.file_id)
            .ok_or_else(not_found)?;
        // The file is read on a guard thread, like every other read of the person's folders: a folder that does not answer
        // (a network volume, a permission prompt) never holds the engine thread.
        let file = rec.out();
        let at = rec.read_path().ok_or_else(not_found)?.to_path_buf();
        let (text, truncated, redactions) = self
            .guard
            .call(
                format!("knowledge:preview:{}:{}", p.project_id, p.file_id),
                &at,
                READ_WAIT,
                move || preview(&rec),
            )
            .map_err(|_| not_available())?
            .ok_or_else(not_found)?;
        Ok(KnowledgeFileResult {
            file,
            text,
            truncated,
            redactions,
        })
    }

    pub(crate) fn h_knowledge_import(
        &mut self,
        conn: crate::conn::ConnId,
        p: KnowledgeImportParams,
    ) -> Res<NeedsGesture> {
        let (_, demo) = self.knowledge_project(&p.project_id)?;
        if demo {
            return Err(not_available());
        }
        self.start_gesture(
            conn,
            GestureKind::FilePick,
            &crate::decisions::helper_text("gx.import.title", &[]),
            &crate::decisions::helper_text("gx.import.body", &[]),
            vec![],
            true,
            crate::gestures::GestureCtx::ImportNote {
                project: p.project_id.clone(),
            },
            Some(p.project_id),
        )
    }

    pub(crate) fn finish_import_note(&mut self, project: &str, path: &str) -> bool {
        let path = Path::new(path);
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ![
            "txt", "md", "markdown", "rst", "csv", "tsv", "json", "yaml", "yml", "toml",
        ]
        .contains(&ext.as_str())
        {
            return false;
        }
        let Some(parent) = path.parent() else {
            return false;
        };
        let Some(file) = path.file_name() else {
            return false;
        };
        let loc = crate::managed::Location::new(parent.to_path_buf(), PathBuf::from(file));
        let Ok(before) = loc.snapshot() else {
            return false;
        };
        let Some(text) = before
            .text
            .filter(|s| s.len() <= MAX_ITEM_BYTES && !s.contains('\0'))
        else {
            return false;
        };
        let title = clean_line(
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Reference"),
            120,
        );
        let p = KnowledgePutParams {
            project_id: project.into(),
            item_id: None,
            kind: Some(KnowledgePutParamsKind::Reference),
            title: Some(title),
            text: Some(text),
            agents: Some(KnowledgePutParamsAgents::Both),
            enabled: Some(true),
        };
        self.h_knowledge_put(0, p).is_ok()
    }

    pub(crate) fn h_knowledge_put(
        &mut self,
        _conn: crate::conn::ConnId,
        p: KnowledgePutParams,
    ) -> Res<KnowledgePutResult> {
        let (_, demo) = self.knowledge_project(&p.project_id)?;
        let mut doc = self.knowledge_doc(&p.project_id, demo);
        let now = now_ms();
        let kind = p.kind.map(|k| match k {
            KnowledgePutParamsKind::Instructions => Kind::Instructions,
            KnowledgePutParamsKind::Reference => Kind::Reference,
        });
        let agents = p.agents.map(|a| match a {
            KnowledgePutParamsAgents::Both => Agents::Both,
            KnowledgePutParamsAgents::Claude => Agents::Claude,
            KnowledgePutParamsAgents::Codex => Agents::Codex,
        });
        let title = p
            .title
            .as_deref()
            .map(clean_title)
            .transpose()
            .map_err(refused)?;
        let text = p
            .text
            .as_deref()
            .map(clean_text)
            .transpose()
            .map_err(refused)?;
        let id = match &p.item_id {
            Some(id) => {
                let item = doc
                    .items
                    .iter_mut()
                    .find(|i| &i.id == id)
                    .ok_or_else(not_found)?;
                if let Some(k) = kind {
                    item.kind = k;
                }
                if let Some(t) = title {
                    item.title = t;
                }
                if let Some((t, n)) = text {
                    item.text = t;
                    item.redactions = n;
                }
                if let Some(e) = p.enabled {
                    item.enabled = e;
                }
                if let Some(a) = agents {
                    item.agents = a;
                }
                item.updated_at = now;
                id.clone()
            }
            None => {
                let (Some(kind), Some(title), Some((text, redactions))) = (kind, title, text)
                else {
                    return Err(bad_request());
                };
                if doc.items.len() >= MAX_ITEMS {
                    return Err(ReqError::new(ErrorCode::TooLarge));
                }
                let id = item_id(&random_hex(12));
                doc.items.push(Item {
                    id: id.clone(),
                    kind,
                    title,
                    text,
                    enabled: p.enabled.unwrap_or(true),
                    agents: agents.unwrap_or(Agents::Both),
                    redactions,
                    created_at: now,
                    updated_at: now,
                });
                id
            }
        };
        doc.rev += 1;
        self.knowledge_save(&p.project_id, demo, &doc)?;
        let (items, _) = items_out(&doc);
        let item = items
            .into_iter()
            .find(|i| i.id == id)
            .ok_or_else(not_found)?;
        Ok(KnowledgePutResult { item, rev: doc.rev })
    }

    pub(crate) fn h_knowledge_delete(
        &mut self,
        _conn: crate::conn::ConnId,
        p: KnowledgeDeleteParams,
    ) -> Res<KnowledgeDeleteResult> {
        let (_, demo) = self.knowledge_project(&p.project_id)?;
        let mut doc = self.knowledge_doc(&p.project_id, demo);
        let before = doc.items.len();
        doc.items.retain(|i| i.id != p.item_id);
        if doc.items.len() == before {
            return Err(not_found());
        }
        doc.rev += 1;
        self.knowledge_save(&p.project_id, demo, &doc)?;
        Ok(KnowledgeDeleteResult { rev: doc.rev })
    }

    pub(crate) fn h_knowledge_context(
        &mut self,
        _conn: crate::conn::ConnId,
        p: KnowledgeContextParams,
    ) -> Res<KnowledgeContextResult> {
        let (_, demo) = self.knowledge_project(&p.project_id)?;
        let doc = self.knowledge_doc(&p.project_id, demo);
        let (agent, gives, how) = match p.agent {
            KnowledgeContextParamsAgent::Claude => (
                KnowledgeContextResultAgent::Claude,
                copy_of(&doc.items, doc.rev, Agent::Claude),
                KnowledgeContextResultDelivery::Launch,
            ),
            // What the profile gives, in every state: the notes now, the earlier copy, or nothing.
            KnowledgeContextParamsAgent::Codex => (
                KnowledgeContextResultAgent::Codex,
                self.codex_profile_now(&p.project_id, demo, &doc)?.gives,
                KnowledgeContextResultDelivery::Profile,
            ),
        };
        Ok(KnowledgeContextResult {
            agent,
            rev: gives.rev,
            bytes: gives.text.len() as u64,
            items: gives.items,
            left_out: gives.left_out,
            delivery: if gives.text.is_empty() {
                KnowledgeContextResultDelivery::None
            } else {
                how
            },
            text: gives.text,
        })
    }
}
