//! What a transcript says about its session, applied as it is read: the turn and its tools (the session's facts, or a
//! subagent's row), usage and cost, title, mode, branch, files touched, media; and the statistics of each tool used.
use super::model_label;
use super::subagents::{end_if_at_work, end_subagent, is_at_work, is_final_tool, revive_subagent};
use crate::engine::Engine;
use crate::util::log;
use shelltown_core::derive::Signal;
use shelltown_core::label::{Label, LocalText};
use shelltown_core::neutralize::{clip_chars, mask_secrets};
use shelltown_core::protocol::*;
use shelltown_core::transcript::{ToolClose, ToolOpen, ToolOutcome, TranscriptEvent};

impl Engine {
    /// The statistics of a tool, made the first time it is used; returns its identifier.
    fn tool_entry(&mut self, name: &str) -> String {
        let id = shelltown_core::tools::tool_id(name);
        let since = self.today.1;
        self.tools.entry(id.clone()).or_insert_with(|| {
            let class = shelltown_core::tools::classify_tool(name);
            crate::engine::ToolEntry {
                stat: ToolStat {
                    id: id.clone(),
                    kind: class.kind,
                    name: name.to_string(),
                    label: LocalText::tool(name),
                    icon: class.icon,
                    mcp_server: class.mcp_server,
                    count: 0,
                    active_count: 0,
                    failure_count: 0,
                    denied_count: 0,
                    last_used_at: None,
                    since,
                    outage: None,
                },
                demo: false,
                active: Default::default(),
                recent: Default::default(),
            }
        });
        id
    }

    /// A tool has just started.
    fn tool_begin(&mut self, session: &str, name: &str, at: u64, live: bool) {
        let today = self.today.1;
        if at < today && !live {
            return;
        }
        let id = self.tool_entry(name);
        if let Some(tool) = self.tools.get_mut(&id) {
            tool.stat.count += 1;
            tool.stat.last_used_at = Some(at);
            tool.recent.insert(session.to_string());
            if live {
                *tool.active.entry(session.to_string()).or_default() += 1;
                tool.stat.active_count += 1;
            }
        }
        self.tool_changed(&id);
    }

    /// A tool found still open once its transcript is read to the end: in use by the session (`add`).
    pub(super) fn tool_active(&mut self, session: &str, name: &str, add: bool) {
        let id = self.tool_entry(name);
        if let Some(tool) = self.tools.get_mut(&id) {
            if add {
                *tool.active.entry(session.to_string()).or_default() += 1;
                tool.stat.active_count += 1;
                tool.recent.insert(session.to_string());
            }
        }
        self.tool_changed(&id);
    }

    /// A tool closed: no longer in use by the session; a failure or a refusal of today counted.
    fn tool_end(&mut self, session: &str, name: &str, outcome: ToolOutcome, at: u64) {
        let today = self.today.1;
        let id = self.tool_entry(name);
        if let Some(tool) = self.tools.get_mut(&id) {
            if let Some(n) = tool.active.get_mut(session) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    tool.active.remove(session);
                }
                tool.stat.active_count = tool.stat.active_count.saturating_sub(1);
            }
            if at >= today {
                match outcome {
                    ToolOutcome::Failed | ToolOutcome::Interrupted => tool.stat.failure_count += 1,
                    ToolOutcome::Denied => tool.stat.denied_count += 1,
                    ToolOutcome::Done => {}
                }
            }
        }
        self.tool_changed(&id);
    }

    /// Applies a fact from a transcript. Returns true if the session changed.
    pub(super) fn on_transcript_event(
        &mut self,
        session_id: &str,
        uuid: &str,
        subagent: Option<&str>,
        event: TranscriptEvent,
        live: bool,
        now: u64,
    ) -> bool {
        let source = StateSource::Transcript;
        match event {
            TranscriptEvent::TurnStarted {
                at,
                origin: _,
                activity,
            } => self.on_turn_started(session_id, subagent, at, activity, live, now),
            TranscriptEvent::ToolOpened(open) => {
                self.on_tool_opened(session_id, subagent, open, live, now)
            }
            TranscriptEvent::ToolClosed(close) => {
                self.on_tool_closed(session_id, subagent, close, live, now)
            }
            TranscriptEvent::TurnEnded { at, evidence } => {
                let Some(entry) = self.sessions.get_mut(session_id) else {
                    return false;
                };
                if let Some(sub) = subagent {
                    if let Some(row) = entry.session.subagents.iter_mut().find(|s| s.id == sub) {
                        end_if_at_work(row, SubagentState::Done, at);
                    }
                    return true;
                }
                if live {
                    entry.facts.apply(
                        &Signal::TurnEnded { source, evidence },
                        at.max(now.saturating_sub(5_000)),
                    );
                    self.turn_over(session_id, crate::turns::TurnEnd::Ok, None);
                }
                true
            }
            TranscriptEvent::Interrupted { at } => {
                // A subagent stopped in its run (its task stopped, its agent interrupted): that run is over.
                if let Some(sub) = subagent {
                    if let Some(row) = self
                        .sessions
                        .get_mut(session_id)
                        .and_then(|e| e.session.subagents.iter_mut().find(|s| s.id == sub))
                    {
                        end_if_at_work(row, SubagentState::Stopped, at);
                    }
                    return true;
                }
                if live {
                    if let Some(entry) = self.sessions.get_mut(session_id) {
                        entry.facts.apply(
                            &Signal::Interrupted { source },
                            at.max(now.saturating_sub(5_000)),
                        );
                    }
                    self.turn_over(session_id, crate::turns::TurnEnd::Interrupted, None);
                }
                live
            }
            TranscriptEvent::ApiError { at } => {
                if live && subagent.is_none() {
                    if let Some(entry) = self.sessions.get_mut(session_id) {
                        entry.facts.apply(
                            &Signal::ApiError { source },
                            at.max(now.saturating_sub(5_000)),
                        );
                    }
                    self.turn_over(session_id, crate::turns::TurnEnd::Error, None);
                }
                live
            }
            TranscriptEvent::ApiRetry { .. } | TranscriptEvent::Compacted { .. } => false,
            TranscriptEvent::Usage {
                at,
                model,
                usage,
                context_tokens,
            } => self.on_usage(session_id, subagent, at, model, usage, context_tokens),
            TranscriptEvent::Cost { .. } if subagent.is_some() => false,
            TranscriptEvent::Cost {
                at,
                usd,
                lines_added,
                lines_removed,
                duration_ms,
            } => self.on_cost(session_id, at, usd, lines_added, lines_removed, duration_ms),
            TranscriptEvent::Title { text, custom: _ } => {
                if self.o.count_only || subagent.is_some() {
                    return false;
                }
                let Some(title) = self.title_for(uuid, Some(&text)) else {
                    return false;
                };
                if let Some(entry) = self.sessions.get_mut(session_id) {
                    if !entry.title_is_custom {
                        entry.session.title = Some(title);
                        return true;
                    }
                }
                false
            }
            TranscriptEvent::PermissionMode(mode) => {
                if subagent.is_some() {
                    return false;
                }
                if let Some(entry) = self.sessions.get_mut(session_id) {
                    entry.session.permission_mode = Some(mode);
                    return true;
                }
                false
            }
            TranscriptEvent::Branch(branch) => {
                if let Some(entry) = self.sessions.get_mut(session_id) {
                    if entry.session.branch.is_none() && subagent.is_none() && branch != "HEAD" {
                        entry.session.branch = Some(branch);
                        return true;
                    }
                }
                false
            }
            TranscriptEvent::Cwd(_) => false,
            TranscriptEvent::TwoWriters => {
                if let Some(entry) = self.sessions.get_mut(session_id) {
                    entry
                        .session
                        .warnings
                        .push(Label::new("notice.two_writers"));
                    return true;
                }
                false
            }
            TranscriptEvent::SubagentSpawned { .. } => {
                self.scan_subagents(session_id, uuid);
                true
            }
            TranscriptEvent::TaskNotification {
                at,
                task_id,
                status,
                ..
            } => self.on_task_notification(session_id, uuid, at, &task_id, &status, live),
            TranscriptEvent::FileTouched(path) => {
                if self.store.file_touched(session_id, &path).is_ok() {
                    let count = self.store.files_touched_count(session_id).ok();
                    if let Some(entry) = self.sessions.get_mut(session_id) {
                        entry.session.stats.files_touched = count;
                        return true;
                    }
                }
                false
            }
            TranscriptEvent::Todos(todos) => {
                if let Some(entry) = self.sessions.get_mut(session_id) {
                    entry.todos = todos;
                }
                false
            }
            TranscriptEvent::MediaInline { media, bytes } => {
                if let Err(e) = self.store.media_put(&media, session_id, Some(&bytes), None) {
                    log("store.media_put", &e.to_string());
                }
                false
            }
            TranscriptEvent::PersistedOutput {
                media, file_name, ..
            } => {
                if let Err(e) = self
                    .store
                    .media_put(&media, session_id, None, Some(&file_name))
                {
                    log("store.media_put", &e.to_string());
                }
                false
            }
        }
    }

    /// A turn starts: the session works, and says at what; in a subagent's transcript, that subagent works again.
    fn on_turn_started(
        &mut self,
        session_id: &str,
        subagent: Option<&str>,
        at: u64,
        activity: Option<String>,
        live: bool,
        now: u64,
    ) -> bool {
        let source = StateSource::Transcript;
        let Some(entry) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if let Some(sub) = subagent {
            // Only what is written now: reading the history of a subagent that already ended does not bring it back.
            if let Some(row) = entry
                .session
                .subagents
                .iter_mut()
                .find(|s| live && s.id == sub)
            {
                revive_subagent(row);
            }
            return true;
        }
        if let Some(activity) = activity {
            entry.session.activity = Some(LocalText::raw(
                mask_secrets(clip_chars(&activity, 160)).text,
            ));
        }
        if live {
            entry.facts.apply(
                &Signal::TurnStarted { source },
                at.max(now.saturating_sub(5_000)),
            );
        }
        true
    }

    /// A tool opens: counted, then held by the session (its facts) or by the subagent whose transcript it is.
    fn on_tool_opened(
        &mut self,
        session_id: &str,
        subagent: Option<&str>,
        open: ToolOpen,
        live: bool,
        now: u64,
    ) -> bool {
        let source = StateSource::Transcript;
        self.tool_begin(session_id, &open.name, open.at, live);
        if let Some(sub) = subagent {
            if let Some(entry) = self.sessions.get_mut(session_id) {
                if let Some(row) = entry.session.subagents.iter_mut().find(|s| s.id == sub) {
                    // A tool it opens now proves it works (it may have been found on disk with no proof either way).
                    if live {
                        revive_subagent(row);
                    }
                    if row.state == SubagentState::Running {
                        row.current_tool = Some(LocalText::tool(&open.name));
                    }
                }
            }
            return true;
        }
        if live {
            if let Some(entry) = self.sessions.get_mut(session_id) {
                entry.facts.apply(
                    &Signal::ToolOpened {
                        source,
                        id: open.tool_use_id.clone(),
                        name: open.name,
                        started_at: open.at,
                        summary: open.summary,
                        tool_use_id: Some(open.tool_use_id),
                    },
                    now,
                );
            }
        }
        true
    }

    /// A tool closes: counted with its outcome, and released by the session or the subagent; the tool a subagent's run ends with
    /// ends that subagent.
    fn on_tool_closed(
        &mut self,
        session_id: &str,
        subagent: Option<&str>,
        close: ToolClose,
        live: bool,
        now: u64,
    ) -> bool {
        let source = StateSource::Transcript;
        self.tool_end(session_id, &close.name, close.outcome, close.at);
        if let Some(sub) = subagent {
            if let Some(entry) = self.sessions.get_mut(session_id) {
                if let Some(row) = entry.session.subagents.iter_mut().find(|s| s.id == sub) {
                    row.current_tool = None;
                    // A workflow's agent and a subagent handing its report back end on this tool's result, not on `end_turn`:
                    // without it they stayed "working" until something else said they were over.
                    if is_final_tool(&close.name) && matches!(close.outcome, ToolOutcome::Done) {
                        end_subagent(row, SubagentState::Done, close.at);
                    }
                }
            }
            return true;
        }
        if live {
            if let Some(entry) = self.sessions.get_mut(session_id) {
                entry.facts.apply(
                    &Signal::ToolClosed {
                        source,
                        id: close.tool_use_id,
                    },
                    now,
                );
            }
        }
        true
    }

    /// Tokens used: today's total counts a subagent's too; the session's context and model come from its own transcript only.
    fn on_usage(
        &mut self,
        session_id: &str,
        subagent: Option<&str>,
        at: u64,
        model: Option<String>,
        usage: TokenUsage,
        context_tokens: u64,
    ) -> bool {
        if at >= self.today.1 {
            self.usage.tokens.input += usage.input;
            self.usage.tokens.output += usage.output;
            self.usage.tokens.cache_read += usage.cache_read;
            self.usage.tokens.cache_write += usage.cache_write;
            self.usage_changed();
        }
        if subagent.is_some() {
            return false;
        }
        if let Some(entry) = self.sessions.get_mut(session_id) {
            // The CLI's own status line is more precise: its recent value stays (statusline.rs).
            if !entry.session.context.as_ref().is_some_and(|c| {
                crate::statusline::fresh(c.source == ContextUsageSource::Statusline, c.as_of, at)
            }) {
                entry.session.context = Some(ContextUsage {
                    used_tokens: context_tokens,
                    max_tokens: None,
                    percent: None,
                    exact: false,
                    source: ContextUsageSource::Usage,
                    as_of: at,
                });
            }
            if let Some(model) = model {
                entry.session.model = Some(ModelInfo {
                    label: model_label(&model),
                    id: model,
                });
            }
            return true;
        }
        false
    }

    /// The session's cost so far (an estimate), and the lines and time its own transcript reports.
    fn on_cost(
        &mut self,
        session_id: &str,
        at: u64,
        usd: f64,
        lines_added: Option<u64>,
        lines_removed: Option<u64>,
        duration_ms: Option<u64>,
    ) -> bool {
        if let Some(entry) = self.sessions.get_mut(session_id) {
            if !entry.session.cost.as_ref().is_some_and(|c| {
                crate::statusline::fresh(c.source == CostInfoSource::Statusline, c.as_of, at)
            }) {
                entry.session.cost = Some(CostInfo {
                    usd,
                    estimated: true,
                    source: CostInfoSource::CostState,
                    as_of: at,
                });
            }
            if lines_added.is_some() {
                entry.session.stats.lines_added = lines_added;
            }
            if lines_removed.is_some() {
                entry.session.stats.lines_removed = lines_removed;
            }
            if duration_ms.is_some() {
                entry.session.duration_ms = duration_ms;
            }
            self.usage_changed();
            return true;
        }
        false
    }

    /// A background task's end, as a transcript announces it: the subagent it names is over, with the state it says.
    fn on_task_notification(
        &mut self,
        session_id: &str,
        uuid: &str,
        at: u64,
        task_id: &str,
        status: &str,
        live: bool,
    ) -> bool {
        if let Some(entry) = self.sessions.get_mut(session_id) {
            if let Some(row) = entry.session.subagents.iter_mut().find(|s| s.id == task_id) {
                let state = match status {
                    "completed" => Some(SubagentState::Done),
                    "failed" => Some(SubagentState::Failed),
                    "killed" | "stopped" => Some(SubagentState::Stopped),
                    _ => None,
                };
                if let Some(state) = state {
                    let at = row.ended_at.unwrap_or(at);
                    end_subagent(row, state, at);
                }
                return true;
            }
        }
        // A workflow's notification names the workflow, not its agents: their cards, read again, say which are over.
        let working = self
            .sessions
            .get(session_id)
            .is_some_and(|e| e.session.subagents.iter().any(|s| is_at_work(s.state)));
        if live && working {
            self.scan_subagents(session_id, uuid);
        }
        false
    }
}
