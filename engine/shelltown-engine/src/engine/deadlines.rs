//! Deadlines: when the loop wakes next, and the work due then (a new day, states that expire, archives, heartbeats).
use super::{Engine, SessionEntry};
use crate::util::{local_day, next_local_midnight, now_ms};
use shelltown_core::derive::Timing;
use shelltown_core::protocol::TokenUsage;

/// A session whose process is gone and whose state nobody knows any more goes to the archives after an hour.
const LOST_ARCHIVE_AFTER_MS: u64 = 3_600_000;

/// When a session goes to the archives on its own: a while after its end, or an hour after its process was lost. Never one that
/// ended with the app: a relaunch is not the person's gesture (issue #142).
fn archive_at(entry: &SessionEntry, archive_after_ms: u64) -> Option<u64> {
    if entry.demo || entry.ended_with_app {
        return None;
    }
    [
        entry.stopped_at.map(|at| at + archive_after_ms),
        entry.lost_at.map(|at| at + LOST_ARCHIVE_AFTER_MS),
    ]
    .into_iter()
    .flatten()
    .min()
}

impl Engine {
    pub(crate) fn timing(&self) -> Timing {
        Timing {
            done_hold_ms: self.settings.engine_ms("doneHoldMs"),
            break_after_ms: self.settings.engine_ms("breakAfterMs"),
        }
    }

    pub fn current_timing(&self) -> Timing {
        self.timing()
    }

    pub(super) fn next_wake(&self) -> u64 {
        let now = now_ms();
        if self.sleep_at.is_some() {
            return now + 1000;
        }
        let timing = self.timing();
        let mut wake = self.next_heartbeat;
        let mut consider = |t: u64| {
            if t < wake {
                wake = t;
            }
        };
        consider(self.next_midnight);
        for w in self
            .session_windows
            .values()
            .chain(self.tool_windows.values())
        {
            consider(w.open_until);
        }
        if self.usage_window.dirty {
            consider(self.usage_window.open_until);
        }
        if self.next_persist != 0 {
            consider(self.next_persist);
        }
        for entry in self.sessions.values() {
            if !entry.demo {
                if let Some(t) = entry.facts.next_deadline(now, &timing) {
                    consider(t);
                }
            }
            if let Some(t) = archive_at(entry, self.o.archive_after_ms) {
                consider(t);
            }
        }
        for room in self.rooms.values() {
            if let Some(at) = room.empty_since {
                if room.visible {
                    consider(at + self.o.room_linger_ms);
                }
            }
        }
        if let Some(t) = self.local_next_wake() {
            consider(t);
        }
        if let Some(t) = self.demo_next_wake() {
            consider(t);
        }
        if let Some(t) = self.hosted_next_wake() {
            consider(t);
        }
        if let Some(t) = self.quota_next_wake() {
            consider(t);
        }
        if let Some(t) = self.meeting_next_wake() {
            consider(t);
        }
        consider(now + 30_000);
        consider(self.gest.next_protection_check);
        if let Some(t) = self.memory_next_wake() {
            consider(t);
        }
        if self.projects_refresh_at != 0 {
            consider(self.projects_refresh_at);
        }
        if let Some(t) = self.runs_next_wake() {
            consider(t);
        }
        wake.max(now)
    }

    pub(super) fn tick(&mut self) {
        let now = now_ms();
        self.outbox_flush();
        if self.sleep_at.is_some() {
            return;
        }
        if now >= self.next_midnight {
            self.roll_day(now);
        }
        self.demo_tick(now);
        self.local_tick(now);
        self.hosted_tick(now);
        self.meeting_tick(now);
        self.trust_and_protection_tick(now);
        self.quota_tick(now);
        self.memory_tick(now);
        self.refresh_due_sessions(now);
        self.archive_due(now);
        self.projects_tick(now);
        self.runs_tick(now);
        self.flush_windows(now);
        if now >= self.next_heartbeat {
            self.send_heartbeats(now);
            self.next_heartbeat = now + self.o.heartbeat_ms;
        }
        if self.next_persist != 0 && now >= self.next_persist {
            self.persist_dirty(false);
        }
    }

    fn roll_day(&mut self, now: u64) {
        self.today = local_day(now);
        self.next_midnight = next_local_midnight(now);
        self.usage.tokens = TokenUsage {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        };
        let since = self.today.1;
        let ids: Vec<String> = self.tools.keys().cloned().collect();
        for id in ids {
            if let Some(tool) = self.tools.get_mut(&id) {
                tool.stat.count = tool.stat.active_count;
                tool.stat.failure_count = 0;
                tool.stat.denied_count = 0;
                tool.stat.since = since;
                tool.recent.clear();
            }
            self.tool_changed(&id);
        }
        self.usage_changed();
    }

    fn refresh_due_sessions(&mut self, now: u64) {
        let timing = self.timing();
        let due: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, e)| !e.demo && e.facts.derive(now, &timing).state != e.session.state)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            self.refresh_session(&id);
        }
    }

    fn archive_due(&mut self, now: u64) {
        let due: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, e)| {
                archive_at(e, self.o.archive_after_ms).is_some_and(|at| now >= at)
                    && !self.desktop_keeps_active(e.provider_id.as_deref())
                    && !self.codex_keeps_active(e.provider_id.as_deref())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            self.archive_session(&id, now);
        }
        let linger = self.o.room_linger_ms;
        let hide: Vec<String> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.visible && r.empty_since.is_some_and(|at| now >= at + linger))
            .map(|(id, _)| id.clone())
            .collect();
        for id in hide {
            self.hide_room(&id, true);
        }
    }
}
