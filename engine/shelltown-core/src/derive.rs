//! Rule of truth: the state of a session is deduced from facts, never from wishful thinking.
//!
//! `status` comes from the process; hooks and the transcript come from the session. `state` from `claude agents` comes out
//! of a model query: only `stopped` without a process is kept from it. A missing pid does not mean finished. A lost signal
//! gives `unknown`, with its reason. See PROTOCOL.md, "What fixes the state".
use crate::label::Label;
use crate::neutralize::neutralize_line;
use crate::protocol::{SessionState, StateSource};
use crate::sessionfile::{is_strict_uuid, ProcStatus};
use serde_json::Value;

/// Reason of a `stopped` session that Shelltown was driving when the app closed (or the engine died), and that a message resumes.
pub const STOPPED_WITH_APP_RESUMABLE: &str = "state.interrupted_resume";
/// Same, for a session that cannot be resumed (discussion, Codex).
pub const STOPPED_WITH_APP: &str = "state.interrupted";

impl SessionState {
    /// Stopping the process now would lose work: a turn is running, or a request waits for the person.
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            SessionState::Working
                | SessionState::Tool
                | SessionState::WaitingPermission
                | SessionState::WaitingAnswer
        )
    }
}

/// Settings `doneHoldMs` and `breakAfterMs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub done_hold_ms: u64,
    pub break_after_ms: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            done_hold_ms: 8_000,
            break_after_ms: 90_000,
        }
    }
}

/// Proof that a turn really ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEvidence {
    /// `stop_reason: end_turn` in the transcript.
    EndTurn,
    /// `system/turn_duration`.
    TurnDuration,
    /// `system/stop_hook_summary`.
    StopSummary,
    /// Hook `Stop`.
    StopHook,
}

/// What the session is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    Permission,
    Question,
}

/// A fact received from a source.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// `sessions/<pid>.json`: the process is alive and says where it stands.
    Proc {
        status: Option<ProcStatus>,
        waiting_for: Option<String>,
    },
    /// The process no longer exists. `clean_exit`: it removed its file on the way out.
    ProcessGone {
        clean_exit: bool,
    },
    /// Entry of `claude agents --json --all`.
    AgentList {
        has_process: bool,
        status: Option<ProcStatus>,
        waiting_for: Option<String>,
        source_state: Option<String>,
    },
    SessionStarted {
        source: StateSource,
    },
    SessionEnded {
        source: StateSource,
    },
    TurnStarted {
        source: StateSource,
    },
    ToolOpened {
        source: StateSource,
        id: String,
        name: String,
        started_at: u64,
        summary: Option<String>,
        tool_use_id: Option<String>,
    },
    ToolClosed {
        source: StateSource,
        id: String,
    },
    /// Replaces the list of open tools, at the end of a transcript catch-up.
    ToolsSnapshot {
        source: StateSource,
        tools: Vec<OpenTool>,
    },
    PermissionAsked {
        source: StateSource,
        question: bool,
    },
    TurnEnded {
        source: StateSource,
        evidence: TurnEvidence,
    },
    Interrupted {
        source: StateSource,
    },
    /// The app (or the engine) closed while Shelltown was driving this session: its process was stopped with it, not by the
    /// session's own choice. `resumable`: sending a message resumes the same conversation.
    StoppedWithApp {
        resumable: bool,
    },
    ApiError {
        source: StateSource,
    },
    /// No effect on the state: event understood, no consequence here.
    Nothing,
}

/// Tool in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTool {
    pub id: String,
    pub name: String,
    pub started_at: u64,
    pub summary: Option<String>,
    pub tool_use_id: Option<String>,
    pub source: StateSource,
}

/// Result of the deduction.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub state: SessionState,
    pub source: StateSource,
    pub reason: Option<Label>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Note {
    HistoryOnly,
    EngineRestarted,
}

/// Facts accumulated about a session.
#[derive(Debug, Clone)]
pub struct Facts {
    alive: Option<bool>,
    status: Option<ProcStatus>,
    status_source: StateSource,
    waiting_for: Option<String>,
    hook_wait: Option<(WaitKind, StateSource)>,
    turn_active: bool,
    turn_source: StateSource,
    open_tools: Vec<OpenTool>,
    end: Option<StateSource>,
    idle_since: Option<u64>,
    idle_source: StateSource,
    done_at: Option<u64>,
    done_source: StateSource,
    error_at: Option<(u64, StateSource)>,
    lost: Option<StateSource>,
    any_signal: bool,
    last_signal_at: Option<u64>,
    note: Option<Note>,
    /// `Some(resumable)` while `end` comes from `Signal::StoppedWithApp`: the state carries a reason and a next step.
    stopped_with_app: Option<bool>,
}

impl Default for Facts {
    fn default() -> Self {
        Self::new()
    }
}

impl Facts {
    /// Preserve relative age across a host sleep. Wall-clock timestamps of tools and transcript events stay unchanged.
    pub fn pause_elapsed(&mut self, elapsed: u64) {
        for at in [
            &mut self.idle_since,
            &mut self.done_at,
            &mut self.last_signal_at,
        ]
        .into_iter()
        .flatten()
        {
            *at = at.saturating_add(elapsed);
        }
        if let Some((at, _)) = &mut self.error_at {
            *at = at.saturating_add(elapsed);
        }
    }

    pub fn new() -> Facts {
        Facts {
            alive: None,
            status: None,
            status_source: StateSource::None,
            waiting_for: None,
            hook_wait: None,
            turn_active: false,
            turn_source: StateSource::None,
            open_tools: Vec::new(),
            end: None,
            idle_since: None,
            idle_source: StateSource::None,
            done_at: None,
            done_source: StateSource::None,
            error_at: None,
            lost: None,
            any_signal: false,
            last_signal_at: None,
            note: None,
            stopped_with_app: None,
        }
    }

    /// Session known only from an old transcript: its end was not observed.
    pub fn history_only(last_seen: Option<u64>) -> Facts {
        let mut f = Facts::new();
        f.note = Some(Note::HistoryOnly);
        f.any_signal = true;
        f.last_signal_at = last_seen;
        f
    }

    /// Resume after an engine restart, from the last state written to the database. What was calm stays calm; what was
    /// active must be reconfirmed: we do not make it up.
    pub fn restored(
        state: SessionState,
        since: u64,
        source: StateSource,
        last_signal_at: Option<u64>,
    ) -> Facts {
        let mut f = Facts::new();
        f.any_signal = true;
        f.last_signal_at = last_signal_at;
        match state {
            SessionState::Idle | SessionState::Break | SessionState::Done => {
                f.idle_since = Some(since);
                f.idle_source = source;
            }
            SessionState::Stopped => f.end = Some(source),
            SessionState::Error => {
                f.idle_since = Some(since);
                f.idle_source = source;
                f.error_at = Some((since, source));
            }
            _ => f.note = Some(Note::EngineRestarted),
        }
        f
    }

    /// The last state written to the database was an active one (working, tool, waiting): the process that carried it is gone.
    pub fn restored_as_active(&self) -> bool {
        self.note == Some(Note::EngineRestarted)
    }

    /// Takes back the marker of a session already stopped by a previous closing, read from the reason written in the database.
    pub fn remember_stopped_with_app(&mut self, resumable: bool) {
        if self.end.is_some() {
            self.stopped_with_app = Some(resumable);
        }
    }

    fn is_active(&self) -> bool {
        matches!(self.status, Some(ProcStatus::Busy | ProcStatus::Waiting))
            || self.hook_wait.is_some()
            || self.turn_active
            || !self.open_tools.is_empty()
    }

    /// A new turn erases the proofs of the previous turn.
    fn begin_turn(&mut self) {
        self.done_at = None;
        self.error_at = None;
        self.idle_since = None;
    }

    fn apply_status(
        &mut self,
        status: Option<ProcStatus>,
        waiting_for: Option<String>,
        source: StateSource,
        at: u64,
    ) {
        self.alive = Some(true);
        self.end = None;
        self.lost = None;
        self.status_source = source;
        let previous = self.status;
        match status {
            Some(ProcStatus::Busy) => {
                if !matches!(previous, Some(ProcStatus::Busy | ProcStatus::Waiting)) {
                    self.begin_turn();
                }
                self.hook_wait = None;
                self.waiting_for = None;
                self.turn_active = true;
                self.turn_source = source;
            }
            Some(ProcStatus::Waiting) => {
                self.idle_since = None;
                self.waiting_for = waiting_for;
                self.turn_active = true;
                self.turn_source = source;
            }
            Some(ProcStatus::Idle) => {
                // `at` may be the CLI's own record of when it came to rest: earlier than the moment Shelltown first saw it at rest,
                // it is the truth (an agent idle for an hour before Shelltown started has not just finished its turn).
                self.idle_since = Some(match self.idle_since {
                    Some(since) if previous == Some(ProcStatus::Idle) => since.min(at),
                    _ => at,
                });
                self.idle_source = source;
                self.open_tools.clear();
                self.hook_wait = None;
                self.waiting_for = None;
                self.turn_active = false;
            }
            Some(ProcStatus::Other) | None => {}
        }
        self.status = match status {
            Some(ProcStatus::Other) | None => None,
            known => known,
        };
    }

    /// Adds a fact.
    pub fn apply(&mut self, signal: &Signal, at: u64) {
        if matches!(signal, Signal::Nothing) {
            return;
        }
        self.any_signal = true;
        let had_note = self.note.take();
        // Never back in time: a signal may carry when it happened (a status written earlier), not when it was read.
        self.last_signal_at = Some(self.last_signal_at.map_or(at, |last| last.max(at)));
        match signal {
            Signal::Proc {
                status,
                waiting_for,
            } => self.apply_status(*status, waiting_for.clone(), StateSource::Process, at),
            Signal::AgentList {
                has_process: true,
                status,
                waiting_for,
                ..
            } => {
                self.apply_status(*status, waiting_for.clone(), StateSource::AgentList, at);
            }
            Signal::AgentList {
                has_process: false,
                source_state,
                ..
            } => {
                let was_active = self.is_active();
                self.alive = Some(false);
                self.clear_activity();
                match source_state.as_deref() {
                    Some("stopped") => self.end = Some(StateSource::AgentList),
                    _ if was_active => self.lost = Some(StateSource::AgentList),
                    Some("done") => {
                        if self.idle_since.is_none() {
                            self.idle_since = Some(at);
                            self.idle_source = StateSource::AgentList;
                        }
                    }
                    _ if self.idle_since.is_none() => self.lost = Some(StateSource::AgentList),
                    _ => {}
                }
            }
            Signal::StoppedWithApp { resumable } => {
                self.alive = Some(false);
                self.clear_activity();
                self.lost = None;
                self.end = Some(StateSource::Process);
                self.stopped_with_app = Some(*resumable);
            }
            Signal::ProcessGone { clean_exit } => {
                if *clean_exit {
                    self.stopped_with_app = None;
                }
                // Resume after an engine restart: what was active stays unknown, never made up as idle.
                let was_active = self.is_active() || had_note == Some(Note::EngineRestarted);
                self.alive = Some(false);
                self.clear_activity();
                if *clean_exit {
                    self.end = Some(StateSource::Process);
                } else if was_active {
                    self.lost = Some(StateSource::Process);
                } else if self.idle_since.is_none() {
                    self.idle_since = Some(at);
                    self.idle_source = StateSource::Process;
                }
            }
            Signal::SessionStarted { source } => {
                self.end = None;
                self.lost = None;
                if self.idle_since.is_none() && !self.is_active() {
                    self.idle_since = Some(at);
                    self.idle_source = *source;
                }
            }
            Signal::SessionEnded { source } => {
                self.stopped_with_app = None;
                self.clear_activity();
                self.end = Some(*source);
            }
            Signal::TurnStarted { source } => {
                self.end = None;
                self.lost = None;
                self.begin_turn();
                self.turn_active = true;
                self.turn_source = *source;
            }
            Signal::ToolOpened {
                source,
                id,
                name,
                started_at,
                summary,
                tool_use_id,
            } => {
                // A late line does not resurrect an activity: the process says it is idle.
                if self.status == Some(ProcStatus::Idle) {
                    return;
                }
                self.end = None;
                self.lost = None;
                if self.status.is_none() {
                    self.turn_active = true;
                    self.turn_source = *source;
                }
                self.idle_since = None;
                self.open_tools.retain(|t| t.id != *id);
                self.open_tools.push(OpenTool {
                    id: id.clone(),
                    name: name.clone(),
                    started_at: if *started_at == 0 { at } else { *started_at },
                    summary: summary.clone(),
                    tool_use_id: tool_use_id.clone(),
                    source: *source,
                });
            }
            Signal::ToolClosed { id, .. } => {
                self.open_tools.retain(|t| t.id != *id);
                // The permission request seen by a hook has necessarily found its answer.
                self.hook_wait = None;
            }
            Signal::ToolsSnapshot { tools, .. } => {
                if self.status != Some(ProcStatus::Idle) {
                    self.open_tools.clone_from(tools);
                }
            }
            Signal::PermissionAsked { source, question } => {
                self.end = None;
                self.lost = None;
                self.idle_since = None;
                self.hook_wait = Some((
                    if *question {
                        WaitKind::Question
                    } else {
                        WaitKind::Permission
                    },
                    *source,
                ));
            }
            Signal::TurnEnded { source, .. } => {
                self.done_at = Some(at);
                self.done_source = *source;
                self.hook_wait = None;
                self.turn_active = false;
                self.open_tools.clear();
                if self.status.is_none() && self.idle_since.is_none() {
                    self.idle_since = Some(at);
                    self.idle_source = *source;
                }
            }
            Signal::Interrupted { source } => {
                self.done_at = None;
                self.hook_wait = None;
                self.turn_active = false;
                self.open_tools.clear();
                if self.status.is_none() && self.idle_since.is_none() {
                    self.idle_since = Some(at);
                    self.idle_source = *source;
                }
            }
            Signal::ApiError { source } => {
                self.error_at = Some((at, *source));
                self.done_at = None;
                self.turn_active = false;
                self.open_tools.clear();
                if self.status.is_none() && self.idle_since.is_none() {
                    self.idle_since = Some(at);
                    self.idle_source = *source;
                }
            }
            Signal::Nothing => {}
        }
    }

    fn clear_activity(&mut self) {
        self.status = None;
        self.waiting_for = None;
        self.hook_wait = None;
        self.turn_active = false;
        self.open_tools.clear();
    }

    /// Process alive? None if nothing is known.
    pub fn process_alive(&self) -> Option<bool> {
        self.alive
    }

    /// Last signal received.
    pub fn last_signal_at(&self) -> Option<u64> {
        self.last_signal_at
    }

    /// Most recent tool.
    pub fn current_tool(&self) -> Option<&OpenTool> {
        self.open_tools.last()
    }

    /// A command is running.
    pub fn bash_active(&self) -> bool {
        self.open_tools.iter().any(|t| t.name == "Bash")
    }

    /// What the session is waiting for, if it is waiting.
    pub fn wait_kind(&self) -> Option<WaitKind> {
        if self.end.is_some() || self.lost.is_some() {
            return None;
        }
        if self.status == Some(ProcStatus::Waiting) {
            return Some(match self.waiting_for.as_deref() {
                Some(text) if text.contains("permission") => WaitKind::Permission,
                Some(_) => WaitKind::Question,
                None => WaitKind::Permission,
            });
        }
        self.hook_wait.map(|(k, _)| k)
    }

    fn idle_path(&self, now: u64, timing: &Timing) -> Derived {
        let Some(idle_since) = self.idle_since else {
            return Derived {
                state: SessionState::Unknown,
                source: StateSource::None,
                reason: Some(Label::new("state.no_signal")),
            };
        };
        if let Some((_, source)) = self.error_at {
            return Derived {
                state: SessionState::Error,
                source,
                reason: Some(Label::new("state.api_error")),
            };
        }
        if let Some(done_at) = self.done_at {
            if now < done_at.max(idle_since) + timing.done_hold_ms {
                return Derived {
                    state: SessionState::Done,
                    source: self.done_source,
                    reason: None,
                };
            }
        }
        let state = if now >= idle_since + timing.break_after_ms {
            SessionState::Break
        } else {
            SessionState::Idle
        };
        Derived {
            state,
            source: self.idle_source,
            reason: None,
        }
    }

    /// The state at this moment.
    pub fn derive(&self, now: u64, timing: &Timing) -> Derived {
        if let Some(source) = self.end {
            return Derived {
                state: SessionState::Stopped,
                source,
                reason: self.stopped_with_app.map(|resumable| {
                    Label::new(if resumable {
                        STOPPED_WITH_APP_RESUMABLE
                    } else {
                        STOPPED_WITH_APP
                    })
                }),
            };
        }
        if let Some(source) = self.lost {
            return Derived {
                state: SessionState::Unknown,
                source,
                reason: Some(Label::new("state.process_lost")),
            };
        }
        match self.note {
            // Recalled from the archives, or opened in Claude Desktop without a process: nothing is running, it is idle (a
            // question mark made people think of a failure). The first signal from the process erases the note.
            Some(Note::HistoryOnly) => {
                return Derived {
                    state: SessionState::Break,
                    source: StateSource::Transcript,
                    reason: Some(Label::new("state.history_only")),
                };
            }
            Some(Note::EngineRestarted) => {
                return Derived {
                    state: SessionState::Unknown,
                    source: StateSource::None,
                    reason: Some(Label::new("state.engine_restarted")),
                };
            }
            None => {}
        }
        if !self.any_signal {
            return Derived {
                state: SessionState::Unknown,
                source: StateSource::None,
                reason: Some(Label::new("state.no_signal")),
            };
        }
        if let Some(kind) = self.wait_kind() {
            let source = if self.status == Some(ProcStatus::Waiting) {
                self.status_source
            } else {
                self.hook_wait.map_or(StateSource::None, |(_, s)| s)
            };
            let state = match kind {
                WaitKind::Permission => SessionState::WaitingPermission,
                WaitKind::Question => SessionState::WaitingAnswer,
            };
            return Derived {
                state,
                source,
                reason: None,
            };
        }
        match self.status {
            Some(ProcStatus::Busy) => self.active_state(self.status_source),
            Some(ProcStatus::Idle) => self.idle_path(now, timing),
            _ => {
                if self.turn_active || !self.open_tools.is_empty() {
                    self.active_state(self.turn_source)
                } else {
                    self.idle_path(now, timing)
                }
            }
        }
    }

    fn active_state(&self, source: StateSource) -> Derived {
        match self.open_tools.last() {
            Some(tool) => Derived {
                state: SessionState::Tool,
                source: tool.source,
                reason: None,
            },
            None => Derived {
                state: SessionState::Working,
                source,
                reason: None,
            },
        }
    }

    /// Next moment when the state can change without a new signal: end of `done`, start of a pause.
    pub fn next_deadline(&self, now: u64, timing: &Timing) -> Option<u64> {
        let state = self.derive(now, timing).state;
        let idle_since = self.idle_since?;
        match state {
            SessionState::Done => self
                .done_at
                .map(|d| d.max(idle_since) + timing.done_hold_ms),
            SessionState::Idle => Some(idle_since + timing.break_after_ms),
            _ => None,
        }
    }
}

/// The state fact a hook payload carries, for the events the hook observes (`hook_install::OBSERVED`), in tolerant mode: an
/// unknown event or an invalid identifier gives nothing, and no path is taken over (F24). What a subagent does is not its
/// session's (`Signal::Nothing`), except a tool it closes: that settles a permission request shown for it. `/clear` ends
/// the identifier, not the session.
pub fn signal_from_hook(payload: &Value, now: u64) -> Option<Signal> {
    let event = payload.get("hook_event_name")?.as_str()?;
    let session_id = payload.get("session_id")?.as_str()?;
    if !is_strict_uuid(session_id) {
        return None;
    }
    let from_subagent = payload
        .get("agent_id")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    let tool_use_id = payload
        .get("tool_use_id")
        .and_then(Value::as_str)
        .map(|s| neutralize_line(s, 120));
    let source = StateSource::Hook;
    Some(match event {
        "PostToolUse" | "PostToolUseFailure" => match tool_use_id {
            Some(id) => Signal::ToolClosed { source, id },
            None => Signal::Nothing,
        },
        _ if from_subagent => Signal::Nothing,
        "SessionStart" => Signal::SessionStarted { source },
        "SessionEnd" => match payload.get("reason").and_then(Value::as_str) {
            Some("clear") => Signal::Nothing,
            _ => Signal::SessionEnded { source },
        },
        "UserPromptSubmit" => Signal::TurnStarted { source },
        "PreToolUse" => match (
            payload.get("tool_name").and_then(Value::as_str),
            tool_use_id,
        ) {
            (Some(name), Some(id)) => Signal::ToolOpened {
                source,
                id: id.clone(),
                name: neutralize_line(name, 120),
                started_at: now,
                summary: None,
                tool_use_id: Some(id),
            },
            _ => Signal::Nothing,
        },
        "Stop" => Signal::TurnEnded {
            source,
            evidence: TurnEvidence::StopHook,
        },
        "Notification" | "SubagentStart" | "SubagentStop" => Signal::Nothing,
        _ => return None,
    })
}
