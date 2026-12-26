//! The decision journal: one line per decision or gesture submitted, without `tool_input` or secrets, each chained to the
//! previous one by its fingerprint, so that a line edited or removed breaks what follows.
use super::{now_ms, Shared, State};
use serde_json::{json, Value};
use shelltown_core::fingerprint::sha256_hex;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

pub(super) fn journal(shared: &Shared, st: &mut State, fields: Value) {
    let Some(path) = shared.cfg.journal.as_ref() else {
        return;
    };
    let mut line = fields;
    line["t"] = json!(now_ms());
    // Chain: a line edited or removed breaks what follows.
    let body = serde_json::to_string(&line).unwrap_or_default();
    let h = sha256_hex(format!("{}{}", st.journal_last, body).as_bytes());
    line["h"] = json!(h);
    st.journal_last = h;
    let text = serde_json::to_string(&line).unwrap_or_default();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
    {
        let _ = writeln!(f, "{text}");
    }
}
