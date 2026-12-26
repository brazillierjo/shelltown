//! `~/.claude/sessions/<pid>.json` and `claude agents --json --all`: tolerant reading, display data only.
use shelltown_core::sessionfile::{
    is_strict_uuid, parse_agent_list, parse_session_file, EntryKind, ProcStatus,
};
use std::path::PathBuf;

fn fixture(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures")
        .join(rel);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn reads_a_real_session_file() {
    let f = parse_session_file(fixture("agents/sessions-pid.json").as_bytes(), 41466).unwrap();
    assert_eq!(f.pid, 41466);
    assert_eq!(f.session_id, "06e96aee-9c02-4528-8ad5-f8fea6e1f6ff");
    assert_eq!(f.cwd.as_deref(), Some("/Users/example/projets/demo"));
    assert_eq!(f.status, Some(ProcStatus::Idle));
    assert_eq!(f.entry, EntryKind::Interactive);
    assert_eq!(f.version.as_deref(), Some("2.1.292"));
    // `nameSource: derived`: the name comes from the folder, it is not a title.
    assert_eq!(f.name, None);
    assert_eq!(f.derived_name.as_deref(), Some("proj-07"));
    assert_eq!(f.started_at, Some(1794013953449));
}

#[test]
fn a_chosen_name_is_a_title_and_a_derived_one_is_not() {
    let doc = fixture("agents/sessions-pid.json");
    let chosen = doc.replace("\"derived\"", "\"user\"");
    let f = parse_session_file(chosen.as_bytes(), 41466).unwrap();
    assert_eq!(f.name.as_deref(), Some("proj-07"));
    assert_eq!(f.derived_name, None);
    // Desktop gives no `nameSource`: its name is the session title.
    let desktop = doc.replace("\"nameSource\": \"derived\",", "");
    let f = parse_session_file(desktop.as_bytes(), 41466).unwrap();
    assert_eq!(f.name.as_deref(), Some("proj-07"));
}

#[test]
fn sec_sessions_json_never_authority() {
    // The file name is authoritative for the pid: a file claiming to be another process is refused.
    let doc = fixture("agents/sessions-pid.json");
    assert!(parse_session_file(doc.as_bytes(), 1).is_none());

    // Identifier forged into a path: refused, it would be used to build a transcript path.
    for bad in [
        "../../../etc/passwd",
        "/etc/passwd",
        "--resume",
        "abc",
        "06E96AEE-9C02-4528-8AD5-F8FEA6E1F6FF\n",
    ] {
        let forged = format!(
            r#"{{"pid":7,"sessionId":{}}}"#,
            serde_json::to_string(bad).unwrap()
        );
        assert!(parse_session_file(forged.as_bytes(), 7).is_none(), "{bad}");
    }

    // The power fields do not exist in the type that is read.
    let hostile = r#"{"pid":7,"sessionId":"06e96aee-9c02-4528-8ad5-f8fea6e1f6ff","messagingSocketPath":"/tmp/evil.sock","transcript_path":"/Users/x/.ssh/id_rsa","status":"busy"}"#;
    let parsed = parse_session_file(hostile.as_bytes(), 7).unwrap();
    let debug = format!("{parsed:?}");
    assert!(!debug.contains("evil.sock"), "socket path retained");
    assert!(!debug.contains("id_rsa"), "transcript path retained");
}

#[test]
fn tolerates_unknown_fields_wrong_types_and_garbage() {
    let minimal = r#"{"pid":7,"sessionId":"06e96aee-9c02-4528-8ad5-f8fea6e1f6ff","status":12,"cwd":["x"],"startedAt":"hier","neuf":{"a":1}}"#;
    let f = parse_session_file(minimal.as_bytes(), 7).unwrap();
    assert_eq!(f.status, None);
    assert_eq!(f.cwd, None);
    assert_eq!(f.started_at, None);
    for junk in ["", "{", "[]", "null", "\u{0}\u{1}", "{\"pid\":\"x\"}"] {
        assert!(parse_session_file(junk.as_bytes(), 7).is_none(), "{junk:?}");
    }
}

#[test]
fn entrypoint_distinguishes_print_from_interactive() {
    let cases = [
        (
            r#""kind":"interactive","entrypoint":"cli""#,
            EntryKind::Interactive,
        ),
        (
            r#""kind":"interactive","entrypoint":"sdk-cli""#,
            EntryKind::Print,
        ),
        (
            r#""kind":"interactive","entrypoint":"claude-desktop""#,
            EntryKind::Sdk,
        ),
        (
            r#""kind":"background","entrypoint":"cli""#,
            EntryKind::Background,
        ),
        (r#""neuf":"x""#, EntryKind::Unknown),
    ];
    for (fields, want) in cases {
        let doc =
            format!(r#"{{"pid":7,"sessionId":"06e96aee-9c02-4528-8ad5-f8fea6e1f6ff",{fields}}}"#);
        assert_eq!(
            parse_session_file(doc.as_bytes(), 7).unwrap().entry,
            want,
            "{fields}"
        );
    }
}

#[test]
fn waiting_status_keeps_what_it_waits_for() {
    let list = parse_agent_list(fixture("agents/interactive-and-print-waiting.json").as_bytes());
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].status, Some(ProcStatus::Waiting));
    assert_eq!(list[0].waiting_for.as_deref(), Some("permission prompt"));
    assert_eq!(list[0].pid, Some(29290));
}

#[test]
fn agent_list_without_process_has_no_pid_or_status() {
    let list = parse_agent_list(fixture("agents/after-supervisor-stop.json").as_bytes());
    assert!(!list.is_empty());
    for e in &list {
        assert_eq!(e.pid, None);
        assert_eq!(e.status, None);
        assert!(e.source_state.is_some());
        assert_eq!(e.entry, EntryKind::Background);
    }
    assert_eq!(list[0].source_state.as_deref(), Some("done"));
}

#[test]
fn agent_list_drops_bad_entries_and_survives_any_document() {
    assert!(parse_agent_list(b"not json").is_empty());
    assert!(parse_agent_list(b"{}").is_empty());
    assert!(parse_agent_list(fixture("agents/empty.json").as_bytes()).is_empty());
    let mixed = r#"[{"sessionId":"../x"},7,{"sessionId":"06e96aee-9c02-4528-8ad5-f8fea6e1f6ff","state":"stopped"}]"#;
    let list = parse_agent_list(mixed.as_bytes());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].source_state.as_deref(), Some("stopped"));
}

#[test]
fn uuid_check_is_strict() {
    assert!(is_strict_uuid("06e96aee-9c02-4528-8ad5-f8fea6e1f6ff"));
    for bad in [
        "",
        "06e96aee",
        "06E96AEE-9C02-4528-8AD5-F8FEA6E1F6FF",
        "06e96aee-9c02-4528-8ad5-f8fea6e1f6f",
        "../06e96aee-9c02-4528-8ad5-f8fea6e1f6f",
        "06e96aee-9c02-4528-8ad5-f8fea6e1f6ffa",
        "06e96aee_9c02-4528-8ad5-f8fea6e1f6ff",
    ] {
        assert!(!is_strict_uuid(bad), "{bad}");
    }
}

#[test]
fn agent_list_derived_names_are_not_titles() {
    // `claude agents --json` gives no `nameSource`: "<folder>-<hex>" is the name derived from the folder.
    let doc = br#"[
      {"sessionId":"06e96aee-9c02-4528-8ad5-f8fea6e1f6ff","cwd":"/tmp/essais-modes","name":"essais-modes-0a"},
      {"sessionId":"16e96aee-9c02-4528-8ad5-f8fea6e1f6ff","cwd":"/tmp/essais-modes","name":"Corriger la grille"},
      {"sessionId":"26e96aee-9c02-4528-8ad5-f8fea6e1f6ff","cwd":"/tmp/essais-modes","name":"essais-modes-zz"}
    ]"#;
    let list = parse_agent_list(doc);
    assert_eq!(list[0].name, None);
    assert_eq!(list[0].derived_name.as_deref(), Some("essais-modes-0a"));
    assert_eq!(list[1].name.as_deref(), Some("Corriger la grille"));
    assert_eq!(list[2].name.as_deref(), Some("essais-modes-zz"));
}
