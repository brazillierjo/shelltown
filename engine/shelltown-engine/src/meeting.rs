//! Meeting room (issue #5, decision 0015): several sessions driven by Shelltown around a common subject.
//!
//! Shelltown creates the sessions (through the `session.create` path), gives the subject to the first agent, then relays the
//! final answer of each agent to the next one itself. It does not use Claude Code's messaging between sessions. Each session
//! keeps its own permissions (`manual` mode, requests on the usual surfaces).
//!
//! The module has two layers. `Orch` is a pure state machine (speaking turn, cap, agreement, holding, end): tested
//! without any process. `impl Engine` plugs it into the sessions, each one the interactive CLI in a terminal of the engine:
//! a relay is a paste through the hosted queue (`send_real`), the end of a turn comes from `turns.rs`
//! (`meeting_on_turn`), the end of a process calls `meeting_on_exit`. Every text composed here begins with a letter: the
//! CLIs give `/`, `!`, `#`, `@` and `$` a meaning at the start of a message.
//!
//! Parts: `orch` is the state machine and `validate` checks a `meeting.create` request, both pure; `requests` creates and
//! stops a meeting, `relay` carries each message to its participant and the answer back to the state machine, and `demo`
//! runs the simulated meeting of demo mode. The meeting as clients see it is built here.
mod demo;
mod orch;
mod relay;
mod requests;
mod validate;

use crate::engine::{Audience, Engine};
use demo::DemoScript;
use orch::Orch;
pub(crate) use orch::Step;
use serde_json::Value;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::collections::HashMap;

/// The identifier of the meeting room.
pub(crate) const ROOM_MEETING: &str = "rom_reunion";
pub const DEFAULT_TURNS: u64 = 12;
pub const MAX_TURNS: u64 = 24;
pub const MIN_AGENTS: usize = 2;
pub const MAX_AGENTS: usize = 4;

/// The engine's meeting: the one that runs or last ended, and what drives it.
#[derive(Default)]
pub struct MeetingBook {
    pub run: Option<Orch>,
    pub demo: Option<DemoScript>,
    /// Idempotency key of `meeting.create` → meeting. Kept in memory (one string per meeting): meetings do not outlive the engine.
    keys: HashMap<String, String>,
    next_message: u64,
    /// The message on its way to a participant, or the one whose answer is awaited.
    relay: Option<Relay>,
    /// The participant the meeting was last announced as waiting for, in its terminal.
    waiting_shown: Option<String>,
}

/// A message of the meeting in the hosted queue of a participant.
struct Relay {
    sid: String,
    key: String,
    /// The CLI recorded it (`UserPromptSubmit`, or the user line of the transcript): its turn is the answer.
    delivered_at: Option<u64>,
}

impl Engine {
    /// The meetings of the world, for the snapshot.
    pub fn meetings_snapshot(&self) -> Vec<Meeting> {
        self.meeting_view().into_iter().collect()
    }

    /// The participant whose answer is awaited and who is itself waiting for the person, in its terminal.
    fn meeting_waiting(&self) -> Option<String> {
        let run = self.meet.run.as_ref().filter(|r| r.running())?;
        let sid = &self.meet.relay.as_ref()?.sid;
        (run.name_of(sid).is_some() && self.waits_in_terminal(sid)).then(|| sid.clone())
    }

    /// The meeting as the page sees it. While it runs, its reason says who it waits for when a participant sits at a
    /// question of its CLI (a trust question, a permission): nothing is relayed meanwhile, and that must show.
    fn meeting_view(&self) -> Option<Meeting> {
        let run = self.meet.run.as_ref()?;
        let mut meeting = run.meeting();
        if let Some(name) = self.meeting_waiting().and_then(|sid| run.name_of(&sid)) {
            meeting.reason = Some(Label::with_params(
                "meeting.waiting_terminal",
                &[("name", Value::String(name.to_string()))],
            ));
        }
        Some(meeting)
    }

    /// Announces the meeting to every client (`meeting.added` or `meeting.updated`), and notes who it was shown waiting for.
    fn meeting_emit(&mut self, added: bool) {
        self.meet.waiting_shown = self.meeting_waiting();
        let Some(meeting) = self.meeting_view() else {
            return;
        };
        if added {
            self.emit(
                "meeting.added",
                Audience::All,
                None,
                &MeetingAddedEvent { meeting },
            );
        } else {
            self.emit(
                "meeting.updated",
                Audience::All,
                None,
                &MeetingUpdatedEvent { meeting },
            );
        }
    }

    /// Removes the ended meeting from the world (a new one replaces it, or the demo ends).
    pub(crate) fn meeting_forget(&mut self) {
        if let Some(run) = self.meet.run.take() {
            self.meet.demo = None;
            self.emit(
                "meeting.removed",
                Audience::All,
                None,
                &MeetingRemovedEvent { meeting_id: run.id },
            );
        }
    }
}
