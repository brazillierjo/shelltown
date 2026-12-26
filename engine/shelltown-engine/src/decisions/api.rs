//! What the engine calls: the start (hook socket and threads), what it reports (a session's status, a hosted session,
//! the settings, a wake), the gestures it proposes, and the stop.
use super::frames::{frame_line, send_helper, settings_frame};
use super::helper::{helper_gone, helper_loop, pinned_peer, process_helper_line};
use super::hook::{accept_loop, admit, permission_request};
use super::{
    lock, now_ms, resolve, Config, Decisions, GestureOutcome, GesturePending, NotchScreen, Notice,
    Outcome, Resolver, SessionInfo, Shared, State, Writer, LOCALE,
};
use crate::strict::StrictRequest;
use serde_json::json;
use shelltown_core::fingerprint::fingerprint_gesture;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Locale;
use shelltown_core::protocol::*;
use std::collections::{HashMap, VecDeque};
use std::os::fd::FromRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

/// How long a question asked in the terminal is kept at most (`terminal_request`): the session's end or its answer withdraws it first.
const TERMINAL_REQUEST_WAIT: Duration = Duration::from_secs(24 * 3600);

impl Decisions {
    /// Opens the hook socket and launches the threads. Called once by the engine, after its initialisation.
    pub fn start(cfg: Config) -> std::io::Result<Decisions> {
        let dir = cfg
            .hook_socket
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default();
        std::fs::create_dir_all(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        // An old socket is removed only if it belongs to us and nobody answers on it.
        if let Ok(meta) = std::fs::symlink_metadata(&cfg.hook_socket) {
            use std::os::unix::fs::MetadataExt;
            if meta.uid() == unsafe { libc::geteuid() }
                && UnixStream::connect(&cfg.hook_socket).is_err()
            {
                let _ = std::fs::remove_file(&cfg.hook_socket);
            }
        }
        // The folder is 0700: nobody else reaches the socket during the fraction of a second before the chmod.
        let listener = UnixListener::bind(&cfg.hook_socket)?;
        std::fs::set_permissions(&cfg.hook_socket, std::fs::Permissions::from_mode(0o600))?;
        let helper_stream = if cfg.routed {
            None
        } else {
            cfg.notch_fd
                .map(|fd| unsafe { UnixStream::from_raw_fd(fd) })
        };
        let shared = Arc::new(Shared {
            cfg,
            st: Mutex::new(State {
                helper: None,
                pending: HashMap::new(),
                order: VecDeque::new(),
                gestures: HashMap::new(),
                requests_log: HashMap::new(),
                submits_log: HashMap::new(),
                journal_last: String::new(),
                routed_writer: None,
                routed_ctx: None,
                sessions: HashMap::new(),
                hosted: Default::default(),
                sound: shelltown_core::protocol::DecisionSettingsFrameSound {
                    enabled: false,
                    volume: 0.4,
                    needs_you: Some(true),
                    finished: Some(true),
                    interface: Some(true),
                },
                screen: NotchScreen::default(),
                shelltown_display: None,
                notch_external: true,
            }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            hook_conns: AtomicUsize::new(0),
        });
        let s = shared.clone();
        std::thread::Builder::new()
            .name("hook-accept".into())
            .spawn(move || accept_loop(s, listener))?;
        if let Some(stream) = helper_stream {
            let s = shared.clone();
            std::thread::Builder::new()
                .name("notch-reader".into())
                .spawn(move || helper_loop(s, stream))?;
        }
        Ok(Decisions { shared })
    }

    /// The engine sees a session's `status` change (`~/.claude/sessions/<pid>.json`). Leaving `waiting` closes the request.
    pub fn session_status(&self, session_uuid: &str, waiting: bool) {
        let mut st = lock(&self.shared);
        let ids: Vec<String> = st
            .pending
            .iter()
            .filter(|(_, p)| p.session_uuid == session_uuid && p.outcome.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            let Some(p) = st.pending.get_mut(&id) else {
                continue;
            };
            // A question asked in the terminal is opened while its session waits (`terminal_request`), so it goes as soon as the
            // session stops waiting; a dialog the CLI redraws in pieces never makes it stop (`Engine::hosted_after_screen` holds the
            // dialog until it has stayed gone).
            if waiting {
                p.seen_waiting = true;
            } else if p.seen_waiting || p.created.elapsed() > Duration::from_millis(1500) {
                resolve(
                    &self.shared,
                    &mut st,
                    &id,
                    Outcome::NoDecision(Resolver::AnsweredElsewhere),
                );
            }
        }
    }

    /// A question a CLI asks in its own terminal, which no hook announces (a Codex approval or question, issue 151): shown on the
    /// notch so that the person sees it, as a Claude Code permission is, and answered in the terminal only (`channel: terminal`,
    /// `normal_prompt`: the notch decides nothing, its "Open the terminal" leads there). One at a time per session; withdrawn when
    /// the session stops waiting (`session_status`) or ends. Nothing without the helper, or while the notch is off for it.
    pub fn terminal_request(&self, session_uuid: &str, cwd: &str, tool: &str, hosted: bool) {
        let shared = &self.shared;
        let known = {
            let mut st = lock(shared);
            if st
                .pending
                .values()
                .any(|p| p.session_uuid == session_uuid && p.outcome.is_none())
            {
                return;
            }
            if hosted {
                st.hosted.insert(session_uuid.to_string());
            }
            st.sessions.get(session_uuid).cloned()
        };
        let info = known.unwrap_or_else(|| (shared.cfg.describe)(session_uuid, cwd));
        // The question in the shape of a hook's request: a tool and its folder, nothing to read of its input, and nothing the
        // notch may approve (`normal_prompt`).
        let asked = StrictRequest {
            session_uuid: session_uuid.to_string(),
            cwd: crate::strict::visible(cwd).0,
            tool_name: tool.to_string(),
            mcp: None,
            permission_mode: None,
            prompt_id: None,
            subagent_id: None,
            subagent_type: None,
            fields: Vec::new(),
            analysis: PermissionRequestAnalysis {
                class: PermissionRequestAnalysisClass::UnknownShape,
                action: PermissionRequestAnalysisAction::NormalPrompt,
                reasons: Vec::new(),
            },
        };
        let now = now_ms();
        let req = permission_request(
            shared,
            &asked,
            info,
            PermissionRequestChannel::Terminal,
            hosted,
            now,
            None,
        );
        // No hook waits for it: it lives as long as the question does, never expiring on its own.
        if admit(shared, &req, session_uuid, TERMINAL_REQUEST_WAIT).is_err() {
            return;
        }
        (shared.cfg.on_notice)(Notice::Requested {
            id: req.id,
            session_uuid: session_uuid.to_string(),
            tool: tool.to_string(),
            requested_at: now,
            expires_at: None,
            in_terminal: true,
        });
    }

    /// A permission request of this session is open (not yet settled): a hosted CLI is not written to meanwhile.
    pub fn has_open_request(&self, session_uuid: &str) -> bool {
        lock(&self.shared)
            .pending
            .values()
            .any(|p| p.session_uuid == session_uuid && p.outcome.is_none())
    }

    pub fn session_ended(&self, session_uuid: &str) {
        let mut st = lock(&self.shared);
        let ids: Vec<String> = st
            .pending
            .iter()
            .filter(|(_, p)| p.session_uuid == session_uuid && p.outcome.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            resolve(
                &self.shared,
                &mut st,
                &id,
                Outcome::NoDecision(Resolver::SessionEnded),
            );
        }
    }

    /// What the engine knows about a session (protocol identifier, title, source), so that the surface can name it.
    pub fn note_session(&self, session_uuid: &str, info: SessionInfo) {
        lock(&self.shared)
            .sessions
            .insert(session_uuid.to_string(), info);
    }

    /// Session hosted in a terminal of the engine: a request closed by the CLI itself (the person answered its dialog) is
    /// reported as "answered in the terminal".
    pub fn mark_hosted(&self, session_uuid: &str, hosted: bool) {
        let mut st = lock(&self.shared);
        if hosted {
            st.hosted.insert(session_uuid.to_string());
        } else {
            st.hosted.remove(session_uuid);
        }
    }

    /// Routed mode: the engine's writer towards the helper. Called once, on wiring.
    pub fn attach_writer(&self, writer: Writer) {
        lock(&self.shared).routed_writer = Some(writer);
    }

    /// Routed mode: a `decision.*`, `gesture.*` or `surface.*` line coming from the helper. Returns true if it was handled here.
    /// The peer is judged before acting (same check as in descriptor mode), the line is read strictly.
    pub fn helper_line(&self, line: &[u8]) -> bool {
        let shared = &self.shared;
        if let Some(requirement) = shared.cfg.pin_notch.clone() {
            let Some(fd) = shared.cfg.notch_fd else {
                return true;
            };
            // Judged without the lock held: the signature check may take a moment.
            let mut known = lock(shared).routed_ctx;
            if !pinned_peer(fd, &mut known, &requirement) {
                return true; // Wrong peer: nothing is accepted, nothing is sent.
            }
            lock(shared).routed_ctx = known;
        }
        let Some(writer) = lock(shared).routed_writer.clone() else {
            return true;
        };
        process_helper_line(shared, line, &writer);
        true
    }

    /// Routed mode: the helper connection has closed. Nobody can decide any more.
    pub fn helper_closed(&self) {
        helper_gone(&self.shared);
    }

    /// A wake reconciles the helper's wall-clock expiry with the engine's monotonic waits. Never extends an approval.
    pub fn wake_at(&self, now: u64) {
        let mut st = lock(&self.shared);
        let expired: Vec<_> = st
            .pending
            .iter()
            .filter(|(_, p)| p.outcome.is_none() && p.req.expires_at.is_some_and(|at| at <= now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            resolve(
                &self.shared,
                &mut st,
                &id,
                Outcome::NoDecision(Resolver::Timeout),
            );
        }
        let gestures: Vec<_> = st
            .gestures
            .iter()
            .filter(|(_, g)| g.req.expires_at.is_some_and(|at| at <= now))
            .map(|(id, _)| id.clone())
            .collect();
        let settings = settings_frame(&st);
        send_helper(&mut st, &settings);
        drop(st);
        for id in gestures {
            self.withdraw_gesture(&id, "expired");
        }
    }

    /// Used by `tests/notch_decisions.rs`, which includes this module.
    #[allow(dead_code)]
    pub fn pending_count(&self) -> usize {
        lock(&self.shared)
            .pending
            .values()
            .filter(|p| p.outcome.is_none())
            .count()
    }

    /// Sound setting: kept for the next helper, sent at once to the connected helper.
    pub fn set_sound(&self, mut sound: shelltown_core::protocol::DecisionSettingsFrameSound) {
        let mut st = lock(&self.shared);
        sound.volume = sound.volume.clamp(0.0, 1.0);
        st.sound = sound;
        let frame = settings_frame(&st);
        send_helper(&mut st, &frame);
    }

    /// Audio only, through the already authenticated helper descriptor. Never queued if absent.
    pub fn play_sound(&self, name: &str, looking: bool, preview: bool) -> bool {
        let mut st = lock(&self.shared);
        let frame = frame_line(
            "decision.sound",
            json!({ "name": name, "looking": looking, "preview": preview }),
        );
        send_helper(&mut st, &frame)
    }

    /// Language chosen in Settings: the following texts go out in that language, and the helper is informed of it.
    pub fn set_locale(&self, locale: Locale) {
        LOCALE.store(locale.index() as u8, Ordering::Relaxed);
        let mut st = lock(&self.shared);
        let frame = settings_frame(&st);
        send_helper(&mut st, &frame);
    }

    /// `notch.screen` setting: the helper is told, and keeps it for its next request.
    pub fn set_notch_screen(&self, screen: NotchScreen) {
        let mut st = lock(&self.shared);
        st.screen = screen;
        let frame = settings_frame(&st);
        send_helper(&mut st, &frame);
    }

    /// The screen that holds Shelltown's main window, reported by the host: the helper is told when it changes.
    pub fn set_shelltown_display(&self, display: Option<u32>) {
        let mut st = lock(&self.shared);
        if st.shelltown_display == display {
            return;
        }
        st.shelltown_display = display;
        let frame = settings_frame(&st);
        send_helper(&mut st, &frame);
    }

    /// `notify.notch` setting, applied to the next request coming from a hook.
    pub fn set_notch_external(&self, on: bool) {
        lock(&self.shared).notch_external = on;
    }

    /// Proposes a native gesture (hook installation, for example). The result arrives on the returned channel.
    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn propose_gesture(
        &self,
        kind: GestureKind,
        title: &str,
        body: Option<&str>,
        fields: Vec<DisplayField>,
        confirm: &str,
        cancel: &str,
        ttl: Duration,
    ) -> Result<mpsc::Receiver<GestureOutcome>, &'static str> {
        self.propose_gesture_ext(kind, title, body, fields, confirm, cancel, ttl, false)
            .map(|(_, rx)| rx)
    }

    /// Like `propose_gesture`, with the system folder picker as an option, and the gesture identifier returned.
    #[allow(clippy::too_many_arguments)]
    pub fn propose_gesture_ext(
        &self,
        kind: GestureKind,
        title: &str,
        body: Option<&str>,
        fields: Vec<DisplayField>,
        confirm: &str,
        cancel: &str,
        ttl: Duration,
        folder_pick: bool,
    ) -> Result<(String, mpsc::Receiver<GestureOutcome>), &'static str> {
        let id = format!("ges_{}", random_hex(8).to_uppercase());
        let (tx, rx) = mpsc::channel();
        let mut st = lock(&self.shared);
        if st.helper.is_none() {
            return Err("helper absent");
        }
        let expires = now_ms() + ttl.as_millis() as u64;
        // The helper refuses a gesture with a hidden character in its texts: they are made visible here (a project's name with
        // an icon in it, say). The fields are the caller's, already made visible.
        let shown = |text: &str| crate::strict::visible(text).0;
        let mut req: GestureRequest = serde_json::from_value(json!({
            "id": id, "kind": kind.as_str(), "title": {"code":"gesture.title","text": shown(title)},
            "body": body.map(|b| json!({"code":"gesture.body","text": shown(b)})),
            "fields": fields,
            "confirmLabel": {"code":"gesture.confirm","text": shown(confirm)},
            "cancelLabel": {"code":"gesture.cancel","text": shown(cancel)},
            "folderPick": folder_pick,
            "fingerprint": {"algo":"sha256-jcs-v1","value": "0".repeat(64)},
            "expiresAt": expires, "armDelayMs": self.shared.cfg.arm_delay_ms,
        }))
        .map_err(|_| "malformed gesture")?;
        req.fingerprint.value = fingerprint_gesture(&req);
        let bytes = frame_line("gesture.request", json!({"gesture": req}));
        st.gestures.insert(
            id.clone(),
            GesturePending {
                req,
                tx,
                spent: false,
            },
        );
        if !send_helper(&mut st, &bytes) {
            st.gestures.remove(&id);
            return Err("write to the helper");
        }
        Ok((id, rx))
    }

    /// Withdraws a gesture nobody waits for any more (cancelled by the client, expired).
    pub fn withdraw_gesture(&self, id: &str, reason: &str) {
        let mut st = lock(&self.shared);
        if let Some(g) = st.gestures.remove(id) {
            let _ = g.tx.send(GestureOutcome::Withdrawn);
            let bytes = frame_line(
                "gesture.withdrawn",
                json!({"gestureId": id, "reason": reason}),
            );
            send_helper(&mut st, &bytes);
        }
    }

    /// Stop: everything waiting receives "no decision".
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        let mut st = lock(&self.shared);
        let ids: Vec<String> = st
            .pending
            .iter()
            .filter(|(_, p)| p.outcome.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            resolve(
                &self.shared,
                &mut st,
                &id,
                Outcome::NoDecision(Resolver::EngineStopping),
            );
        }
        for (id, g) in st.gestures.drain() {
            let _ = g.tx.send(GestureOutcome::Withdrawn);
            let _ = id;
        }
        let _ = std::fs::remove_file(&self.shared.cfg.hook_socket);
    }
}

impl Drop for Decisions {
    fn drop(&mut self) {
        self.stop();
    }
}
