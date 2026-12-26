//! Carrying the meeting between its participants: what the state machine asks for is done (a paste through the hosted
//! queue of a participant, or the end of every session), and each delivery, end of turn and exit goes back to it.
use super::orch::{Outcome, Step};
use super::Relay;
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::util::{log, now_ms};
use shelltown_core::protocol::*;

impl Engine {
    /// Ends a participant's session (SIGTERM: clean exit, the session goes to the archives).
    pub(super) fn meeting_terminate(&mut self, sid: &str) {
        let demo = self.sessions.get(sid).is_some_and(|e| e.demo);
        if demo {
            self.demo_set_state(sid, SessionState::Stopped, now_ms());
            return;
        }
        let _ = self.stop_real(SessionStopParams {
            session_id: sid.to_string(),
            mode: SessionStopParamsMode::Terminate,
            cancel_queued: None,
        });
    }

    /// Applies what the state machine asks for, then announces the updated meeting.
    pub(super) fn meeting_apply(&mut self, conn: ConnId, step: Step) {
        match step {
            Step::Nothing => {}
            Step::Send { session, text } => {
                self.meet.next_message += 1;
                let key = format!("meeting-{:08}", self.meet.next_message);
                self.meet.relay = Some(Relay {
                    sid: session.clone(),
                    key: key.clone(),
                    delivered_at: None,
                });
                let sent = self.send_real(
                    conn,
                    SessionSendParams {
                        session_id: session,
                        client_message_id: key,
                        text,
                        attachments: None,
                    },
                );
                if let Err(e) = sent {
                    log("meeting.send_failed", e.code.as_str());
                    self.meet.relay = None;
                    if let Some(step) = self.meet.run.as_mut().map(|r| r.fail(now_ms())) {
                        self.meeting_apply(conn, step);
                        return;
                    }
                }
            }
            Step::Finished => {
                self.meet.relay = None;
                let sessions: Vec<String> = self
                    .meet
                    .run
                    .as_ref()
                    .map(|r| r.sessions().to_vec())
                    .unwrap_or_default();
                for sid in sessions {
                    self.meeting_terminate(&sid);
                }
            }
        }
        self.meeting_emit(false);
    }

    /// The message of the meeting in a participant's queue was recorded by its CLI, or was given up.
    pub(crate) fn meeting_on_delivery(&mut self, sid: &str, key: &str, delivery: Delivery) {
        let Some(relay) = self
            .meet
            .relay
            .as_mut()
            .filter(|r| r.sid == sid && r.key == key)
        else {
            return;
        };
        match delivery {
            Delivery::Started => relay.delivered_at = Some(now_ms()),
            Delivery::Failed => {
                // Never a second attempt (it could be delivered twice): the meeting ends, and says why.
                self.meet.relay = None;
                let step = match self.meet.run.as_mut() {
                    Some(run) if run.running() => {
                        run.fail_because("meeting.reason.undelivered", now_ms())
                    }
                    _ => return,
                };
                self.meeting_apply(0, step);
            }
            _ => {}
        }
    }

    /// A turn ended in the hosted CLI of a participant (`turns.rs`). Only the turn that answers a delivered relay counts:
    /// what the person types in a participant's terminal is theirs.
    pub(crate) fn meeting_on_turn(&mut self, sid: &str, outcome: Outcome, reply: Option<String>) {
        if !self
            .meet
            .run
            .as_ref()
            .is_some_and(|r| r.running() && r.name_of(sid).is_some())
        {
            return;
        }
        if !self
            .meet
            .relay
            .as_ref()
            .is_some_and(|r| r.sid == sid && crate::turns::answers(r.delivered_at, now_ms()))
        {
            return;
        }
        self.meet.relay = None;
        let reply = reply
            .filter(|t| !t.trim().is_empty())
            .or_else(|| self.last_reply(sid))
            .unwrap_or_default();
        let Some(run) = self.meet.run.as_mut() else {
            return;
        };
        let busy = vec![false; run.sessions().len()];
        let step = run.on_result(sid, &reply, outcome, &busy, now_ms());
        self.meeting_apply(0, step);
    }

    pub(crate) fn meeting_next_wake(&self) -> Option<u64> {
        (self.meet.relay.is_some() && self.meet.demo.is_none()).then(|| now_ms() + 1_000)
    }

    /// What no event announces: a participant that sits at a question of its CLI (shown as such), and a turn that ended
    /// without a word (an interruption in the terminal, a refused permission): the prompt stays idle.
    pub(crate) fn meeting_tick(&mut self, now: u64) {
        let Some(relay) = &self.meet.relay else {
            return;
        };
        let sid = relay.sid.clone();
        if let Some((end, reply)) = self.idle_end(&sid, relay.delivered_at, now) {
            self.meeting_on_turn(&sid, end, reply);
            return;
        }
        if self.meeting_waiting() != self.meet.waiting_shown {
            self.meeting_emit(false);
        }
    }

    /// The process of a participant stopped.
    pub(crate) fn meeting_on_exit(&mut self, sid: &str) {
        let step = match self.meet.run.as_mut() {
            Some(run) if run.running() => run.on_exit(sid, now_ms()),
            _ => return,
        };
        self.meeting_apply(0, step);
    }
}
