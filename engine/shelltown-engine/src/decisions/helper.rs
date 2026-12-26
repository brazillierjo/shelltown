//! The helper channel, the only place a decision comes from: its hello, its acknowledgements, the decisions and gestures it
//! submits (each checked against what was shown, then journaled), and the requests it asks the engine to open.
use super::frames::{frame_line, read_line_capped, render, send_helper, settings_frame, StateWire};
use super::journal::journal;
use super::{
    lock, now_ms, resolve, trim_log, GestureOutcome, Helper, Outcome, Resolver, Shared, State,
    Writer,
};
use crate::peer;
use crate::strict;
use serde_json::{json, Value};
use shelltown_core::protocol::*;
use std::io::Write;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HELPER_LINE_MAX: usize = 64 * 1024;

pub(super) fn helper_loop(shared: Arc<Shared>, mut stream: UnixStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut buf = Vec::new();
    let req = shared.cfg.pin_notch.clone();
    let mut first_token: Option<peer::Token> = None;
    let writer: Writer = match stream.try_clone() {
        Ok(w) => {
            let w = Mutex::new(w);
            Arc::new(move |bytes: &[u8]| w.lock().is_ok_and(|mut g| g.write_all(bytes).is_ok()))
        }
        Err(_) => return,
    };
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let line = match read_line_capped(&mut stream, &mut buf, HELPER_LINE_MAX) {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                // Line too long: discard up to the next line break.
                buf.clear();
                continue;
            }
            Err(_) => break,
        };
        // The peer is judged before acting on what it wrote: wrong peer, nothing is accepted, and nothing is sent.
        if let Some(requirement) = &req {
            if !pinned_peer(stream.as_raw_fd(), &mut first_token, requirement) {
                continue;
            }
        }
        process_helper_line(&shared, &line, &writer);
    }
    helper_gone(&shared);
}

/// Whether the line just read on `fd` comes from the pinned helper. The peer is the last process that wrote on the socket: the same
/// one as before, or a new one that meets the requirement too. The host restarts the helper on the same socket, whose end it keeps
/// open (macOS quits the helper when "Input Monitoring" is switched on), so the new process must be heard: its hello brings the
/// queue back, and without it every card it shows would stay on "Sending…".
pub(super) fn pinned_peer(fd: RawFd, known: &mut Option<peer::Token>, requirement: &str) -> bool {
    if known.is_some_and(|t| peer::still_same(fd, &t, requirement)) {
        return true;
    }
    let Some(token) = peer::check_peer(fd, requirement) else {
        return false;
    };
    *known = Some(token);
    true
}

/// End of file: the engine or the host stops. Nobody can decide any more.
pub(super) fn helper_gone(shared: &Shared) {
    let mut st = lock(shared);
    st.helper = None;
    let ids: Vec<String> = st
        .pending
        .iter()
        .filter(|(_, p)| p.outcome.is_none())
        .map(|(k, _)| k.clone())
        .collect();
    for id in ids {
        resolve(
            shared,
            &mut st,
            &id,
            Outcome::NoDecision(Resolver::HostCancelled),
        );
    }
}

pub(super) fn process_helper_line(shared: &Shared, line: &[u8], writer: &Writer) {
    if line.is_empty() {
        return; // The helper starts with an empty line to discard a possibly truncated line.
    }
    let Ok(value) = strict::parse_strict(line) else {
        return;
    };
    let Some(kind) = value
        .get("type")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return;
    };
    let mut body = value.clone();
    if let Some(m) = body.as_object_mut() {
        m.remove("type");
    }
    match kind.as_str() {
        "decision.hello" => on_hello(shared, writer.clone(), body),
        "decision.ack" => on_ack(shared, body),
        "decision.submit" => on_submit(shared, body),
        "gesture.submit" => on_gesture_submit(shared, body),
        "surface.openSession" => {
            if let Some(s) = body.get("sessionId").and_then(Value::as_str) {
                (shared.cfg.on_open_session)(s.to_string());
            }
        }
        "surface.openTerminal" => {
            if let Some(s) = body.get("sessionId").and_then(Value::as_str) {
                (shared.cfg.on_open_terminal)(s.to_string());
            }
        }
        _ => {}
    }
}

fn on_hello(shared: &Shared, send: Writer, body: Value) {
    let Ok(hello) = serde_json::from_value::<DecisionHelloFrame>(body) else {
        return;
    };
    if hello.protocol.major != PROTOCOL_MAJOR {
        return;
    }
    let build_test = hello.helper.build == DecisionHelloFrameHelperBuild::Test;
    // A test build cannot decide in a final engine: its input proofs would be refused anyway.
    let mut st = lock(shared);
    st.helper = Some(Helper { send, build_test });
    let open: Vec<PermissionId> = st
        .order
        .iter()
        .filter(|id| st.pending.get(*id).is_some_and(|p| p.outcome.is_none()))
        .cloned()
        .collect();
    let welcome = frame_line(
        "decision.welcome",
        json!({"protocol": {"major": PROTOCOL_MAJOR, "minor": PROTOCOL_MINOR}, "serverTime": now_ms(), "pending": open.len() + st.gestures.len(),
               "rateLimit": {"perSession": shared.cfg.rate_per_session, "windowMs": shared.cfg.rate_window.as_millis() as u64}}),
    );
    send_helper(&mut st, &welcome);
    let settings = settings_frame(&st);
    send_helper(&mut st, &settings);
    // A restarted helper loses nothing: everything waiting is sent to it again, in the order.
    for id in open {
        if let Some(p) = st.pending.get_mut(&id) {
            p.helper_fp = None;
            let bytes = render(
                "decision.request",
                &DecisionRequestFrame {
                    request: p.req.clone(),
                },
            );
            send_helper(&mut st, &bytes);
        }
    }
    let gestures: Vec<Vec<u8>> = st
        .gestures
        .values()
        .filter(|g| !g.spent)
        .map(|g| frame_line("gesture.request", json!({"gesture": g.req})))
        .collect();
    for g in gestures {
        send_helper(&mut st, &g);
    }
    shared.cv.notify_all();
}

fn on_ack(shared: &Shared, body: Value) {
    let Ok(ack) = serde_json::from_value::<DecisionAckFrame>(body) else {
        return;
    };
    let mut st = lock(shared);
    if let Some(p) = st.pending.get_mut(&ack.permission_id) {
        if p.outcome.is_none() {
            p.helper_fp = Some(ack.fingerprint.value.clone());
        }
    }
    shared.cv.notify_all();
}

fn result_line(id: &str, accepted: bool, state: PermissionState, refusal: Option<&str>) -> Vec<u8> {
    frame_line(
        "decision.result",
        json!({"permissionId": id, "accepted": accepted, "state": state.as_str_wire(), "refusal": refusal}),
    )
}

fn on_submit(shared: &Shared, body: Value) {
    // Any unknown field makes the frame refused (`deny_unknown_fields`): neither `updatedInput`, nor free text.
    let Ok(sub) = serde_json::from_value::<DecisionSubmitFrame>(body) else {
        return;
    };
    let mut st = lock(shared);
    let id = sub.permission_id.clone();
    let reply = |st: &mut State, accepted: bool, state: PermissionState, refusal: Option<&str>| {
        let bytes = result_line(&id, accepted, state, refusal);
        send_helper(st, &bytes);
    };
    let helper_is_test = st.helper.as_ref().is_some_and(|h| h.build_test);
    let Some(p) = st.pending.get(&id) else {
        return reply(
            &mut st,
            false,
            PermissionState::Unknown,
            Some("unknown_request"),
        );
    };
    if p.outcome.is_some() || p.spent {
        let state = match p.outcome {
            Some(Outcome::Allow) => PermissionState::Allowed,
            Some(Outcome::Deny) => PermissionState::Denied,
            Some(Outcome::NoDecision(r)) => r.state(),
            None => PermissionState::Pending,
        };
        return reply(&mut st, false, state, Some("already_resolved"));
    }
    let behavior = sub.behavior;
    let fp_ok = sub.fingerprint.value == p.req.fingerprint.value
        && p.helper_fp.as_deref() == Some(p.req.fingerprint.value.as_str());
    let expired = Instant::now() >= p.deadline;
    let session = p.session_uuid.clone();
    let normal_prompt = p.req.analysis.action == PermissionRequestAnalysisAction::NormalPrompt;
    // A question asked in the CLI's terminal (`terminal_request`) is answered there only: no button of the notch settles it.
    let in_terminal = p.req.channel == PermissionRequestChannel::Terminal;
    let tool = p.req.tool.name.clone();
    let fingerprint = p.req.fingerprint.value.clone();
    let refusal: Option<&str> = if expired {
        Some("expired")
    } else if !fp_ok {
        Some("fingerprint_mismatch")
    } else {
        None
    };
    // Rate: at most `perSession` decisions per window and per session.
    let limited = {
        let window = shared.cfg.rate_window;
        let log = st.submits_log.entry(session.clone()).or_default();
        trim_log(log, window);
        let limited = log.len() >= shared.cfg.rate_per_session;
        if !limited {
            log.push_back(Instant::now());
        }
        limited
    };
    let refusal = refusal.or(if limited { Some("rate_limited") } else { None });
    let refusal = refusal.or(in_terminal.then_some("accept_blocked"));
    let refusal = refusal.or_else(|| {
        if behavior != DecisionSubmitFrameBehavior::Allow {
            return None;
        }
        // `fullyDisplayed` is recorded with the decision, never required: the buttons stay in view, and the person decides
        // without scrolling.
        if normal_prompt {
            return Some("accept_blocked");
        }
        match sub.evidence.input {
            InputEvidenceInput::Hardware => None,
            InputEvidenceInput::Unverified => Some("input_unverified"),
            InputEvidenceInput::TestBuild if shared.cfg.accept_test_input && helper_is_test => None,
            InputEvidenceInput::TestBuild => Some("test_input_refused"),
        }
    });
    let behavior_text = behavior.as_str();
    if let Some(r) = refusal {
        let fields = json!({"k": "decision", "session": session, "tool": tool, "fp": fingerprint, "behavior": behavior_text, "result": r, "input": sub.evidence.input.as_str()});
        journal(shared, &mut st, fields);
        return reply(&mut st, false, PermissionState::Pending, Some(r));
    }
    let outcome = if behavior == DecisionSubmitFrameBehavior::Allow {
        Outcome::Allow
    } else {
        Outcome::Deny
    };
    if let Some(p) = st.pending.get_mut(&id) {
        p.spent = true;
    }
    let fields = json!({"k": "decision", "session": session, "tool": tool, "fp": fingerprint, "behavior": behavior_text, "result": "accepted", "input": sub.evidence.input.as_str(), "armedMs": sub.evidence.armed_ms, "fullyDisplayed": sub.evidence.fully_displayed});
    journal(shared, &mut st, fields);
    let state = if outcome == Outcome::Allow {
        PermissionState::Allowed
    } else {
        PermissionState::Denied
    };
    reply(&mut st, true, state, None);
    resolve(shared, &mut st, &id, outcome);
}

fn on_gesture_submit(shared: &Shared, body: Value) {
    let Ok(sub) = serde_json::from_value::<GestureSubmitFrame>(body) else {
        return;
    };
    let mut st = lock(shared);
    let helper_is_test = st.helper.as_ref().is_some_and(|h| h.build_test);
    let id = sub.gesture_id.clone();
    let line = |accepted: bool, refusal: Option<&str>| {
        frame_line(
            "gesture.result",
            json!({"gestureId": id, "accepted": accepted, "refusal": refusal}),
        )
    };
    let Some(g) = st.gestures.get_mut(&id) else {
        let l = line(false, Some("unknown_gesture"));
        send_helper(&mut st, &l);
        return;
    };
    let refusal = if g.spent {
        Some("already_resolved")
    } else if g.req.expires_at.is_some_and(|t| now_ms() >= t) {
        Some("expired")
    } else if sub.fingerprint.value != g.req.fingerprint.value {
        Some("fingerprint_mismatch")
    } else if sub.action == GestureSubmitFrameAction::Confirm
        && g.req.folder_pick
        && !sub
            .folder_path
            .as_deref()
            .is_some_and(|p| p.starts_with('/') && p.len() <= 1024 && !p.contains('\0'))
    {
        Some("invalid_folder")
    } else if sub.action == GestureSubmitFrameAction::Confirm
        && sub.evidence.input == InputEvidenceInput::Unverified
    {
        Some("input_unverified")
    } else if sub.action == GestureSubmitFrameAction::Confirm
        && sub.evidence.input == InputEvidenceInput::TestBuild
        && !(shared.cfg.accept_test_input && helper_is_test)
    {
        Some("test_input_refused")
    } else {
        None
    };
    let outcome = match (refusal, sub.action) {
        (Some(r), _) => GestureOutcome::Refused(match r {
            "already_resolved" => "already_resolved",
            "expired" => "expired",
            "fingerprint_mismatch" => "fingerprint_mismatch",
            "input_unverified" => "input_unverified",
            "invalid_folder" => "invalid_folder",
            _ => "test_input_refused",
        }),
        (None, GestureSubmitFrameAction::Confirm) if g.req.folder_pick => match &sub.folder_path {
            Some(path) if path.starts_with('/') && path.len() <= 1024 && !path.contains('\0') => {
                GestureOutcome::Folder(path.clone())
            }
            _ => GestureOutcome::Refused("invalid_folder"),
        },
        (None, GestureSubmitFrameAction::Confirm) => GestureOutcome::Confirmed,
        (None, GestureSubmitFrameAction::Cancel) => GestureOutcome::Cancelled,
    };
    if refusal.is_none() {
        g.spent = true;
    }
    let _ = g.tx.send(outcome);
    let l = line(refusal.is_none(), refusal);
    send_helper(&mut st, &l);
    let (kind, fp) = st.gestures.get(&id).map_or(("?", String::new()), |g| {
        (g.req.kind.as_str(), g.req.fingerprint.value.clone())
    });
    let fields = json!({"k": "gesture", "gesture": kind, "fp": fp, "action": sub.action.as_str(), "result": refusal.unwrap_or("accepted"), "input": sub.evidence.input.as_str(), "fullyDisplayed": sub.evidence.fully_displayed});
    journal(shared, &mut st, fields);
}
