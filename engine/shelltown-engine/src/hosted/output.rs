//! What a hosted CLI writes: the screen model reads it (and answers the CLI's start-up queries), the views receive it cleaned.
//! And the CLI's end: its session is told, its views are closed.
use super::{prompt_info, Start, CODEX_QUIET_MS, DIALOG_GONE_MS};
use crate::conn::ConnId;
use crate::engine::{Audience, Engine};
use crate::pty::PtyEvent;
use crate::util::{log, now_ms};
use shelltown_core::protocol::*;
use shelltown_core::vtscreen::{Cli, Prompt};

/// A CLI that ends in error this soon after its launch never really started: its last words become a notice.
const EARLY_EXIT_MS: u64 = 8_000;

impl Engine {
    /// An event of a hosted CLI's pseudo-terminal: output, or the process's end. One of an earlier process (another
    /// `generation`) is ignored.
    pub(crate) fn on_pty(&mut self, sid: &str, generation: u64, event: PtyEvent) {
        match event {
            PtyEvent::Data(bytes) => {
                let Some(h) = self.hosted.procs.get_mut(sid) else {
                    return;
                };
                if h.generation != generation {
                    return;
                }
                h.handle.consumed(bytes.len());
                if let Some(r) = h.redraw.as_mut() {
                    r.output = true;
                }
                h.screen.feed(&bytes);
                let replies = h.screen.take_replies();
                if !replies.is_empty() {
                    h.handle.write(replies);
                }
                let clean = h.sanitizer.feed(&bytes);
                h.ring.push(&clean);
                let now = now_ms();
                h.changed_at = now;
                if !clean.is_empty() {
                    self.terminal_send_output(sid, &clean);
                }
                self.hosted_after_screen(sid, now);
            }
            PtyEvent::Exit { code, signal } => self.hosted_exit(sid, generation, code, signal),
        }
    }

    /// Output of a terminal (a hosted CLI's, a dock shell's) to the views open on it, except those still waiting for their first frame.
    pub(crate) fn terminal_send_output(&mut self, sid: &str, bytes: &[u8]) {
        let subs: Vec<String> = self
            .terminal
            .subs
            .iter()
            .filter(|(id, s)| s.session == sid && !self.terminal.snapshots.contains(id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in subs {
            self.send_screen_frame(&id, bytes);
        }
    }

    pub(super) fn send_screen_frame(&mut self, sub: &str, bytes: &[u8]) {
        let Some(conn_id) = self.terminal.subs.get(sub).map(|r| r.conn) else {
            return;
        };
        // A hidden or stalled connection receives nothing: the view is told when it is back (`stale`), not before.
        if self
            .conns
            .get(&conn_id)
            .is_some_and(|c| c.hidden || c.stalled)
        {
            if let Some(row) = self.terminal.subs.get_mut(sub) {
                row.missed = true;
            }
            return;
        }
        let Some(row) = self.terminal.subs.get_mut(sub) else {
            return;
        };
        row.n += 1;
        let conn = row.conn;
        let frame = TerminalFrameStream {
            subscription_id: sub.to_string(),
            n: row.n,
            kind: TerminalFrameStreamKind::Screen,
            encoding: Some(TerminalFrameStreamEncoding::Base64),
            data: Some(crate::util::base64_encode(bytes)),
            notice: None,
        };
        self.send_stream_firm("terminal.frame", Audience::Only(conn), &frame);
    }

    /// The screen changed: its reading, and what depends on it.
    pub(super) fn hosted_after_screen(&mut self, sid: &str, now: u64) {
        let Some(h) = self.hosted.procs.get_mut(sid) else {
            return;
        };
        let mut prompt = h.screen.classify(h.cli);
        if h.start != Start::Done {
            if h.screen.started(h.cli, prompt) {
                h.start = Start::Done;
            } else if matches!(prompt, Prompt::Idle | Prompt::Typing) {
                if h.start == Start::Waiting {
                    h.start = Start::Early(now);
                }
                prompt = Prompt::Unknown;
            } else {
                h.start = Start::Waiting;
            }
        }
        // A dialog stays the reading until it has stayed gone `DIALOG_GONE_MS`; `hosted_tick` reads the screen again then, output
        // or not. One that comes back meanwhile was a redraw: the session never stopped waiting.
        let held = h.prompt == Prompt::Dialog && prompt != Prompt::Dialog && {
            let since = *h.dialog_gone_at.get_or_insert(now);
            now.saturating_sub(since) < DIALOG_GONE_MS
        };
        if held {
            prompt = Prompt::Dialog;
        } else {
            h.dialog_gone_at = None;
        }
        // Claude Code's footer says its mode as soon as the person switches it (issue 122): the status line follows at once.
        let mode = (h.cli == Cli::Claude)
            .then(|| h.screen.claude_mode())
            .flatten()
            .and_then(|m| {
                serde_json::from_value::<PermissionMode>(serde_json::Value::String(m.into())).ok()
            });
        let mut changed = false;
        if prompt != h.prompt {
            h.prompt = prompt;
            h.prompt_at = now;
            if let Some(e) = self.sessions.get_mut(sid) {
                e.session.terminal.screen = Some(Some(prompt_info(prompt)));
            }
            changed = true;
        }
        if let (Some(mode), Some(e)) = (mode, self.sessions.get_mut(sid)) {
            if e.session.permission_mode != Some(mode) {
                e.session.permission_mode = Some(mode);
                changed = true;
            }
        }
        if changed {
            self.refresh_session(sid);
        }
    }

    /// The CLI's process ended: the session learns it (ended at rest, or lost in the middle of a turn), the views are closed and
    /// the images attached in its terminal let go.
    pub(super) fn hosted_exit(
        &mut self,
        sid: &str,
        generation: u64,
        code: Option<i32>,
        signal: Option<i32>,
    ) {
        if self
            .hosted
            .procs
            .get(sid)
            .is_none_or(|h| h.generation != generation)
        {
            return;
        }
        let Some(h) = self.hosted.procs.remove(sid) else {
            return;
        };
        self.statusline_ended(sid);
        let now = now_ms();
        let uuid = self.sessions.get(sid).and_then(|e| e.provider_id.clone());
        if let (Cli::Codex, Some(thread)) = (h.cli, &uuid) {
            // Only the last CODEX_QUIET_MS matter: older ends are forgotten.
            self.hosted
                .codex_ended
                .retain(|_, at| now.saturating_sub(*at) < CODEX_QUIET_MS);
            self.hosted.codex_ended.insert(thread.clone(), now);
        }
        if let (Some(dec), Some(uuid)) = (&self.decisions, &uuid) {
            dec.session_ended(uuid);
            dec.mark_hosted(uuid, false);
        }
        // The images attached in this terminal are not needed any more (the transcript keeps them).
        if !self.o.count_only {
            let _ = std::fs::remove_dir_all(self.o.data_dir.join("hosted").join(sid));
        }
        let clean = code == Some(0) || h.stop_requested || signal == Some(libc::SIGTERM);
        let timing = self.timing();
        if let Some(entry) = self.sessions.get_mut(sid) {
            entry.driver_alive = false;
            entry.session.waiting = None;
            // The terminal is where the conversation lives: a CLI that left while at rest has ended, whatever its exit code.
            // One that left in the middle of a turn is "lost", one in error keeps its error.
            let at_rest = matches!(
                entry.facts.derive(now, &timing).state,
                SessionState::Idle | SessionState::Break | SessionState::Done
            );
            entry.facts.apply(
                &shelltown_core::derive::Signal::ProcessGone {
                    clean_exit: clean || at_rest,
                },
                now,
            );
        }
        if !clean {
            log("hosted.exit", &format!("code {code:?} signal {signal:?}"));
        }
        // A CLI that ended in error right after its launch (a wrong install, an option it refuses, an account problem): the
        // conversation says so, with its exit code, rather than a bare "Stopped". Its reason is on its own screen, in the
        // terminal: the screen's text is never copied into the notice (it often names absolute paths, which no client gets).
        if let Some(code) = code.filter(|c| *c != 0 && !h.stop_requested) {
            if now.saturating_sub(h.launched_at) < EARLY_EXIT_MS {
                let cli = match h.cli {
                    Cli::Claude => "Claude Code",
                    Cli::Codex => "Codex",
                };
                self.add_notice(
                    sid,
                    shelltown_core::label::Label::with_params(
                        "notice.cli_exited_early",
                        &[("cli", cli.into()), ("code", code.to_string().into())],
                    ),
                    None,
                );
            }
        }
        // The orchestrators first: "its session ended" says more than "its message was not delivered".
        self.meeting_on_exit(sid);
        self.pending_session_ended(sid);
        let _ = self.store.child_delete(h.handle.pid);
        // The views are told, then closed.
        self.terminal_close_views(sid, "term.hosted_ended");
        self.mark_terminal_hosted(sid, false);
        self.refresh_session(sid);
        self.flush_all();
    }

    /// A view that was hidden comes back: if output went by while it was away, it must draw the screen again (`stale`).
    pub(crate) fn terminal_views_back(&mut self, conn: ConnId) {
        let mut stale = Vec::new();
        for (id, s) in &mut self.terminal.subs {
            if s.conn == conn && std::mem::take(&mut s.missed) {
                stale.push(id.clone());
            }
        }
        for sub in stale {
            let Some(row) = self.terminal.subs.get_mut(&sub) else {
                continue;
            };
            row.n += 1;
            let frame = TerminalFrameStream {
                subscription_id: sub.clone(),
                n: row.n,
                kind: TerminalFrameStreamKind::Stale,
                encoding: None,
                data: None,
                notice: None,
            };
            self.send_stream_firm("terminal.frame", Audience::Only(conn), &frame);
        }
    }
}
