//! Contract with the protocol: each example in `shared/protocol/examples` goes through the generated Rust types and
//! comes out identical. If model.mjs changes without regenerating, or if a Rust type loses a field, this test fails.
use serde_json::Value;
use shelltown_core::label::{self, Label, Locale};
use shelltown_core::protocol::{self, typed_roundtrip, METHODS};
use std::path::PathBuf;

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shared/protocol/examples")
}

/// Removes `text` from Label objects: this text is rendered at send time, connection by connection.
fn strip_label_text(v: &mut Value) {
    match v {
        Value::Object(map) => {
            if map.contains_key("code") && map.contains_key("text") {
                map.remove("text");
            }
            for x in map.values_mut() {
                strip_label_text(x);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(strip_label_text),
        _ => {}
    }
}

/// Two equal numbers stay equal even if one went through f64 (`1` and `1.0`).
fn normalize_numbers(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 && f.abs() < 9e15 {
                    *v = Value::from(f as i64);
                }
            }
        }
        Value::Object(map) => map.values_mut().for_each(normalize_numbers),
        Value::Array(items) => items.iter_mut().for_each(normalize_numbers),
        _ => {}
    }
}

fn split_example(name: &str, frame: &Value) -> (&'static str, String, Value) {
    let take = |key: &str| frame.get(key).cloned().unwrap_or(Value::Null);
    if let Some(m) = name.strip_prefix("client.req.") {
        return ("params", m.to_string(), take("params"));
    }
    if let Some(m) = name.strip_prefix("client.res.") {
        return ("result", m.to_string(), take("result"));
    }
    if let Some(m) = name.strip_prefix("client.evt.") {
        return ("event", m.to_string(), take("data"));
    }
    if let Some(m) = name.strip_prefix("client.str.") {
        return ("stream", m.to_string(), take("data"));
    }
    // Frames: the `type` field is removed, as it is carried by the envelope.
    let mut body = frame.clone();
    let wire = body
        .as_object_mut()
        .and_then(|o| o.remove("type"))
        .and_then(|t| t.as_str().map(str::to_string));
    ("frame", wire.unwrap_or_default(), body)
}

#[test]
fn every_protocol_example_survives_typed_roundtrip() {
    let mut checked = 0;
    let mut failures = Vec::new();
    for entry in std::fs::read_dir(examples_dir()).expect("protocol examples present") {
        let path = entry.unwrap().path();
        let Some(file) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(name) = file.strip_suffix(".json") else {
            continue;
        };
        if name.starts_with("client.res.error.") {
            continue; // Error shape tested separately: no `result`.
        }
        let frame: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (kind, message, body) = split_example(name, &frame);
        let (result, _) =
            label::with_locale(Locale::Fr, || typed_roundtrip(kind, &message, body.clone()));
        match result {
            Ok(mut got) => {
                let mut want = body;
                strip_label_text(&mut want);
                strip_label_text(&mut got);
                normalize_numbers(&mut want);
                normalize_numbers(&mut got);
                if got != want {
                    failures.push(format!(
                        "{name}: different\n  expected {want}\n  got      {got}"
                    ));
                }
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
        checked += 1;
    }
    assert!(checked > 100, "only {checked} examples read");
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn error_response_examples_parse_as_protocol_error() {
    for name in [
        "capability_denied",
        "method_not_found",
        "rate_limited",
        "two_writers",
    ] {
        let raw =
            std::fs::read_to_string(examples_dir().join(format!("client.res.error.{name}.json")))
                .unwrap();
        let frame: Value = serde_json::from_str(&raw).unwrap();
        let err: protocol::ProtocolError = serde_json::from_value(frame["error"].clone()).unwrap();
        assert_eq!(err.code.as_str(), name);
    }
}

#[test]
fn sec_protocol_no_decision_verb_among_client_methods() {
    let forbidden = [
        "decide", "decision", "approve", "deny", "allow", "grant", "behavior", "verdict",
    ];
    for (method, _) in METHODS {
        let lower = method.to_lowercase();
        for word in forbidden {
            assert!(!lower.contains(word), "suspicious client method: {method}");
        }
    }
}

#[test]
fn label_text_follows_connection_locale_and_is_not_stored() {
    let label = Label::new("room.pause");
    let (fr, dependent) = label::with_locale(Locale::Fr, || serde_json::to_value(&label).unwrap());
    assert!(dependent, "a Label depends on the language");
    assert_eq!(fr["text"], "Salle de pause");
    let (en, _) = label::with_locale(Locale::En, || serde_json::to_value(&label).unwrap());
    assert_eq!(en["text"], "Break room");
    // Outside sending (database write): no translated text.
    let stored = serde_json::to_value(&label).unwrap();
    assert!(
        stored.get("text").is_none(),
        "translated text stored: {stored}"
    );
    assert_eq!(stored["code"], "room.pause");
    // Read back from the database, it renders in the language of the send.
    let back: Label = serde_json::from_value(stored).unwrap();
    let (again, _) = label::with_locale(Locale::En, || serde_json::to_value(&back).unwrap());
    assert_eq!(again["text"], "Break room");
}

#[test]
fn label_params_fill_the_text() {
    let label = Label::with_params(
        "notice.compact_boundary",
        &[("pre", 6107.into()), ("post", 1330.into())],
    );
    let (fr, _) = label::with_locale(Locale::Fr, || serde_json::to_value(&label).unwrap());
    let text = fr["text"].as_str().unwrap();
    assert!(
        text.contains("6 107") || text.contains("6\u{a0}107"),
        "{text}"
    );
    assert!(
        text.contains("1 330") || text.contains("1\u{a0}330"),
        "{text}"
    );
    assert_eq!(fr["params"]["pre"], 6107);
}

#[test]
fn every_label_code_of_the_examples_has_french_and_english_text() {
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(examples_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut stack = vec![&v];
        while let Some(x) = stack.pop() {
            match x {
                Value::Object(map) => {
                    if let (Some(Value::String(code)), Some(Value::String(_))) =
                        (map.get("code"), map.get("text"))
                    {
                        if !label::has_translation(code) {
                            missing.push(code.clone());
                        }
                    }
                    stack.extend(map.values());
                }
                Value::Array(items) => stack.extend(items.iter()),
                _ => {}
            }
        }
    }
    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "codes without a translation: {missing:?}"
    );
}

#[test]
fn generated_types_are_fresh() {
    // The contract lives in `shared/protocol/model.mjs`: the Rust types never deviate from it.
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = manifest.join("../gen-protocol.mjs");
    let out = std::process::Command::new("node")
        .arg(&script)
        .arg("--print")
        .output()
        .expect("node missing");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let committed = std::fs::read_to_string(manifest.join("src/protocol/generated.rs")).unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout) == committed,
        "generated.rs is stale: rerun node engine/gen-protocol.mjs"
    );
}
