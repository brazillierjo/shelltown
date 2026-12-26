//! The numbered stream: events kept for resuming and fanned out to their audience, ephemeral streams, back-pressure, and
//! the snapshot a connection starts from or falls back to.
use super::{
    render_both, tagged, Audience, Conn, Engine, EventEnvelope, Frames, RingEntry, StreamEnvelope,
};
use crate::conn::ConnId;
use crate::util::{log, now_ms};
use serde::Serialize;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::rc::Rc;

const RING_EVENTS: usize = 10_000;
/// Queue of a connection: beyond it, the client is too far behind (PROTOCOL.md, section 6).
const QUEUE_LIMIT: usize = 8 * 1024 * 1024;
const QUEUE_AGE_LIMIT_MS: u64 = 5_000;
const DROP_STREAMS_AT: usize = 4 * 1024 * 1024;

impl Engine {
    // --- Numbered stream -----------------------------------------------------------------------------------------

    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        if self.seq > self.store.seq_ceiling() {
            // We reserve ahead of time: after a crash, we restart above anything that may have gone out.
            let ceiling = self.seq + 4_096;
            if let Err(e) = self.store.reserve_seq(ceiling) {
                log("store.reserve_seq", &e.to_string());
            }
        }
        self.seq
    }

    /// Emits a numbered event.
    pub fn emit<T: Serialize>(
        &mut self,
        event: &str,
        audience: Audience,
        actor: Option<&Actor>,
        data: &T,
    ) -> u64 {
        let seq = self.next_seq();
        self.emit_seq(seq, event, audience, actor, data, true);
        seq
    }

    /// Emits an event with an already-taken number. `keep`: to keep for resuming.
    pub fn emit_seq<T: Serialize>(
        &mut self,
        seq: u64,
        event: &str,
        audience: Audience,
        actor: Option<&Actor>,
        data: &T,
        keep: bool,
    ) {
        let at = now_ms();
        let frames = render_both(&EventEnvelope {
            kind: "event",
            seq,
            at,
            event,
            actor,
            data,
        });
        self.emit_frames(seq, audience, frames, keep, at);
    }

    /// Sends an event already rendered to its audience, and keeps it for resuming (`keep`).
    pub(super) fn emit_frames(
        &mut self,
        seq: u64,
        audience: Audience,
        frames: Frames,
        keep: bool,
        at: u64,
    ) {
        self.stats.emitted += 1;
        self.ring.push_back(RingEntry {
            seq,
            audience: audience.clone(),
            frames: if keep { Some(frames.clone()) } else { None },
        });
        while self.ring.len() > RING_EVENTS {
            if let Some(old) = self.ring.pop_front() {
                self.oldest_seq = old.seq;
            }
        }
        self.fan_out(seq, &audience, &frames, at);
    }

    fn audience_includes(audience: &Audience, conn: &Conn) -> bool {
        match audience {
            Audience::All => true,
            Audience::Subscribers(session) => conn.subscriptions.contains(session),
            Audience::Journal(session) => conn.journal.contains(session),
            Audience::Principal { except } => *except != Some(conn.id),
            Audience::Only(id) => *id == conn.id,
        }
    }

    fn fan_out(&mut self, seq: u64, audience: &Audience, frames: &Frames, now: u64) {
        let mut overflowed = Vec::new();
        for conn in self.conns.values_mut() {
            if !conn.ready || conn.hidden || conn.stalled {
                continue;
            }
            conn.sent_seq = seq;
            if !Self::audience_includes(audience, conn) {
                continue;
            }
            conn.outbox
                .push(frames.for_locale(conn.locale).clone(), now);
            if conn.outbox.queued_bytes() > QUEUE_LIMIT
                || conn.outbox.oldest_age(now) > QUEUE_AGE_LIMIT_MS
            {
                overflowed.push(conn.id);
            }
        }
        for id in overflowed {
            self.overflow(id);
        }
    }

    /// Ephemeral stream: never replayed, and dropped first under back-pressure.
    pub fn send_stream<T: Serialize>(&mut self, stream: &str, audience: Audience, data: &T) {
        self.send_stream_inner(stream, audience, data, true);
    }

    /// Ephemeral stream that is not dropped: the frames of a terminal screen, whose bytes the emulator needs in order.
    pub fn send_stream_firm<T: Serialize>(&mut self, stream: &str, audience: Audience, data: &T) {
        self.send_stream_inner(stream, audience, data, false);
    }

    fn send_stream_inner<T: Serialize>(
        &mut self,
        stream: &str,
        audience: Audience,
        data: &T,
        droppable: bool,
    ) {
        let frames = render_both(&StreamEnvelope {
            kind: "stream",
            stream,
            data,
        });
        let now = now_ms();
        for conn in self.conns.values() {
            if !conn.ready
                || conn.hidden
                || conn.stalled
                || !Self::audience_includes(&audience, conn)
            {
                continue;
            }
            if droppable && conn.outbox.queued_bytes() > DROP_STREAMS_AT {
                continue;
            }
            conn.outbox
                .push(frames.for_locale(conn.locale).clone(), now);
        }
    }

    /// Sends a frame to a single connection, without a number.
    pub fn send_to<T: Serialize>(&self, conn: ConnId, kind: &str, body: &T) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        let frames = tagged(kind, body);
        c.outbox.push(frames.for_locale(c.locale).clone(), now_ms());
    }

    fn overflow(&mut self, id: ConnId) {
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        conn.outbox.clear();
        conn.stalled = true;
        conn.outbox.want_drain();
        self.stats.resets += 1;
        self.send_reset(id, "sync.overflow");
    }

    /// `sync.reset`, snapshot, `synced`.
    pub(crate) fn send_reset(&mut self, id: ConnId, reason: &str) {
        self.flush_all();
        let seq = self.next_seq();
        let at = now_ms();
        let data = SyncResetEvent {
            reason: Label::new(reason),
        };
        let frames = render_both(&EventEnvelope {
            kind: "event",
            seq,
            at,
            event: "sync.reset",
            actor: None,
            data: &data,
        });
        if let Some(conn) = self.conns.get(&id) {
            conn.outbox.push(frames.for_locale(conn.locale).clone(), at);
        }
        self.send_snapshot(id);
    }

    pub fn send_snapshot(&mut self, id: ConnId) {
        let snapshot = self.build_snapshot();
        let seq = self.seq;
        let frame = SnapshotFrame {
            seq,
            at: now_ms(),
            data: snapshot,
        };
        self.send_to(id, "snapshot", &frame);
        self.send_to(id, "synced", &SyncedFrame { seq });
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.sent_seq = seq;
        }
    }

    /// Catches up a returning connection: the missing events if retention suffices, otherwise a new snapshot.
    pub fn catch_up(&mut self, id: ConnId, reason: &str) {
        self.flush_all();
        let Some(conn) = self.conns.get(&id) else {
            return;
        };
        let since = conn.sent_seq;
        if since < self.oldest_seq {
            self.stats.resets += 1;
            self.send_reset(id, reason);
            return;
        }
        let subscribed: Vec<String> = conn.subscriptions.iter().cloned().collect();
        let locale = conn.locale;
        let outbox = conn.outbox.clone();
        let mut frames: Vec<(u64, Rc<str>)> = Vec::new();
        let now = now_ms();
        for entry in self.ring.iter().filter(|e| e.seq > since) {
            if let Some(f) = &entry.frames {
                let conn = &self.conns[&id];
                if Self::audience_includes(&entry.audience, conn) {
                    frames.push((entry.seq, f.for_locale(locale).clone()));
                }
            }
        }
        // Messages are not kept in memory: the database returns them, with their event number.
        for session in subscribed {
            match self.store.messages_since(&session, since, 200) {
                Ok(changes) if changes.resync_required => {
                    self.stats.resets += 1;
                    self.send_reset(id, reason);
                    return;
                }
                Ok(changes) => {
                    for message in changes.messages {
                        let data = MessageUpsertedEvent {
                            session_id: session.clone(),
                            message,
                        };
                        let seq = data.message.rev;
                        let rendered = render_both(&EventEnvelope {
                            kind: "event",
                            seq,
                            at: now,
                            event: "message.upserted",
                            actor: None,
                            data: &data,
                        });
                        frames.push((seq, rendered.for_locale(locale).clone()));
                    }
                }
                Err(e) => log("store.messages_since", &e.to_string()),
            }
        }
        frames.sort_by_key(|(seq, _)| *seq);
        for (_, frame) in frames {
            outbox.push(frame, now);
        }
        let head = self.seq;
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.sent_seq = head;
        }
    }

    pub fn replay_to(&mut self, id: ConnId, since: u64) {
        let Some(conn) = self.conns.get(&id) else {
            return;
        };
        let locale = conn.locale;
        let outbox = conn.outbox.clone();
        let now = now_ms();
        for entry in self.ring.iter().filter(|e| e.seq > since) {
            if let Some(f) = &entry.frames {
                if Self::audience_includes(&entry.audience, &self.conns[&id]) {
                    outbox.push(f.for_locale(locale).clone(), now);
                }
            }
        }
    }

    pub(super) fn send_heartbeats(&mut self, now: u64) {
        for conn in self.conns.values() {
            if !conn.ready || conn.stalled {
                continue;
            }
            let frame = HeartbeatFrame {
                seq: conn.sent_seq,
                time: now,
            };
            let frames = tagged("heartbeat", &frame);
            conn.outbox.push(frames.any().clone(), now);
        }
    }

    pub fn stream_cursor(&self) -> (u64, u64) {
        (self.seq, self.oldest_seq)
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    // --- Snapshot ------------------------------------------------------------------------------------------------

    pub fn build_snapshot(&mut self) -> Snapshot {
        let mut rooms: Vec<Room> = self
            .rooms
            .values()
            .filter(|r| r.visible)
            .map(|r| r.room.clone())
            .collect();
        rooms.sort_by(|a, b| (a.row, a.order, &a.id).cmp(&(b.row, b.order, &b.id)));
        let mut projects: Vec<Project> =
            self.projects.values().map(|p| p.project.clone()).collect();
        projects.sort_by(|a, b| a.id.cmp(&b.id));
        let mut sessions: Vec<Session> = self
            .sessions
            .values()
            .filter(|e| !e.session.archived)
            .map(|e| e.session.clone())
            .collect();
        sessions.sort_by(|a, b| a.id.cmp(&b.id));
        let mut tools: Vec<ToolStat> = self.tools.values().map(|t| t.stat.clone()).collect();
        tools.sort_by(|a, b| a.id.cmp(&b.id));
        Snapshot {
            rooms,
            projects,
            sessions,
            archived_count: self.store.archived_count().unwrap_or(0),
            store_set_aside: self.store.quarantined().is_some(),
            tools,
            meetings: self.meetings_snapshot(),
            permissions: self.permissions.values().cloned().collect(),
            gestures: Vec::new(),
            usage: self.usage.clone(),
            adapters: self.adapters.clone(),
            protection: self.protection.clone(),
            settings: SnapshotSettings {
                engine: self.settings.engine.clone(),
                principal: self.settings.principal.clone(),
            },
            demo: self.demo_status.clone(),
        }
    }
}
