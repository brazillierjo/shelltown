//! Terminal screen subscriptions. The only screen there is: the live screen of a CLI Shelltown hosts (`hosted.rs`, decision 0030).
//! A session without a process here has no screen: the page shows a placard, never a copy of its log.
use crate::engine::{Audience, Engine};
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::collections::HashMap;

/// A subscription to the screen.
pub struct TermSub {
    pub conn: u64,
    pub session: String,
    pub n: u64,
    /// Output was not sent to this view because its connection was hidden or stalled: it is told when it is back (`stale`).
    pub missed: bool,
}

/// State of the terminal screen.
#[derive(Default)]
pub struct TerminalState {
    pub subs: HashMap<String, TermSub>,
    /// Views that subscribed and have not received their first frame yet: sent on the next turn of the loop, after the response
    /// that tells the client its subscription identifier. No live output goes to them before.
    pub snapshots: Vec<String>,
}

impl Engine {
    pub fn terminal_conn_closed(&mut self, conn: u64) {
        self.terminal.subs.retain(|_, s| s.conn != conn);
    }

    /// The session went away: its open screens are told, then closed.
    pub fn terminal_session_gone(&mut self, session: &str) {
        self.terminal_close_views(session, "term.closed");
    }

    /// Every open screen of a session gets its last frame (`closed`, with why), then the subscription ends.
    pub(crate) fn terminal_close_views(&mut self, session: &str, notice: &str) {
        let gone: Vec<String> = self
            .terminal
            .subs
            .iter()
            .filter(|(_, s)| s.session == session)
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            let Some(row) = self.terminal.subs.remove(&id) else {
                continue;
            };
            let frame = TerminalFrameStream {
                subscription_id: id,
                n: row.n + 1,
                kind: TerminalFrameStreamKind::Closed,
                encoding: None,
                data: None,
                notice: Some(Label::new(notice)),
            };
            self.send_stream_firm("terminal.frame", Audience::Only(row.conn), &frame);
        }
    }

    /// Opens a session's screen: only a CLI hosted here (or a simulated hosted one) has one.
    pub fn terminal_subscribe(
        &mut self,
        conn: u64,
        session_id: &str,
        size: Option<(u64, u64)>,
    ) -> Result<TerminalSubscribeResult, crate::requests::ReqError> {
        if self.hosted_has(session_id) || self.demo_hosted(session_id) {
            return Ok(self.hosted_subscribe(conn, session_id, size));
        }
        let exists = self.sessions.contains_key(session_id)
            || matches!(self.store.session(session_id), Ok(Some(_)));
        if !exists {
            return Err(crate::requests::ReqError::new(ErrorCode::NotFound));
        }
        Err(crate::requests::ReqError::because(
            ErrorCode::CapabilityDenied,
            Some(Label::new("term.no_screen")),
        ))
    }

    /// What a subscription of this connection shows: a session's identifier, or a dock shell's.
    pub(crate) fn terminal_owner(&self, conn: u64, sub: &str) -> Option<String> {
        self.terminal
            .subs
            .get(sub)
            .filter(|s| s.conn == conn)
            .map(|s| s.session.clone())
    }

    pub fn terminal_unsubscribe(&mut self, id: &str) -> bool {
        self.terminal.subs.remove(id).is_some()
    }
}
