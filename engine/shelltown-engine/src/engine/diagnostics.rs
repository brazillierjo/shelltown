//! What the engine records and reports about itself: the journal of notable events, and its uptime for `diag.stats`.
use super::Engine;
use crate::util::{log, now_ms};
use shelltown_store::JournalEntry;

impl Engine {
    /// Notes a notable event in the database's journal.
    pub fn journal(&mut self, kind: &str, code: &str, detail: &str) {
        let entry = JournalEntry {
            at: now_ms(),
            kind,
            code,
            session_id: None,
            detail,
        };
        if let Err(e) = self.store.journal(&entry) {
            log("store.journal", &e.to_string());
        }
    }

    pub fn uptime_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}
