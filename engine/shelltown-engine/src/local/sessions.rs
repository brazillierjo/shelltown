//! The Shelltown session of each conversation the adapter observes: found again (in memory, in the archives) or created,
//! the record it starts as, and what Shelltown may do with it (its capabilities: decisions 0025, 0030, 0032).
use super::{entry_kind, Target};
use crate::engine::{Engine, SessionEntry};
use crate::util::log;
use serde_json::Map;
use shelltown_core::derive::{Facts, Signal};
use shelltown_core::fingerprint::appearance_seed;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::sessionfile::EntryKind;

/// A conversation that a person had in Claude Desktop or a terminal can be continued in Shelltown (decision 0025). Not what a
/// script (`claude -p`, the SDK) or the daemon (`--bg`) runs: there is no conversation to continue there.
pub(crate) fn takeover_possible(provider: &ProviderRef) -> bool {
    match provider.entry {
        ProviderRefEntry::Interactive | ProviderRefEntry::Unknown => true,
        // Claude Desktop and the VS Code extension report themselves as SDK entry points: the same `claude` transcript (decision 0032).
        ProviderRefEntry::Sdk => matches!(
            provider.app,
            Some(ProviderRefApp::ClaudeDesktop | ProviderRefApp::Vscode)
        ),
        ProviderRefEntry::Background | ProviderRefEntry::Print => false,
    }
}

/// Capabilities of a session observed in Claude Desktop or a terminal. We read. We do not reply into a live one: the person
/// continues it in Shelltown once nothing else has a process on it (`takeover`). There is no cross-session mailbox any more
/// (decision 0030): a message for a session that is still open elsewhere is refused. An archived conversation can be continued
/// like any other: the resume brings it back from the archives (decision 0032), so `archived` only changes the reason shown.
pub(crate) fn local_capabilities(
    alive: Option<bool>,
    provider: &ProviderRef,
    archived: bool,
) -> Capabilities {
    let deny = |code: &str| Capability {
        allowed: false,
        modes: Vec::new(),
        reason: Some(Label::new(code)),
    };
    let takeover = takeover_possible(provider);
    let live = alive == Some(true);
    Capabilities {
        can_read: Capability {
            allowed: true,
            modes: vec!["transcript".to_string()],
            reason: Some(Label::new("cap.read.terminal")),
        },
        can_reply: if live {
            // No cross-session mailbox (decision 0030): the way is "Continue in Shelltown" once the other process has ended.
            deny("cap.reply.elsewhere")
        } else if takeover {
            Capability {
                allowed: true,
                modes: vec!["takeover".to_string()],
                reason: Some(Label::new("cap.reply.takeover")),
            }
        } else {
            deny("cap.reply.read_only")
        },
        can_approve: deny("cap.approve.hook_missing"),
        can_stop: deny(if provider.entry == ProviderRefEntry::Background {
            "cap.stop.not_yet"
        } else {
            "cap.stop.terminal"
        }),
        can_resume: if live {
            deny("cap.resume.elsewhere")
        } else if takeover {
            Capability {
                allowed: true,
                modes: vec!["takeover".to_string()],
                reason: archived.then(|| Label::new("cap.resume.unarchive")),
            }
        } else {
            deny("cap.resume.script")
        },
    }
}

impl Engine {
    /// The Shelltown session of a conversation: the one on stage, one brought back from the archives to its place, or a new
    /// one; it enters the scene with the state `first` tells.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_session(
        &mut self,
        uuid: &str,
        cwd: Option<&str>,
        entry: EntryKind,
        version: Option<&str>,
        name: Option<&str>,
        started_at: Option<u64>,
        now: u64,
        first: &[Signal],
    ) -> String {
        if let Some(id) = self.local.by_provider.get(uuid).cloned() {
            if self.sessions.contains_key(&id) {
                return id;
            }
        }
        if let Ok(Some(id)) = self.store.session_for_provider(uuid) {
            self.local.by_provider.insert(uuid.to_string(), id.clone());
            if self.sessions.contains_key(&id) {
                return id;
            }
            if let Ok(Some(row)) = self.store.session(&id) {
                // Resume of a session from the archives: it comes back, to its place.
                let mut session = row.session;
                session.archived = false;
                session.archived_at = None;
                session.ended_at = None;
                let room = session.room_id.clone();
                let seat = self.free_seat(&room);
                session.seat = seat;
                self.enter_scene(
                    SessionEntry {
                        last_sent: Map::new(),
                        session,
                        provider_id: Some(uuid.to_string()),
                        title_is_custom: row.title_is_custom,
                        facts: Facts::new(),
                        demo: false,
                        dirty: true,
                        cwd: cwd.map(str::to_string),
                        todos: Vec::new(),
                        listed_in_agents: false,
                        stopped_at: None,
                        lost_at: None,
                        driver_alive: false,
                        ended_with_app: false,
                    },
                    first,
                    now,
                );
                return id;
            }
        }
        let id = format!("ses_{}", random_hex(12));
        self.create_session(
            &id,
            uuid,
            cwd,
            entry,
            version,
            name,
            started_at.unwrap_or(now),
            now,
            first,
        );
        id
    }

    /// Brings a session into the world, with the state its first signals tell.
    pub(crate) fn enter_scene(&mut self, mut entry: SessionEntry, first: &[Signal], now: u64) {
        for signal in first {
            entry.facts.apply(signal, now);
        }
        let timing = self.current_timing();
        entry.sync_with_facts(now, &timing);
        self.add_session(entry);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn base_session(
        &self,
        id: &str,
        uuid: &str,
        entry: EntryKind,
        version: Option<&str>,
        name: Option<&str>,
        started_at: u64,
        now: u64,
    ) -> Session {
        let provider = ProviderRef {
            kind: ProviderRefKind::Claude,
            session_id: Some(uuid.to_string()),
            version: version.map(str::to_string),
            entry: entry_kind(entry),
            app: None,
        };
        Session {
            id: id.to_string(),
            source: SessionSource::ClaudeLocal,
            project_id: None,
            room_id: String::new(),
            seat: 0,
            title: if self.o.count_only {
                None
            } else {
                self.title_for(uuid, name)
            },
            appearance_seed: appearance_seed(uuid),
            persona: None,
            state: SessionState::Unknown,
            state_since: now,
            state_source: StateSource::None,
            state_reason: Some(Label::new("state.no_signal")),
            process_alive: None,
            last_signal_at: None,
            current_tool: None,
            activity: None,
            waiting: None,
            capabilities: local_capabilities(None, &provider, false),
            provider,
            branch: None,
            worktree: None,
            workdir: None,
            started_at,
            ended_at: None,
            duration_ms: None,
            context: None,
            cost: None,
            model: None,
            permission_mode: None,
            codex_mode: None,
            mode_held: None,
            remote_control: None,
            subagents: Vec::new(),
            terminal: TerminalInfo {
                available: false,
                level: TerminalLevel::None,
                reason: None,
                command_active: false,
                hosted: None,
                screen: None,
            },
            outbox: None,
            stats: SessionStats {
                messages: 0,
                turns: None,
                files_touched: None,
                lines_added: None,
                lines_removed: None,
            },
            warnings: Vec::new(),
            experimental: false,
            archived: false,
            archived_at: None,
            resumed_from: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn create_session(
        &mut self,
        id: &str,
        uuid: &str,
        cwd: Option<&str>,
        entry: EntryKind,
        version: Option<&str>,
        name: Option<&str>,
        started_at: u64,
        now: u64,
        first: &[Signal],
    ) {
        let (project_id, room_id, branch, worktree, workdir) = self.place_for_cwd(cwd, now);
        let mut session = self.base_session(id, uuid, entry, version, name, started_at, now);
        session.seat = self.free_seat(&room_id);
        session.project_id = project_id;
        session.room_id = room_id;
        session.branch = branch;
        session.worktree = worktree;
        session.workdir = workdir;
        self.local
            .by_provider
            .insert(uuid.to_string(), id.to_string());
        if let Err(e) = self.store.save_session(&session, Some(uuid), false) {
            log("store.save_session", &e.to_string());
        }
        self.enter_scene(
            SessionEntry {
                last_sent: Map::new(),
                session,
                provider_id: Some(uuid.to_string()),
                title_is_custom: false,
                facts: Facts::new(),
                demo: false,
                dirty: true,
                cwd: cwd.map(str::to_string),
                todos: Vec::new(),
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: false,
                ended_with_app: false,
            },
            first,
            now,
        );
    }

    /// Frees what follows a session that went to the archives.
    pub fn local_session_archived(&mut self, session_id: &str) {
        let keys: Vec<String> = self
            .local
            .tails
            .iter()
            .filter(|(_, t)| t.session_id == session_id)
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            if let Some(tail) = self.local.tails.remove(&key) {
                self.local.targets.remove(&tail.token);
                if tail.subagent.is_none() {
                    let uuid = tail.uuid;
                    self.local.subagent_dirs.retain(|_, (u, _)| *u != uuid);
                    self.local.awaiting_subagents.remove(&uuid);
                    self.local
                        .targets
                        .retain(|_, t| !matches!(t, Target::SubagentsDir(u) if *u == uuid));
                    self.local
                        .known_subagents
                        .retain(|k| !k.starts_with(uuid.as_str()));
                }
            }
        }
        self.stats.files_watched = self.local.tails.len() as u64;
        self.local.pending.retain(|_, p| p.session_id != session_id);
        if let Some(pid) = self.local.session_proc.remove(session_id) {
            if let Some(p) = self.local.procs.remove(&pid) {
                if let Some(token) = p.token {
                    self.local.targets.remove(&token);
                }
            }
        }
        self.terminal_session_gone(session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(entry: ProviderRefEntry, app: Option<ProviderRefApp>) -> ProviderRef {
        ProviderRef {
            kind: ProviderRefKind::Claude,
            session_id: None,
            version: None,
            entry,
            app,
        }
    }

    #[test]
    fn capabilities_refuse_with_a_reason_and_never_grant_a_decision() {
        let terminal = provider(
            ProviderRefEntry::Interactive,
            Some(ProviderRefApp::Terminal),
        );
        let c = local_capabilities(Some(true), &terminal, false);
        assert!(c.can_read.allowed);
        for denied in [&c.can_approve, &c.can_stop, &c.can_resume] {
            assert!(!denied.allowed);
            assert!(denied.modes.is_empty());
            assert!(denied.reason.is_some());
        }
        // Still open elsewhere: never taken over (two writers), and no mailbox (decision 0030): no reply at all.
        assert!(
            !c.can_reply.allowed
                && c.can_reply.modes.is_empty()
                && c.can_reply.reason.as_ref().unwrap().code == "cap.reply.elsewhere"
        );
        assert_eq!(c.can_resume.reason.unwrap().code, "cap.resume.elsewhere");
        // No process: "Continue in Shelltown", and a message continues it as the person.
        let idle = local_capabilities(Some(false), &terminal, false);
        assert!(idle.can_reply.allowed && idle.can_reply.modes == ["takeover"]);
        assert!(idle.can_resume.allowed && idle.can_resume.modes == ["takeover"]);
        let unknown = local_capabilities(None, &terminal, false);
        assert_eq!(unknown.can_resume.modes, ["takeover"]);
        // Not a conversation: the daemon's, a script's.
        for entry in [ProviderRefEntry::Background, ProviderRefEntry::Print] {
            let d = local_capabilities(Some(false), &provider(entry, None), false);
            assert!(!d.can_reply.allowed && !d.can_resume.allowed);
            assert_eq!(d.can_resume.reason.unwrap().code, "cap.resume.script");
        }
        // Claude Desktop reports itself as an SDK entry point; another SDK client is a script.
        let desktop = provider(ProviderRefEntry::Sdk, Some(ProviderRefApp::ClaudeDesktop));
        assert!(
            local_capabilities(Some(false), &desktop, false)
                .can_resume
                .allowed
        );
        // The VS Code extension too: the same transcript, the same two-writers checks (decision 0032).
        let vscode = provider(ProviderRefEntry::Sdk, Some(ProviderRefApp::Vscode));
        assert!(
            local_capabilities(Some(false), &vscode, false)
                .can_resume
                .allowed
        );
        let script = provider(ProviderRefEntry::Sdk, Some(ProviderRefApp::Other));
        assert!(
            !local_capabilities(Some(false), &script, false)
                .can_resume
                .allowed
        );
        // Archived: continued like any other, and the resume brings it back (the capability agrees with `session.resume`).
        let archived = local_capabilities(Some(false), &terminal, true);
        assert!(archived.can_reply.allowed && archived.can_reply.modes == ["takeover"]);
        assert!(archived.can_resume.allowed && archived.can_resume.modes == ["takeover"]);
        assert_eq!(
            archived.can_resume.reason.unwrap().code,
            "cap.resume.unarchive"
        );
        // Still not a conversation when it is a script's.
        let script_archived =
            local_capabilities(Some(false), &provider(ProviderRefEntry::Print, None), true);
        assert!(!script_archived.can_reply.allowed && !script_archived.can_resume.allowed);
        assert_eq!(
            script_archived.can_reply.reason.unwrap().code,
            "cap.reply.read_only"
        );
    }
}
