//! `sha256-jcs-v1` fingerprint of what is shown on the native surface (PROTOCOL.md, section 13).
use crate::protocol::{GestureRequest, PermissionMode, PermissionRequest};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// SHA-256 as lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in &digest {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0xf), 16).unwrap_or('0'));
    }
    out
}

/// The seed of a character's look, from its conversation's (or subagent's) identifier: always the same for the same one. The
/// world and the notch both name a session by it, so it is computed here only.
pub fn appearance_seed(uuid: &str) -> u64 {
    u64::from_str_radix(&sha256_hex(uuid.as_bytes())[..8], 16).unwrap_or(0)
}

/// JCS canonical form (RFC 8785): keys sorted in UTF-16 units, integer numbers only. A float is rejected
/// rather than rounded: the protocol passes the numbers of `tool_input` as strings.
pub fn canonical_json(value: &Value) -> Result<String, &'static str> {
    let mut out = String::new();
    write_canonical(value, &mut out)?;
    Ok(out)
}

fn write_canonical(value: &Value, out: &mut String) -> Result<(), &'static str> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                out.push_str(&n.to_string());
            } else {
                return Err("float rejected in a fingerprint");
            }
        }
        Value::String(s) => write_string(s, out)?,
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out)?;
                out.push(':');
                if let Some(v) = map.get(*key) {
                    write_canonical(v, out)?;
                }
            }
            out.push('}');
        }
    }
    Ok(())
}

fn write_string(s: &str, out: &mut String) -> Result<(), &'static str> {
    // serde_json escapes like ECMAScript's JSON.stringify: \b \f \n \r \t, lowercase \u00xx, UTF-8 for the rest.
    let encoded = serde_json::to_string(s).map_err(|_| "unreadable string")?;
    out.push_str(&encoded);
    Ok(())
}

fn digest_of(value: &Value) -> String {
    match canonical_json(value) {
        Ok(text) => sha256_hex(text.as_bytes()),
        // Cannot happen: this input contains no float. An empty value will match nothing.
        Err(_) => String::new(),
    }
}

/// Fingerprint of a permission request.
pub fn fingerprint_permission(r: &PermissionRequest) -> String {
    let fields: Vec<Value> = r
        .fields
        .iter()
        .map(|f| json!({"path": f.path, "type": f.type_.as_str(), "value": f.value}))
        .collect();
    digest_of(&json!({
        "v": 1,
        "kind": "permission",
        "id": r.id,
        "sessionId": r.session.id,
        "channel": r.channel.as_str(),
        "agent": {"subagentId": r.agent.subagent_id, "subagentType": r.agent.subagent_type},
        "tool": {"name": r.tool.name, "mcpServer": r.tool.mcp_server, "mcpTool": r.tool.mcp_tool},
        "cwd": r.cwd,
        "permissionMode": r.permission_mode.map(PermissionMode::as_str),
        "fields": fields,
    }))
}

/// Fingerprint of a native gesture.
pub fn fingerprint_gesture(r: &GestureRequest) -> String {
    let fields: Vec<Value> = r
        .fields
        .iter()
        .map(|f| json!({"path": f.path, "type": f.type_.as_str(), "value": f.value}))
        .collect();
    digest_of(&json!({
        "v": 1,
        "kind": "gesture",
        "id": r.id,
        "gestureKind": r.kind.as_str(),
        "fields": fields,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_is_stable() {
        assert_eq!(appearance_seed("x"), appearance_seed("x"));
        assert_ne!(appearance_seed("x"), appearance_seed("y"));
        assert!(appearance_seed("x") <= u64::from(u32::MAX));
    }
}
