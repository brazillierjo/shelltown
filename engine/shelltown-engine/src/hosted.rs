//! Hosted sessions (decision 0030): the provider's own interactive CLI (`claude`, `codex`) in a pseudo-terminal owned by the
//! engine. That terminal is the conversation: Shelltown renders no chat of its own.
//!
//! What the engine does here, and the bounds it keeps:
//! - **One private writer.** Only this module writes to the pseudo-terminal (`pty.rs`): messages through `send`, keystrokes of
//!   the person through `input`, and the answers the screen model gives to a CLI's start-up queries.
//! - **A message is one bracketed paste and one Enter**, written only at a positive idle check: the screen shows an empty input
//!   box, nothing is running, no dialog is open, the CLI turned bracketed paste on, no permission request of the session is open
//!   and (Claude Code) the session is not busy by the hooks and the transcript. A message sent while the CLI is busy waits in a
//!   queue on Shelltown's side. Delivery is confirmed by **evidence** (the `UserPromptSubmit` hook or the user line in the
//!   transcript or rollout), never by pressing Enter again: an unconfirmed message is reported, not retried.
//! - **Keystrokes of the person** pass `termio::filter_input`; output for the page passes `termio::StreamSanitizer`.
//!
//! This file holds the state of a hosted CLI, what its parts share, and the two ends of the writer: the pseudo-terminal is
//! opened here (`spawn_hosted`) and the person's keystrokes reach it here (`hosted_input`); `tests/security.rs` reads this
//! file for both. The parts: `launch` (the command lines, a stop), `output` (what the CLI writes, for the views, and its end),
//! `send` (the queue, the idle check, the paste and its evidence), `views` (a view's subscription and size), `attachments`
//! (images pasted as paths), `codex` (a Codex conversation, new or resumed), `rollout` (Codex's rollout files) and `demo` (a
//! simulated screen).
mod attachments;
mod codex;
mod demo;
mod launch;
mod output;
mod remote;
mod rollout;
mod send;
mod views;

pub(crate) use attachments::prune_attachment_dirs;
pub(crate) use rollout::find_rollout_of;

use crate::conn::ConnId;
use crate::engine::{Engine, Internal};
use crate::pty::{spawn_pty, PtyHandle};
use crate::requests::{bad_request, not_found, ReqError, Res};
use crate::util::{log, now_ms};
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use shelltown_core::termio::{
    filter_input, input_class, InputClass, ReplayRing, StreamSanitizer, MAX_INPUT_BYTES,
};
use shelltown_core::vtscreen::{Cli, Prompt, Screen};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

/// Size of a hosted terminal until a view asks for another.
pub const DEFAULT_ROWS: u16 = 32;
pub const DEFAULT_COLS: u16 = 120;
/// Output kept for a view that opens late (already cleaned).
pub(crate) const RING_MAX: usize = 256 * 1024;
/// After the Enter: how long evidence may take before the message is reported as unconfirmed.
pub const CONFIRM_MS: u64 = 15_000;
const INPUT_RATE_BYTES: usize = 64 * 1024;
/// How long an input that reached the page through AppKit (`host.input`) lets the page's keys through where they could answer a
/// dialog. The host tells the engine as AppKit delivers the input, before WebKit hands it to the page: the page's `terminal.input`
/// follows within milliseconds, a busy bridge or engine within a few hundred, and a paste cut in pieces is sent within the rate limit
/// (64 KiB a second). A second is that with room, and too short for a script to keep an old input for later. The notch accepts a
/// click event under the same age.
const NATIVE_INPUT_MS: u64 = 1_000;
/// A redraw the engine asks for keeps the pseudo-terminal one row shorter at least this long, then gives it its size back once the
/// CLI has written something (or after `REDRAW_MAX_MS`). Node and Bun read the size when they handle SIGWINCH and emit `resize`
/// only when it differs from the last one they read: a shrink undone before that is never seen, and nothing is drawn again.
const REDRAW_HOLD_MS: u64 = 150;
const REDRAW_MAX_MS: u64 = 1_000;
/// How often a hosted Codex looks for the rollout of its thread, until it is found.
const THREAD_LOOK_MS: u64 = 1_000;
/// A rollout written this recently may still have a writer: a resume is refused as two writers.
const CODEX_QUIET_MS: u64 = 30_000;
/// A rollout last modified this long before a hosted Codex was launched is not its thread's.
const ROLLOUT_SLACK_MS: u64 = 2_000;
/// A new Codex shows its prompt before it has read its configuration, then completes its footer, or replaces the prompt with a
/// folder-access dialog (issue 147). Without that sign, the early prompt counts after this long.
const CODEX_START_MS: u64 = 5_000;
/// A dialog leaves the screen's reading once it has stayed gone this long. A CLI redraws its screen in pieces (when a view opens
/// on it, at a resize), and a dialog still there reads as gone for a moment: without this, its session would stop waiting and
/// wait again at each redraw, and the notch would close and chime again (issue 151). Gone is measured on the reading, not on the
/// output: a CLI animates its working line, so its screen is never at rest once the dialog is answered. The value the issue's
/// field trial with a real Codex was made with.
const DIALOG_GONE_MS: u64 = 1_200;

/// How far a CLI is from its first real prompt (`Screen::started`, issue 147).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Start {
    /// No prompt yet, or not one now (a dialog, a turn).
    Waiting,
    /// A prompt drawn before the CLI is ready, since this time: it reads as `Prompt::Unknown`, so nothing is pasted and only
    /// the person's attested input goes in.
    Early(u64),
    /// The real prompt was seen, or the early one lasted `CODEX_START_MS`.
    Done,
}

/// A message for the CLI: it waits in the queue for an idle prompt, then is written (`Inflight`).
struct Queued {
    key: String,
    /// What is pasted: the message, and the path of each image attached to it (Claude Code turns such a path into `[Image #n]`).
    text: String,
    /// What the CLI records as the person's message when it differs from what is pasted (the attachment paths are not in it).
    shown: Option<String>,
    at: u64,
}

enum Phase {
    /// Pasted at `at`, Enter not written yet.
    Pasted(u64),
    /// Enter written at `at`.
    Entered(u64),
}

/// The message being written: pasted, then entered, until its evidence comes or its time runs out.
struct Inflight {
    /// `SentText::at` of this message: the evidence is tied to it, not to the text.
    sent_at: u64,
    q: Queued,
    phase: Phase,
    command: bool,
}

/// A text Shelltown pasted, kept to attribute the transcript line (origin Shelltown) and as evidence.
struct SentText {
    norm: String,
    at: u64,
    confirmed: bool,
    /// The transcript line of this text has been given the origin Shelltown (the hook usually confirms the delivery first).
    attributed: bool,
}

/// A CLI running in a pseudo-terminal of the engine for one session: its process, its screen, the messages Shelltown sends it.
pub struct Hosted {
    pub cli: Cli,
    generation: u64,
    handle: PtyHandle,
    screen: Screen,
    ring: ReplayRing,
    sanitizer: StreamSanitizer,
    prompt: Prompt,
    prompt_at: u64,
    changed_at: u64,
    queue: VecDeque<Queued>,
    inflight: Option<Inflight>,
    sent: Vec<SentText>,
    /// `client_message_id` → provisional message id, so a retry of the same send does nothing.
    keys: HashMap<String, String>,
    deferred_input: Vec<u8>,
    input_window: (u64, usize),
    cwd: PathBuf,
    launched_at: u64,
    /// Codex: the rollout file of the thread, once found.
    rollout: Option<PathBuf>,
    next_thread_look: u64,
    stop_requested: bool,
    /// Another application opened this conversation: the CLI ends at its next empty prompt (`hosted_yield`).
    yield_requested: bool,
    /// A redraw under way: when the pseudo-terminal was made one row shorter, and whether the CLI wrote since.
    redraw: Option<Redraw>,
    /// Claude Code: launched with Remote Control (`remoteControlAtStartup` in its settings, `Session.remoteControl`).
    remote_control: bool,
    start: Start,
    /// Since when the screen reads as no dialog while `prompt` still says one (`hosted_after_screen`, `DIALOG_GONE_MS`).
    dialog_gone_at: Option<u64>,
}

/// A redraw the engine asks of a full-screen program (a CLI, or what runs in a dock shell): the pseudo-terminal one row shorter for
/// a moment, its size back once the program wrote (or after `REDRAW_MAX_MS`).
pub(crate) struct Redraw {
    since: u64,
    pub(crate) output: bool,
}

impl Redraw {
    /// One row less than the screen's size now.
    pub(crate) fn start(handle: &PtyHandle, screen: &Screen, now: u64) -> Redraw {
        let (rows, cols) = screen.size();
        handle.resize((rows as u16).saturating_sub(1).max(5), cols as u16);
        Redraw {
            since: now,
            output: false,
        }
    }

    /// The screen's size back, once the program has had time to see the shorter one. True when done.
    pub(crate) fn settle(&self, handle: &PtyHandle, screen: &Screen, now: u64) -> bool {
        let held = now.saturating_sub(self.since);
        if held >= REDRAW_HOLD_MS && (self.output || held >= REDRAW_MAX_MS) {
            let (rows, cols) = screen.size();
            handle.resize(rows as u16, cols as u16);
            return true;
        }
        false
    }
}

/// A view's size within what a pseudo-terminal takes: 20 to 400 columns, 5 to 200 rows.
pub(crate) fn clamp_grid(cols: u64, rows: u64) -> (u16, u16) {
    (cols.clamp(20, 400) as u16, rows.clamp(5, 200) as u16)
}

/// The input of one second (`window`: when it began, what it counted): false once `len` more bytes pass `INPUT_RATE_BYTES`.
pub(crate) fn admit_input(window: &mut (u64, usize), now: u64, len: usize) -> bool {
    if now.saturating_sub(window.0) >= 1_000 {
        *window = (now, 0);
    }
    window.1 += len;
    window.1 <= INPUT_RATE_BYTES
}

/// When the native host last saw each kind of input reach the page (ms).
#[derive(Default)]
struct NativeInputs {
    key: Option<u64>,
    pointer: Option<u64>,
    wheel: Option<u64>,
}

impl NativeInputs {
    /// Did the person just make an input that produces this? A key lets anything through, as it always did; a click only mouse
    /// reports; the wheel only wheel reports, which press nothing.
    fn attests(&self, class: InputClass, now: u64) -> bool {
        let fresh = |at: Option<u64>| at.is_some_and(|at| now >= at && now - at < NATIVE_INPUT_MS);
        fresh(self.key)
            || match class {
                InputClass::Keys => false,
                InputClass::Pointer => fresh(self.pointer),
                InputClass::Wheel => fresh(self.wheel),
            }
    }
}

/// Every hosted CLI, by session, and what the engine keeps beside them.
#[derive(Default)]
pub struct HostedState {
    pub procs: HashMap<String, Hosted>,
    next_generation: u64,
    /// Demo mode: what each simulated hosted screen shows below its header (pasted messages, the CLI's answers).
    pub demo_lines: HashMap<String, Vec<DemoLine>>,
    /// Demo mode: the columns of each simulated hosted screen, as its last view said them; it is drawn for them.
    pub demo_cols: HashMap<String, u16>,
    /// Codex thread → when Shelltown's own CLI for it ended (ms): its last writes to the rollout are not another writer's.
    codex_ended: HashMap<String, u64>,
    /// When the native host last said an input of each kind reached the page through AppKit (`host.input`).
    native_input: NativeInputs,
    /// Sessions whose CLI a `session.remoteControl` ended to relaunch it, with the number of that request (`remote.rs`).
    relaunch: HashMap<String, u64>,
}

/// A line of a simulated hosted screen, already cleaned; wrapped when the screen is drawn, for its view's columns.
pub struct DemoLine {
    text: String,
    /// What Shelltown pasted (the person's message, a meeting relay); otherwise the CLI's answer.
    pasted: bool,
}

/// A text compared across the paste, the hook and the transcript: whitespace collapsed, and Claude Code's `[Image #n]` markers (which
/// replace the path of an attached image) left out.
pub(crate) fn norm(text: &str) -> String {
    if !text.contains("[Image #") {
        return text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("[Image #") {
        let after = &rest[at + "[Image #".len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(']') {
            plain.push_str(&rest[..at]);
            rest = &after[digits + 1..];
        } else {
            plain.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
        }
    }
    plain.push_str(rest);
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn prompt_info(p: Prompt) -> TerminalInfoScreen {
    match p {
        Prompt::Idle => TerminalInfoScreen::Idle,
        Prompt::Typing => TerminalInfoScreen::Typing,
        Prompt::Busy => TerminalInfoScreen::Busy,
        Prompt::Dialog => TerminalInfoScreen::Dialog,
        Prompt::Unknown => TerminalInfoScreen::Unknown,
    }
}

/// What a hosted session allows. The person types in the CLI or sends through Shelltown; permissions of Claude Code go to the
/// notch, Codex approvals are answered in the terminal.
pub fn hosted_capabilities(alive: bool, archived: bool, cli: Cli) -> Capabilities {
    let ok = |modes: &[&str], reason: Option<&str>| Capability {
        allowed: true,
        modes: modes.iter().map(|m| (*m).to_string()).collect(),
        reason: reason.map(Label::new),
    };
    let no = |code: &str| Capability {
        allowed: false,
        modes: Vec::new(),
        reason: Some(Label::new(code)),
    };
    let claude = cli == Cli::Claude;
    Capabilities {
        can_read: ok(&["live", "transcript"], None),
        can_reply: if alive {
            ok(&["direct"], None)
        } else {
            // A message resumes the conversation, and brings it back from the archives if it is there (decision 0032).
            ok(
                &["resume"],
                Some(if archived {
                    "cap.reply.unarchive"
                } else {
                    "cap.reply.resume"
                }),
            )
        },
        can_approve: if alive && claude {
            ok(&["native_surface"], Some("cap.approve.surface"))
        } else if alive {
            no("cap.approve.codex_terminal")
        } else {
            no("cap.approve.resolved")
        },
        can_stop: if alive {
            ok(&["interrupt", "terminate"], None)
        } else {
            no("cap.stop.not_yet")
        },
        can_resume: if alive {
            no("cap.resume.alive")
        } else {
            ok(&["in_place"], archived.then_some("cap.resume.unarchive"))
        },
    }
}

/// A child of the engine that has not ended: not gone, and not a zombie waiting for its reaper either (looked at with
/// `WNOWAIT`, so the reaper still collects its status).
fn still_running(pid: i32) -> bool {
    if !crate::util::process_exists(pid) {
        return false;
    }
    // SAFETY: a zeroed siginfo_t is a valid value to be filled; `WNOWAIT` leaves the child to its reaper.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    !(rc == 0 && info.si_pid != 0)
}

impl Engine {
    /// A simulated session that plays a hosted one: a scripted screen, local echo, nothing launched.
    pub(crate) fn demo_hosted(&self, sid: &str) -> bool {
        self.sessions
            .get(sid)
            .is_some_and(|e| e.demo && e.session.terminal.hosted == Some(true))
    }

    /// Which launch of the session's CLI runs now: an answer read for an earlier one is dropped.
    pub(crate) fn hosted_generation(&self, sid: &str) -> Option<u64> {
        self.hosted.procs.get(sid).map(|h| h.generation)
    }

    /// What a ⌘-click on a path needs from a hosted terminal (issue #127): the folder its CLI started in and the rows now on its screen.
    pub(crate) fn hosted_link_view(&self, sid: &str) -> Option<(PathBuf, Vec<String>)> {
        let h = self.hosted.procs.get(sid)?;
        Some((h.cwd.clone(), h.screen.lines()))
    }

    pub(crate) fn hosted_has(&self, sid: &str) -> bool {
        self.hosted.procs.contains_key(sid)
    }

    /// The Claude Code CLIs running in Shelltown's terminals, by session, with the folder each runs in.
    pub(crate) fn hosted_claude_cwds(&self) -> Vec<(String, PathBuf)> {
        self.hosted
            .procs
            .iter()
            .filter(|(_, h)| h.cli == Cli::Claude && !h.stop_requested)
            .map(|(sid, h)| (sid.clone(), h.cwd.clone()))
            .collect()
    }

    /// A Claude Code in Shelltown's terminal: whether it runs with Remote Control. `None` for anything else (`Session.remoteControl`).
    pub(crate) fn hosted_remote_control(&self, sid: &str) -> Option<bool> {
        self.hosted
            .procs
            .get(sid)
            .filter(|h| h.cli == Cli::Claude)
            .map(|h| h.remote_control)
    }

    /// A resume of a session whose CLI already runs in a terminal of the engine (a double click on Resume, Resume right after
    /// Stop): that process is Shelltown's own, never "open elsewhere". Without a prompt and with the CLI staying, the resume is
    /// already done (`Some(Ok)`); with a prompt to carry, or while the CLI is ending, it says so (`cap.resume.alive`). `None`:
    /// no CLI of the engine runs it.
    pub(crate) fn resume_of_hosted(&self, sid: &str, prompt: Option<&str>) -> Option<Res<()>> {
        let h = self.hosted.procs.get(sid)?;
        // A CLI that already left on its own, its end not read yet, is no success: the page waits for that end, then resumes.
        if prompt.is_none()
            && !h.stop_requested
            && !h.yield_requested
            && still_running(h.handle.pid)
        {
            return Some(Ok(()));
        }
        Some(Err(ReqError::because(
            ErrorCode::CapabilityDenied,
            Some(Label::new("cap.resume.alive")),
        )))
    }

    /// A CLI Shelltown hosts, for any session: never "another application".
    pub(crate) fn is_hosted_pid(&self, pid: i32) -> bool {
        self.hosted.procs.values().any(|h| h.handle.pid == pid)
    }

    /// Another application opened this conversation (`after_registry_change`): two processes would write the same transcript and
    /// fork it, so Shelltown's CLI steps aside, at its next empty prompt and never in the middle of a turn. What was queued for it
    /// stays in the outbox, failed, never lost; the conversation comes back here once that application ends it.
    pub(crate) fn hosted_yield(&mut self, sid: &str) {
        let Some(h) = self.hosted.procs.get_mut(sid) else {
            return;
        };
        if h.yield_requested || h.stop_requested {
            return;
        }
        h.yield_requested = true;
        log("hosted.yield", sid);
        self.hosted_pump(sid, now_ms());
    }

    /// What the screen of the hosted CLI shows, and since when nothing moved on it.
    pub(crate) fn hosted_screen(&self, sid: &str) -> Option<(Prompt, u64)> {
        self.hosted
            .procs
            .get(sid)
            .map(|h| (h.prompt, h.changed_at.max(h.prompt_at)))
    }

    // --- The pseudo-terminal --------------------------------------------------------------------------------------

    /// `env` with the terminal type of the engine's pseudo-terminals: 256 colours and true colour.
    pub(crate) fn terminal_env(mut env: Vec<(String, String)>) -> Vec<(String, String)> {
        env.retain(|(k, _)| k != "TERM" && k != "COLORTERM");
        env.push(("TERM".into(), "xterm-256color".into()));
        env.push(("COLORTERM".into(), "truecolor".into()));
        env
    }

    /// Starts the CLI on a pseudo-terminal for session `sid`. `args` is the whole argument array; `remote_control`: its settings
    /// start Remote Control.
    #[allow(clippy::too_many_arguments)]
    fn spawn_hosted(
        &mut self,
        sid: &str,
        cli: Cli,
        path: &Path,
        args: &[String],
        env: Vec<(String, String)>,
        cwd: &Path,
        remote_control: bool,
    ) -> Result<(), String> {
        self.hosted.next_generation += 1;
        let generation = self.hosted.next_generation;
        let tx = self.internal_tx.clone();
        let sid_owned = sid.to_string();
        let handle = spawn_pty(
            path,
            args,
            &Self::terminal_env(env),
            cwd,
            (DEFAULT_ROWS, DEFAULT_COLS),
            move |event| {
                tx.send(Internal::Pty {
                    sid: sid_owned.clone(),
                    generation,
                    event,
                })
                .is_ok()
            },
            |pid| {
                let started = crate::util::process_started_at(pid)
                    .ok_or_else(|| std::io::Error::other("child identity unavailable"))?;
                self.store
                    .child_put(pid, started)
                    .map_err(|_| std::io::Error::other("child identity not persisted"))
            },
        )
        .map_err(|e| format!("launch: {e}"))?;
        let now = now_ms();
        self.hosted.procs.insert(
            sid.to_string(),
            Hosted {
                cli,
                generation,
                handle,
                screen: Screen::new(DEFAULT_ROWS as usize, DEFAULT_COLS as usize),
                ring: ReplayRing::new(RING_MAX),
                sanitizer: StreamSanitizer::default(),
                prompt: Prompt::Unknown,
                prompt_at: now,
                changed_at: now,
                queue: VecDeque::new(),
                inflight: None,
                sent: Vec::new(),
                keys: HashMap::new(),
                deferred_input: Vec::new(),
                input_window: (now, 0),
                cwd: cwd.to_path_buf(),
                launched_at: now,
                rollout: None,
                next_thread_look: now + THREAD_LOOK_MS,
                stop_requested: false,
                yield_requested: false,
                redraw: None,
                remote_control,
                start: Start::Waiting,
                dialog_gone_at: None,
            },
        );
        if let Some(entry) = self.sessions.get_mut(sid) {
            entry.driver_alive = true;
        }
        if cli == Cli::Claude {
            self.statusline_launched(sid, generation, cwd);
        }
        self.mark_terminal_hosted(sid, true);
        Ok(())
    }

    /// `TerminalInfo` of the session, after a launch or an exit.
    fn mark_terminal_hosted(&mut self, sid: &str, alive: bool) {
        let prompt = self.hosted.procs.get(sid).map(|h| h.prompt);
        if let Some(e) = self.sessions.get_mut(sid) {
            let t = &mut e.session.terminal;
            t.available = alive;
            t.level = if alive {
                TerminalLevel::LiveScreen
            } else {
                TerminalLevel::None
            };
            t.hosted = Some(true);
            t.screen = if alive {
                prompt.map(|p| Some(prompt_info(p)))
            } else {
                None
            };
            t.reason = None;
        }
        self.refresh_session(sid);
    }

    // --- The person's keystrokes ----------------------------------------------------------------------------------

    /// `terminal.input` on a hosted terminal: what the person typed or pasted in a view, written to the CLI.
    pub(crate) fn hosted_input(
        &mut self,
        conn: ConnId,
        sub: &str,
        data: &str,
    ) -> Res<TerminalInputResult> {
        let sid = match self.terminal.subs.get(sub) {
            Some(s) if s.conn == conn => s.session.clone(),
            _ => return Err(not_found()),
        };
        if self.demo_hosted(&sid) {
            return Ok(self.demo_hosted_input(sub, data));
        }
        let now = now_ms();
        let h = self.hosted.procs.get_mut(&sid).ok_or_else(|| {
            ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.terminal.not_hosted")),
            )
        })?;
        if data.len() > MAX_INPUT_BYTES {
            return Err(bad_request());
        }
        if !admit_input(&mut h.input_window, now, data.len()) {
            return Err(ReqError::new(ErrorCode::RateLimited));
        }
        let (bytes, dropped) = filter_input(data.as_bytes());
        // A dialog of the CLI (its approvals, a trust question) is a decision: only what the person did in the window answers it
        // (anything AppKit delivered to the page), never a script of the page on its own. Outside the prompt the detectors read,
        // the screen may be one: a dialog they do not recognise, or one opening under a running turn before its screen is read.
        // Each kind of input lets through what it produces and nothing else: the wheel only scrolls, a click only clicks.
        if !matches!(h.prompt, Prompt::Idle | Prompt::Typing)
            && !self.hosted.native_input.attests(input_class(&bytes), now)
        {
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.terminal.unattested")),
            ));
        }
        let accepted = bytes.len();
        h.write_or_defer(bytes);
        Ok(TerminalInputResult {
            accepted: accepted as u64,
            dropped: dropped as u64,
        })
    }

    /// An input reached the main window's page through AppKit (`host.input`): only the native host's own connection says so.
    pub(crate) fn h_host_input(
        &mut self,
        conn: ConnId,
        p: HostInputParams,
    ) -> Res<HostInputResult> {
        self.require_host(conn)?;
        let at = Some(now_ms());
        match p.kind.unwrap_or(HostInputParamsKind::Key) {
            HostInputParamsKind::Key => self.hosted.native_input.key = at,
            HostInputParamsKind::Pointer => self.hosted.native_input.pointer = at,
            HostInputParamsKind::Wheel => self.hosted.native_input.wheel = at,
        }
        Ok(HostInputResult { applied: true })
    }

    /// Did the person just make an input that produces this (`host.input`)? For the shells of the tools' dock, which no detector reads.
    pub(crate) fn native_input_attests(&self, class: InputClass, now: u64) -> bool {
        self.hosted.native_input.attests(class, now)
    }

    /// Did the person just press a key or click in the window? A gesture that starts something (`shell.open`).
    pub(crate) fn native_input_attests_gesture(&self, now: u64) -> bool {
        self.hosted.native_input.attests(InputClass::Pointer, now)
    }
}

impl Hosted {
    /// Makes the CLI draw its whole screen again: one row less than the screen's size now, that size back in `redraw_settle`.
    /// Nothing more when a redraw is already under way.
    fn force_redraw(&mut self, now: u64) {
        if self.redraw.is_none() {
            self.redraw = Some(Redraw::start(&self.handle, &self.screen, now));
        }
    }

    /// The screen's size back, once the CLI has had time to see the shorter one.
    fn redraw_settle(&mut self, now: u64) {
        if self
            .redraw
            .as_ref()
            .is_some_and(|r| r.settle(&self.handle, &self.screen, now))
        {
            self.redraw = None;
        }
    }

    /// Writes what the person typed or pasted, or holds it while the engine is between its own paste and its Enter: it is
    /// written right after that Enter, never inside the engine's message.
    fn write_or_defer(&mut self, bytes: Vec<u8>) {
        if matches!(
            self.inflight.as_ref().map(|i| &i.phase),
            Some(Phase::Pasted(_))
        ) {
            self.deferred_input.extend_from_slice(&bytes);
        } else {
            self.handle.write(bytes);
        }
    }

    fn rollout_wanted(&self) -> bool {
        self.cli == Cli::Codex && self.rollout.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_that_ended_is_not_running_even_before_it_is_reaped() {
        let mut up = std::process::Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let mut done = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = |c: &std::process::Child| i32::try_from(c.id()).unwrap();
        assert!(still_running(pid(&up)));
        // Ended, not reaped yet (a zombie): `kill(pid, 0)` still succeeds, the process is gone all the same.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while still_running(pid(&done)) {
            assert!(std::time::Instant::now() < end, "never seen ended");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(crate::util::process_exists(pid(&done)), "still a zombie");
        // Its status is left to its reaper.
        assert!(done.wait().unwrap().success());
        up.kill().unwrap();
        up.wait().unwrap();
    }

    #[test]
    fn texts_are_compared_without_their_spacing() {
        assert_eq!(norm("a  b\n\nc "), norm("a b c"));
        assert_ne!(norm("a b"), norm("a c"));
    }
}
