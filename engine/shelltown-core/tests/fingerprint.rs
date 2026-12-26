//! `sha256-jcs-v1` fingerprint. The vector comes from `shared/protocol/examples`: JavaScript already passes it, Rust must
//! produce exactly the same bytes (PROTOCOL.md, section 13).
use serde_json::{json, Value};
use shelltown_core::fingerprint::{
    canonical_json, fingerprint_gesture, fingerprint_permission, sha256_hex,
};
use shelltown_core::protocol::{DecisionRequestFrame, GestureRequestFrame};
use std::path::PathBuf;

fn example(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../shared/protocol/examples")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn permission_fingerprint_matches_the_shared_vector() {
    let mut frame = example("decision.request.json");
    frame.as_object_mut().unwrap().remove("type");
    let parsed: DecisionRequestFrame = serde_json::from_value(frame.clone()).unwrap();
    let want = frame["request"]["fingerprint"]["value"].as_str().unwrap();
    assert_eq!(fingerprint_permission(&parsed.request), want);
}

#[test]
fn gesture_fingerprint_matches_the_shared_vector() {
    let mut frame = example("decision.gesture.request.json");
    frame.as_object_mut().unwrap().remove("type");
    let parsed: GestureRequestFrame = serde_json::from_value(frame.clone()).unwrap();
    let want = frame["gesture"]["fingerprint"]["value"].as_str().unwrap();
    assert_eq!(fingerprint_gesture(&parsed.gesture), want);
}

#[test]
fn jcs_sorts_keys_by_utf16_units_and_escapes_like_ecmascript() {
    // RFC 8785, section 3.2.3: U+1F600 (surrogates D83D DE00) sorts before U+FB33 in UTF-16, whereas it sorts after in UTF-8.
    let v = json!({"\u{fb33}": 1, "\u{1f600}": 2, "a": 3, "\r": 4, "1": 5});
    assert_eq!(
        canonical_json(&v).unwrap(),
        "{\"\\r\":4,\"1\":5,\"a\":3,\"\u{1f600}\":2,\"\u{fb33}\":1}"
    );
    assert_eq!(
        canonical_json(&json!("a\"b\\c\n\u{1}é\u{2028}")).unwrap(),
        "\"a\\\"b\\\\c\\n\\u0001é\u{2028}\""
    );
    assert_eq!(
        canonical_json(&json!([true, null, 12])).unwrap(),
        "[true,null,12]"
    );
}

#[test]
fn jcs_refuses_floats_rather_than_rounding() {
    assert!(canonical_json(&json!(1.5)).is_err());
    assert!(canonical_json(&json!({"a": [2.5]})).is_err());
}

#[test]
fn sha256_of_abc_is_the_known_digest() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
