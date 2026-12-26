//! The lines this module writes, to the helper and to the hook: JSON frames whose texts are in the Settings language. And
//! the bounded read of a line.
use super::{current_locale, State};
use serde_json::{json, Value};
use shelltown_core::label::with_locale;
use shelltown_core::protocol::PermissionState;
use std::io::Read;
use std::os::unix::net::UnixStream;

/// The `decision.settings` frame: the chime, the language and the screens the helper shows on.
pub(super) fn settings_frame(st: &State) -> Vec<u8> {
    frame_line(
        "decision.settings",
        json!({"sound": st.sound, "locale": current_locale().as_str(), "screen": st.screen.as_str(), "shelltownDisplay": st.shelltown_display}),
    )
}

/// Renders a frame as a JSON line, texts in the helper's language.
pub(super) fn frame_line(kind: &str, body: Value) -> Vec<u8> {
    let (mut value, _) = with_locale(current_locale(), || body);
    if let Some(map) = value.as_object_mut() {
        map.insert("type".into(), Value::String(kind.into()));
    }
    let mut line = serde_json::to_vec(&value).unwrap_or_default();
    line.push(b'\n');
    line
}

pub(super) fn render<T: serde::Serialize>(kind: &str, frame: &T) -> Vec<u8> {
    let (value, _) = with_locale(current_locale(), || {
        serde_json::to_value(frame).unwrap_or(Value::Null)
    });
    frame_line(kind, value)
}

pub(super) fn send_helper(st: &mut State, bytes: &[u8]) -> bool {
    match st.helper.as_ref() {
        Some(h) => (h.send)(bytes),
        None => false,
    }
}

/// Reads a line of bounded size. `Ok(None)`: end of file. `Err`: too long or error.
pub(super) fn read_line_capped(
    stream: &mut UnixStream,
    buf: &mut Vec<u8>,
    cap: usize,
) -> std::io::Result<Option<Vec<u8>>> {
    loop {
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            return Ok(Some(line[..line.len() - 1].to_vec()));
        }
        if buf.len() > cap {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "line too long",
            ));
        }
        let mut chunk = [0u8; 16384];
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

pub(super) trait StateWire {
    fn as_str_wire(&self) -> &'static str;
}
impl StateWire for PermissionState {
    fn as_str_wire(&self) -> &'static str {
        match self {
            PermissionState::Pending => "pending",
            PermissionState::Allowed => "allowed",
            PermissionState::Denied => "denied",
            PermissionState::Withdrawn => "withdrawn",
            PermissionState::Expired => "expired",
            PermissionState::Unknown => "unknown",
        }
    }
}
