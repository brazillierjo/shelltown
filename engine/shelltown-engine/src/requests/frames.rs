//! Received frames: read strictly, refused without repeating their content, and routed to `hello`, to the requests or,
//! on the native helper's connection only, to its strict channel.
use super::ReqError;
use crate::conn::ConnId;
use crate::engine::{Engine, Transport, BAD_FRAMES_LIMIT};
use crate::util::now_ms;
use serde_json::{Map, Value};
use shelltown_core::label::{Label, Locale};
use shelltown_core::protocol::*;

impl Engine {
    pub fn on_line(&mut self, conn: ConnId, line: &[u8]) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.outbox.is_closing() {
            return;
        }
        let transport = c.transport;
        let ready = c.ready;
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            self.frame_error(
                conn,
                FrameErrorFrameCode::BadFrame,
                "frame.bad",
                Some(line.len() as u64),
            );
            return;
        };
        let Some(kind) = value
            .get("type")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            self.frame_error(
                conn,
                FrameErrorFrameCode::BadFrame,
                "frame.bad",
                Some(line.len() as u64),
            );
            return;
        };
        if ["decision.", "gesture.", "surface.", "hook."]
            .iter()
            .any(|p| kind.starts_with(p))
        {
            if transport != Transport::Notch {
                // There is no decision on this channel (PROTOCOL.md, section 8).
                self.journal("security", "client.decision_frame_refused", "");
                self.frame_error(conn, FrameErrorFrameCode::BadFrame, "frame.channel", None);
                return;
            }
            self.on_native_frame(conn, &kind, value, line);
            return;
        }
        match kind.as_str() {
            "hello" => {
                self.reset_bad_frames(conn);
                self.on_hello(conn, value);
            }
            "request" => {
                let id = value
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .map(str::to_string);
                let method = value
                    .get("method")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let (Some(id), Some(method)) = (id, method) else {
                    self.frame_error(conn, FrameErrorFrameCode::BadFrame, "frame.bad", None);
                    return;
                };
                self.reset_bad_frames(conn);
                if !ready && transport != Transport::Host {
                    self.respond_error(conn, &id, ReqError::new(ErrorCode::NotSynced));
                    return;
                }
                let params = match value.get("params") {
                    None | Some(Value::Null) => Value::Object(Map::new()),
                    Some(p) => p.clone(),
                };
                self.on_request(conn, &id, &method, params);
            }
            _ => self.frame_error(conn, FrameErrorFrameCode::BadFrame, "frame.bad", None),
        }
    }

    fn reset_bad_frames(&mut self, conn: ConnId) {
        if let Some(c) = self.conns.get_mut(&conn) {
            c.bad_frames = 0;
        }
    }

    /// Frame refused. The connection continues, except after 16 in a row. The offending content is never repeated.
    pub fn frame_error(
        &mut self,
        conn: ConnId,
        code: FrameErrorFrameCode,
        label_code: &str,
        bytes: Option<u64>,
    ) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if c.outbox.is_closing() {
            return;
        }
        c.bad_frames += 1;
        let too_many = c.bad_frames >= BAD_FRAMES_LIMIT;
        self.send_to(
            conn,
            "frame_error",
            &FrameErrorFrame {
                code,
                message: Label::new(label_code),
                bytes,
            },
        );
        if too_many {
            self.say_goodbye(
                conn,
                GoodbyeFrameCode::TooManyBadFrames,
                "goodbye.too_many_bad_frames",
                None,
            );
        }
    }

    pub(super) fn say_goodbye(
        &mut self,
        conn: ConnId,
        code: GoodbyeFrameCode,
        label_code: &str,
        supported: Option<Vec<GoodbyeFrameSupported>>,
    ) {
        self.send_to(
            conn,
            "goodbye",
            &GoodbyeFrame {
                code,
                message: Label::new(label_code),
                retry_after_ms: None,
                supported,
            },
        );
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.close();
        }
    }

    /// Strict channel of the native helper. A frame outside the contract is refused and noted. No request exists at this milestone:
    /// the refusal is therefore always "unknown". The real decision arrives at milestone 4.
    fn on_native_frame(&mut self, conn: ConnId, kind: &str, mut value: Value, line: &[u8]) {
        // `decisions` module plugged in: it alone decides, on the strictly read line.
        if let Some(decisions) = &self.decisions {
            decisions.helper_line(line);
            return;
        }
        if let Some(object) = value.as_object_mut() {
            object.remove("type");
        }
        let refuse = |engine: &mut Engine| {
            engine.journal("security", "native.bad_frame", "");
            engine.frame_error(conn, FrameErrorFrameCode::BadFrame, "frame.bad", None);
        };
        match kind {
            "decision.hello" => {
                let Ok(hello) = serde_json::from_value::<DecisionHelloFrame>(value) else {
                    return refuse(self);
                };
                if hello.protocol.major != 1 {
                    self.say_goodbye(
                        conn,
                        GoodbyeFrameCode::ProtocolUnsupported,
                        "goodbye.protocol",
                        Some(vec![GoodbyeFrameSupported { major: 1, minor: 0 }]),
                    );
                    return;
                }
                self.reset_bad_frames(conn);
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.locale = Locale::negotiate(&hello.locale);
                }
                let welcome = DecisionWelcomeFrame {
                    protocol: DecisionWelcomeFrameProtocol { major: 1, minor: 0 },
                    server_time: now_ms(),
                    pending: 0,
                    rate_limit: DecisionWelcomeFrameRateLimit {
                        per_session: 6,
                        window_ms: 10_000,
                    },
                };
                self.send_to(conn, "decision.welcome", &welcome);
            }
            "decision.submit" => {
                let Ok(submit) = serde_json::from_value::<DecisionSubmitFrame>(value) else {
                    return refuse(self);
                };
                self.reset_bad_frames(conn);
                let result = DecisionResultFrame {
                    permission_id: submit.permission_id,
                    accepted: false,
                    state: PermissionState::Unknown,
                    refusal: Some(DecisionResultFrameRefusal::UnknownRequest),
                };
                self.send_to(conn, "decision.result", &result);
            }
            "gesture.submit" => {
                let Ok(submit) = serde_json::from_value::<GestureSubmitFrame>(value) else {
                    return refuse(self);
                };
                self.reset_bad_frames(conn);
                let result = GestureResultFrame {
                    gesture_id: submit.gesture_id,
                    accepted: false,
                    refusal: Some(GestureResultFrameRefusal::UnknownGesture),
                };
                self.send_to(conn, "gesture.result", &result);
            }
            "decision.ack" => {
                if serde_json::from_value::<DecisionAckFrame>(value).is_err() {
                    return refuse(self);
                }
                self.reset_bad_frames(conn);
            }
            _ => refuse(self),
        }
    }
}
