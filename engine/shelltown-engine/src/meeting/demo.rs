//! The simulated meeting of demo mode: demo sessions already in the room, whose pre-written answers are fed at regular
//! intervals to the real state machine.
use super::orch::{Orch, Outcome, Step};
use crate::demo::demo_text;
use crate::engine::Engine;
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;

/// Simulated meeting of demo mode: pre-written answers, fed at regular intervals to the same state machine.
#[derive(Debug)]
pub(crate) struct DemoScript {
    next_at: u64,
    k: usize,
    /// Pause between two speaking turns: follows the demo speed.
    step_ms: u64,
}

const DEMO_STEP_MS: u64 = 3_200;
/// Number of pre-written turns of the simulated meeting: the catalog codes `demo.meeting.line.0` to `.7`.
const DEMO_LINES: usize = 8;
/// The turns that end with the agreement marker, which the state machine reads (never translated).
const DEMO_AGREE: std::ops::RangeInclusive<usize> = 4..=6;

impl Engine {
    /// Starts the simulated meeting of the `meeting` scenario: three demo sessions, already in the room.
    pub(crate) fn meeting_demo_start(
        &mut self,
        room: &str,
        sessions: Vec<(String, String)>,
        now: u64,
    ) {
        // Never on top of a real meeting: its sessions would no longer be driven by anyone.
        if self.meet.run.as_ref().is_some_and(Orch::running) {
            return;
        }
        self.meeting_forget();
        let mut run = Orch::new(
            format!("mtg_demo{}", random_hex(6)),
            demo_text("demo.meeting.topic", self.demo_locale()),
            None,
            room.to_string(),
            sessions,
            12,
            now,
        );
        let busy = vec![false; run.sessions().len()];
        let first = run.start(&busy);
        if let Step::Send { session, .. } = &first {
            self.demo_set_state(session, SessionState::Working, now);
        }
        self.meet.run = Some(run);
        self.demo_meeting_relay(&first);
        let speed = self.demo.as_ref().map_or(1.0, |d| d.run.speed);
        let step_ms = if speed > 0.0 {
            ((DEMO_STEP_MS as f64 / speed) as u64).max(30)
        } else {
            u64::MAX / 4
        };
        self.meet.demo = Some(DemoScript {
            next_at: now + step_ms,
            k: 0,
            step_ms,
        });
        self.meeting_emit(true);
    }

    pub fn meeting_demo_wake(&self) -> Option<u64> {
        self.meet
            .demo
            .as_ref()
            .filter(|_| self.meet.run.as_ref().is_some_and(Orch::running))
            .map(|d| d.next_at)
    }

    /// Makes the awaited agent speak: its pre-written answer goes through the real state machine.
    pub(crate) fn meeting_demo_tick(&mut self, now: u64) {
        let Some(script) = self.meet.demo.as_mut() else {
            return;
        };
        if now < script.next_at {
            return;
        }
        script.next_at = now + script.step_ms;
        let turn = script.k.min(DEMO_LINES - 1);
        script.k += 1;
        let mut line = demo_text(&format!("demo.meeting.line.{turn}"), self.demo_locale());
        if DEMO_AGREE.contains(&turn) {
            line.push_str("\n[AGREE]");
        }
        let Some(run) = self.meet.run.as_mut().filter(|r| r.running()) else {
            return;
        };
        let Some(speaker) = run.speaker_id() else {
            return;
        };
        let busy = vec![false; run.sessions().len()];
        let step = run.on_result(&speaker, &line, Outcome::Ok, &busy, now);
        self.demo_screen_line(&speaker, &line, false);
        self.demo_meeting_relay(&step);
        self.demo_set_state(&speaker, SessionState::Idle, now);
        match &step {
            Step::Send { session, .. } => {
                let target = session.clone();
                self.demo_set_state(&target, SessionState::Working, now);
            }
            Step::Finished => {
                let all: Vec<String> = self
                    .meet
                    .run
                    .as_ref()
                    .map(|r| r.sessions().to_vec())
                    .unwrap_or_default();
                for sid in all {
                    self.demo_set_state(&sid, SessionState::Done, now);
                }
            }
            Step::Nothing => {}
        }
        self.meeting_emit(false);
    }
}
