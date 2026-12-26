//! Sending a message to a hosted CLI: the queue, the idle check, one bracketed paste and one Enter, then the evidence that
//! confirms the delivery (the hook, the transcript, a Codex rollout). An unconfirmed message is reported, never sent again.
use super::rollout::{find_rollout, rollout_has_user_text};
use super::{
    norm, Inflight, Phase, Queued, SentText, Start, CODEX_START_MS, DIALOG_GONE_MS,
    ROLLOUT_SLACK_MS, THREAD_LOOK_MS,
};
use crate::engine::Engine;
use crate::requests::{bad_request, ReqError, Res};
use crate::util::now_ms;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::termio::paste_message;
use shelltown_core::vtscreen::Prompt;
use std::path::Path;

/// Messages waiting for an idle prompt, per session.
const QUEUE_MAX: usize = 20;
/// The screen must not have changed for this long before it counts as at rest.
const SETTLE_MS: u64 = 250;
/// Between the paste and the Enter (the CLI shows the text, a long paste shows a placeholder).
const ENTER_DELAY_MS: u64 = 220;
/// Like `CONFIRM_MS`, for a command the CLI runs itself (`/model`): it leaves no user line, the prompt emptying is the evidence.
const COMMAND_CONFIRM_MS: u64 = 3_000;
/// A queued message nobody could deliver in this long is given up, with a notice.
const QUEUE_GIVE_UP_MS: u64 = 30 * 60_000;
/// Sent texts remembered to attribute the transcript line to Shelltown.
const SENT_KEEP_MS: u64 = 10 * 60_000;
/// How often the engine comes back while a hosted CLI has something under way (a queue, a message, a redraw).
const TICK_MS: u64 = 100;
/// How long the observer leaves a new thread to the hosted Codex waiting for it (`hosted_codex_thread` looks every second).
const AWAIT_THREAD_MS: u64 = 10_000;

impl Engine {
    /// `session.send` on a hosted session that is running: queue the text, paste it when the CLI is at an empty prompt.
    pub(crate) fn hosted_send(
        &mut self,
        sid: &str,
        key: &str,
        text: &str,
    ) -> Res<SessionSendResult> {
        self.hosted_send_with(sid, key, text, None)
    }

    /// `hosted_send` with the text the CLI will record when it is not the pasted one (images attached, see `hosted_stage_images`).
    pub(crate) fn hosted_send_with(
        &mut self,
        sid: &str,
        key: &str,
        text: &str,
        shown: Option<String>,
    ) -> Res<SessionSendResult> {
        let now = now_ms();
        let ended = || {
            ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.reply.ended")),
            )
        };
        // Every check comes before the record: an early refusal must not leave a Queued record that later reads as a failed send.
        let h = self.hosted.procs.get(sid).ok_or_else(ended)?;
        if let Some(done) = h.keys.get(key) {
            let waiting = h.queue.iter().any(|q| q.key == key);
            return Ok(SessionSendResult {
                message_id: done.clone(),
                delivery: if waiting {
                    Delivery::Queued
                } else {
                    Delivery::Unconfirmed
                },
                warnings: Vec::new(),
            });
        }
        if h.queue.len() >= QUEUE_MAX {
            return Err(ReqError::new(ErrorCode::RateLimited));
        }
        if paste_message(text).is_none() {
            return Err(bad_request());
        }
        let record =
            self.pending_prepare(sid, key, shown.as_deref().unwrap_or(text), Vec::new())?;
        let h = self.hosted.procs.get_mut(sid).ok_or_else(ended)?;
        let message_id = record.id;
        h.keys.insert(key.to_string(), message_id.clone());
        h.queue.push_back(Queued {
            key: key.to_string(),
            text: text.to_string(),
            shown,
            at: now,
        });
        self.hosted_pump(sid, now);
        let waiting = self
            .hosted
            .procs
            .get(sid)
            .is_some_and(|h| h.queue.iter().any(|q| q.key == key));
        Ok(SessionSendResult {
            message_id,
            delivery: if waiting {
                Delivery::Queued
            } else {
                Delivery::Unconfirmed
            },
            warnings: Vec::new(),
        })
    }

    pub(crate) fn hosted_forget_failed(&mut self, sid: &str, key: &str) {
        if let Some(h) = self.hosted.procs.get_mut(sid) {
            h.keys.remove(key);
        }
    }

    /// A message discarded from the outbox leaves the queue: it is never pasted. One already pasted cannot be taken back.
    pub(crate) fn hosted_discard(&mut self, sid: &str, key: &str) {
        let in_flight = self.hosted.procs.get_mut(sid).is_some_and(|h| {
            h.queue.retain(|q| q.key != key);
            h.inflight.as_ref().is_some_and(|i| i.q.key == key)
        });
        if !in_flight {
            self.hosted_forget_failed(sid, key);
        }
    }

    /// Texts waiting in the CLI's queue for an empty prompt: the person's sends, and a first or resume prompt.
    pub(crate) fn hosted_queue_len(&self, sid: &str) -> usize {
        self.hosted.procs.get(sid).map_or(0, |h| h.queue.len())
    }

    pub(crate) fn hosted_key_pending(&self, sid: &str, key: &str) -> bool {
        self.hosted.procs.get(sid).is_some_and(|h| {
            h.queue.iter().any(|q| q.key == key)
                || h.inflight.as_ref().is_some_and(|i| i.q.key == key)
        })
    }

    /// Is the CLI ready for a paste? Every check must be positive.
    pub(crate) fn hosted_idle(&self, sid: &str, now: u64) -> bool {
        let Some(h) = self.hosted.procs.get(sid) else {
            return false;
        };
        if h.inflight.is_some() || h.prompt != Prompt::Idle || !h.screen.bracketed_paste() {
            return false;
        }
        if now.saturating_sub(h.changed_at) < SETTLE_MS {
            return false;
        }
        let Some(entry) = self.sessions.get(sid) else {
            return false;
        };
        if entry.session.waiting.is_some() {
            return false;
        }
        if let (Some(dec), Some(uuid)) = (&self.decisions, &entry.provider_id) {
            if dec.has_open_request(uuid) {
                return false;
            }
        }
        // The hooks and the transcript, for Claude Code: busy means a turn or a tool is open. No evidence at all is not
        // "busy": the screen is the positive proof there.
        !matches!(
            entry.session.state,
            SessionState::Working
                | SessionState::Tool
                | SessionState::WaitingPermission
                | SessionState::WaitingAnswer
                | SessionState::Stopped
        )
    }

    /// Advances the queue and the message being written.
    pub(super) fn hosted_pump(&mut self, sid: &str, now: u64) {
        // Stepping aside for another application: nothing more is written, the CLI ends as soon as its prompt is empty again.
        if self
            .hosted
            .procs
            .get(sid)
            .is_some_and(|h| h.yield_requested && !h.stop_requested)
        {
            if self.hosted_idle(sid, now) {
                if let Some(h) = self.hosted.procs.get_mut(sid) {
                    h.stop_requested = true;
                    h.handle.terminate();
                }
            }
            return;
        }
        // 1. A message pasted: the Enter, then the evidence.
        let mut finished = None;
        if let Some(h) = self.hosted.procs.get_mut(sid) {
            if let Some(inf) = &mut h.inflight {
                match inf.phase {
                    Phase::Pasted(at) => {
                        // Never an Enter into a dialog that opened meanwhile, nor on an empty box: the paste did not land.
                        let shown =
                            matches!(h.prompt, Prompt::Typing | Prompt::Busy | Prompt::Unknown);
                        if now.saturating_sub(at) >= 1_500 && !shown {
                            // The bytes are written all the same: a slow CLI may show them later, and an Enter of the
                            // person's would submit them. "May already be delivered", as below; the keystrokes held back
                            // for after this paste are dropped, never written after a paste that was given up.
                            finished = Some(false);
                            h.deferred_input.clear();
                        } else if now.saturating_sub(at) >= ENTER_DELAY_MS && shown {
                            h.handle.write(b"\r".to_vec());
                            inf.phase = Phase::Entered(now);
                            // The person's keystrokes held back during the paste.
                            let held = std::mem::take(&mut h.deferred_input);
                            h.handle.write(held);
                        }
                    }
                    Phase::Entered(at) => {
                        let confirmed = h.sent.iter().any(|s| s.at == inf.sent_at && s.confirmed);
                        let window = if inf.command {
                            COMMAND_CONFIRM_MS
                        } else {
                            self.o.hosted_confirm_ms
                        };
                        // A command the CLI runs itself leaves no user line: the box emptying is the evidence.
                        let command_done = inf.command
                            && now.saturating_sub(at) >= 800
                            && !matches!(h.prompt, Prompt::Typing);
                        if confirmed || command_done {
                            finished = Some(true);
                        } else if now.saturating_sub(at) >= window {
                            finished = Some(false);
                        }
                    }
                }
            }
        }
        match finished {
            Some(true) => {
                if let Some(h) = self.hosted.procs.get_mut(sid) {
                    if let Some(inf) = h.inflight.take() {
                        let key = inf.q.key;
                        self.pending_finish(sid, &key, Delivery::Started);
                    }
                }
            }
            Some(false) => {
                // Not confirmed: never press Enter again. The text may still be in the box, or the CLI may be slow.
                // It stays in the outbox, failed and "may already be delivered".
                if let Some(h) = self.hosted.procs.get_mut(sid) {
                    if let Some(inf) = h.inflight.take() {
                        let key = inf.q.key;
                        self.pending_finish(sid, &key, Delivery::Failed);
                    }
                }
            }
            None => {}
        }
        // 2. The next message, only at a positive idle check.
        let give_up: Vec<String> = self
            .hosted
            .procs
            .get(sid)
            .map(|h| {
                h.queue
                    .iter()
                    .filter(|q| now.saturating_sub(q.at) > QUEUE_GIVE_UP_MS)
                    .map(|q| q.key.clone())
                    .collect()
            })
            .unwrap_or_default();
        if !give_up.is_empty() {
            if let Some(h) = self.hosted.procs.get_mut(sid) {
                h.queue
                    .retain(|q| now.saturating_sub(q.at) <= QUEUE_GIVE_UP_MS);
            }
            for key in give_up {
                self.pending_finish(sid, &key, Delivery::Failed);
            }
        }
        if self
            .hosted
            .procs
            .get(sid)
            .is_some_and(|h| !h.queue.is_empty())
            && self.hosted_idle(sid, now)
        {
            let key = self
                .hosted
                .procs
                .get(sid)
                .and_then(|h| h.queue.front())
                .map(|q| q.key.clone());
            if key
                .as_deref()
                .is_some_and(|key| !self.pending_writing(sid, key))
            {
                return;
            }
            if let Some(h) = self.hosted.procs.get_mut(sid) {
                if let Some(q) = h.queue.pop_front() {
                    if let Some(bytes) = paste_message(&q.text) {
                        let command =
                            matches!(q.text.trim_start().chars().next(), Some('/' | '!' | '#'));
                        h.sent.retain(|s| now.saturating_sub(s.at) < SENT_KEEP_MS);
                        h.sent.push(SentText {
                            norm: norm(q.shown.as_deref().unwrap_or(&q.text)),
                            at: now,
                            confirmed: false,
                            attributed: false,
                        });
                        h.handle.write(bytes);
                        h.inflight = Some(Inflight {
                            sent_at: now,
                            q,
                            phase: Phase::Pasted(now),
                            command,
                        });
                    }
                }
            }
        }
    }

    pub(crate) fn hosted_next_wake(&self) -> Option<u64> {
        if !self.terminal.snapshots.is_empty() {
            return Some(now_ms());
        }
        let hosted = self.hosted.procs.values().any(|h| {
            !h.queue.is_empty()
                || h.inflight.is_some()
                || h.rollout_wanted()
                || h.redraw.is_some()
                || matches!(h.start, Start::Early(_))
                || h.dialog_gone_at.is_some()
        });
        (hosted || self.shells_redrawing()).then(|| now_ms() + TICK_MS)
    }

    pub(crate) fn hosted_tick(&mut self, now: u64) {
        self.terminal_send_snapshots();
        for h in self.hosted.procs.values_mut() {
            h.redraw_settle(now);
        }
        self.shells_settle(now);
        // The screen read again without output: an early prompt whose sign never came (a narrow window, another footer) counts
        // after `CODEX_START_MS`, and a dialog that stayed gone `DIALOG_GONE_MS` leaves.
        let due: Vec<String> = self
            .hosted
            .procs
            .iter_mut()
            .filter_map(|(sid, h)| {
                let early =
                    matches!(h.start, Start::Early(at) if now.saturating_sub(at) >= CODEX_START_MS);
                if early {
                    h.start = Start::Done;
                }
                let gone = h
                    .dialog_gone_at
                    .is_some_and(|at| now.saturating_sub(at) >= DIALOG_GONE_MS);
                (early || gone).then(|| sid.clone())
            })
            .collect();
        for sid in due {
            self.hosted_after_screen(&sid, now);
        }
        let ids: Vec<String> = self
            .hosted
            .procs
            .iter()
            .filter(|(_, h)| {
                !h.queue.is_empty()
                    || h.inflight.is_some()
                    || h.rollout_wanted()
                    || (h.yield_requested && !h.stop_requested)
            })
            .map(|(s, _)| s.clone())
            .collect();
        for sid in ids {
            self.hosted_codex_thread(&sid, now);
            self.hosted_codex_evidence(&sid);
            self.hosted_pump(&sid, now);
        }
    }

    /// After a sleep of `gap` ms: a CLI that ended meanwhile is let go, and the clocks of the queue and of the message being
    /// written skip the sleep (nothing expires because the clock jumped). The screen must settle again before a paste.
    pub(crate) fn hosted_wake(&mut self, gap: u64, now: u64) {
        let gone: Vec<_> = self
            .hosted
            .procs
            .iter()
            .filter(|(_, h)| !crate::util::process_exists(h.handle.pid))
            .map(|(sid, h)| (sid.clone(), h.generation))
            .collect();
        for (sid, generation) in gone {
            self.hosted_exit(&sid, generation, None, None);
        }
        for h in self.hosted.procs.values_mut() {
            for q in &mut h.queue {
                q.at = q.at.saturating_add(gap);
            }
            if let Some(inf) = &mut h.inflight {
                match &mut inf.phase {
                    Phase::Pasted(at) | Phase::Entered(at) => *at = at.saturating_add(gap),
                }
            }
            // Keep the last observed screen; demand a fresh settle period before pasting.
            h.prompt_at = now;
            h.changed_at = now;
            h.next_thread_look = now;
            let (rows, cols) = h.screen.size();
            h.handle.resize(rows as u16, cols as u16);
        }
    }

    // --- Evidence -------------------------------------------------------------------------------------------------

    /// A user message was seen: the `UserPromptSubmit` hook, a transcript line or a rollout event. If it is what Shelltown
    /// pasted, the delivery is confirmed. True if it was Shelltown's own text.
    pub(crate) fn hosted_user_text_seen(&mut self, sid: &str, text: &str, at: Option<u64>) -> bool {
        self.pending_evidence(sid, text, at);
        let Some(h) = self.hosted.procs.get_mut(sid) else {
            return false;
        };
        let n = norm(text);
        // A transcript line (`at` is its time) is attributed once, even when the hook already confirmed the delivery; the hook and the
        // rollout (`at` is none) only confirm.
        for s in &mut h.sent {
            let open = if at.is_some() {
                !s.attributed
            } else {
                !s.confirmed
            };
            if open && s.norm == n && at.is_none_or(|a| a + 3_000 >= s.at) {
                s.confirmed = true;
                if at.is_some() {
                    s.attributed = true;
                }
                return true;
            }
        }
        false
    }

    /// A Codex Shelltown launched in `cwd` still waits for its thread, and a thread started there at `started` (ms) can be its own:
    /// the observer then leaves it to `hosted_codex_thread`, which binds it to the hosted session. Same tests as `find_rollout`
    /// (the folder as Codex wrote it, started since the launch). Only a new session that has no thread yet waits, and only for a
    /// thread the observer first saw (`seen_at`) in the last few seconds: if the bind does not happen by then, the observer shows the
    /// thread as usual. Not counted from `started`: Codex writes the thread's file at its first message, which may come long after
    /// the launch its start records (issue 123).
    pub(crate) fn hosted_codex_awaits(
        &self,
        cwd: Option<&str>,
        started: Option<u64>,
        seen_at: u64,
    ) -> bool {
        let (Some(cwd), Some(started)) = (cwd, started) else {
            return false;
        };
        if now_ms().saturating_sub(seen_at) > AWAIT_THREAD_MS {
            return false;
        }
        self.hosted.procs.iter().any(|(sid, h)| {
            h.rollout_wanted()
                && super::rollout::same_folder(&h.cwd, Path::new(cwd))
                && started + ROLLOUT_SLACK_MS >= h.launched_at
                && self
                    .sessions
                    .get(sid)
                    .is_some_and(|e| e.session.provider.session_id.is_none())
        })
    }

    /// Codex: the rollout of the thread, to see the user message and to give the session its thread identifier.
    fn hosted_codex_thread(&mut self, sid: &str, now: u64) {
        let Some(h) = self.hosted.procs.get_mut(sid) else {
            return;
        };
        if !h.rollout_wanted() || now < h.next_thread_look {
            return;
        }
        h.next_thread_look = now + THREAD_LOOK_MS;
        let (cwd, since) = (h.cwd.clone(), h.launched_at);
        let root = Path::new(&self.o.home).join(".codex").join("sessions");
        let known: Vec<String> = self.local.by_provider.keys().cloned().collect();
        let Some((path, thread)) = find_rollout(&root, &cwd, since, &known) else {
            return;
        };
        if let Some(h) = self.hosted.procs.get_mut(sid) {
            h.rollout = Some(path);
        }
        self.codex_bind_thread_pub(sid, &thread);
    }

    /// Codex: the user line of the message just entered, found in the rollout, is its evidence.
    fn hosted_codex_evidence(&mut self, sid: &str) {
        let Some(h) = self.hosted.procs.get(sid) else {
            return;
        };
        let (Some(path), Some(inf)) = (h.rollout.clone(), h.inflight.as_ref()) else {
            return;
        };
        if !matches!(inf.phase, Phase::Entered(_)) {
            return;
        }
        let target = norm(inf.q.shown.as_deref().unwrap_or(&inf.q.text));
        if rollout_has_user_text(&path, &target) {
            self.hosted_user_text_seen(sid, &inf.q.text.clone(), None);
        }
    }
}

#[cfg(all(test, feature = "test-tools"))]
mod tests {
    use super::*;
    use shelltown_core::vtscreen::Cli;

    #[test]
    fn a_queued_message_does_not_expire_because_sleep_jumped_the_clock() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let options = crate::args::Options::parse(
            ["--client-fd", "3", "--count-only", "--no-local"]
                .into_iter()
                .map(str::to_string),
        )
        .unwrap();
        let mut e = Engine::new(options).unwrap();
        e.spawn_hosted(
            "ses_wake",
            Cli::Claude,
            Path::new("/bin/cat"),
            &[],
            vec![("PATH".into(), "/usr/bin:/bin".into())],
            Path::new("/tmp"),
            false,
        )
        .unwrap();
        e.hosted_send("ses_wake", "wake-message", "Retain over sleep")
            .unwrap();
        let now = now_ms();
        let gap = 8 * 60 * 60 * 1000;
        e.hosted
            .procs
            .get_mut("ses_wake")
            .unwrap()
            .queue
            .front_mut()
            .unwrap()
            .at = now - gap - 10;
        e.sleep_at = Some(now - gap);
        e.power_wake(now);
        e.hosted_pump("ses_wake", now);
        assert_eq!(e.hosted.procs["ses_wake"].queue.len(), 1);
        assert_eq!(
            e.pending_get("ses_wake", "wake-message").unwrap().delivery,
            Delivery::Queued
        );
        e.shutdown_hosted();
    }

    /// A hosted Codex session `ses_codex` whose CLI is `cat`: its screen is fed by hand (`show`).
    fn codex_session(e: &mut Engine, now: u64) {
        let session = e.base_session(
            "ses_codex",
            "019a0000-0000-7000-8000-000000000147",
            shelltown_core::sessionfile::EntryKind::Unknown,
            None,
            None,
            now,
            now,
        );
        e.sessions.insert(
            "ses_codex".into(),
            crate::engine::SessionEntry {
                session,
                facts: shelltown_core::derive::Facts::new(),
                last_sent: serde_json::Map::new(),
                provider_id: None,
                title_is_custom: false,
                demo: false,
                dirty: false,
                cwd: None,
                todos: vec![],
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: true,
                ended_with_app: false,
            },
        );
        e.spawn_hosted(
            "ses_codex",
            Cli::Codex,
            Path::new("/bin/cat"),
            &[],
            vec![("PATH".into(), "/usr/bin:/bin".into())],
            Path::new("/tmp"),
            false,
        )
        .unwrap();
    }

    /// The screen of `ses_codex` cleared and drawn as `screen`, read at `at`.
    fn show(e: &mut Engine, screen: &str, at: u64) {
        let h = e.hosted.procs.get_mut("ses_codex").unwrap();
        h.screen.feed(b"\x1b[?2004h\x1b[2J\x1b[H");
        h.screen.feed(screen.replace('\n', "\r\n").as_bytes());
        e.hosted_after_screen("ses_codex", at);
    }

    #[test]
    fn a_new_codex_reads_as_starting_until_its_footer_is_whole() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let mut e = Engine::new(crate::args::Options::for_unit_tests()).unwrap();
        let now = now_ms();
        codex_session(&mut e, now);
        let prompt = |e: &Engine| e.hosted.procs["ses_codex"].prompt;
        // codex-cli 0.167.1 while it reads its configuration (issue 147): the prompt, a bare footer. It reads as start-up.
        let loading = "› Ask Codex to do anything\n\n  ? for shortcuts";
        show(&mut e, loading, now);
        assert_eq!(prompt(&e), Prompt::Unknown);
        assert!(!e.hosted_idle("ses_codex", now + 1_000));
        // The folder-access dialog in its place, then answered: the wait starts again from the prompt.
        show(
            &mut e,
            "  Folder access\n\n› 1. Open restricted\n  2. Back to Agent Command Center\n\n  enter continue · esc back",
            now + 600,
        );
        assert_eq!(prompt(&e), Prompt::Dialog);
        show(&mut e, loading, now + 10_000);
        // Gone, the dialog stays the reading a moment (`DIALOG_GONE_MS`), then leaves with no output.
        assert_eq!(prompt(&e), Prompt::Dialog);
        e.hosted_tick(now + 10_000 + DIALOG_GONE_MS);
        assert_eq!(prompt(&e), Prompt::Unknown);
        // The engine wakes for that release even with nothing queued.
        assert!(e.hosted_next_wake().is_some());
        // Without the sign, the early prompt counts after `CODEX_START_MS`.
        e.hosted_tick(now + 10_000 + CODEX_START_MS);
        assert_eq!(prompt(&e), Prompt::Idle);
        assert!(e.hosted_idle("ses_codex", now + 10_000 + CODEX_START_MS));
        // With it, at once.
        e.hosted.procs.get_mut("ses_codex").unwrap().start = Start::Waiting;
        show(&mut e, loading, now + 20_000);
        assert_eq!(prompt(&e), Prompt::Unknown);
        show(
            &mut e,
            "› Ask Codex to do anything\n\n  gpt-5.5 low · /tmp\n  ← for agents · ? for shortcuts",
            now + 20_300,
        );
        assert_eq!(prompt(&e), Prompt::Idle);
        assert!(e.hosted_idle("ses_codex", now + 20_300));
        e.shutdown_hosted();
    }

    /// Issue 151: a CLI redraws its screen in pieces, and its dialog reads as gone for a moment. Its session keeps waiting through
    /// such a redraw (no second "needs you", the notch's request stays open); once the dialog is answered, it leaves after
    /// `DIALOG_GONE_MS`, though the CLI keeps writing.
    #[test]
    fn a_dialog_redrawn_in_pieces_keeps_its_session_waiting_until_it_has_stayed_gone() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let mut e = Engine::new(crate::args::Options::for_unit_tests()).unwrap();
        let now = now_ms();
        codex_session(&mut e, now);
        e.hosted.procs.get_mut("ses_codex").unwrap().start = Start::Done;
        let prompt = |e: &Engine| e.hosted.procs["ses_codex"].prompt;
        let state = |e: &Engine| {
            let s = &e.sessions["ses_codex"].session;
            (s.state, s.state_since)
        };
        let dialog = "  Would you like to run the following command?\n  $ touch x\n› 1. Yes, proceed (y)\n  2. No (esc)\n  Press enter to confirm or esc to cancel";
        let working =
            "Working (1s • esc to interrupt)\n› Ask Codex to do anything\n  gpt-5.5 low · /tmp";
        show(&mut e, dialog, now);
        assert_eq!(prompt(&e), Prompt::Dialog);
        let asked = state(&e);
        assert_eq!(asked.0, SessionState::WaitingPermission);
        // A redraw: the screen cleared, then the dialog again.
        show(&mut e, "", now + 100);
        show(&mut e, dialog, now + 150);
        assert_eq!(prompt(&e), Prompt::Dialog);
        assert_eq!(state(&e), asked, "never stopped waiting");
        // Answered: the turn goes on, its working line animated.
        show(&mut e, working, now + 1_000);
        show(&mut e, working, now + 1_000 + DIALOG_GONE_MS - 100);
        e.hosted_tick(now + 1_000 + DIALOG_GONE_MS - 1);
        assert_eq!(prompt(&e), Prompt::Dialog);
        assert_eq!(state(&e), asked);
        assert!(
            e.hosted_next_wake().is_some(),
            "the release needs no output"
        );
        e.hosted_tick(now + 1_000 + DIALOG_GONE_MS);
        assert_eq!(prompt(&e), Prompt::Busy);
        assert_ne!(state(&e).0, SessionState::WaitingPermission);
        e.shutdown_hosted();
    }
}
