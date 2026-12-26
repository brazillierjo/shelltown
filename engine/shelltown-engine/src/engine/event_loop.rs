//! The event loop: file events, frames from the connections and answers from other threads, handled one at a time on
//! the engine thread until it stops; then the orderly shutdown.
use super::{tagged, Audience, Engine, Internal, Transport};
use crate::conn::{ConnId, Inbound};
use crate::util::{log, now_ms};
use crate::watcher::WatchEvent;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Maximum wait for the first reads before answering the first `hello` (partial snapshot beyond that).
const STARTUP_SETTLE_MS: u64 = 200;

impl Engine {
    pub async fn run(mut self) -> i32 {
        const TOKEN_TERM: u64 = u64::MAX - 1;
        const TOKEN_INT: u64 = u64::MAX - 2;
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
            libc::signal(libc::SIGINT, libc::SIG_IGN);
        }
        let watcher = self.watcher.clone();
        let _ = watcher.watch_signal(libc::SIGTERM, TOKEN_TERM);
        let _ = watcher.watch_signal(libc::SIGINT, TOKEN_INT);
        self.cleanup_hosted_children();
        self.start_reader();
        // A permissive default read back without its seal is the cautious one, for every client from the first hello on.
        self.defaults_verify();
        self.start_real();
        #[cfg(feature = "dev-ws")]
        if let Some((scenario, seed, speed)) = self.o.demo.clone() {
            if let Err(e) = self.start_demo(&scenario, seed, speed, self.settings.locale()) {
                log("demo.refused", &format!("{e:?}"));
            }
        }
        let mut inbound_rx = self.inbound_rx.take().expect("a single loop");
        let mut internal_rx = self.internal_rx.take().expect("a single loop");
        self.settle_startup(&mut internal_rx).await;
        loop {
            self.tick();
            if self.stopping {
                break;
            }
            let wake = self.next_wake();
            let sleep = async {
                tokio::time::sleep(Duration::from_millis(wake.saturating_sub(now_ms()))).await;
            };
            tokio::select! {
                events = watcher.wait() => {
                    match events {
                        Ok(events) => {
                            for WatchEvent { token, kind } in events {
                                if token == TOKEN_TERM || token == TOKEN_INT {
                                    self.stopping = true;
                                } else {
                                    self.on_watch(token, kind);
                                }
                            }
                        }
                        Err(e) => log("watcher.error", &e.to_string()),
                    }
                }
                Some(message) = inbound_rx.recv() => {
                    self.on_inbound(message);
                    // Everything already waiting, before recomputing the deadlines.
                    let mut budget = 256;
                    while budget > 0 {
                        match inbound_rx.try_recv() {
                            Ok(next) => self.on_inbound(next),
                            Err(_) => break,
                        }
                        budget -= 1;
                    }
                }
                Some(message) = internal_rx.recv() => self.on_internal(message),
                () = sleep => {}
            }
        }
        self.shutdown().await;
        0
    }

    /// At startup, gives the first reads (`~/.claude`, session projects) a moment. Normally they
    /// answer within a few milliseconds and the first snapshot is complete. A read that drags on holds nobody back
    /// beyond `STARTUP_SETTLE_MS`: we answer with what we have, the rest arrives as events.
    async fn settle_startup(&mut self, rx: &mut mpsc::UnboundedReceiver<Internal>) {
        let end = Instant::now() + Duration::from_millis(STARTUP_SETTLE_MS);
        while self.local_startup_pending() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match tokio::time::timeout(left.min(Duration::from_millis(10)), rx.recv()).await {
                Ok(Some(message)) => self.on_internal(message),
                Ok(None) => break,
                Err(_) => {}
            }
            self.release_due_parked(now_ms());
        }
        self.release_due_parked(now_ms());
    }

    async fn shutdown(&mut self) {
        self.pending_recover();
        // The shells hear first: they end while the CLIs are waited for.
        self.shells_hang_up();
        self.shutdown_hosted();
        self.shutdown_shells();
        if let Some(d) = &self.decisions {
            d.stop();
        }
        self.flush_all();
        self.persist_dirty(true);
        let goodbye = GoodbyeFrame {
            code: GoodbyeFrameCode::EngineStopping,
            message: Label::new("goodbye.engine_stopping"),
            retry_after_ms: Some(500),
            supported: None,
        };
        let frames = tagged("goodbye", &goodbye);
        let now = now_ms();
        for conn in self.conns.values() {
            conn.outbox
                .push(frames.for_locale(conn.locale).clone(), now);
            conn.outbox.close();
        }
        // Time to drain the queues, without depending on a slow client.
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end && self.conns.values().any(|c| !c.outbox.is_empty()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        self.store.checkpoint();
    }

    /// `ui.focus` to the page's connections (those that may act on the Mac screen), for a session the engine knows: the helper
    /// only names a session, it opens nothing itself.
    fn open_from_notch(&mut self, sid: &str) {
        if !self.sessions.contains_key(sid) {
            return;
        }
        let targets: Vec<ConnId> = self
            .conns
            .values()
            .filter(|c| {
                !matches!(c.transport, Transport::Notch | Transport::Host)
                    && c.scopes.contains(&Scope::Local)
            })
            .map(|c| c.id)
            .collect();
        let focus = UiFocusStream {
            session_id: sid.to_string(),
        };
        for conn in targets {
            self.send_stream_firm("ui.focus", Audience::Only(conn), &focus);
        }
    }

    fn on_internal(&mut self, message: Internal) {
        match message {
            Internal::AgentList { stdout, ok } => self.on_agent_list(stdout, ok),
            Internal::SearchDone { conn, id, outcome } => self.on_search_done(conn, id, outcome),
            Internal::Pty {
                sid,
                generation,
                event,
            } if crate::shell::is_shell(&sid) => self.shell_on_pty(&sid, generation, event),
            Internal::Pty {
                sid,
                generation,
                event,
            } => self.on_pty(&sid, generation, event),
            Internal::Gesture { id, outcome } => self.on_gesture(&id, outcome),
            Internal::ProtectionDone(outcome) => self.on_protection_done(outcome),
            Internal::Notice(notice) => self.on_notice(notice),
            Internal::OpenSession(sid) => self.open_from_notch(&sid),
            Internal::Observe { event, payload } => self.on_observe(&event, &payload),
            Internal::StatusLine(frame) => self.on_statusline(frame),
            Internal::TurnOver { sid, end, reply } => self.on_turn_over(&sid, end, reply),
            Internal::Guarded(then) => then(self),
            Internal::DecisionOut(text) => {
                if let Some(conn) = self.notch_conn.and_then(|id| self.conns.get(&id)) {
                    conn.outbox.push(Rc::from(text), now_ms());
                }
            }
        }
    }

    fn on_inbound(&mut self, message: Inbound) {
        match message {
            Inbound::Line { conn, line } => self.on_line(conn, &line),
            Inbound::TooLong { conn, bytes } => self.frame_error(
                conn,
                FrameErrorFrameCode::TooLarge,
                "frame.too_large",
                Some(bytes as u64),
            ),
            Inbound::Closed { conn } => self.on_closed(conn),
            Inbound::Drained { conn } => self.on_drained(conn),
            #[cfg(feature = "dev-ws")]
            Inbound::WsOpened { conn, outbox } => {
                self.register_conn(conn, Transport::DevWs, outbox);
            }
        }
    }
}
