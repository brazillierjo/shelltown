//! The hook socket: one thread per connection. A permission request is read strictly, admitted to the queue, shown on the
//! notch and awaited; the hook only submits and waits, none of its frames can decide.
use super::frames::{frame_line, read_line_capped, render, send_helper};
use super::{
    lock, now_ms, resolve, trim_log, Notice, Outcome, Pending, Resolver, SessionInfo, Shared,
};
use crate::peer;
use crate::strict::{self, Reject, StrictRequest};
use serde_json::{json, Value};
use shelltown_core::fingerprint::{appearance_seed, fingerprint_permission};
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOOK_LINE_MAX: usize = 1_500_000;
const MAX_HOOK_CONNECTIONS: usize = 32;

pub(super) fn accept_loop(shared: Arc<Shared>, listener: UnixListener) {
    for conn in listener.incoming() {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = conn else { continue };
        if shared.hook_conns.fetch_add(1, Ordering::SeqCst) >= MAX_HOOK_CONNECTIONS {
            shared.hook_conns.fetch_sub(1, Ordering::SeqCst);
            continue; // No acknowledgement: the hook exits without a decision.
        }
        let s = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("hook-conn".into())
            .spawn(move || {
                serve_hook(&s, stream);
                s.hook_conns.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            shared.hook_conns.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn send_verdict(
    stream: &mut UnixStream,
    request_id: &str,
    challenge: &str,
    sha: &str,
    decision: &str,
) {
    let line = frame_line(
        "hook.verdict",
        json!({"requestId": request_id, "challenge": challenge, "inputSha256": sha, "decision": decision}),
    );
    let _ = stream.write_all(&line);
}

fn serve_hook(shared: &Shared, mut stream: UnixStream) {
    // Same user only. The hook is not pinned here: any process of this user may submit,
    // and receives only the answer to its own request.
    match peer::peer_token(stream.as_raw_fd()) {
        Some(t) if t.euid() == unsafe { libc::geteuid() } => {}
        _ => return,
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut buf = Vec::new();
    let Ok(Some(line)) = read_line_capped(&mut stream, &mut buf, HOOK_LINE_MAX) else {
        return;
    };
    let Ok(tolerant) = serde_json::from_slice::<Value>(&line) else {
        return;
    };
    match tolerant.get("type").and_then(Value::as_str) {
        Some("hook.observe") => {
            let mut body = tolerant;
            if let Some(m) = body.as_object_mut() {
                m.remove("type");
            }
            if let Ok(frame) = serde_json::from_value::<HookObserveFrame>(body) {
                (shared.cfg.on_observe)(frame.event, frame.payload);
            }
        }
        Some("hook.permission") => handle_permission(shared, stream, buf, &line, &tolerant),
        Some("hook.statusline") => {
            if let Ok(frame) = serde_json::from_value::<HookStatuslineFrame>(tolerant) {
                (shared.cfg.on_statusline)(frame);
            }
        }
        _ => {}
    }
}

fn handle_permission(
    shared: &Shared,
    mut stream: UnixStream,
    mut buf: Vec<u8>,
    line: &[u8],
    tolerant: &Value,
) {
    // Strict read of the whole frame: a duplicated key, anywhere, causes a refusal.
    let identity = |v: &Value| {
        (
            v.get("requestId")
                .and_then(Value::as_str)
                .map(str::to_string),
            v.get("challenge")
                .and_then(Value::as_str)
                .map(str::to_string),
            v.get("inputSha256")
                .and_then(Value::as_str)
                .map(str::to_string),
        )
    };
    let none = |stream: &mut UnixStream| {
        if let (Some(r), Some(c), Some(h)) = identity(tolerant) {
            if is_request_id(&r) && is_hex64(&c) && is_hex64(&h) {
                send_verdict(stream, &r, &c, &h, "none");
            }
        }
    };
    let Ok(mut strict_value) = strict::parse_strict(line) else {
        return none(&mut stream);
    };
    if let Some(m) = strict_value.as_object_mut() {
        m.remove("type");
    }
    let Ok(frame) = serde_json::from_value::<HookPermissionFrame>(strict_value) else {
        return none(&mut stream);
    };
    if !is_request_id(&frame.request_id)
        || !is_hex64(&frame.challenge)
        || !is_hex64(&frame.input_sha256)
    {
        return;
    }
    let (rid, challenge, sha) = (
        frame.request_id.clone(),
        frame.challenge.clone(),
        frame.input_sha256.clone(),
    );
    let origin_verified = frame.parent_verified == Some(true);
    let read = match strict::read_permission(&frame.payload, origin_verified) {
        Ok(r) => r,
        Err(Reject(_)) => return send_verdict(&mut stream, &rid, &challenge, &sha, "none"),
    };
    let known = lock(shared).sessions.get(&read.session_uuid).cloned();
    let info = known.unwrap_or_else(|| (shared.cfg.describe)(&read.session_uuid, &read.cwd));
    let now = now_ms();
    let wait =
        Duration::from_millis(frame.deadline_ms.clamp(1000, 600_000)).min(shared.cfg.max_wait);
    let expires = now + wait.as_millis() as u64;
    let req = permission_request(
        shared,
        &read,
        info,
        PermissionRequestChannel::Hook,
        origin_verified,
        now,
        Some(expires),
    );
    let id = req.id.clone();

    let wake_rx = match admit(shared, &req, &read.session_uuid, wait) {
        Ok(wake_rx) => wake_rx,
        Err(Refused::NoDecision) => {
            return send_verdict(&mut stream, &rid, &challenge, &sha, "none")
        }
        Err(Refused::Unanswered) => return,
    };
    if !await_ack(shared, &id) {
        return;
    }
    (shared.cfg.on_notice)(Notice::Requested {
        id: id.clone(),
        session_uuid: read.session_uuid.clone(),
        tool: read.tool_name.clone(),
        requested_at: now,
        expires_at: Some(expires),
        in_terminal: false,
    });
    let ack = frame_line(
        "hook.ack",
        json!({"requestId": rid, "challenge": challenge, "inputSha256": sha, "permissionId": id}),
    );
    if stream.write_all(&ack).is_err() {
        let mut st = lock(shared);
        resolve(
            shared,
            &mut st,
            &id,
            Outcome::NoDecision(Resolver::HookEnded),
        );
        st.pending.remove(&id);
        return;
    }

    let Some(outcome) = await_outcome(shared, &id, &rid, &stream, &wake_rx, &mut buf) else {
        return;
    };
    let wire = match outcome {
        Outcome::Allow => "allow",
        Outcome::Deny => "deny",
        Outcome::NoDecision(_) => "none",
    };
    send_verdict(&mut stream, &rid, &challenge, &sha, wire);
    {
        let mut st = lock(shared);
        st.pending.remove(&id);
    }
    linger(&mut stream);
}

/// The request shown on the notch, named after the session, with the fingerprint of all that is displayed: what a hook asked
/// (`channel: hook`), or a question a CLI asks in its terminal (`channel: terminal`, `Decisions::terminal_request`), which never
/// expires on its own (`expires_at: None`).
pub(super) fn permission_request(
    shared: &Shared,
    read: &StrictRequest,
    info: SessionInfo,
    channel: PermissionRequestChannel,
    origin_verified: bool,
    now: u64,
    expires_at: Option<u64>,
) -> PermissionRequest {
    // Everything the notch shows is made visible here, once: a title, a folder or a branch name with a private-use icon or a
    // format character would otherwise make the helper refuse the request (and every request of that session).
    let shown = |text: Option<String>| text.map(|t| strict::visible(&t).0);
    let mut req = PermissionRequest {
        id: format!("prm_{}", random_hex(16)),
        session: PermissionRequestSession {
            id: info.id,
            title: shown(info.title),
            source: info.source,
            project_name: shown(info.project_name),
            branch: shown(info.branch),
            appearance_seed: appearance_seed(&read.session_uuid),
        },
        channel,
        agent: PermissionRequestAgent {
            subagent_id: read.subagent_id.clone(),
            subagent_type: shown(read.subagent_type.clone()),
        },
        tool: PermissionRequestTool {
            name: strict::visible(&read.tool_name).0,
            display_name: None,
            mcp_server: read.mcp.as_ref().map(|m| m.0.clone()),
            mcp_tool: read.mcp.as_ref().map(|m| m.1.clone()),
        },
        cwd: read.cwd.clone(),
        permission_mode: read.permission_mode,
        tool_use_id: None,
        prompt_id: read.prompt_id.clone(),
        decision_reason: None,
        fields: read.fields.clone(),
        analysis: read.analysis.clone(),
        origin_verified,
        agent_can_synthesize_input: None,
        fingerprint: Fingerprint {
            algo: Default::default(),
            value: String::new(),
        },
        requested_at: now,
        expires_at,
        arm_delay_ms: shared.cfg.arm_delay_ms,
    };
    req.fingerprint.value = fingerprint_permission(&req);
    req
}

/// Why the queue did not take a request.
pub(super) enum Refused {
    /// No helper, or the notch is off for sessions launched elsewhere: the hook hears "no decision" at once.
    NoDecision,
    /// Queue full, rate exceeded: no acknowledgement, the hook exits without a decision.
    Unanswered,
}

/// Admission: helper present, queue and rate bounded. Otherwise no acknowledgement, hence the normal prompt. An admitted request
/// is queued and sent to the helper; the returned stream wakes this thread when the request is settled.
pub(super) fn admit(
    shared: &Shared,
    req: &PermissionRequest,
    session_uuid: &str,
    wait: Duration,
) -> Result<UnixStream, Refused> {
    let mut st = lock(shared);
    // No helper, or notch cut off for sessions launched elsewhere: no decision, the normal prompt resumes.
    if st.helper.is_none() || !st.notch_external {
        return Err(Refused::NoDecision);
    }
    if st.pending.values().filter(|p| p.outcome.is_none()).count() >= shared.cfg.max_pending {
        return Err(Refused::Unanswered);
    }
    let log = st.requests_log.entry(session_uuid.to_string()).or_default();
    trim_log(log, shared.cfg.rate_window);
    if log.len() >= shared.cfg.rate_per_session * 4 {
        return Err(Refused::Unanswered);
    }
    log.push_back(Instant::now());
    let Ok((wake_rx, wake_tx)) = UnixStream::pair() else {
        return Err(Refused::Unanswered);
    };
    let bytes = render(
        "decision.request",
        &DecisionRequestFrame {
            request: req.clone(),
        },
    );
    let id = &req.id;
    st.pending.insert(
        id.clone(),
        Pending {
            req: req.clone(),
            session_uuid: session_uuid.to_string(),
            helper_fp: None,
            deadline: Instant::now() + wait,
            outcome: None,
            seen_waiting: false,
            created: Instant::now(),
            wake: wake_tx,
            spent: false,
        },
    );
    st.order.push_back(id.clone());
    if !send_helper(&mut st, &bytes) {
        st.pending.remove(id);
        st.order.retain(|x| x != id);
        return Err(Refused::NoDecision);
    }
    Ok(wake_rx)
}

/// Helper acknowledgement, 400 ms at most: without it, the request is withdrawn, the hook exits without a decision and the normal
/// prompt stays alone.
fn await_ack(shared: &Shared, id: &str) -> bool {
    let mut st = lock(shared);
    let ack_deadline = Instant::now() + shared.cfg.ack_wait;
    loop {
        if st.pending.get(id).is_some_and(|p| p.helper_fp.is_some()) {
            return true;
        }
        let now = Instant::now();
        if now >= ack_deadline || shared.stop.load(Ordering::SeqCst) {
            st.pending.remove(id);
            st.order.retain(|x| x != id);
            let w = frame_line(
                "decision.withdrawn",
                json!({"permissionId": id, "reason": "hook_ended", "state": "withdrawn"}),
            );
            send_helper(&mut st, &w);
            return false;
        }
        st = shared
            .cv
            .wait_timeout(st, ack_deadline - now)
            .map_or_else(|e| e.into_inner().0, |(g, _)| g);
    }
}

/// Wait: helper decision, withdrawal by the hook (SIGTERM), end of the hook, or timeout. `None`: the request is gone, the hook
/// is not answered.
fn await_outcome(
    shared: &Shared,
    id: &str,
    rid: &str,
    stream: &UnixStream,
    mut wake_rx: &UnixStream,
    buf: &mut Vec<u8>,
) -> Option<Outcome> {
    let _ = stream.set_read_timeout(None);
    loop {
        {
            let st = lock(shared);
            match st.pending.get(id).map(|p| (p.outcome, p.deadline)) {
                Some((Some(o), _)) => return Some(o),
                Some((None, deadline)) if Instant::now() >= deadline => {
                    drop(st);
                    let mut st = lock(shared);
                    resolve(shared, &mut st, id, Outcome::NoDecision(Resolver::Timeout));
                    return Some(Outcome::NoDecision(Resolver::Timeout));
                }
                Some(_) => {}
                None => return None,
            }
        }
        let timeout = {
            let st = lock(shared);
            st.pending.get(id).map_or(100, |p| {
                p.deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(1000) as i32
            })
        };
        let mut fds = [
            libc::pollfd {
                fd: stream.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_rx.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout.max(1)) };
        if rc < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return Some(Outcome::NoDecision(Resolver::HookEnded));
        }
        if fds[1].revents != 0 {
            let mut b = [0u8; 8];
            let _ = wake_rx.read(&mut b);
            continue;
        }
        if fds[0].revents != 0 {
            // Only frame admitted after submission: the withdrawal. Everything else is ignored, never a decision.
            let mut chunk = [0u8; 4096];
            let n =
                unsafe { libc::read(stream.as_raw_fd(), chunk.as_mut_ptr().cast(), chunk.len()) };
            if n <= 0 {
                let mut st = lock(shared);
                resolve(
                    shared,
                    &mut st,
                    id,
                    Outcome::NoDecision(Resolver::HookEnded),
                );
                continue;
            }
            buf.extend_from_slice(&chunk[..n as usize]);
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let l: Vec<u8> = buf.drain(..=pos).collect();
                let v: Value = serde_json::from_slice(&l[..l.len() - 1]).unwrap_or(Value::Null);
                if v.get("type").and_then(Value::as_str) == Some("hook.withdraw")
                    && v.get("requestId").and_then(Value::as_str) == Some(rid)
                {
                    let mut st = lock(shared);
                    resolve(
                        shared,
                        &mut st,
                        id,
                        Outcome::NoDecision(Resolver::AnsweredElsewhere),
                    );
                }
            }
            if buf.len() > 65536 {
                buf.clear();
            }
        }
    }
}

/// Keeps the connection open until the hook closes it: it re-reads the peer token after each read, and a peer
/// that has already left would make this check fail, hence lose a valid decision.
fn linger(stream: &mut UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut sink = [0u8; 256];
    while matches!(stream.read(&mut sink), Ok(n) if n > 0) {}
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_request_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
