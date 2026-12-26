//! Tolerant transcript reader: real lines, broken lines, incremental reading, deduplication.
use shelltown_core::protocol::{
    Block, ContentBlock, Message, MessageOrigin, MessageRole, ToolBlockStatus,
};
use shelltown_core::transcript::{
    mask_message, parse_timestamp_ms, AggConfig, AggState, Aggregator, MessageLookup, ReadOutcome,
    TailReader, ToolOutcome, TranscriptEvent, TurnEvidence, MAX_LINE_BYTES,
};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/transcripts")
        .join(name)
}

fn config() -> AggConfig {
    AggConfig {
        session_id: "ses_test".into(),
        provider_session: "a9a5b089-0613-433c-9a4d-334bc41b3a81".into(),
        subagent_id: None,
        project_root: Some("/Users/example/projets/demo".into()),
        home: "/Users/example".into(),
        keep_content: true,
    }
}

#[derive(Default)]
struct MapStore(HashMap<String, Message>);
impl MessageLookup for MapStore {
    fn load(&mut self, id: &str) -> Option<Message> {
        self.0.get(id).cloned()
    }
}

struct Ingested {
    messages: Vec<Message>,
    events: Vec<TranscriptEvent>,
    state: AggState,
    ignored: u64,
}

/// Reads a file line by line, with an in-memory store, as the engine would.
fn ingest(text: &[u8], cfg: AggConfig) -> Ingested {
    let mut agg = Aggregator::new(cfg, AggState::default());
    let mut store = MapStore::default();
    let mut order: Vec<String> = Vec::new();
    let mut events = Vec::new();
    let mut ignored = 0;
    for line in text.split(|b| *b == b'\n') {
        agg.ingest(line, &mut store, 1_794_000_000_000);
        let batch = agg.finish_batch();
        ignored += batch.lines_ignored;
        events.extend(batch.events);
        for m in batch.messages {
            if !store.0.contains_key(&m.id) {
                order.push(m.id.clone());
            }
            store.0.insert(m.id.clone(), m);
        }
    }
    let messages = order.iter().map(|id| store.0[id].clone()).collect();
    Ingested {
        messages,
        events,
        state: agg.state().clone(),
        ignored,
    }
}

fn tools(m: &Message) -> Vec<&shelltown_core::protocol::ToolBlock> {
    m.blocks
        .iter()
        .filter_map(|b| {
            if let Block::ToolBlock(t) = b {
                Some(t)
            } else {
                None
            }
        })
        .collect()
}

fn all_tools(i: &Ingested) -> Vec<&shelltown_core::protocol::ToolBlock> {
    i.messages.iter().flat_map(tools).collect()
}

fn text_of(m: &Message) -> String {
    m.blocks
        .iter()
        .filter_map(|b| {
            if let Block::TextBlock(t) = b {
                Some(t.text.clone())
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn iso_timestamps_parse_to_milliseconds() {
    assert_eq!(parse_timestamp_ms("1970-01-01T00:00:00.000Z"), Some(0));
    assert_eq!(
        parse_timestamp_ms("2026-11-07T00:49:10.578Z"),
        Some(1_794_012_550_578)
    );
    assert_eq!(
        parse_timestamp_ms("2026-11-07T00:49:10Z"),
        Some(1_794_012_550_000)
    );
    for bad in [
        "",
        "hier",
        "2026-13-07T00:00:00Z",
        "2026-11-07",
        "2026-11-07T25:00:00Z",
        "é",
    ] {
        assert_eq!(parse_timestamp_ms(bad), None, "{bad}");
    }
}

#[test]
fn assistant_lines_are_deduplicated_by_message_id_and_tool_results_join_their_block() {
    let i = ingest(&fs::read(fixture("print-session.jsonl")).unwrap(), config());
    // 1 prompt, 6 replies (7 lines, one of them in two blocks), 1 task notification.
    assert_eq!(i.messages.len(), 8);
    let human = &i.messages[0];
    assert_eq!(human.role, MessageRole::Human);
    assert_eq!(human.origin, MessageOrigin::Terminal);
    assert_eq!(human.ordinal, 0);

    let first = &i.messages[1];
    assert_eq!(first.role, MessageRole::Assistant);
    assert_eq!(first.origin, MessageOrigin::Model);
    assert_eq!(first.blocks.len(), 2, "text and tool merged");
    assert_eq!(text_of(first), "Je regarde le dossier.");
    assert_eq!(first.model.as_deref(), Some("claude-haiku-4-5-20251001"));
    assert_eq!(
        first.usage.as_ref().unwrap().output,
        55,
        "a single usage for the two lines"
    );

    let names: Vec<(&str, ToolBlockStatus)> = all_tools(&i)
        .iter()
        .map(|t| (t.name.as_str(), t.status))
        .collect();
    assert_eq!(
        names,
        vec![
            ("Bash", ToolBlockStatus::Done),
            ("Agent", ToolBlockStatus::Done),
            ("Bash", ToolBlockStatus::Done),
            ("Bash", ToolBlockStatus::Failed),
            ("Bash", ToolBlockStatus::Denied),
        ]
    );
    let ls = all_tools(&i)[0];
    assert_eq!(ls.input.summary.as_deref(), Some("ls"));
    let result = ls.result.as_ref().unwrap();
    assert!(!result.is_error);
    match &result.blocks[0] {
        ContentBlock::CodeBlock(c) => assert_eq!(c.text, "probe.sh"),
        other => panic!("expected code: {other:?}"),
    }
    let failed = all_tools(&i)[3].result.as_ref().unwrap();
    assert!(failed.is_error);
    assert_eq!(failed.exit_code, Some(1));
    // Result only at the end: the transcript has no partial output.
    assert!(all_tools(&i)
        .iter()
        .all(|t| t.output_timing == shelltown_core::protocol::ToolBlockOutputTiming::FinalOnly));
}

#[test]
fn token_usage_is_counted_once_per_message_id() {
    let i = ingest(&fs::read(fixture("print-session.jsonl")).unwrap(), config());
    let mut input = 0;
    let mut output = 0;
    for e in &i.events {
        if let TranscriptEvent::Usage { usage, .. } = e {
            input += usage.input;
            output += usage.output;
        }
    }
    // Values read by hand in the fixture, six distinct messages.
    assert_eq!(output, 55 + 70 + 46 + 47 + 46 + 21);
    assert_eq!(input, 2545 + 2658 + 3069 + 3511 + 3629 + 3737);
}

#[test]
fn signals_follow_the_real_order_of_a_turn() {
    let i = ingest(&fs::read(fixture("print-session.jsonl")).unwrap(), config());
    let kinds: Vec<&str> = i
        .events
        .iter()
        .filter_map(|e| match e {
            TranscriptEvent::TurnStarted { .. } => Some("turn"),
            TranscriptEvent::ToolOpened(_) => Some("open"),
            TranscriptEvent::ToolClosed(_) => Some("close"),
            TranscriptEvent::TurnEnded { .. } => Some("end"),
            _ => None,
        })
        .collect();
    assert_eq!(kinds[..3], ["turn", "open", "close"]);
    assert_eq!(kinds.iter().filter(|k| **k == "open").count(), 5);
    assert_eq!(kinds.iter().filter(|k| **k == "close").count(), 5);
    assert_eq!(kinds.last(), Some(&"end"));
    assert!(i.state.open_tools.is_empty(), "all tools are closed");

    let outcomes: Vec<ToolOutcome> = i
        .events
        .iter()
        .filter_map(|e| {
            if let TranscriptEvent::ToolClosed(c) = e {
                Some(c.outcome)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        outcomes,
        vec![
            ToolOutcome::Done,
            ToolOutcome::Done,
            ToolOutcome::Done,
            ToolOutcome::Failed,
            ToolOutcome::Denied
        ]
    );
    assert!(i.events.iter().any(|e| matches!(
        e,
        TranscriptEvent::TurnEnded {
            evidence: TurnEvidence::EndTurn,
            ..
        }
    )));
    assert!(i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::Cost { usd, .. } if (*usd - 0.028469).abs() < 1e-9)));
}

#[test]
fn task_notification_is_never_presented_as_written_by_a_person() {
    let i = ingest(&fs::read(fixture("print-session.jsonl")).unwrap(), config());
    let notes: Vec<&Message> = i
        .messages
        .iter()
        .filter(|m| m.origin == MessageOrigin::TaskNotification)
        .collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].role, MessageRole::System);
    assert!(!text_of(notes[0]).contains("<task-notification>"));
    assert!(i.events.iter().any(|e| matches!(e, TranscriptEvent::TaskNotification { task_id, status, .. } if task_id == "a7350bb7f8f3cb431" && status == "completed")));
    assert!(i.events.iter().any(|e| matches!(
        e,
        TranscriptEvent::TurnStarted {
            origin: MessageOrigin::TaskNotification,
            ..
        }
    )));
}

#[test]
fn origin_kind_of_the_line_says_who_spoke() {
    let line = |kind: &str, text: &str| {
        serde_json::json!({
            "type": "user", "timestamp": "2026-11-07T00:49:23.259Z", "uuid": "u1", "origin": {"kind": kind},
            "message": {"role": "user", "content": text},
        })
        .to_string()
    };
    let human = ingest(line("human", "bonjour").as_bytes(), config());
    assert_eq!(human.messages[0].origin, MessageOrigin::Terminal);
    let peer = ingest(line("peer", "fais ceci").as_bytes(), config());
    assert_eq!(peer.messages[0].origin, MessageOrigin::PeerMessage);
    assert!(
        peer.messages[0]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::NoticeBlock(n) if n.label.code == "notice.peer_message")),
        "presented honestly"
    );
    let other = ingest(line("coordinator", "x").as_bytes(), config());
    assert_eq!(other.messages[0].origin, MessageOrigin::Unknown);
    let note = ingest(
        line(
            "task-notification",
            "<task-id>a1</task-id><status>failed</status>",
        )
        .as_bytes(),
        config(),
    );
    assert_eq!(note.messages[0].origin, MessageOrigin::TaskNotification);
    assert!(note.events.iter().any(
        |e| matches!(e, TranscriptEvent::TaskNotification { status, .. } if status == "failed")
    ));
}

#[test]
fn compaction_title_and_local_commands_are_understood() {
    let i = ingest(&fs::read(fixture("with-compact.jsonl")).unwrap(), config());
    assert!(i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::Title { text, custom: true } if text == "nom test")));
    let notice = i.messages.iter().find_map(|m| {
        m.blocks.iter().find_map(|b| {
            if let Block::NoticeBlock(n) = b {
                (n.label.code == "notice.compact_boundary").then_some(n)
            } else {
                None
            }
        })
    });
    let notice = notice.expect("compaction limit present");
    assert_eq!(notice.label.params.as_ref().unwrap()["pre"], 6107);
    assert!(i.ignored > 0, "internal lines are counted, not lost");
    // Claude Code's internal preamble does not reach the chat.
    assert!(!i
        .messages
        .iter()
        .any(|m| text_of(m).contains("local-command-caveat")));
    // A compaction is not an error.
    assert!(!i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::ApiError { .. })));
}

#[test]
fn large_output_is_truncated_and_its_path_is_reduced_to_a_file_name() {
    let i = ingest(&fs::read(fixture("large-output.jsonl")).unwrap(), config());
    let t = all_tools(&i)[0];
    let result = t.result.as_ref().unwrap();
    assert!(result.truncated);
    let persisted = i.events.iter().find_map(|e| {
        if let TranscriptEvent::PersistedOutput {
            file_name, size, ..
        } = e
        {
            Some((file_name.clone(), *size))
        } else {
            None
        }
    });
    assert_eq!(
        persisted,
        Some(("brhz4eaqw.txt".to_string(), Some(274_890)))
    );
    let json = serde_json::to_string(&i.messages).unwrap();
    assert!(
        !json.contains("/Users/example/.claude/projects"),
        "internal path sent to a client"
    );
    assert_eq!(
        result.full_media.as_ref().unwrap().origin,
        shelltown_core::protocol::MediaRefOrigin::ToolResult
    );
}

#[test]
fn sec_persisted_output_path_scope() {
    // The path comes from the transcript: hostile. Only a strict file name is kept, never a folder.
    for (path, want) in [
        ("/Users/x/.ssh/id_rsa", None),
        ("../../../../etc/passwd", None),
        ("/etc/passwd.txt", Some("passwd.txt")),
        ("/a/b/c.txt/../../etc/hosts", None),
        ("tool-results/\u{1b}[2J.txt", None),
        ("/a/b/ok-name_1.txt", Some("ok-name_1.txt")),
    ] {
        let line = serde_json::json!({
            "type": "user",
            "timestamp": "2026-11-07T00:49:23.259Z",
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "<persisted-output>\nOutput too large"}]},
            "toolUseResult": {"stdout": "x", "persistedOutputPath": path, "persistedOutputSize": 10},
        });
        let i = ingest(line.to_string().as_bytes(), config());
        let got = i.events.iter().find_map(|e| {
            if let TranscriptEvent::PersistedOutput { file_name, .. } = e {
                Some(file_name.clone())
            } else {
                None
            }
        });
        assert_eq!(got.as_deref(), want, "{path}");
    }
}

#[test]
fn two_writers_in_one_file_are_detected() {
    let i = ingest(&fs::read(fixture("two-writers.jsonl")).unwrap(), config());
    assert!(i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::TwoWriters)));
    let single = ingest(&fs::read(fixture("print-session.jsonl")).unwrap(), config());
    assert!(!single
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::TwoWriters)));
}

#[test]
fn subagent_transcript_keeps_its_id_and_its_own_order() {
    let mut cfg = config();
    cfg.subagent_id = Some("a7350bb7f8f3cb431".into());
    let i = ingest(
        &fs::read(fixture("print-session.subagent.jsonl")).unwrap(),
        cfg,
    );
    assert!(i
        .messages
        .iter()
        .all(|m| m.subagent_id.as_deref() == Some("a7350bb7f8f3cb431")));
    assert_eq!(i.messages[0].ordinal, 0);
    assert_eq!(i.messages.len(), 4);
    assert!(i
        .events
        .iter()
        .all(|e| !matches!(e, TranscriptEvent::ToolOpened(o) if o.subagent.is_none())));
    assert!(i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::TurnEnded { .. })));
}

#[test]
fn interrupt_marker_is_a_notice_not_a_message_from_a_person() {
    let line = serde_json::json!({
        "type": "user", "timestamp": "2026-11-07T00:49:23.259Z",
        "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user for tool use]"}]},
    });
    let i = ingest(line.to_string().as_bytes(), config());
    assert!(i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::Interrupted { .. })));
    assert!(!i.messages.iter().any(|m| m.role == MessageRole::Human));
}

#[test]
fn api_error_line_gives_the_error_signal() {
    let line = serde_json::json!({
        "type": "assistant", "isApiErrorMessage": true, "timestamp": "2026-11-07T00:49:23.259Z",
        "message": {"id": "e1", "role": "assistant", "model": "<synthetic>", "content": [{"type": "text", "text": "API Error: 529 overloaded"}]},
    });
    let i = ingest(line.to_string().as_bytes(), config());
    assert!(i
        .events
        .iter()
        .any(|e| matches!(e, TranscriptEvent::ApiError { .. })));
    assert_eq!(
        i.messages[0].status,
        shelltown_core::protocol::MessageStatus::Error
    );
    assert_eq!(i.messages[0].model, None, "`<synthetic>` is not a model");
}

#[test]
fn hostile_content_is_neutralized_and_unknown_blocks_are_reported() {
    let line = serde_json::json!({
        "type": "assistant", "timestamp": "2026-11-07T00:49:23.259Z",
        "message": {"id": "h1", "role": "assistant", "content": [
            {"type": "text", "text": "ok\u{1b}]52;c;ZXZpbA==\u{7}\u{1b}[31m rouge"},
            {"type": "bloc_du_futur", "x": 1},
        ]},
    });
    let i = ingest(line.to_string().as_bytes(), config());
    let m = &i.messages[0];
    assert_eq!(text_of(m), "ok rouge");
    assert!(m.blocks.iter().any(|b| matches!(b, Block::UnsupportedBlock(u) if u.source_type.as_deref() == Some("bloc_du_futur"))));
}

#[test]
fn sec_web_media_scope_paths_and_remote_images_never_become_media() {
    use shelltown_core::protocol::ImageBlockState::*;
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    let line = serde_json::json!({
        "type": "user", "timestamp": "2026-11-07T00:49:23.259Z",
        "message": {"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png}},
            {"type": "image", "source": {"type": "url", "url": "https://evil.example/p.png?x=1"}},
            {"type": "image", "source": {"type": "file", "path": "/Users/x/.ssh/id_rsa"}},
        ]},
    });
    let i = ingest(line.to_string().as_bytes(), config());
    let images: Vec<_> = i.messages[0]
        .blocks
        .iter()
        .filter_map(|b| {
            if let Block::ImageBlock(x) = b {
                Some(x)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(images.len(), 3);
    assert_eq!(images[0].state, Available);
    assert_eq!(images[0].media.as_ref().unwrap().mime, "image/png");
    assert_eq!(images[1].state, BlockedRemote);
    assert_eq!(images[1].remote_host.as_deref(), Some("evil.example"));
    assert!(images[1].media.is_none());
    assert_eq!(images[2].state, BlockedScope);
    assert!(images[2].media.is_none());
    assert_eq!(
        i.events
            .iter()
            .filter(|e| matches!(e, TranscriptEvent::MediaInline { .. }))
            .count(),
        1
    );
    assert!(!serde_json::to_string(&i.messages)
        .unwrap()
        .contains("id_rsa"));
}

#[test]
fn sec_web_no_svg_media() {
    use base64_for_test::encode;
    let cases = [
        (
            "image/svg+xml",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>".to_vec(),
        ),
        // The announced type lies: the content decides.
        ("image/png", b"<svg onload=alert(1)>".to_vec()),
        ("text/html", b"<html>".to_vec()),
    ];
    for (mime, bytes) in cases {
        let line = serde_json::json!({
            "type": "user", "timestamp": "2026-11-07T00:49:23.259Z",
            "message": {"role": "user", "content": [{"type": "image", "source": {"type": "base64", "media_type": mime, "data": encode(&bytes)}}]},
        });
        let i = ingest(line.to_string().as_bytes(), config());
        let block = i.messages[0]
            .blocks
            .iter()
            .find_map(|b| {
                if let Block::ImageBlock(x) = b {
                    Some(x)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(
            block.state,
            shelltown_core::protocol::ImageBlockState::RefusedType,
            "{mime}"
        );
        assert!(block.media.is_none());
        assert!(!i
            .events
            .iter()
            .any(|e| matches!(e, TranscriptEvent::MediaInline { .. })));
    }
}

mod base64_for_test {
    pub fn encode(bytes: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = (u32::from(chunk[0]) << 16)
                | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
                | u32::from(*chunk.get(2).unwrap_or(&0));
            out.push(T[(n >> 18) as usize & 63] as char);
            out.push(T[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                T[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                T[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }
}

#[test]
fn count_only_mode_keeps_signals_and_drops_all_content() {
    let mut cfg = config();
    cfg.keep_content = false;
    let i = ingest(&fs::read(fixture("print-session.jsonl")).unwrap(), cfg);
    assert!(i.messages.is_empty(), "no message kept");
    assert_eq!(
        i.events
            .iter()
            .filter(|e| matches!(e, TranscriptEvent::ToolOpened(_)))
            .count(),
        5
    );
    let debug = format!("{:?}", i.events);
    for leak in ["SCENARIO", "probe.sh", "missing-file", "Termine t1"] {
        assert!(!debug.contains(leak), "content retained: {leak}");
    }
}

#[test]
fn state_survives_a_restart_in_the_middle_of_a_file() {
    // Resuming with the persisted state gives the same messages as a single-pass read.
    let text = fs::read(fixture("print-session.jsonl")).unwrap();
    let lines: Vec<&[u8]> = text.split(|b| *b == b'\n').collect();
    let whole = ingest(&text, config());
    for cut in [3, 17, 20, 30] {
        let mut store = MapStore::default();
        let mut agg = Aggregator::new(config(), AggState::default());
        let run = |agg: &mut Aggregator, store: &mut MapStore, part: &[&[u8]]| {
            for line in part {
                agg.ingest(line, store, 1_794_000_000_000);
                for m in agg.finish_batch().messages {
                    store.0.insert(m.id.clone(), m);
                }
            }
        };
        run(&mut agg, &mut store, &lines[..cut]);
        let saved = serde_json::to_string(agg.state()).unwrap();
        let restored: AggState = serde_json::from_str(&saved).unwrap();
        let mut agg = Aggregator::new(config(), restored);
        run(&mut agg, &mut store, &lines[cut..]);
        assert_eq!(store.0.len(), whole.messages.len(), "cut at {cut}");
        for m in &whole.messages {
            assert_eq!(&store.0[&m.id], m, "cut at {cut}");
        }
    }
}

#[test]
fn sec_masking_covers_every_text_of_a_message_and_counts() {
    let secret = concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    let line = serde_json::json!({
        "type": "assistant", "timestamp": "2026-11-07T00:49:23.259Z",
        "message": {"id": "s1", "role": "assistant", "content": [
            {"type": "text", "text": format!("clé {secret}")},
            {"type": "thinking", "thinking": format!("je pense {secret}")},
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": format!("curl -H 'x: {secret}' https://e.example"), "description": "appel"}},
        ]},
    });
    let result = serde_json::json!({
        "type": "user", "timestamp": "2026-11-07T00:49:24.000Z",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": format!("sortie {secret}")}]},
    });
    let text = format!("{line}\n{result}\n");
    let i = ingest(text.as_bytes(), config());
    let mut m = i.messages[0].clone();
    mask_message(&mut m);
    let json = serde_json::to_string(&m).unwrap();
    assert!(!json.contains(secret), "{json}");
    assert_eq!(
        m.redactions, 6,
        "text, reasoning, input summary, command, result summary, output"
    );
    // Idempotent: reading it again recounts nothing.
    let before = m.redactions;
    mask_message(&mut m);
    assert_eq!(m.redactions, before);
}

#[test]
fn sec_tolerant_reader_fuzz() {
    // Mutated real lines, and random bytes: never a panic, and the state stays serializable.
    let mut seed: u64 = 0xdead_beef_cafe_f00d;
    let mut rng = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut corpus = Vec::new();
    for name in [
        "print-session.jsonl",
        "interactive-session.jsonl",
        "with-compact.jsonl",
        "large-output.jsonl",
        "two-writers.jsonl",
        "print-session.subagent.jsonl",
    ] {
        let text = fs::read(fixture(name)).unwrap();
        corpus.extend(
            text.split(|b| *b == b'\n')
                .filter(|l| l.len() < 20_000)
                .map(<[u8]>::to_vec),
        );
    }
    let mut agg = Aggregator::new(config(), AggState::default());
    let mut store = MapStore::default();
    for _ in 0..4_000 {
        let mut line = corpus[(rng() as usize) % corpus.len()].clone();
        match rng() % 5 {
            0 => {
                if !line.is_empty() {
                    let at = (rng() as usize) % line.len();
                    line[at] = rng() as u8;
                }
            }
            1 => line.truncate((rng() as usize) % (line.len() + 1)),
            2 => {
                let v = String::from_utf8_lossy(&line)
                    .replace("\"message\"", "\"mess\"")
                    .replace("\"content\"", "\"content2\"");
                line = v.into_bytes();
            }
            3 => {
                let v = String::from_utf8_lossy(&line).replace(":\"", ":[{\"a\":\"");
                line = v.into_bytes();
            }
            _ => line = (0..(rng() % 200)).map(|_| rng() as u8).collect(),
        }
        agg.ingest(&line, &mut store, 1);
        for m in agg.finish_batch().messages {
            store.0.insert(m.id.clone(), m);
        }
    }
    assert!(serde_json::to_string(agg.state()).is_ok());
    // Unexpected field types: none of this breaks anything.
    for odd in [
        r#"{"type":"assistant","message":{"id":12,"content":"pas une liste","usage":"x"}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":{},"name":[],"input":3}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":5,"content":{"a":1}}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"image","source":{"type":"base64","data":"!!!"}}]}}"#,
        r#"{"type":"system","subtype":7}"#,
        r#"{"type":["x"]}"#,
        r"[]",
        r"null",
        "",
    ] {
        agg.ingest(odd.as_bytes(), &mut store, 1);
    }
}

// --- Incremental reading ------------------------------------------------------------------------

struct TmpFile(PathBuf, fs::File);
fn tmp_file(name: &str) -> TmpFile {
    let path = std::env::temp_dir().join(format!(
        "shelltown-tail-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let file = fs::File::create(&path).unwrap();
    TmpFile(path, file)
}
impl Drop for TmpFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn read_lines(tail: &mut TailReader, path: &std::path::Path) -> (Vec<Vec<u8>>, ReadOutcome) {
    let file = fs::File::open(path).unwrap();
    let mut lines = Vec::new();
    let outcome = tail
        .read_some(&file, 1 << 30, &mut |l: &[u8]| lines.push(l.to_vec()))
        .unwrap();
    (lines, outcome)
}

#[test]
fn tail_reads_only_what_was_appended() {
    let mut t = tmp_file("append");
    t.1.write_all(b"un\ndeux\n").unwrap();
    let mut tail = TailReader::new(0);
    let (lines, outcome) = read_lines(&mut tail, &t.0);
    assert_eq!(lines, vec![b"un".to_vec(), b"deux".to_vec()]);
    assert_eq!(outcome, ReadOutcome::CaughtUp);
    assert_eq!(tail.consumed(), 8);
    assert_eq!(tail.stats.bytes_read, 8);

    t.1.write_all(b"trois\n").unwrap();
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(lines, vec![b"trois".to_vec()]);
    assert_eq!(tail.stats.bytes_read, 14, "never read again: L1");
    assert_eq!(tail.stats.full_rereads, 0);

    let (lines, _) = read_lines(&mut tail, &t.0);
    assert!(lines.is_empty());
    assert_eq!(tail.stats.bytes_read, 14);
}

#[test]
fn final_partial_line_waits_for_its_end() {
    let mut t = tmp_file("partial");
    t.1.write_all(b"complete\n{\"type\":\"as").unwrap();
    let mut tail = TailReader::new(0);
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(lines, vec![b"complete".to_vec()]);
    assert_eq!(
        tail.consumed(),
        9,
        "the cursor stops after the last complete line"
    );
    t.1.write_all(b"sistant\"}\n").unwrap();
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(lines, vec![b"{\"type\":\"assistant\"}".to_vec()]);
    assert_eq!(
        tail.stats.bytes_read, 30,
        "9 + 11 + 10: the part already read is not read again"
    );
}

#[test]
fn resuming_from_a_saved_offset_skips_what_was_read() {
    let mut t = tmp_file("reprise");
    t.1.write_all(b"un\ndeux\ntrois\n").unwrap();
    let mut tail = TailReader::new(3);
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(lines, vec![b"deux".to_vec(), b"trois".to_vec()]);
}

#[test]
fn long_real_line_passes() {
    let mut t = tmp_file("longue");
    let long = vec![b'x'; 156 * 1024];
    t.1.write_all(&long).unwrap();
    t.1.write_all(b"\nfin\n").unwrap();
    let mut tail = TailReader::new(0);
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].len(), 156 * 1024);
    assert_eq!(tail.stats.longest_line, 156 * 1024);
}

#[test]
fn sec_tolerant_reader_huge_line() {
    let mut t = tmp_file("geante");
    t.1.write_all(b"avant\n").unwrap();
    let chunk = vec![b'y'; 1 << 20];
    for _ in 0..(MAX_LINE_BYTES / (1 << 20) + 2) {
        t.1.write_all(&chunk).unwrap();
    }
    t.1.write_all(b"\napres\n").unwrap();
    let mut tail = TailReader::new(0);
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(
        lines,
        vec![b"avant".to_vec(), b"apres".to_vec()],
        "the giant line is counted and ignored"
    );
    assert_eq!(tail.stats.lines_too_long, 1);
    assert!(
        tail.buffer_capacity() < 2 * 1024 * 1024,
        "memory released: {}",
        tail.buffer_capacity()
    );
}

#[test]
fn budget_limits_one_slice_and_says_there_is_more() {
    let mut t = tmp_file("budget");
    for i in 0..1000 {
        writeln!(t.1, "ligne {i}").unwrap();
    }
    let mut tail = TailReader::new(0);
    let file = fs::File::open(&t.0).unwrap();
    let mut seen = 0;
    let first = tail.read_some(&file, 1024, &mut |_| seen += 1).unwrap();
    assert_eq!(first, ReadOutcome::More);
    assert!(seen > 0 && seen < 1000);
    while tail.read_some(&file, 1024, &mut |_| seen += 1).unwrap() == ReadOutcome::More {}
    assert_eq!(seen, 1000);
}

#[test]
fn truncated_or_replaced_file_restarts_and_is_counted() {
    let mut t = tmp_file("tronque");
    t.1.write_all(b"un\ndeux\n").unwrap();
    let mut tail = TailReader::new(0);
    read_lines(&mut tail, &t.0);
    fs::write(&t.0, b"neuf\n").unwrap();
    let (lines, outcome) = read_lines(&mut tail, &t.0);
    assert_eq!(lines, vec![b"neuf".to_vec()]);
    assert_eq!(outcome, ReadOutcome::Restarted);
    assert_eq!(tail.stats.full_rereads, 1);

    // Replaced by another, larger file: same effect.
    let other = tmp_file("autre");
    fs::write(&other.0, b"a\nb\nc\nd\ne\nf\ng\nh\n").unwrap();
    fs::rename(&other.0, &t.0).unwrap();
    let (lines, _) = read_lines(&mut tail, &t.0);
    assert_eq!(lines.len(), 8);
    assert_eq!(tail.stats.full_rereads, 2);
}

fn jsonl(lines: &[serde_json::Value]) -> Vec<u8> {
    lines
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes()
}

fn assistant_tool(n: u32, name: &str, input: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant", "uuid": format!("a{n}"), "timestamp": format!("2026-11-07T00:44:{:02}.000Z", n),
        "sessionId": "914b762a-631b-4329-a2bd-56c956e012d8",
        "message": {"role": "assistant", "id": format!("m{n}"), "content": [{"type": "tool_use", "id": format!("toolu_{n}"), "name": name, "input": input}]}
    })
}

fn tool_result(n: u32, text: &str, is_error: bool) -> serde_json::Value {
    serde_json::json!({
        "type": "user", "uuid": format!("u{n}"), "timestamp": format!("2026-11-07T00:45:{:02}.000Z", n),
        "sessionId": "914b762a-631b-4329-a2bd-56c956e012d8",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": format!("toolu_{n}"), "content": text, "is_error": is_error}]}
    })
}

#[test]
fn a_transcript_becomes_a_review_of_its_edits_and_checks() {
    use shelltown_core::protocol::{ChangedFileChange, CheckRunOutcome};
    use shelltown_core::review::ReviewBuilder;
    let root = "/Users/example/projets/demo";
    let text = jsonl(&[
        assistant_tool(
            1,
            "Edit",
            serde_json::json!({"file_path": format!("{root}/src/a.rs"), "old_string": "let a = 1;", "new_string": "let a = 2;\nlet b = 3;"}),
        ),
        tool_result(1, "The file has been updated", false),
        assistant_tool(
            2,
            "MultiEdit",
            serde_json::json!({"file_path": format!("{root}/src/a.rs"), "edits": [
            {"old_string": "fn x()", "new_string": "fn y()"}, {"old_string": "// todo", "new_string": ""}]}),
        ),
        tool_result(2, "Applied 2 edits", false),
        assistant_tool(
            3,
            "Write",
            serde_json::json!({"file_path": format!("{root}/notes.md"), "content": "# Notes\n\ntext"}),
        ),
        tool_result(
            3,
            "File created successfully at: /Users/example/projets/demo/notes.md",
            false,
        ),
        assistant_tool(
            4,
            "NotebookEdit",
            serde_json::json!({"notebook_path": format!("{root}/n.ipynb"), "new_source": "print(1)", "edit_mode": "replace", "cell_id": "c1"}),
        ),
        tool_result(4, "Updated cell", false),
        assistant_tool(
            5,
            "Edit",
            serde_json::json!({"file_path": format!("{root}/src/b.rs"), "old_string": "q", "new_string": "r"}),
        ),
        tool_result(5, "String to replace not found in file", true),
        assistant_tool(
            6,
            "Bash",
            serde_json::json!({"command": "cargo test -p demo"}),
        ),
        tool_result(
            6,
            "Exit code 101\nthread 'main' panicked at src/a.rs:3\nassertion failed",
            true,
        ),
        assistant_tool(
            7,
            "Bash",
            serde_json::json!({"command": "cargo test -p demo"}),
        ),
        tool_result(7, "test result: ok. 3 passed", false),
        assistant_tool(8, "Bash", serde_json::json!({"command": "npm run lint"})),
    ]);
    let ingested = ingest(&text, config());
    let mut builder = ReviewBuilder::new();
    for m in &ingested.messages {
        builder.push(m);
    }
    let review = builder.finish();
    let paths: Vec<_> = review
        .files
        .iter()
        .map(|f| f.path.display.as_str())
        .collect();
    assert_eq!(
        paths,
        vec!["src/a.rs", "notes.md", "n.ipynb"],
        "relative paths, the failed edit left out"
    );
    let a = &review.files[0];
    assert_eq!((a.edits, a.added, a.removed), (2, 3, 3));
    assert_eq!(
        a.hunks.len(),
        3,
        "the edit, then the two pieces of the multi-edit"
    );
    assert_eq!(a.hunks[1].lines, vec!["-fn x()", "+fn y()"]);
    assert_eq!(review.files[1].change, ChangedFileChange::Create);
    assert_eq!(review.files[2].hunks[0].lines, vec!["+print(1)"]);
    let outcomes: Vec<_> = review
        .checks
        .iter()
        .map(|c| (c.command.as_str(), c.outcome, c.exit_code))
        .collect();
    assert_eq!(
        outcomes,
        vec![
            ("cargo test -p demo", CheckRunOutcome::Failed, Some(101)),
            ("cargo test -p demo", CheckRunOutcome::Passed, Some(0)),
            ("npm run lint", CheckRunOutcome::NoResult, None),
        ]
    );
    assert!(review.checks[0]
        .tail
        .as_deref()
        .unwrap()
        .contains("assertion failed"));
}
