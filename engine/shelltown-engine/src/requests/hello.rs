//! `hello`: the protocol and the rights agreed, then the connection resumes where it left off or starts from a snapshot.
use crate::conn::ConnId;
use crate::engine::{
    Engine, Transport, ALLOWED_MIMES, MAX_FRAME_BYTES, MAX_MESSAGE_BYTES, MAX_REQUEST_BYTES,
    MAX_SEND_BYTES, MEDIA_CHUNK, MEDIA_MAX, PAGE_MAX, PRINCIPAL, REQUESTS_PER_SECOND,
};
use crate::util::now_ms;
use serde_json::Value;
use shelltown_core::label::Locale;
use shelltown_core::protocol::*;

impl Engine {
    pub(super) fn on_hello(&mut self, conn: ConnId, mut value: Value) {
        // Tolerant channel: a client type from a future version does not prevent talking. It grants no right.
        if let Some(kind) = value.pointer_mut("/client/kind") {
            if serde_json::from_value::<HelloFrameClientKind>(kind.clone()).is_err() {
                *kind = Value::String("other".to_string());
            }
        }
        let Ok(hello) = serde_json::from_value::<HelloFrame>(value) else {
            self.frame_error(conn, FrameErrorFrameCode::BadFrame, "frame.bad", None);
            return;
        };
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        // The native helper says `hello` again when it reconnects. So does the host page: it reloads (language change)
        // on the same descriptor, and its replacement starts from zero. A development client never does it.
        let rehello = c.ready && matches!(c.transport, Transport::ClientFd);
        if c.ready && !rehello && c.transport != Transport::Notch {
            self.frame_error(conn, FrameErrorFrameCode::BadFrame, "frame.bad", None);
            return;
        }
        if hello.protocol.major != 1 {
            self.say_goodbye(
                conn,
                GoodbyeFrameCode::ProtocolUnsupported,
                "goodbye.protocol",
                Some(vec![GoodbyeFrameSupported { major: 1, minor: 0 }]),
            );
            return;
        }
        #[cfg(feature = "dev-ws")]
        if c.transport == Transport::DevWs {
            let accepted = hello.auth.as_ref().is_some_and(|auth| {
                crate::util::constant_time_eq(auth.token.as_bytes(), self.dev_token.as_bytes())
            });
            if !accepted {
                self.say_goodbye(
                    conn,
                    GoodbyeFrameCode::AuthFailed,
                    "goodbye.auth_failed",
                    None,
                );
                return;
            }
        }
        // Everything that is waiting goes to the others first: the snapshot that follows includes it.
        self.flush_all();
        let locale = Locale::negotiate(&hello.locale);
        let (head, oldest) = self.stream_cursor();
        let stream_id = self.store.stream_id().to_string();
        let replay = hello
            .resume
            .as_ref()
            .filter(|r| r.stream_id == stream_id && r.seq >= oldest && r.seq <= head)
            .map(|r| r.seq);
        let wire_id;
        let scopes;
        {
            let Some(c) = self.conns.get_mut(&conn) else {
                return;
            };
            if rehello {
                // Nothing the old page had opened comes back with the new one.
                c.ready = false;
                c.subscriptions.clear();
                c.journal.clear();
                c.hidden = false;
                c.stalled = false;
                c.sent_seq = 0;
            }
            c.locale = locale;
            c.client_kind = hello.client.kind.as_str().to_string();
            wire_id = c.wire_id.clone();
            scopes = c.scopes.clone();
        }
        self.sync_locales();
        let features: Vec<String> = hello
            .features
            .iter()
            .filter(|f| f.as_str() == "transcript.follow")
            .cloned()
            .collect();
        let welcome = WelcomeFrame {
            protocol: WelcomeFrameProtocol { major: 1, minor: 0 },
            engine: WelcomeFrameEngine {
                name: "shelltown-engine".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                instance_id: self.instance_id().to_string(),
            },
            connection_id: wire_id,
            principal: Principal {
                id: PRINCIPAL.to_string(),
                kind: PrincipalKind::Local,
                display_name: None,
            },
            scopes,
            features,
            server_time: now_ms(),
            stream: WelcomeFrameStream {
                id: stream_id,
                head_seq: head,
                oldest_seq: oldest,
            },
            sync: if replay.is_some() {
                WelcomeFrameSync::Replay
            } else {
                WelcomeFrameSync::Snapshot
            },
            limits: WelcomeFrameLimits {
                max_frame_bytes: MAX_FRAME_BYTES,
                max_request_bytes: MAX_REQUEST_BYTES,
                max_send_bytes: MAX_SEND_BYTES,
                max_message_bytes: MAX_MESSAGE_BYTES,
                transcript_page_max: PAGE_MAX,
                media_chunk_bytes: MEDIA_CHUNK,
                media_max_bytes: MEDIA_MAX,
                requests_per_second: REQUESTS_PER_SECOND,
            },
            media: WelcomeFrameMedia {
                url_template: None,
                allowed_mimes: ALLOWED_MIMES.iter().map(|m| (*m).to_string()).collect(),
            },
            heartbeat_ms: self.o.heartbeat_ms,
            locale: locale.as_str().to_string(),
        };
        self.send_to(conn, "welcome", &welcome);
        match replay {
            Some(since) => {
                self.replay_to(conn, since);
                self.send_to(conn, "synced", &SyncedFrame { seq: head });
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.sent_seq = head;
                }
            }
            None => self.send_snapshot(conn),
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.ready = true;
        }
        // An agent's change made while no page was there: its notice, with Undo, reaches this one.
        self.mcp_notices_to(conn, replay.is_none());
    }
}
