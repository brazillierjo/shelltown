//! Building the engine: the database opened, the world it kept restored (rooms, projects, sessions, the day's counters),
//! and the read thread that takes heavy searches off the engine thread. Apart because all of it happens once, at start.
use super::{
    session_map, Engine, Internal, ProjectEntry, RoomEntry, SearchJob, SessionEntry, Stats,
    ToolEntry, Window, ROOM_PAUSE,
};
use crate::args::Options;
use crate::conn::ConnId;
use crate::local::LocalState;
use crate::settings::{Scope as SettingsScope, SettingsState};
use crate::terminal::TerminalState;
use crate::util::{local_day, log, next_local_midnight, now_ms};
use crate::watcher::Watcher;
use serde_json::Map;
use shelltown_core::derive::Facts;
use shelltown_core::ids::random_hex;
use shelltown_core::label::{Label, LocalText, Locale};
use shelltown_core::protocol::*;
use shelltown_core::theme::BREAK_THEME;
use shelltown_store::{Reader, SearchRequest, Store};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::Rc;
use std::time::Instant;
use tokio::sync::mpsc;

impl Engine {
    pub fn new(o: Options) -> Result<Engine, String> {
        let mut store = if o.count_only {
            Store::open_memory()
        } else {
            Store::open(&o.data_dir)
        }
        .map_err(|e| e.to_string())?;
        let (instance_lock, instance_owner) = if o.count_only {
            (None, true)
        } else {
            crate::continuity::take_instance_lock(&o.data_dir)
        };
        // Context files of project notes nobody used for two weeks (decision 0027).
        if !o.count_only {
            crate::knowledge::prune_context_files(&o.data_dir, std::path::Path::new(""));
            crate::hosted::prune_attachment_dirs(&o.data_dir);
        }
        if !o.count_only {
            // Handovers whose conversations are gone (decision 0028).
            let _ = store.prune_handovers();
        }
        if let Some(path) = store.quarantined() {
            log(
                "store.quarantined",
                &path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
        }
        let (inbound_tx, inbound_rx) = mpsc::channel(4096);
        let (internal_tx, internal_rx) = mpsc::unbounded_channel();
        let now = now_ms();
        let seq = store.seq_ceiling();
        let today = local_day(now);
        let watcher = Rc::new(Watcher::new().map_err(|e| e.to_string())?);
        let mut settings = SettingsState::defaults();
        for row in store.settings().map_err(|e| e.to_string())? {
            let scope = if row.scope == "engine" {
                SettingsScope::Engine
            } else {
                SettingsScope::Principal
            };
            settings.load(scope, &row.key, row.value);
        }
        let mut engine = Engine {
            local: LocalState::new(&o),
            mcp: crate::mcp::McpState::new(o.mcp_write_every),
            o,
            store,
            conns: HashMap::new(),
            next_conn: 1,
            inbound_tx,
            inbound_rx: Some(inbound_rx),
            guard: {
                let back = internal_tx.clone();
                crate::guard::Guard::new(std::sync::Arc::new(move |c| {
                    drop(back.send(Internal::Guarded(c)));
                }))
            },
            internal_tx,
            internal_rx: Some(internal_rx),
            decisions: None,
            notch_conn: None,
            watcher,
            stats: Stats::default(),
            instance_id: format!("eng_{}", random_hex(8)),
            started: Instant::now(),
            seq,
            oldest_seq: seq,
            ring: VecDeque::new(),
            rooms: HashMap::new(),
            projects: HashMap::new(),
            projects_refresh_at: 0,
            sessions: HashMap::new(),
            tools: HashMap::new(),
            permissions: BTreeMap::new(),
            usage: empty_usage(now),
            adapters: adapters_at_start(),
            protection: Protection {
                state: ProtectionState::NotInstalled,
                reason: Some(Label::new("protection.not_installed")),
                checked_at: now,
            },
            settings,
            demo_status: DemoStatus {
                active: false,
                scenario: None,
                seed: None,
                speed: None,
                started_at: None,
            },
            demo: None,
            gest: Default::default(),
            hosted: Default::default(),
            shells: Default::default(),
            meet: Default::default(),
            seals: Default::default(),
            codex: Default::default(),
            setup: Default::default(),
            quota: Default::default(),
            outbox: Default::default(),
            statusline: Default::default(),
            notices: Default::default(),
            memory: Default::default(),
            caps: Default::default(),
            knowledge: Default::default(),
            handover: Default::default(),
            open: Default::default(),
            pr: Default::default(),
            runs: Default::default(),
            login_env: Default::default(),
            desktop_listed: Default::default(),
            rawlog: Default::default(),
            terminal: TerminalState::default(),
            next_midnight: next_local_midnight(now),
            today,
            session_windows: HashMap::new(),
            tool_windows: HashMap::new(),
            usage_window: Window::default(),
            next_heartbeat: 0,
            next_persist: 0,
            search_tx: None,
            in_flight: HashMap::new(),
            uploads: HashMap::new(),
            stopping: false,
            sleep_at: None,
            _instance_lock: instance_lock,
            instance_owner,
            inherited_alive: 0,
            #[cfg(feature = "dev-ws")]
            dev_token: random_hex(32),
        };
        engine.next_heartbeat = now + engine.o.heartbeat_ms;
        engine.restore()?;
        Ok(engine)
    }

    /// The world as the database kept it, before any source has spoken again.
    fn restore(&mut self) -> Result<(), String> {
        self.restore_rooms()?;
        self.restore_projects()?;
        self.restore_sessions()?;
        self.restore_today()?;
        self.recount_all_rooms();
        // At once: the folders are checked on dedicated threads while the first reads settle, so that the first snapshot
        // already holds the person's projects.
        self.offer_projects();
        Ok(())
    }

    /// The rooms the database kept, and the break room.
    fn restore_rooms(&mut self) -> Result<(), String> {
        let now = now_ms();
        // The break room always exists, at order 0 of row 0, against the bay window.
        for row in self.store.rooms().map_err(|e| e.to_string())? {
            self.rooms.insert(
                row.room.id.clone(),
                RoomEntry {
                    visible: row.visible,
                    room: row.room,
                    demo: false,
                    empty_since: None,
                },
            );
        }
        if !self.rooms.contains_key(ROOM_PAUSE) {
            let room = Room {
                id: ROOM_PAUSE.to_string(),
                project_id: None,
                kind: RoomKind::Break,
                name: LocalText::code("room.pause"),
                name_is_custom: false,
                theme: BREAK_THEME.to_string(),
                theme_is_custom: false,
                row: 0,
                order: 0,
                seats: 4,
                active_sessions: 0,
                created_at: now,
            };
            let _ = self.store.save_room(&room, true);
            self.rooms.insert(
                ROOM_PAUSE.to_string(),
                RoomEntry {
                    room,
                    visible: true,
                    demo: false,
                    empty_since: None,
                },
            );
        }
        Ok(())
    }

    /// The known projects, each with as many worktrees as last counted.
    fn restore_projects(&mut self) -> Result<(), String> {
        let rows = self.store.projects().map_err(|e| e.to_string())?;
        for mut row in rows {
            // `ghRead` is derived, never stored: it comes from the sealed record.
            row.project.gh_read = match row.root.as_deref() {
                Some(root) => self.pr_granted(&row.project.id, root).then_some(true),
                None => None,
            };
            let mut entry = ProjectEntry::new(row.project, row.root);
            for i in 0..entry.project.worktrees {
                entry.worktrees.insert(format!("connu-{i}"));
            }
            self.projects.insert(entry.project.id.clone(), entry);
        }
        Ok(())
    }

    /// The sessions still in the world, without what was only true while the engine ran.
    fn restore_sessions(&mut self) -> Result<(), String> {
        for row in self.store.active_sessions().map_err(|e| e.to_string())? {
            let provider = row.provider_id.clone();
            let id = row.session.id.clone();
            let mut facts = Facts::restored(
                row.session.state,
                row.session.state_since,
                row.session.state_source,
                row.session.last_signal_at,
            );
            // A session already stopped by a previous closing keeps its reason and its next step across restarts.
            if row.session.state == SessionState::Stopped {
                match row.session.state_reason.as_ref().map(|r| r.code.as_str()) {
                    Some(shelltown_core::derive::STOPPED_WITH_APP_RESUMABLE) => {
                        facts.remember_stopped_with_app(true);
                    }
                    Some(shelltown_core::derive::STOPPED_WITH_APP) => {
                        facts.remember_stopped_with_app(false);
                    }
                    _ => {}
                }
            }
            let mut entry = SessionEntry {
                last_sent: Map::new(),
                session: row.session,
                provider_id: row.provider_id,
                title_is_custom: row.title_is_custom,
                facts,
                demo: false,
                dirty: false,
                cwd: None,
                todos: Vec::new(),
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: false,
                ended_with_app: false,
            };
            // Nothing that follows is certain until the sources have spoken again.
            entry.session.current_tool = None;
            entry.session.waiting = None;
            entry.session.process_alive = None;
            // No CLI of the engine runs it yet.
            entry.session.remote_control = None;
            // A subagent that worked when the engine stopped may have ended since: what its transcript or its card says next decides.
            // One row per subagent: earlier versions added one at each restart (the one that says it ended is kept).
            let mut rows: Vec<Subagent> = Vec::new();
            for mut row in std::mem::take(&mut entry.session.subagents) {
                if row.state == SubagentState::Running {
                    row.state = SubagentState::Unknown;
                    row.current_tool = None;
                }
                match rows.iter_mut().find(|r| r.id == row.id) {
                    Some(kept) if crate::local::is_at_work(kept.state) => *kept = row,
                    Some(_) => {}
                    None => rows.push(row),
                }
            }
            entry.session.subagents = rows;
            // A hosted session has no pseudo-terminal after a restart (decision 0030): what its screen showed is not true any more.
            // `hosted` stays (the placard resumes it in a new one); the screen goes.
            if entry.session.terminal.hosted == Some(true) {
                entry.session.terminal.screen = None;
                entry.session.terminal.available = false;
                entry.session.terminal.level = shelltown_core::protocol::TerminalLevel::None;
            }
            entry.last_sent = session_map(&entry.session, Some(Locale::Fr));
            if let Some(provider) = provider {
                self.local.by_provider.insert(provider, id.clone());
            }
            self.sessions.insert(id, entry);
        }
        Ok(())
    }

    /// Today's counters: the tool bar and the tokens.
    fn restore_today(&mut self) -> Result<(), String> {
        for (key, value) in self
            .store
            .daily_all(&self.today.0, "tool")
            .map_err(|e| e.to_string())?
        {
            if let Ok(stat) = serde_json::from_value::<ToolStat>(value) {
                self.tools.insert(
                    key,
                    ToolEntry {
                        stat,
                        demo: false,
                        active: BTreeMap::new(),
                        recent: BTreeSet::new(),
                    },
                );
            }
        }
        for (_, value) in self
            .store
            .daily_all(&self.today.0, "usage")
            .map_err(|e| e.to_string())?
        {
            if let Ok(tokens) = serde_json::from_value::<TokenUsage>(value) {
                self.usage.tokens = tokens;
            }
        }
        Ok(())
    }

    /// Read thread for heavy requests. Without it (in-memory database), they run on the engine thread.
    pub(super) fn start_reader(&mut self) {
        if self.o.count_only {
            return;
        }
        let Ok(reader) = Reader::open(&self.o.data_dir) else {
            log("reader.unavailable", "");
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel::<SearchJob>();
        let back = self.internal_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("shelltown-lecture".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let outcome = reader.search(&job.request).map_err(|e| e.to_string());
                    if back
                        .send(Internal::SearchDone {
                            conn: job.conn,
                            id: job.id,
                            outcome,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        if spawned.is_ok() {
            self.search_tx = Some(tx);
        }
    }

    /// Sends a search to the read thread. Without one, the job comes back (`Err`) to be run on the engine thread.
    pub fn submit_search(
        &mut self,
        conn: ConnId,
        id: String,
        request: SearchRequest,
    ) -> Result<(), Box<(ConnId, String, SearchRequest)>> {
        let Some(tx) = &self.search_tx else {
            return Err(Box::new((conn, id, request)));
        };
        match tx.send(SearchJob {
            conn,
            id: id.clone(),
            request,
        }) {
            Ok(()) => Ok(()),
            Err(e) => {
                let job = e.0;
                Err(Box::new((job.conn, job.id, job.request)))
            }
        }
    }
}

/// The adapters as the engine starts, before any source has been read.
fn adapters_at_start() -> Vec<Adapter> {
    vec![
        adapter(
            SessionSource::ClaudeLocal,
            AdapterState::Active,
            false,
            false,
            Some("adapter.not_tested"),
        ),
        adapter(
            SessionSource::ClaudeSpawned,
            AdapterState::Inactive,
            false,
            false,
            Some("adapter.not_yet"),
        ),
        adapter(
            SessionSource::Discussion,
            AdapterState::Inactive,
            false,
            false,
            Some("adapter.not_yet"),
        ),
        adapter(
            SessionSource::Codex,
            AdapterState::Unavailable,
            false,
            true,
            Some("adapter.codex_absent"),
        ),
        adapter(
            SessionSource::Demo,
            AdapterState::Inactive,
            false,
            true,
            Some("adapter.demo_inactive"),
        ),
    ]
}

fn empty_usage(now: u64) -> Usage {
    Usage {
        as_of: now,
        counters: UsageCounters {
            sessions: 0,
            working: 0,
            tool: 0,
            waiting: 0,
            idle: 0,
            on_break: 0,
            done: 0,
            error: 0,
            stopped: 0,
            unknown: 0,
        },
        tokens: TokenUsage {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        },
        cost: None,
        limits: Vec::new(),
    }
}

fn adapter(
    id: SessionSource,
    state: AdapterState,
    experimental: bool,
    tested: bool,
    reason: Option<&str>,
) -> Adapter {
    Adapter {
        id,
        state,
        experimental,
        tested_for_real: tested,
        reason: reason.map(Label::new),
        version: None,
    }
}
