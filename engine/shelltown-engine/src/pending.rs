//! Durable sends (#39). A write-ahead ambiguity marker prevents a crash retry from submitting twice.
//! Unsent failures stay in the session's outbox (`outbox.rs`) until the person sends them again or discards them. Completed keys
//! and failed texts expire after 24 h; private draft text is not indexed.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{bad_request, from_store, not_found, Res};
use crate::util::{log, now_ms};
use serde::{Deserialize, Serialize};
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;

const KEEP_MS: u64 = 86_400_000;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PendingSend {
    pub session: String,
    pub key: String,
    pub id: String,
    pub text: String,
    pub attachments: Vec<String>,
    pub at: u64,
    pub delivery: Delivery,
    /// Persisted BEFORE crossing the CLI boundary. Absence of evidence is not evidence of non-delivery.
    pub ambiguous: bool,
}

impl PendingSend {
    /// Not delivered yet: waiting, or written without a confirmation.
    pub(crate) fn is_unsent(&self) -> bool {
        matches!(self.delivery, Delivery::Queued | Delivery::Unconfirmed)
    }

    /// Where the record stands in its session's outbox; none once delivered.
    pub(crate) fn outbox_state(&self) -> Option<OutboxItemState> {
        match self.delivery {
            Delivery::Queued => Some(OutboxItemState::Queued),
            Delivery::Unconfirmed => Some(OutboxItemState::Unconfirmed),
            Delivery::Failed => Some(OutboxItemState::Failed),
            Delivery::Started => None,
        }
    }

    /// Confirmed keys and failed texts both leave after the TTL (a failed text is private draft content: it is not kept forever).
    pub(crate) fn expired(&self) -> bool {
        matches!(self.delivery, Delivery::Started | Delivery::Failed)
            && now_ms().saturating_sub(self.at) > KEEP_MS
    }
}

impl Engine {
    pub(crate) fn pending_all(&self) -> Vec<PendingSend> {
        self.store
            .sends()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| serde_json::from_str(&s).ok())
            .collect()
    }

    /// The records of a session that have not expired.
    pub(crate) fn pending_for(&self, sid: &str) -> Vec<PendingSend> {
        self.store
            .sends_for(sid)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| serde_json::from_str::<PendingSend>(&s).ok())
            .filter(|r| !r.expired())
            .collect()
    }

    pub(crate) fn pending_by_message(&self, sid: &str, message_id: &str) -> Option<PendingSend> {
        self.pending_for(sid)
            .into_iter()
            .find(|r| r.id == message_id)
    }

    pub(crate) fn pending_get(&self, sid: &str, key: &str) -> Option<PendingSend> {
        let r: PendingSend = serde_json::from_str(&self.store.send_get(sid, key).ok()??).ok()?;
        if r.expired() {
            self.pending_delete(sid, key);
            return None;
        }
        Some(r)
    }

    /// Every write of a record goes through here: the session's outbox is published after the event (`outbox_flush`).
    pub(crate) fn pending_save(&self, r: &PendingSend) -> Res<()> {
        let data = serde_json::to_string(r).map_err(|_| bad_request())?;
        self.outbox.touch(&r.session);
        self.store
            .send_put(&r.session, &r.key, &data)
            .map_err(from_store)
    }

    pub(crate) fn pending_delete(&self, sid: &str, key: &str) {
        self.outbox.touch(sid);
        let _ = self.store.send_delete(sid, key);
    }

    pub(crate) fn pending_prepare(
        &self,
        sid: &str,
        key: &str,
        text: &str,
        attachments: Vec<String>,
    ) -> Res<PendingSend> {
        if let Some(r) = self.pending_get(sid, key) {
            return Ok(r);
        }
        let r = PendingSend {
            session: sid.into(),
            key: key.into(),
            id: format!("msg_{}", random_hex(12)),
            text: text.into(),
            attachments,
            at: now_ms(),
            delivery: Delivery::Queued,
            ambiguous: false,
        };
        self.pending_save(&r)?;
        Ok(r)
    }

    /// Must succeed before writing. A failed database write never permits a paste.
    pub(crate) fn pending_writing(&self, sid: &str, key: &str) -> bool {
        let Some(mut r) = self.pending_get(sid, key) else {
            return false;
        };
        r.ambiguous = true;
        r.delivery = Delivery::Unconfirmed;
        self.pending_save(&r).is_ok()
    }

    pub(crate) fn pending_finish(&mut self, sid: &str, key: &str, delivery: Delivery) {
        self.meeting_on_delivery(sid, key, delivery);
        let Some(mut r) = self.pending_get(sid, key) else {
            return;
        };
        r.delivery = delivery;
        if r.delivery == Delivery::Started {
            r.ambiguous = false;
        }
        if self.pending_save(&r).is_err() {
            log("store.send", "delivery update failed");
        }
    }

    pub(crate) fn pending_evidence(&mut self, sid: &str, text: &str, at: Option<u64>) {
        let mut ambiguous: Vec<PendingSend> = self
            .pending_for(sid)
            .into_iter()
            .filter(|r| r.ambiguous)
            .collect();
        if ambiguous.is_empty() {
            return;
        }
        let wanted = crate::hosted::norm(text);
        ambiguous.retain(|r| {
            at.is_none_or(|at| at.saturating_add(3000) >= r.at)
                && crate::hosted::norm(&r.text) == wanted
        });
        if let Some(r) = ambiguous.into_iter().min_by_key(|r| r.at) {
            self.pending_finish(sid, &r.key, Delivery::Started);
        }
    }

    /// At start-up and at quit: what was not delivered becomes a failed item of its outbox, with its text.
    pub(crate) fn pending_recover(&mut self) {
        for r in self.pending_all() {
            // Every session holding a record gets its counts published, changed or not.
            self.outbox.touch(&r.session);
            if r.is_unsent() {
                self.pending_finish(&r.session, &r.key, Delivery::Failed);
            } else if r.expired() {
                self.pending_delete(&r.session, &r.key);
            }
        }
    }

    pub(crate) fn pending_session_ended(&mut self, sid: &str) {
        for r in self
            .pending_for(sid)
            .into_iter()
            .filter(PendingSend::is_unsent)
        {
            self.pending_finish(sid, &r.key, Delivery::Failed);
        }
    }

    pub(crate) fn h_session_retry_send(
        &mut self,
        conn: ConnId,
        p: SessionRetrySendParams,
    ) -> Res<SessionRetrySendResult> {
        // A sample of the demo: the same answers as a real record, and sent again through the demo's own send.
        if let Some(item) = self
            .outbox
            .demo
            .get(&p.session_id)
            .and_then(|items| items.iter().find(|i| i.message_id == p.message_id))
            .cloned()
        {
            if item.state != OutboxItemState::Failed
                || (item.maybe_delivered && p.force != Some(true))
            {
                let (delivery, warnings) = if item.maybe_delivered {
                    (
                        Delivery::Unconfirmed,
                        vec![shelltown_core::label::Label::new("notice.send_unconfirmed")],
                    )
                } else {
                    (Delivery::Queued, Vec::new())
                };
                return Ok(SessionRetrySendResult {
                    message_id: item.message_id,
                    delivery,
                    warnings,
                });
            }
            self.outbox_demo_take(&p.session_id, &p.message_id);
            let sent = self.h_session_send(
                conn,
                SessionSendParams {
                    session_id: p.session_id,
                    client_message_id: item.message_id,
                    text: item.text,
                    attachments: None,
                },
            )?;
            return Ok(SessionRetrySendResult {
                message_id: sent.message_id,
                delivery: sent.delivery,
                warnings: sent.warnings,
            });
        }
        let mut r = self
            .pending_by_message(&p.session_id, &p.message_id)
            .ok_or_else(not_found)?;
        // The person's explicit "it may already have been delivered, send it again anyway": the ambiguity is cleared, so the
        // record is a plain failed one and the send below is a new attempt. Never on a message still in flight.
        let forced = p.force == Some(true) && r.delivery == Delivery::Failed && r.ambiguous;
        if forced {
            r.ambiguous = false;
            self.pending_save(&r)?;
        }
        let sent = self.send_real(
            conn,
            SessionSendParams {
                session_id: r.session.clone(),
                client_message_id: r.key.clone(),
                text: r.text.clone(),
                attachments: Some(r.attachments.clone()),
            },
        );
        // Refused at once: nothing crossed the boundary, so the earlier paste may still have been delivered.
        if sent.is_err() && forced {
            if let Some(mut back) = self.pending_get(&r.session, &r.key) {
                back.ambiguous = true;
                let _ = self.pending_save(&back);
            }
        }
        let result = sent?;
        Ok(SessionRetrySendResult {
            message_id: result.message_id,
            delivery: result.delivery,
            warnings: result.warnings,
        })
    }

    pub(crate) fn send_real(
        &mut self,
        conn: ConnId,
        mut p: SessionSendParams,
    ) -> Res<SessionSendResult> {
        self.known_session_pub(&p.session_id)?;
        if !(8..=64).contains(&p.client_message_id.len()) {
            return Err(bad_request());
        }
        let attachments = p.attachments.clone().unwrap_or_default();
        if self
            .pending_get(&p.session_id, &p.client_message_id)
            .is_none()
        {
            // The same text as a failed message of the outbox is that message sent again, so it does not show twice. Not one
            // that may already have been delivered: that one only goes again through its own "send again"
            // (`session.retrySend`, `force`); a new send by the person is a new message, pasted like any other.
            if let Some(failed) = self.pending_for(&p.session_id).into_iter().find(|r| {
                r.delivery == Delivery::Failed
                    && !r.ambiguous
                    && r.text == p.text
                    && r.attachments == attachments
            }) {
                p.client_message_id = failed.key;
            }
        }
        let mut r = self.pending_prepare(
            &p.session_id,
            &p.client_message_id,
            &p.text,
            attachments.clone(),
        )?;
        if r.text != p.text || r.attachments != attachments {
            return Err(bad_request());
        }
        // A failed message sent again that is refused at once stays in the outbox as it was: it is never lost.
        let failed_before = (r.delivery == Delivery::Failed).then(|| r.clone());
        if r.ambiguous
            || r.delivery == Delivery::Started
            || (r.delivery == Delivery::Queued && (self.hosted_key_pending(&r.session, &r.key)))
        {
            return Ok(SessionSendResult {
                message_id: r.id,
                delivery: if r.ambiguous {
                    Delivery::Unconfirmed
                } else {
                    r.delivery
                },
                warnings: if r.ambiguous {
                    vec![shelltown_core::label::Label::new("notice.send_unconfirmed")]
                } else {
                    vec![]
                },
            });
        }
        if r.delivery == Delivery::Failed {
            self.hosted_forget_failed(&r.session, &r.key);
            // A retry is a new attempt (the record was not ambiguous, or it would have answered above): a new TTL.
            r.at = now_ms();
        }
        r.delivery = Delivery::Queued;
        self.pending_save(&r)?;
        // Behind a request on this session that waits for a process run, or waiting for one itself (`runs.rs`): handled again
        // later, and its record stays in the outbox meanwhile (durable, counted by a quit), settled when it is dropped.
        let sent = self
            .wait_behind(&r.session)
            .and_then(|()| self.send_real_inner(conn, p));
        if sent.is_err() && self.runs.is_parked() {
            if let Some(old) = failed_before {
                let _ = self.pending_save(&old);
            } else {
                self.park_outbox(&r.session, &r.key);
            }
            return sent;
        }
        match sent {
            Ok(mut result) => {
                // Every send that goes through is hosted (the CLI runs, or the send resumed it in a terminal): it announces the
                // id of the stored record, whose delivery then follows the evidence, never "started" without it.
                result.message_id.clone_from(&r.id);
                Ok(result)
            }
            Err(e) => {
                // A synchronous refusal did not cross the provider boundary: the caller sees the error and keeps its
                // text and key, so no record (and no failed message) is left behind.
                match failed_before {
                    Some(old) => {
                        let _ = self.pending_save(&old);
                    }
                    None => self.pending_delete(&r.session, &r.key),
                }
                Err(e)
            }
        }
    }
}

#[cfg(all(test, feature = "test-tools"))]
mod tests {
    use super::*;
    use crate::args::Options;

    #[test]
    fn a_failed_record_leaves_after_the_ttl_and_is_not_kept_forever() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let options = Options::parse(
            ["--client-fd", "3", "--count-only", "--no-local"]
                .into_iter()
                .map(str::to_string),
        )
        .unwrap();
        let e = Engine::new(options).unwrap();
        let mut r = e
            .pending_prepare("ses_x", "key-long-enough", "hello", vec![])
            .unwrap();
        r.delivery = Delivery::Failed;
        r.ambiguous = true;
        e.pending_save(&r).unwrap();
        assert!(e.pending_get("ses_x", "key-long-enough").is_some());
        r.at = now_ms() - KEEP_MS - 1;
        e.pending_save(&r).unwrap();
        assert!(e.pending_get("ses_x", "key-long-enough").is_none());
    }
}
