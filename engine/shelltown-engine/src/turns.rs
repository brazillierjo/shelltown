//! The end of a turn in a hosted CLI, for what Shelltown orchestrates (meetings).
//!
//! An interactive CLI never says "result": the end of a turn is read from the `Stop` hook (which carries the last reply), from
//! the transcript (`TurnEnded`, `Interrupted`, an API error) and, when neither came, from a prompt that stays idle. Each
//! source calls `turn_over`; the orchestrators only listen to the turn of a message whose delivery was confirmed.
use crate::engine::{Engine, Internal};
use crate::handover::text_of;
use shelltown_core::protocol::*;

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEnd {
    Ok,
    Interrupted,
    Error,
}

/// A prompt that stays idle this long after a delivered message means the turn is over, whatever was (not) written about it:
/// `Stop` does not fire after an interruption or a refused permission.
pub const IDLE_MEANS_OVER_MS: u64 = 20_000;

/// One turn is announced several times (the hook, then lines of the transcript). An end that comes this soon after the
/// delivery of the next message to the same CLI belongs to the turn before: no model answers that fast.
const TOO_SOON_MS: u64 = 200;

/// Was the message delivered, long enough ago for a turn end to be its answer?
pub(crate) fn answers(delivered_at: Option<u64>, now: u64) -> bool {
    delivered_at.is_some_and(|at| now.saturating_sub(at) >= TOO_SOON_MS)
}

impl Engine {
    /// Announces the end of a turn of session `sid`. Handled on the next pass of the engine loop: the caller may be in the
    /// middle of reading a transcript.
    pub(crate) fn turn_over(&self, sid: &str, end: TurnEnd, reply: Option<String>) {
        if !self.hosted_has(sid) {
            return;
        }
        let _ = self.internal_tx.send(Internal::TurnOver {
            sid: sid.to_string(),
            end,
            reply,
        });
    }

    pub(crate) fn on_turn_over(&mut self, sid: &str, end: TurnEnd, reply: Option<String>) {
        // The evidence that the awaited message was delivered may have come since the last pass of the queue.
        self.hosted_tick(crate::util::now_ms());
        self.meeting_on_turn(sid, end, reply);
    }

    /// The agent's last reply: the text of the assistant messages that follow the last message it received.
    pub(crate) fn last_reply(&self, sid: &str) -> Option<String> {
        if let Some(reply) = self.codex_last_reply(sid) {
            return Some(reply);
        }
        let messages = self.recent_messages(sid, 40).ok()?;
        let after = messages
            .iter()
            .rposition(|m| m.role == MessageRole::Human)
            .map_or(0, |i| i + 1);
        messages[after..]
            .iter()
            .rev()
            .filter(|m| m.role == MessageRole::Assistant && m.subagent_id.is_none())
            .map(text_of)
            .find(|t| !t.trim().is_empty())
    }

    /// The turn that answers a message delivered at `delivered_at` ended without any event saying so: the hosted CLI of
    /// `sid` shows an empty prompt and nothing moved on its screen for `IDLE_MEANS_OVER_MS`. With the reply, if there is one.
    pub(crate) fn idle_end(
        &self,
        sid: &str,
        delivered_at: Option<u64>,
        now: u64,
    ) -> Option<(TurnEnd, Option<String>)> {
        let long = |since: u64| now.saturating_sub(since) >= IDLE_MEANS_OVER_MS;
        // The same checks as before a paste (an empty prompt, no dialog, no open permission request, no turn or tool open
        // according to the hooks and the transcript), and a screen that has not moved for long.
        let idle = self.hosted_idle(sid, now)
            && self
                .hosted_screen(sid)
                .is_some_and(|(_, since)| long(since));
        if !idle || !delivered_at.is_some_and(long) {
            return None;
        }
        let reply = self.last_reply(sid);
        Some((
            if reply.is_some() {
                TurnEnd::Ok
            } else {
                TurnEnd::Interrupted
            },
            reply,
        ))
    }

    /// The hosted CLI of `sid` waits for the person: a dialog on its screen, or a permission request on the notch.
    pub(crate) fn waits_in_terminal(&self, sid: &str) -> bool {
        self.hosted_screen(sid)
            .is_some_and(|(prompt, _)| prompt == shelltown_core::vtscreen::Prompt::Dialog)
            || self
                .sessions
                .get(sid)
                .is_some_and(|e| e.session.waiting.is_some())
    }
}
