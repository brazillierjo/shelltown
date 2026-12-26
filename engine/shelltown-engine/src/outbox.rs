//! The outbox: what Shelltown still holds for a session, now that every conversation is the CLI's own terminal and no chat shows
//! a queued or a failed message. It is a view of the durable send records (`pending.rs`): a record that is queued, pasted
//! without evidence yet, or not delivered is an `OutboxItem`; a confirmed one leaves the outbox.
//!
//! The records are written from paths that only borrow the engine (`pending_save`), so a write marks its session here and the
//! loop publishes the changed outboxes (`outbox.updated`, the counts of `Session.outbox`) once per turn, right after the event
//! that caused them.
use crate::conn::ConnId;
use crate::engine::{Audience, Engine};
use crate::pending::PendingSend;
use crate::requests::{not_found, Res};
use crate::util::now_ms;
use shelltown_core::neutralize::{clip_chars, mask_secrets, neutralize_text};
use shelltown_core::protocol::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

/// What a client is shown of a message's text.
const TEXT_MAX_CHARS: usize = 2_000;
/// How often the records past their 24 h are deleted, so that the counts of `Session.outbox` lose them too.
const SWEEP_EVERY_MS: u64 = 3_600_000;

#[derive(Default)]
pub struct OutboxState {
    /// Sessions whose send records changed since the last publication.
    dirty: RefCell<BTreeSet<String>>,
    /// What was last published per session (absent: empty), so that an unchanged outbox is not sent again.
    last: HashMap<String, Vec<OutboxItem>>,
    /// Demo mode: the simulated sessions hold no send record, only these samples (`demo_rt.rs`).
    pub demo: HashMap<String, Vec<OutboxItem>>,
    next_sweep: u64,
}

impl OutboxState {
    pub(crate) fn touch(&self, sid: &str) {
        self.dirty.borrow_mut().insert(sid.to_string());
    }
}

/// The record as the client sees it, or none once it is delivered.
fn item_of(r: &PendingSend) -> Option<OutboxItem> {
    let state = r.outbox_state()?;
    // The text may be a relay of another agent's reply: content, cleaned and masked like a transcript line.
    let clean = mask_secrets(&neutralize_text(&r.text)).text;
    let text = clip_chars(&clean, TEXT_MAX_CHARS);
    Some(OutboxItem {
        message_id: r.id.clone(),
        truncated: text.len() < clean.len(),
        text: text.to_string(),
        attachments: r.attachments.len() as u64,
        at: r.at,
        state,
        // Pasted and never confirmed: the CLI may have it.
        maybe_delivered: state == OutboxItemState::Failed && r.ambiguous,
    })
}

fn counts(items: &[OutboxItem]) -> Option<SessionOutbox> {
    let n = |s: OutboxItemState| items.iter().filter(|i| i.state == s).count() as u64;
    let c = SessionOutbox {
        queued: n(OutboxItemState::Queued),
        unconfirmed: n(OutboxItemState::Unconfirmed),
        failed: n(OutboxItemState::Failed),
    };
    (c.queued + c.unconfirmed + c.failed > 0).then_some(c)
}

impl Engine {
    /// The outbox of a session, oldest first.
    pub(crate) fn outbox_items(&self, sid: &str) -> Vec<OutboxItem> {
        if let Some(items) = self.outbox.demo.get(sid) {
            return items.clone();
        }
        let mut records = self.pending_for(sid);
        records.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        records.iter().filter_map(item_of).collect()
    }

    /// Publishes every outbox that changed: called once per turn of the loop. Once an hour, the records past their time are
    /// deleted first (a write like any other, so their outbox is published too).
    pub(crate) fn outbox_flush(&mut self) {
        let now = now_ms();
        // The first sweep waits an hour: the start-up recovery has just deleted what had expired.
        if self.outbox.next_sweep == 0 {
            self.outbox.next_sweep = now + SWEEP_EVERY_MS;
        } else if now >= self.outbox.next_sweep {
            self.outbox.next_sweep = now + SWEEP_EVERY_MS;
            for r in self.pending_all().into_iter().filter(PendingSend::expired) {
                self.pending_delete(&r.session, &r.key);
            }
        }
        let dirty = std::mem::take(&mut *self.outbox.dirty.borrow_mut());
        for sid in dirty {
            self.outbox_publish(&sid);
        }
    }

    pub(crate) fn outbox_publish(&mut self, sid: &str) {
        let items = self.outbox_items(sid);
        let unchanged = self
            .outbox
            .last
            .get(sid)
            .map_or(items.is_empty(), |last| *last == items);
        let counts = counts(&items);
        if let Some(entry) = self.sessions.get_mut(sid) {
            if entry.session.outbox != counts {
                entry.session.outbox = counts;
                self.session_changed(sid, false);
            }
        }
        if unchanged {
            return;
        }
        let event = OutboxUpdatedEvent {
            session_id: sid.to_string(),
            items,
        };
        self.emit(
            "outbox.updated",
            Audience::Principal { except: None },
            None,
            &event,
        );
        if event.items.is_empty() {
            self.outbox.last.remove(sid);
        } else {
            self.outbox.last.insert(event.session_id, event.items);
        }
    }

    /// Takes a sample out of a simulated session's outbox.
    pub(crate) fn outbox_demo_take(&mut self, sid: &str, message_id: &str) -> Option<OutboxItem> {
        let items = self.outbox.demo.get_mut(sid)?;
        let at = items.iter().position(|i| i.message_id == message_id)?;
        let item = items.remove(at);
        self.outbox.touch(sid);
        Some(item)
    }

    pub(crate) fn h_session_outbox(
        &mut self,
        _conn: ConnId,
        p: SessionOutboxParams,
    ) -> Res<SessionOutboxResult> {
        self.known_session_pub(&p.session_id)?;
        Ok(SessionOutboxResult {
            items: self.outbox_items(&p.session_id),
        })
    }

    /// Forgets a message of the outbox; a queued one leaves the queue of its terminal and is never pasted.
    pub(crate) fn h_session_discard_send(
        &mut self,
        _conn: ConnId,
        p: SessionDiscardSendParams,
    ) -> Res<SessionDiscardSendResult> {
        self.known_session_pub(&p.session_id)?;
        if self
            .outbox_demo_take(&p.session_id, &p.message_id)
            .is_some()
        {
            return Ok(SessionDiscardSendResult {});
        }
        let r = self
            .pending_by_message(&p.session_id, &p.message_id)
            .filter(|r| r.outbox_state().is_some())
            .ok_or_else(not_found)?;
        self.hosted_discard(&r.session, &r.key);
        self.pending_delete(&r.session, &r.key);
        Ok(SessionDiscardSendResult {})
    }
}
