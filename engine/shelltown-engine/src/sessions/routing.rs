//! Where `session.send` and `session.stop` go: the hosted CLI that runs the session, a resume in a terminal of the engine,
//! another application's process (a stop), or a refusal that gives the session's own reason.
use super::{is_uuid, message_fits, resumes_on_send, takes_over_on_send};
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{bad_request, ReqError, Res};
use crate::util::log;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;

impl Engine {
    /// `session.send` on a session that is not simulated: queued for its running CLI, or carried by the resume of a
    /// conversation that has no process. The same size limit whichever way it goes (`message_fits`).
    pub(crate) fn send_real_inner(
        &mut self,
        _conn: ConnId,
        p: SessionSendParams,
    ) -> Res<SessionSendResult> {
        let session = self.known_session_pub(&p.session_id)?;
        if p.client_message_id.len() < 8 || p.client_message_id.len() > 64 {
            return Err(bad_request());
        }
        message_fits(&p.text)?;
        let mut warnings = Vec::new();
        let has_attachments = p.attachments.as_ref().is_some_and(|a| !a.is_empty());
        // A hosted Claude Code receives attachments (images, pasted as paths); elsewhere they are ignored and we say so.
        let hosted_claude = self
            .hosted
            .procs
            .get(&p.session_id)
            .is_some_and(|h| h.cli == shelltown_core::vtscreen::Cli::Claude);
        if has_attachments && !hosted_claude {
            warnings.push(Label::new("warn.attachments_ignored"));
        }
        // Hosted in a terminal of the engine (decision 0030): queued, pasted at an empty prompt.
        if self.hosted.procs.contains_key(&p.session_id) {
            if has_attachments && !hosted_claude {
                // Codex's terminal takes no attachment from here: said, not silently dropped.
                return Err(ReqError::because(
                    ErrorCode::MediaRefused,
                    Some(Label::new("cap.attach.codex_terminal")),
                ));
            }
            let sent = if has_attachments {
                let ids = p.attachments.clone().unwrap_or_default();
                let pasted = self.hosted_text_with_images(&p.session_id, &p.text, &ids)?;
                self.hosted_send_with(
                    &p.session_id,
                    &p.client_message_id,
                    &pasted,
                    Some(p.text.clone()),
                )
            } else {
                self.hosted_send(&p.session_id, &p.client_message_id, &p.text)
            };
            return sent.map(|mut r| {
                r.warnings.extend(warnings);
                r
            });
        }
        if session.source == SessionSource::Codex {
            // Not running: the thread comes back in a terminal.
            let id = self.codex_resume(
                &p.session_id,
                Some(p.text.as_str()),
                Some(p.client_message_id.as_str()),
            )?;
            return Ok(SessionSendResult {
                message_id: id.unwrap_or_default(),
                delivery: Delivery::Queued,
                warnings,
            });
        }
        // Session launched elsewhere and alive: Shelltown cannot write as the person (two writers), and there is no mailbox
        // (decision 0030): the way is "Continue in Shelltown" once the other process has ended.
        if !session.provider.session_id.as_deref().is_some_and(is_uuid) {
            return Err(bad_request());
        }
        if self.observed_alive(&p.session_id, &session) {
            return Err(ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.reply.elsewhere")),
            ));
        }
        // No process (app closed, engine restarted, ended), unless the session is alive elsewhere: the conversation comes back
        // in a terminal of the engine, with the idempotency key of this send (a retry finds the message already queued).
        if resumes_on_send(&session, false) || takes_over_on_send(&session) {
            let message_id = self.resume_in_place(
                &p.session_id,
                Some(p.text.as_str()),
                Some(p.client_message_id.as_str()),
            )?;
            // The text waits for the resumed CLI's first empty prompt: queued, until the evidence says it went in.
            return Ok(SessionSendResult {
                message_id: message_id.unwrap_or_default(),
                delivery: Delivery::Queued,
                warnings,
            });
        }
        // The same reason as the capability says.
        let code = if session.source == SessionSource::ClaudeLocal {
            "cap.reply.read_only"
        } else {
            "cap.reply.ended"
        };
        Err(ReqError::because(
            ErrorCode::CapabilityDenied,
            Some(Label::new(code)),
        ))
    }

    /// Refusal because of the session's capability: the reason shown is its own.
    fn deny_with(
        &self,
        sid: &str,
        pick: fn(&Capabilities) -> &Capability,
        fallback: &str,
    ) -> ReqError {
        let reason = self
            .sessions
            .get(sid)
            .and_then(|e| pick(&e.session.capabilities).reason.clone())
            .unwrap_or_else(|| Label::new(fallback));
        ReqError::because(ErrorCode::CapabilityDenied, Some(reason))
    }

    /// `session.stop` on a session that is not simulated: its hosted CLI interrupted or ended, or the `claude` of another
    /// application ended ("Continue here now").
    pub(crate) fn stop_real(&mut self, p: SessionStopParams) -> Res<SessionStopResult> {
        // A resume of it still waiting for a process run (`runs.rs`) never happens now.
        self.drop_session(&p.session_id);
        if self.hosted_has(&p.session_id) {
            let terminate = p.mode == SessionStopParamsMode::Terminate;
            return if self.hosted_stop(&p.session_id, terminate) {
                Ok(SessionStopResult {
                    status: SessionStopResultStatus::Requested,
                    still_queued: Vec::new(),
                })
            } else {
                // Nothing runs: the Escape key would only dismiss something in the person's input box.
                Ok(SessionStopResult {
                    status: SessionStopResultStatus::AlreadyStopped,
                    still_queued: Vec::new(),
                })
            };
        }
        let session = self.known_session_pub(&p.session_id)?;
        // Open in another application (Claude Desktop, a terminal, VS Code): "Continue here now" ends that application's Claude Code,
        // once the page asked the person, and the conversation comes back here when it is free. Only a real `claude` of this user
        // (`is_own_claude`): a file in `~/.claude/sessions` can name any process.
        if p.mode == SessionStopParamsMode::Terminate {
            if let Some(pid) = self.external_claude_pid(&p.session_id) {
                if !crate::util::is_own_claude(pid) {
                    return Err(ReqError::because(
                        ErrorCode::CapabilityDenied,
                        Some(Label::new("cap.stop.terminal")),
                    ));
                }
                // SAFETY: a signal to a process of this user, checked just above.
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
                log("session.stop_elsewhere", &p.session_id);
                return Ok(SessionStopResult {
                    status: SessionStopResultStatus::Requested,
                    still_queued: Vec::new(),
                });
            }
        }
        // A session that Shelltown started and that has no process left is stopped. The others are not stopped from here.
        if matches!(
            session.source,
            SessionSource::ClaudeSpawned | SessionSource::Discussion | SessionSource::Codex
        ) {
            return Ok(SessionStopResult {
                status: SessionStopResultStatus::AlreadyStopped,
                still_queued: Vec::new(),
            });
        }
        Err(self.deny_with(&p.session_id, |c| &c.can_stop, "cap.stop.not_yet"))
    }
}
