//! The real sources, started with the event loop, and the check of what only the native host may say.
use super::{Engine, Transport};
use crate::conn::ConnId;
use shelltown_core::protocol::*;

impl Engine {
    /// Starts the real sources: the sessions of this Mac, the hook's state, Codex, what was left to send.
    pub(super) fn start_real(&mut self) {
        // The sealing key, read off the loop before the first seal needs it (`seal.rs`).
        self.seal_key_warm_up();
        // The person's login-shell environment, read off the loop before the first launch needs it (`login_env.rs`).
        self.login_env_start();
        self.local_start();
        self.protection_refresh();
        self.codex_start();
        self.pending_recover();
    }

    /// What only the native host may say, on its own inherited connection: a page asking the same is refused.
    pub(crate) fn require_host(&self, conn: ConnId) -> crate::requests::Res<()> {
        if self
            .conns
            .get(&conn)
            .is_some_and(|c| c.transport == Transport::Host)
        {
            Ok(())
        } else {
            Err(crate::requests::ReqError::new(ErrorCode::ScopeDenied))
        }
    }
}
