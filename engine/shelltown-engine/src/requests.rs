//! Client channel: received frames, `hello`, requests and responses. Rights come from the transport, never from what arrives
//! on the wire. No received content is repeated in an error or in a log.
//!
//! This file holds the reply and error types and the dispatch of a request to its handler; the rest is in its parts:
//! - `frames`: what arrives on the wire, read strictly and routed, and the native helper's channel;
//! - `hello`: the handshake, then a resume or a snapshot;
//! - the handlers, by group of methods: `sessions`, `transcripts`, `search`, `terminal`, `rooms`, `settings`, `media`,
//!   and `control` (the demo, the diagnostics, the connection itself).
mod control;
mod frames;
mod hello;
mod media;
mod rooms;
mod search;
mod sessions;
mod settings;
mod terminal;
mod transcripts;

pub(crate) use media::chunk_at;

use crate::conn::ConnId;
use crate::engine::{Engine, Transport, PRINCIPAL, REQUESTS_PER_SECOND};
use crate::util::{log, now_ms};
use serde::Serialize;
use serde_json::Value;
use shelltown_core::label::{self, Label};
use shelltown_core::protocol::*;
use shelltown_store::StoreError;

/// Simulated response being written: the CLI draws it in its terminal, and it arrives whole at `due`, as a transcript line does.
pub struct Reply {
    pub session: String,
    pub message: Message,
    pub due: u64,
}

/// Attachment upload in progress, in chunks.
pub struct Upload {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub bytes: Vec<u8>,
    pub started_at: u64,
}

/// Search sent off to the reading thread.
pub struct InFlight {
    pub cancelled: bool,
    pub query: String,
    pub first_page: bool,
    pub kinds: Vec<SearchHitKind>,
}

/// Failure of a request.
#[derive(Debug, Clone)]
pub struct ReqError {
    pub code: ErrorCode,
    pub reason: Option<Label>,
    pub retry_after_ms: Option<u64>,
}

impl ReqError {
    pub fn new(code: ErrorCode) -> ReqError {
        ReqError {
            code,
            reason: None,
            retry_after_ms: None,
        }
    }

    pub fn because(code: ErrorCode, reason: Option<Label>) -> ReqError {
        ReqError {
            code,
            reason,
            retry_after_ms: None,
        }
    }
}

pub(crate) type Res<T> = Result<T, ReqError>;

pub(crate) fn bad_request() -> ReqError {
    ReqError::new(ErrorCode::BadRequest)
}

pub(crate) fn not_found() -> ReqError {
    ReqError::new(ErrorCode::NotFound)
}

pub(crate) fn not_available() -> ReqError {
    ReqError::new(ErrorCode::NotAvailable)
}

pub(crate) fn from_store(e: StoreError) -> ReqError {
    match e {
        StoreError::BadCursor => bad_request(),
        StoreError::NotFound => not_found(),
        other => {
            log("store.request", &other.to_string());
            ReqError::new(ErrorCode::Internal)
        }
    }
}

#[derive(Serialize)]
struct OkBody<'a, T> {
    id: &'a str,
    ok: bool,
    result: &'a T,
}

#[derive(Serialize)]
struct ErrBody<'a> {
    id: &'a str,
    ok: bool,
    error: ProtocolError,
}

/// Tool calls read for a review: the most recent ones; a session with more says `partial`.
pub(crate) const REVIEW_SCAN_MAX: u64 = 20_000;

/// The answer of `Engine::review_of`.
pub(crate) struct ReviewScan {
    pub review: shelltown_core::review::Review,
    pub links: Vec<PullRequestLink>,
    pub partial: bool,
    pub head_rev: u64,
}

impl Engine {
    fn respond<T: Serialize>(&mut self, conn: ConnId, id: &str, result: Res<T>) {
        match result {
            Ok(value) => self.send_to(
                conn,
                "response",
                &OkBody {
                    id,
                    ok: true,
                    result: &value,
                },
            ),
            Err(error) => self.respond_error(conn, id, error),
        }
    }

    pub(crate) fn respond_error(&mut self, conn: ConnId, id: &str, error: ReqError) {
        let locale = self.conn_locale(conn);
        let message = label::text_for(&format!("error.{}", error.code.as_str()), None, locale)
            .unwrap_or_else(|| error.code.as_str().to_string());
        let body = ErrBody {
            id,
            ok: false,
            error: ProtocolError {
                code: error.code,
                message,
                retryable: error.code.retryable(),
                retry_after_ms: error.retry_after_ms,
                reason: error.reason,
            },
        };
        self.send_to(conn, "response", &body);
    }

    /// Takes a rate token, or says how long to wait.
    fn take_token(&mut self, conn: ConnId) -> Result<(), u64> {
        let now = now_ms();
        let Some(c) = self.conns.get_mut(&conn) else {
            return Ok(());
        };
        let rate = REQUESTS_PER_SECOND as f64;
        c.tokens =
            (c.tokens + now.saturating_sub(c.tokens_at) as f64 * rate / 1000.0).min(rate * 2.0);
        c.tokens_at = now;
        if c.tokens < 1.0 {
            return Err((((1.0 - c.tokens) * 1000.0 / rate).ceil() as u64).max(1));
        }
        c.tokens -= 1.0;
        Ok(())
    }

    /// Admits a request before its handler runs: the host's connection sends its own methods only, each request takes a rate
    /// token, and the method must exist within the connection's scopes.
    fn on_request(&mut self, conn: ConnId, id: &str, method: &str, params: Value) {
        if self
            .conns
            .get(&conn)
            .is_some_and(|c| c.transport == Transport::Host)
            && !matches!(
                method,
                "host.quitImpact" | "host.windowScreen" | "host.power" | "host.input"
            )
        {
            self.respond_error(conn, id, ReqError::new(ErrorCode::ScopeDenied));
            return;
        }
        if let Err(wait) = self.take_token(conn) {
            self.respond_error(
                conn,
                id,
                ReqError {
                    code: ErrorCode::RateLimited,
                    reason: None,
                    retry_after_ms: Some(wait),
                },
            );
            return;
        }
        let Some((_, scope)) = METHODS.iter().find(|(name, _)| *name == method) else {
            // The received name is repeated nowhere: a secret may be in it.
            self.journal("client", "client.unknown_method", "");
            self.respond_error(conn, id, ReqError::new(ErrorCode::MethodNotFound));
            return;
        };
        if !self
            .conns
            .get(&conn)
            .is_some_and(|c| c.scopes.contains(scope))
        {
            self.respond_error(conn, id, ReqError::new(ErrorCode::ScopeDenied));
            return;
        }
        self.dispatch(conn, id, method, params);
    }

    /// Hands an admitted request to its handler.
    fn dispatch(&mut self, conn: ConnId, id: &str, method: &str, params: Value) {
        self.handle_request(conn, id, method, Some(params));
    }

    /// Runs a request's handler: its parameters are read strictly (`None`: those kept with a request handled again, `runs.rs`),
    /// and what the handler returns is the response, unless the request was parked to wait for a process run (its answer comes
    /// when the run is back). A request that may wait keeps its typed parameters written again, never the frame it came in: a
    /// field its handler does not read is not kept.
    pub(crate) fn handle_request(
        &mut self,
        conn: ConnId,
        id: &str,
        method: &str,
        mut params: Option<Value>,
    ) {
        macro_rules! call {
            ($params:ty, $handler:ident) => {{
                let parsed: Option<$params> = match params.take() {
                    Some(v) => serde_json::from_value(v).ok(),
                    None => self
                        .runs
                        .params()
                        .and_then(|b| serde_json::from_slice::<$params>(b).ok()),
                };
                match parsed {
                    Some(p) => {
                        if crate::runs::MAY_WAIT.contains(&method) && !self.runs.handling_again() {
                            self.runs.begin(crate::runs::Waiter::Request {
                                conn,
                                id: id.to_string(),
                                method: method.to_string(),
                                params: serde_json::to_vec(&p).unwrap_or_default(),
                            });
                        }
                        let result = self.$handler(conn, p);
                        if !self.runs.finish() {
                            self.respond(conn, id, result);
                        }
                    }
                    None => {
                        self.runs.finish();
                        self.respond_error(conn, id, bad_request());
                    }
                }
            }};
        }
        match method {
            "session.list" => call!(SessionListParams, h_session_list),
            "session.details" => call!(SessionDetailsParams, h_session_details),
            "session.create" => call!(SessionCreateParams, h_session_create),
            "session.retrySend" => call!(SessionRetrySendParams, h_session_retry_send),
            "session.outbox" => call!(SessionOutboxParams, h_session_outbox),
            "session.discardSend" => call!(SessionDiscardSendParams, h_session_discard_send),
            "host.power" => call!(HostPowerParams, h_host_power),
            "host.input" => call!(HostInputParams, h_host_input),
            "session.send" => call!(SessionSendParams, h_session_send),
            "session.stop" => call!(SessionStopParams, h_session_stop),
            "session.resume" => call!(SessionResumeParams, h_session_resume),
            "session.archive" => call!(SessionArchiveParams, h_session_archive),
            "session.rename" => call!(SessionRenameParams, h_session_rename),
            "session.remoteControl" => {
                call!(SessionRemoteControlParams, h_session_remote_control);
            }
            "session.customize" => call!(SessionCustomizeParams, h_session_customize),
            "transcript.page" => call!(TranscriptPageParams, h_transcript_page),
            "session.changes" => call!(SessionChangesParams, h_session_changes),
            "session.deliverables" => call!(SessionDeliverablesParams, h_session_deliverables),
            "project.deliverables" => call!(ProjectDeliverablesParams, h_project_deliverables),
            "transcript.subscribe" => call!(TranscriptSubscribeParams, h_transcript_subscribe),
            "transcript.unsubscribe" => {
                call!(TranscriptUnsubscribeParams, h_transcript_unsubscribe);
            }
            "journal.subscribe" => call!(JournalSubscribeParams, h_journal_subscribe),
            "journal.unsubscribe" => call!(JournalUnsubscribeParams, h_journal_unsubscribe),
            "search" => match params
                .take()
                .and_then(|v| serde_json::from_value::<SearchParams>(v).ok())
            {
                Some(p) => self.h_search(conn, id, p),
                None => self.respond_error(conn, id, bad_request()),
            },
            "terminal.subscribe" => call!(TerminalSubscribeParams, h_terminal_subscribe),
            "terminal.unsubscribe" => call!(TerminalUnsubscribeParams, h_terminal_unsubscribe),
            "terminal.input" => call!(TerminalInputParams, h_terminal_input),
            "terminal.openPath" => call!(TerminalOpenPathParams, h_terminal_open_path),
            "terminal.attach" => call!(TerminalAttachParams, h_terminal_attach),
            "terminal.resize" => call!(TerminalResizeParams, h_terminal_resize),
            "shell.open" => call!(ShellOpenParams, h_shell_open),
            "shell.close" => call!(ShellCloseParams, h_shell_close),
            "session.openOptions" => call!(SessionOpenOptionsParams, h_session_open_options),
            "session.openIn" => call!(SessionOpenInParams, h_session_open_in),
            "room.rename" => call!(RoomRenameParams, h_room_rename),
            "room.setTheme" => call!(RoomSetThemeParams, h_room_set_theme),
            "meeting.create" => call!(MeetingCreateParams, h_meeting_create),
            "meeting.stop" => call!(MeetingStopParams, h_meeting_stop),
            "toolstat.sessions" => call!(ToolstatSessionsParams, h_toolstat_sessions),
            "project.add" => call!(ProjectAddParams, h_project_add),
            "project.archive" => call!(ProjectArchiveParams, h_project_archive),
            "managed.read" => call!(ManagedReadParams, h_managed_read),
            "managed.propose" => call!(ManagedProposeParams, h_managed_propose),
            "managed.history" => call!(ManagedHistoryParams, h_managed_history),
            "managed.restore" => call!(ManagedRestoreParams, h_managed_restore),
            "capabilities.set" => call!(CapabilitiesSetParams, h_capabilities_set),
            "knowledge.import" => call!(KnowledgeImportParams, h_knowledge_import),
            "capabilities.get" => call!(CapabilitiesGetParams, h_capabilities_get),
            "handover.prepare" => call!(HandoverPrepareParams, h_handover_prepare),
            "handover.links" => call!(HandoverLinksParams, h_handover_links),
            "handover.feedback" => call!(HandoverFeedbackParams, h_handover_feedback),
            "handover.handBack" => call!(HandoverHandBackParams, h_handover_hand_back),
            "handover.feedbackMark" => call!(HandoverFeedbackMarkParams, h_handover_feedback_mark),
            "codex.models" => call!(CodexModelsParams, h_codex_models),
            "claude.defaults" => call!(ClaudeDefaultsParams, h_claude_defaults),
            "claude.desktopListing" => call!(ClaudeDesktopListingParams, h_claude_desktop_listing),
            "knowledge.get" => call!(KnowledgeGetParams, h_knowledge_get),
            "knowledge.file" => call!(KnowledgeFileParams, h_knowledge_file),
            "knowledge.put" => call!(KnowledgePutParams, h_knowledge_put),
            "knowledge.delete" => call!(KnowledgeDeleteParams, h_knowledge_delete),
            "knowledge.context" => call!(KnowledgeContextParams, h_knowledge_context),
            "knowledge.codexProfile" => {
                call!(KnowledgeCodexProfileParams, h_knowledge_codex_profile);
            }
            "memory.summary" => call!(MemorySummaryParams, h_memory_summary),
            "memory.list" => call!(MemoryListParams, h_memory_list),
            "project.requestTrust" => call!(ProjectRequestTrustParams, h_project_trust),
            "protection.request" => call!(ProtectionRequestParams, h_protection_request),
            "quota.get" => call!(QuotaGetParams, h_quota_get),
            "sound.play" => call!(SoundPlayParams, h_sound_play),
            "settings.get" => call!(SettingsGetParams, h_settings_get),
            "settings.set" => call!(SettingsSetParams, h_settings_set),
            "mcp.status" => call!(McpStatusParams, h_mcp_status),
            "mcp.connect" => call!(McpConnectParams, h_mcp_connect),
            "mcp.setup" => call!(McpSetupParams, h_mcp_setup),
            "permission.openSurface" => {
                call!(PermissionOpenSurfaceParams, h_permission_open_surface);
            }
            "gesture.cancel" => call!(GestureCancelParams, h_gesture_cancel_req),
            "media.get" => call!(MediaGetParams, h_media_get),
            "media.put" => call!(MediaPutParams, h_media_put),
            "fs.reveal" => call!(FsRevealParams, h_not_found),
            "deliverable.open" => call!(DeliverableOpenParams, h_deliverable_open),
            "pullRequest.open" => call!(PullRequestOpenParams, h_pull_request_open),
            "pullRequest.status" => call!(PullRequestStatusParams, h_pull_request_status),
            "project.requestGhAccess" => {
                call!(ProjectRequestGhAccessParams, h_project_gh_access);
            }
            "deliverable.read" => call!(DeliverableReadParams, h_deliverable_read),
            "demo.start" => call!(DemoStartParams, h_demo_start),
            "demo.stop" => call!(DemoStopParams, h_demo_stop),
            "diag.stats" => call!(DiagStatsParams, h_diag_stats),
            "setup.get" => call!(SetupGetParams, h_setup_get),
            "setup.propose" => call!(SetupProposeParams, h_setup_propose),
            "client.setVisibility" => call!(ClientSetVisibilityParams, h_client_visibility),
            "host.quitImpact" => call!(HostQuitImpactParams, h_host_quit_impact),
            "host.windowScreen" => call!(HostWindowScreenParams, h_host_window_screen),
            "request.cancel" => call!(RequestCancelParams, h_request_cancel),
            _ => self.respond_error(conn, id, ReqError::new(ErrorCode::MethodNotFound)),
        }
    }

    fn actor(&self, conn: ConnId) -> Actor {
        Actor {
            kind: ActorKind::Principal,
            principal_id: Some(PRINCIPAL.to_string()),
            connection_id: self.conns.get(&conn).map(|c| c.wire_id.clone()),
        }
    }

    /// The session, in the world or in the archives.
    pub(crate) fn known_session(&self, id: &str) -> Res<Session> {
        if let Some(entry) = self.sessions.get(id) {
            return Ok(entry.session.clone());
        }
        match self.store.session(id) {
            Ok(Some(row)) => Ok(Self::archived_view(row.session)),
            Ok(None) => Err(not_found()),
            Err(e) => Err(from_store(e)),
        }
    }

    pub(crate) fn is_demo(&self, id: &str) -> bool {
        self.sessions.get(id).is_some_and(|e| e.demo)
    }

    fn h_gesture_cancel_req(
        &mut self,
        _conn: ConnId,
        p: GestureCancelParams,
    ) -> Res<GestureCancelResult> {
        self.h_gesture_cancel(p)
    }

    // Reason: a request handler: `call!` in `dispatch` calls every handler as a method.
    #[allow(clippy::unused_self)]
    fn h_not_found<P>(&mut self, _conn: ConnId, _p: P) -> Res<()> {
        Err(not_found())
    }
}
