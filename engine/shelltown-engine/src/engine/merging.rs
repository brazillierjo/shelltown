//! Merging: the first change to a session, a tool or the usage goes out at once, the next ones at the end of
//! its window; dirty sessions are saved in batches.
use super::{session_map, Audience, Engine, EventEnvelope, Frames, Window};
use crate::util::{log, now_ms};
use serde_json::{Map, Value};
use shelltown_core::label::Locale;
use shelltown_core::protocol::*;
use std::rc::Rc;

const SESSION_WINDOW_MS: u64 = 100;
const TOOL_WINDOW_MS: u64 = 250;
const USAGE_WINDOW_MS: u64 = 500;
const PERSIST_EVERY_MS: u64 = 1_000;

impl Engine {
    /// A session changed. The first change of a window goes out immediately, the following ones at its end. `urgent`: moving
    /// to `waiting_*` never waits.
    pub fn session_changed(&mut self, id: &str, urgent: bool) {
        let now = now_ms();
        if let Some(entry) = self.sessions.get_mut(id) {
            if !entry.demo {
                entry.dirty = true;
                if self.next_persist == 0 {
                    self.next_persist = now + PERSIST_EVERY_MS;
                }
            }
        }
        let window = self.session_windows.entry(id.to_string()).or_default();
        if urgent || now >= window.open_until {
            window.open_until = now + SESSION_WINDOW_MS;
            window.dirty = false;
            self.flush_session(id);
        } else {
            if window.dirty {
                self.stats.coalesced += 1;
            }
            window.dirty = true;
        }
    }

    pub fn flush_session(&mut self, id: &str) {
        let Some(entry) = self.sessions.get_mut(id) else {
            return;
        };
        let current = session_map(&entry.session, Some(Locale::Fr));
        let changed: Vec<String> = current
            .iter()
            .filter(|(k, v)| entry.last_sent.get(*k) != Some(*v))
            .map(|(k, _)| k.clone())
            .collect();
        if changed.is_empty() {
            return;
        }
        let state_change = changed.iter().any(|k| k == "state").then(|| {
            (
                entry
                    .last_sent
                    .get("state")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                current
                    .get("state")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            )
        });
        let previous = std::mem::replace(&mut entry.last_sent, current);
        let session = entry.session.clone();
        if let Some((from, Some(to))) = state_change {
            self.rawlog_state(id, from.as_deref(), &to);
            // A turn begins: the project is being used now (its place in the folder list, `projects.rs`).
            if to == "working" {
                self.projects_changed();
            }
        }
        let seq = self.next_seq();
        let pick = |locale: Locale| -> Map<String, Value> {
            let full = session_map(&session, Some(locale));
            changed
                .iter()
                .filter_map(|k| {
                    full.get(k)
                        .map(|v| (k.clone(), with_removed_as_null(previous.get(k), v)))
                })
                .collect()
        };
        let at = now_ms();
        let build = |patch: Map<String, Value>| -> Rc<str> {
            let data = SessionUpdatedEvent {
                session_id: session.id.clone(),
                patch,
            };
            Rc::from(
                serde_json::to_string(&EventEnvelope {
                    kind: "event",
                    seq,
                    at,
                    event: "session.updated",
                    actor: None,
                    data: &data,
                })
                .unwrap_or_default(),
            )
        };
        let frames = Frames::from_fn(|locale| build(pick(locale)));
        self.emit_frames(seq, Audience::All, frames, true, at);
    }

    pub fn tool_changed(&mut self, id: &str) {
        let now = now_ms();
        let window = self.tool_windows.entry(id.to_string()).or_default();
        if now >= window.open_until {
            window.open_until = now + TOOL_WINDOW_MS;
            window.dirty = false;
            self.flush_tool(id);
        } else {
            if window.dirty {
                self.stats.coalesced += 1;
            }
            window.dirty = true;
        }
    }

    fn flush_tool(&mut self, id: &str) {
        let Some(tool) = self.tools.get(id) else {
            return;
        };
        let stat = tool.stat.clone();
        let demo = tool.demo;
        self.emit(
            "toolstat.updated",
            Audience::All,
            None,
            &ToolstatUpdatedEvent { tool: stat.clone() },
        );
        if !demo {
            if let Ok(value) = serde_json::to_value(&stat) {
                let day = self.today.0.clone();
                if let Err(e) = self.store.daily_put(&day, "tool", id, &value) {
                    log("store.daily", &e.to_string());
                }
            }
        }
    }

    pub fn usage_changed(&mut self) {
        let now = now_ms();
        if now >= self.usage_window.open_until {
            self.usage_window.open_until = now + USAGE_WINDOW_MS;
            self.usage_window.dirty = false;
            self.flush_usage();
        } else {
            self.usage_window.dirty = true;
        }
    }

    fn recount_usage(&mut self) {
        let mut c = UsageCounters {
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
        };
        let mut cost = 0.0;
        let mut has_cost = false;
        for entry in self.sessions.values() {
            let s = &entry.session;
            if s.archived {
                continue;
            }
            c.sessions += 1;
            match s.state {
                SessionState::Working => c.working += 1,
                SessionState::Tool => c.tool += 1,
                SessionState::WaitingPermission | SessionState::WaitingAnswer => c.waiting += 1,
                SessionState::Idle => c.idle += 1,
                SessionState::Break => c.on_break += 1,
                SessionState::Done => c.done += 1,
                SessionState::Error => c.error += 1,
                SessionState::Stopped => c.stopped += 1,
                SessionState::Unknown => c.unknown += 1,
            }
            if let Some(info) = &s.cost {
                cost += info.usd;
                has_cost = true;
            }
        }
        self.usage.counters = c;
        self.usage.cost = has_cost.then_some(UsageCost {
            usd: cost,
            estimated: true,
        });
        self.usage.as_of = now_ms();
    }

    fn flush_usage(&mut self) {
        self.recount_usage();
        let usage = self.usage.clone();
        if let Ok(value) = serde_json::to_value(&usage.tokens) {
            let day = self.today.0.clone();
            if usage.tokens.input + usage.tokens.output > 0 {
                let _ = self.store.daily_put(&day, "usage", "tokens", &value);
            }
        }
        self.emit(
            "usage.updated",
            Audience::All,
            None,
            &UsageUpdatedEvent { usage },
        );
    }

    pub(super) fn flush_windows(&mut self, now: u64) {
        let due: Vec<String> = self
            .session_windows
            .iter()
            .filter(|(_, w)| w.open_until <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for id in due {
            let dirty = self.session_windows.get(&id).is_some_and(|w| w.dirty);
            if dirty {
                self.session_windows.insert(
                    id.clone(),
                    Window {
                        open_until: now + SESSION_WINDOW_MS,
                        dirty: false,
                    },
                );
                self.flush_session(&id);
            } else {
                self.session_windows.remove(&id);
            }
        }
        let due: Vec<String> = self
            .tool_windows
            .iter()
            .filter(|(_, w)| w.open_until <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for id in due {
            let dirty = self.tool_windows.get(&id).is_some_and(|w| w.dirty);
            if dirty {
                self.tool_windows.insert(
                    id.clone(),
                    Window {
                        open_until: now + TOOL_WINDOW_MS,
                        dirty: false,
                    },
                );
                self.flush_tool(&id);
            } else {
                self.tool_windows.remove(&id);
            }
        }
        if self.usage_window.dirty && self.usage_window.open_until <= now {
            self.usage_window = Window {
                open_until: now + USAGE_WINDOW_MS,
                dirty: false,
            };
            self.flush_usage();
        }
    }

    /// Everything waiting to be merged goes out now: before a snapshot, or before a request's answer.
    pub fn flush_all(&mut self) {
        let dirty: Vec<String> = self
            .session_windows
            .iter()
            .filter(|(_, w)| w.dirty)
            .map(|(k, _)| k.clone())
            .collect();
        for id in dirty {
            if let Some(w) = self.session_windows.get_mut(&id) {
                w.dirty = false;
            }
            self.flush_session(&id);
        }
        let dirty: Vec<String> = self
            .tool_windows
            .iter()
            .filter(|(_, w)| w.dirty)
            .map(|(k, _)| k.clone())
            .collect();
        for id in dirty {
            if let Some(w) = self.tool_windows.get_mut(&id) {
                w.dirty = false;
            }
            self.flush_tool(&id);
        }
        if self.usage_window.dirty {
            self.usage_window.dirty = false;
            self.flush_usage();
        }
    }

    pub fn forget_windows(&mut self, session: &str) {
        self.session_windows.remove(session);
    }

    pub fn persist_dirty(&mut self, _force: bool) {
        self.next_persist = 0;
        let dirty: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, e)| e.dirty && !e.demo)
            .map(|(k, _)| k.clone())
            .collect();
        if dirty.is_empty() {
            return;
        }
        let mut rows: Vec<(Session, Option<String>, bool)> = Vec::with_capacity(dirty.len());
        for id in &dirty {
            if let Some(e) = self.sessions.get_mut(id) {
                e.dirty = false;
                rows.push((e.session.clone(), e.provider_id.clone(), e.title_is_custom));
            }
        }
        let errors = self.store.batch(|s| {
            rows.iter()
                .filter(|(session, provider, custom)| {
                    s.save_session(session, provider.as_deref(), *custom)
                        .is_err()
                })
                .count()
        });
        if errors > 0 {
            log("store.save_session", &errors.to_string());
        }
    }
}

/// A patch is a JSON Merge Patch (RFC 7396) that the page merges into what it has: a nested key that is gone from the new value must be
/// said (`null`), or the page keeps the old one (a stopped hosted session kept `terminal.screen`).
fn with_removed_as_null(previous: Option<&Value>, current: &Value) -> Value {
    let (Some(Value::Object(old)), Value::Object(new)) = (previous, current) else {
        return current.clone();
    };
    let mut out = Map::new();
    for (k, v) in new {
        out.insert(k.clone(), with_removed_as_null(old.get(k), v));
    }
    for k in old.keys().filter(|k| !new.contains_key(*k)) {
        out.insert(k.clone(), Value::Null);
    }
    Value::Object(out)
}
