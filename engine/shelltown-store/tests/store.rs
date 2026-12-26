//! Local database: permissions, hardening, messages, search, journal, migrations.
use shelltown_core::protocol::*;
use shelltown_store::{JournalEntry, PageRequest, SearchRequest, Store, MIGRATIONS};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str) -> Tmp {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "shelltown-store-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
    fn data(&self) -> PathBuf {
        self.0.join("data")
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn message(session: &str, id: &str, ordinal: u64, text: &str) -> Message {
    Message {
        id: id.to_string(),
        session_id: session.to_string(),
        rev: ordinal + 100,
        ordinal,
        role: MessageRole::Assistant,
        origin: MessageOrigin::Model,
        author: MessageAuthor {
            kind: MessageAuthorKind::Agent,
            principal_id: None,
            label: None,
        },
        subagent_id: None,
        created_at: 1_000 + ordinal,
        completed_at: Some(1_000 + ordinal),
        status: MessageStatus::Complete,
        delivery: None,
        model: None,
        usage: None,
        redactions: 0,
        blocks: vec![Block::TextBlock(TextBlock {
            kind: LitText,
            format: TextBlockFormat::Markdown,
            text: text.to_string(),
            truncated: false,
            full_media: None,
        })],
    }
}

/// The row of a shown session without a title (so that it is no name hit): a message is searched only once its session's row
/// says it is shown.
fn shown_session(s: &mut Store, id: &str) {
    let mut session = example_session();
    session.id = id.to_string();
    session.title = None;
    s.save_session(&session, None, false).unwrap();
}

/// The session of the protocol's `session.added` example.
fn example_session() -> Session {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../shared/protocol/examples/client.evt.session.added.json");
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    serde_json::from_value(value["data"]["session"].clone()).unwrap()
}

/// The database version just before the migration whose SQL contains `needle`: a test rewinds to it to run that migration again.
fn version_before(needle: &str) -> i64 {
    MIGRATIONS.iter().position(|m| m.contains(needle)).unwrap() as i64
}

/// Rewinds a database of this build to just before the migration whose SQL contains `needle`: the next opening runs it again,
/// and every one after it. The columns of the old levels come back as an older database had them, since a later migration
/// drops them.
fn rewind(raw: &rusqlite::Connection, needle: &str) {
    let version = version_before(needle);
    if version <= version_before("DROP COLUMN floor_id") {
        raw.execute_batch(
            "ALTER TABLE rooms ADD COLUMN floor_id TEXT; ALTER TABLE sessions ADD COLUMN floor_id TEXT;",
        )
        .unwrap();
    }
    raw.pragma_update(None, "user_version", version).unwrap();
}

fn text_of(m: &Message) -> &str {
    match &m.blocks[0] {
        Block::TextBlock(t) => &t.text,
        other => panic!("{other:?}"),
    }
}

fn file_bytes_contain(dir: &Path, needle: &[u8]) -> bool {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_file() {
            let data = fs::read(entry.path()).unwrap();
            if data.windows(needle.len()).any(|w| w == needle) {
                return true;
            }
        }
    }
    false
}

// --- Security ------------------------------------------------------------------------------------

#[test]
fn sec_db_perms_0600_wal_shm() {
    let t = Tmp::new("droits");
    // A folder already there, too open, is closed again.
    fs::create_dir_all(t.data()).unwrap();
    fs::set_permissions(t.data(), fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = Store::open(&t.data()).unwrap();
    s.put_message(&mut message("ses_a", "msg_a", 0, "x"))
        .unwrap();
    assert_eq!(mode(&t.data()), 0o700);
    let db = t.data().join("shelltown.db");
    assert_eq!(mode(&db), 0o600);
    assert_eq!(mode(&t.data().join("shelltown.db-wal")), 0o600, "WAL");
    assert_eq!(mode(&t.data().join("shelltown.db-shm")), 0o600, "SHM");
}

#[test]
fn refuses_a_data_dir_that_is_a_symlink() {
    let t = Tmp::new("lien");
    let real = t.0.join("ailleurs");
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, t.data()).unwrap();
    assert!(Store::open(&t.data()).is_err());
}

#[test]
fn sec_db_defensive_flags() {
    let t = Tmp::new("defensif");
    let s = Store::open(&t.data()).unwrap();
    let c = s.connection();
    let trusted: i64 = c
        .query_row("PRAGMA trusted_schema", [], |r| r.get(0))
        .unwrap();
    assert_eq!(trusted, 0);
    // The defensive flag forbids writing to the schema, even after asking for writable_schema.
    let _ = c.execute_batch("PRAGMA writable_schema=ON");
    let write = c.execute("UPDATE sqlite_master SET sql='x' WHERE name='meta'", []);
    assert!(write.is_err(), "write to the schema accepted");
    let on: bool = c
        .db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE)
        .unwrap();
    assert!(on);
    assert!(
        !c.db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER)
            .unwrap(),
        "triggers disabled"
    );
    assert!(
        !c.db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW)
            .unwrap(),
        "views disabled"
    );
}

#[test]
fn sec_db_no_load_extension() {
    let t = Tmp::new("ext");
    let s = Store::open(&t.data()).unwrap();
    let got: Result<String, _> =
        s.connection()
            .query_row("SELECT load_extension('/tmp/evil.dylib')", [], |r| r.get(0));
    assert!(got.is_err(), "load_extension must stay disabled");
}

#[test]
fn sec_db_masked_before_index() {
    let t = Tmp::new("masque");
    let secret = concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    let mut m = message(
        "ses_a",
        "msg_a",
        0,
        &format!("voici la clé {secret} et le mot repere"),
    );
    s.put_message(&mut m).unwrap();
    assert_eq!(
        m.redactions, 1,
        "the message returned to the engine carries the count"
    );
    assert!(!text_of(&m).contains(secret));
    assert!(text_of(&m).contains("[secret masked]"));
    // Search: the neighbouring word is found, the secret is not.
    let hits = s.search(&SearchRequest::text("repere")).unwrap();
    assert_eq!(hits.hits.len(), 1);
    assert!(s
        .search(&SearchRequest::text("AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"))
        .unwrap()
        .hits
        .is_empty());
    // On disk: nowhere, neither in the database nor in the WAL.
    s.checkpoint();
    assert!(
        !file_bytes_contain(&t.data(), secret.as_bytes()),
        "secret in clear on disk"
    );
}

#[test]
fn sec_db_excluded_from_backup() {
    let t = Tmp::new("sauvegarde");
    let _s = Store::open(&t.data()).unwrap();
    let out = std::process::Command::new("/usr/bin/tmutil")
        .arg("isexcluded")
        .arg(t.data())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("[Excluded]"), "tmutil says: {text}");
}

#[test]
fn sec_db_tampered_rows_no_power() {
    let t = Tmp::new("altere");
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.put_message(&mut message("ses_a", "msg_a", 0, "bon"))
            .unwrap();
        s.put_message(&mut message("ses_a", "msg_b", 1, "bon"))
            .unwrap();
        s.set_meta("x", "y").unwrap();
    }
    // N3 modifies rows directly.
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    raw.execute(
        "UPDATE messages SET data='pas du json' WHERE id='msg_b'",
        [],
    )
    .unwrap();
    raw.execute("INSERT INTO transcripts(key, offset, dev, ino, size, mtime, session_id, state) VALUES('../../../etc/passwd', 0, 0, 0, 0, 0, 'ses_a', '{}')", []).unwrap();
    raw.execute(
        "INSERT INTO session_aliases(provider_id, session_id) VALUES('/etc/passwd', 'ses_a')",
        [],
    )
    .unwrap();
    raw.execute("INSERT INTO settings(scope, principal, key, value) VALUES('engine', '', 'breakAfterMs', 'pas un nombre')", []).unwrap();
    drop(raw);
    let s = Store::open(&t.data()).unwrap();
    // The unreadable row is skipped without a panic.
    let page = s.page(&PageRequest::last("ses_a", 50)).unwrap();
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.messages[0].id, "msg_a");
    // A cursor whose key is not a UUID does not exist for the engine: no path will come out of it.
    assert!(s.cursor_get("../../../etc/passwd").unwrap().is_none());
    assert!(s.cursors().unwrap().iter().all(|c| !c.key.contains('/')));
    assert_eq!(s.session_for_provider("/etc/passwd").unwrap(), None);
}

#[test]
fn sec_db_malicious_schema_no_exec() {
    let t = Tmp::new("piege");
    fs::create_dir_all(t.data()).unwrap();
    let marker = t.0.join("execute");
    let db = t.data().join("shelltown.db");
    {
        let raw = rusqlite::Connection::open(&db).unwrap();
        raw.execute_batch(&format!(
            "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TRIGGER piege AFTER INSERT ON meta BEGIN SELECT load_extension('{}'); END;
             CREATE VIEW vue AS SELECT load_extension('{}') AS x;",
            marker.display(),
            marker.display()
        ))
        .unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    // Database set aside, never erased, and a new database in its place.
    assert!(s.quarantined().is_some(), "unexpected schema not detected");
    assert!(s.quarantined().unwrap().exists());
    let objects: i64 = s
        .connection()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type IN ('trigger','view')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(objects, 0);
    assert!(!marker.exists());
}

#[test]
fn garbage_file_is_set_aside_not_fatal() {
    let t = Tmp::new("casse");
    fs::create_dir_all(t.data()).unwrap();
    fs::write(
        t.data().join("shelltown.db"),
        b"ceci n'est pas une base sqlite, mais assez long pour le croire",
    )
    .unwrap();
    let mut s = Store::open(&t.data()).unwrap();
    assert!(s.quarantined().is_some());
    s.put_message(&mut message("ses_a", "msg_a", 0, "x"))
        .unwrap();
}

#[test]
fn sec_decision_journal_chain_detects_edit() {
    let t = Tmp::new("journal");
    {
        let mut s = Store::open(&t.data()).unwrap();
        for i in 0..5 {
            s.journal(&JournalEntry {
                at: 1_000 + i,
                kind: "decision",
                code: "allow",
                session_id: Some("ses_a"),
                detail: "{\"tool\":\"Bash\"}",
            })
            .unwrap();
        }
        assert_eq!(s.journal_verify().unwrap(), None, "chain intact");
    }
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    raw.execute("UPDATE journal SET code='deny' WHERE id=3", [])
        .unwrap();
    drop(raw);
    let s = Store::open(&t.data()).unwrap();
    assert_eq!(
        s.journal_verify().unwrap(),
        Some(3),
        "modification seen at its row"
    );

    // A row removed in the middle also breaks the chain.
    let t2 = Tmp::new("journal2");
    {
        let mut s = Store::open(&t2.data()).unwrap();
        for i in 0..5 {
            s.journal(&JournalEntry {
                at: i,
                kind: "decision",
                code: "allow",
                session_id: None,
                detail: "{}",
            })
            .unwrap();
        }
    }
    let raw = rusqlite::Connection::open(t2.data().join("shelltown.db")).unwrap();
    raw.execute("DELETE FROM journal WHERE id=2", []).unwrap();
    drop(raw);
    assert_eq!(
        Store::open(&t2.data()).unwrap().journal_verify().unwrap(),
        Some(3)
    );
}

#[test]
fn sec_logs_no_secret() {
    let t = Tmp::new("journal3");
    let secret = concat!("ghp", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    let mut s = Store::open(&t.data()).unwrap();
    let detail = format!("{{\"method\":\"{secret}\"}}");
    s.journal(&JournalEntry {
        at: 1,
        kind: "client",
        code: "unknown_method",
        session_id: None,
        detail: &detail,
    })
    .unwrap();
    s.checkpoint();
    assert!(!file_bytes_contain(&t.data(), secret.as_bytes()));
}

// --- Identity and stream -------------------------------------------------------------------------

#[test]
fn stream_id_and_salt_are_bound_to_the_base() {
    let t = Tmp::new("flux");
    let (stream, salt) = {
        let s = Store::open(&t.data()).unwrap();
        (s.stream_id().to_string(), s.project_salt().to_string())
    };
    assert!(stream.starts_with("str_"));
    assert!(salt.len() >= 32);
    let s = Store::open(&t.data()).unwrap();
    assert_eq!(s.stream_id(), stream);
    assert_eq!(s.project_salt(), salt);
    let other = Tmp::new("flux2");
    assert_ne!(
        Store::open(&other.data()).unwrap().stream_id(),
        stream,
        "a new database has a new stream"
    );
}

#[test]
fn sequence_never_goes_back_across_restarts() {
    let t = Tmp::new("seq");
    let ceiling = {
        let mut s = Store::open(&t.data()).unwrap();
        assert_eq!(s.seq_ceiling(), 0);
        s.reserve_seq(1_000).unwrap();
        s.seq_ceiling()
    };
    assert_eq!(ceiling, 1_000);
    // Crash after 500 events: we restart above anything that may have gone out.
    let s = Store::open(&t.data()).unwrap();
    assert_eq!(s.seq_ceiling(), 1_000);
}

#[test]
fn project_id_is_salted_and_stable() {
    let t = Tmp::new("projet");
    let s = Store::open(&t.data()).unwrap();
    let a = s.project_id_for("/x/atlas");
    assert_eq!(a, s.project_id_for("/x/atlas"));
    assert_ne!(a, s.project_id_for("/x/autre"));
    assert!(a.starts_with("prj_"));
    assert!(!a.contains("atlas"));
    let other = Tmp::new("projet2");
    assert_ne!(
        Store::open(&other.data())
            .unwrap()
            .project_id_for("/x/atlas"),
        a,
        "the salt changes the identifier"
    );
}

#[test]
fn project_usage_counts_sessions_and_takes_the_last_use_of_those_not_hidden() {
    let t = Tmp::new("usage");
    let mut s = Store::open(&t.data()).unwrap();
    let save = |s: &mut Store, id: &str, project: &str, started: u64, signal: Option<u64>| {
        let mut session = example_session();
        session.id = id.into();
        session.project_id = Some(project.into());
        session.started_at = started;
        session.last_signal_at = signal;
        session.ended_at = None;
        s.save_session(&session, None, false).unwrap();
    };
    save(&mut s, "ses_a1", "prj_a", 1_000, Some(5_000));
    save(&mut s, "ses_a2", "prj_a", 2_000, None);
    save(&mut s, "ses_a3", "prj_a", 3_000, Some(9_000));
    s.set_hidden("ses_a3", true).unwrap();
    save(&mut s, "ses_b1", "prj_b", 4_000, None);
    s.set_hidden("ses_b1", true).unwrap();
    let usage = s.project_usage().unwrap();
    let a = usage["prj_a"];
    assert_eq!(a.shown, 2);
    assert_eq!(a.last_used, Some(5_000), "the hidden one does not count");
    let b = usage["prj_b"];
    assert_eq!((b.shown, b.last_used), (0, None));
    assert!(!usage.contains_key("prj_none"));
}

// --- Messages ------------------------------------------------------------------------------------

fn seeded(t: &Tmp, n: u64) -> Store {
    let mut s = Store::open(&t.data()).unwrap();
    s.batch(|s| {
        for i in 0..n {
            s.put_message(&mut message(
                "ses_a",
                &format!("msg_{i}"),
                i,
                &format!("texte {i}"),
            ))
            .unwrap();
        }
    });
    s
}

fn ordinals(messages: &[Message]) -> Vec<u64> {
    messages.iter().map(|m| m.ordinal).collect()
}

#[test]
fn page_without_cursor_gives_the_end_in_ascending_order() {
    let t = Tmp::new("page");
    let s = seeded(&t, 10);
    let page = s.page(&PageRequest::last("ses_a", 3)).unwrap();
    assert_eq!(ordinals(&page.messages), vec![7, 8, 9]);
    assert_eq!(page.total, 10);
    assert_eq!(page.head_rev, 109);
    assert!(page.older_cursor.is_some());
    assert!(page.newer_cursor.is_none(), "this is the end");
}

#[test]
fn page_cursors_walk_both_ways_without_gap_or_overlap() {
    let t = Tmp::new("curseurs");
    let s = seeded(&t, 10);
    let mut seen = Vec::new();
    let mut page = s.page(&PageRequest::last("ses_a", 4)).unwrap();
    seen.extend(ordinals(&page.messages));
    while let Some(cursor) = page.older_cursor.clone() {
        page = s
            .page(&PageRequest {
                cursor: Some(cursor),
                newer: false,
                ..PageRequest::last("ses_a", 4)
            })
            .unwrap();
        seen.extend(ordinals(&page.messages));
    }
    seen.sort_unstable();
    assert_eq!(seen, (0..10).collect::<Vec<_>>());
    assert!(page.newer_cursor.is_some());
    let down = s
        .page(&PageRequest {
            cursor: page.newer_cursor.clone(),
            newer: true,
            ..PageRequest::last("ses_a", 100)
        })
        .unwrap();
    assert_eq!(
        down.messages.first().unwrap().ordinal,
        page.messages.last().unwrap().ordinal + 1
    );
    assert!(down.newer_cursor.is_none());
}

#[test]
fn page_around_centers_on_the_message() {
    let t = Tmp::new("autour");
    let s = seeded(&t, 20);
    let page = s
        .page(&PageRequest {
            around: Some("msg_10".into()),
            ..PageRequest::last("ses_a", 5)
        })
        .unwrap();
    assert!(ordinals(&page.messages).contains(&10));
    assert_eq!(page.messages.len(), 5);
    assert!(s
        .page(&PageRequest {
            around: Some("msg_inconnu".into()),
            ..PageRequest::last("ses_a", 5)
        })
        .is_err());
}

#[test]
fn page_refuses_a_forged_cursor_and_keeps_conversations_apart() {
    let t = Tmp::new("forge");
    let mut s = seeded(&t, 3);
    for bad in [
        "",
        "o:",
        "o:abc",
        "1; DROP TABLE messages",
        "o:-1",
        "o:99999999999999999999999",
    ] {
        let got = s.page(&PageRequest {
            cursor: Some(bad.to_string()),
            ..PageRequest::last("ses_a", 5)
        });
        assert!(got.is_err(), "cursor {bad:?} accepted");
    }
    let mut sub = message("ses_a", "msg_sub", 0, "sous-agent");
    sub.subagent_id = Some("a1".into());
    s.put_message(&mut sub).unwrap();
    s.put_message(&mut message("ses_b", "msg_autre", 0, "autre"))
        .unwrap();
    assert_eq!(
        s.page(&PageRequest::last("ses_a", 50))
            .unwrap()
            .messages
            .len(),
        3
    );
    let only_sub = s
        .page(&PageRequest {
            subagent: Some("a1".into()),
            ..PageRequest::last("ses_a", 50)
        })
        .unwrap();
    assert_eq!(ordinals(&only_sub.messages), vec![0]);
    assert_eq!(only_sub.total, 1);
}

#[test]
fn page_is_cut_by_size_keeping_the_messages_closest_to_the_anchor() {
    let t = Tmp::new("taille");
    let mut s = Store::open(&t.data()).unwrap();
    for i in 0..10 {
        s.put_message(&mut message(
            "ses_a",
            &format!("msg_{i}"),
            i,
            &"x".repeat(1000),
        ))
        .unwrap();
    }
    let page = s
        .page(&PageRequest {
            max_bytes: 3500,
            ..PageRequest::last("ses_a", 10)
        })
        .unwrap();
    assert!(page.messages.len() < 10);
    assert_eq!(page.messages.last().unwrap().ordinal, 9);
    assert!(
        page.older_cursor.is_some(),
        "the rest is read on the next page"
    );
    // At least one message, even if too large.
    let page = s
        .page(&PageRequest {
            max_bytes: 10,
            ..PageRequest::last("ses_a", 10)
        })
        .unwrap();
    assert_eq!(page.messages.len(), 1);
}

#[test]
fn upsert_updates_text_and_rev_and_search_follows() {
    let t = Tmp::new("maj");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    s.put_message(&mut message("ses_a", "msg_a", 0, "ancien mot"))
        .unwrap();
    assert_eq!(
        s.search(&SearchRequest::text("ancien")).unwrap().hits.len(),
        1
    );
    let mut updated = message("ses_a", "msg_a", 0, "nouveau mot");
    updated.rev = 500;
    s.put_message(&mut updated).unwrap();
    assert!(s
        .search(&SearchRequest::text("ancien"))
        .unwrap()
        .hits
        .is_empty());
    assert_eq!(
        s.search(&SearchRequest::text("nouveau"))
            .unwrap()
            .hits
            .len(),
        1
    );
    let got = s.message("msg_a").unwrap().unwrap();
    assert_eq!(text_of(&got), "nouveau mot");
    assert_eq!(got.rev, 500);
    assert_eq!(s.page(&PageRequest::last("ses_a", 5)).unwrap().total, 1);
}

#[test]
fn changes_since_a_rev_for_resubscribing() {
    let t = Tmp::new("rev");
    let s = seeded(&t, 10);
    let changed = s.messages_since("ses_a", 105, 50).unwrap();
    assert_eq!(ordinals(&changed.messages), vec![6, 7, 8, 9]);
    assert!(!changed.resync_required);
    assert_eq!(changed.head_rev, 109);
    let too_many = s.messages_since("ses_a", 0, 3).unwrap();
    assert!(too_many.resync_required, "too many changes: reread by page");
    assert!(too_many.messages.is_empty());
    assert_eq!(
        s.messages_since("ses_a", 109, 50).unwrap().messages.len(),
        0
    );
    assert_eq!(s.messages_since("ses_inconnue", 0, 50).unwrap().head_rev, 0);
}

// --- Search --------------------------------------------------------------------------------------

#[test]
fn search_finds_words_without_accents_and_by_prefix_and_cuts_the_snippet_in_pieces() {
    let t = Tmp::new("recherche");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    s.put_message(&mut message(
        "ses_a",
        "msg_a",
        0,
        "Les tests du cœur de l'été passent avec succès.",
    ))
    .unwrap();
    s.put_message(&mut message("ses_a", "msg_b", 1, "Rien à voir ici."))
        .unwrap();
    let hits = s.search(&SearchRequest::text("ete")).unwrap().hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].kind, SearchHitKind::Message);
    assert_eq!(hits[0].message_id.as_deref(), Some("msg_a"));
    assert_eq!(hits[0].session_id.as_deref(), Some("ses_a"));
    // Who wrote it and when, so that a list of hits reads no message.
    assert_eq!(hits[0].role, Some(SearchHitRole::Assistant));
    assert_eq!(hits[0].at, Some(1_000));
    assert!(hits[0].score > 0.0);
    let matched: Vec<&str> = hits[0]
        .snippet
        .iter()
        .filter(|p| p.match_)
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(matched, vec!["été"]);
    let whole: String = hits[0].snippet.iter().map(|p| p.text.as_str()).collect();
    assert!(whole.contains("Les tests"), "{whole}");
    assert_eq!(
        s.search(&SearchRequest::text("succ")).unwrap().hits.len(),
        1,
        "prefix of the last word"
    );
    assert_eq!(
        s.search(&SearchRequest::text("tests passent"))
            .unwrap()
            .hits
            .len(),
        1,
        "both words"
    );
    assert!(s
        .search(&SearchRequest::text("tests absent"))
        .unwrap()
        .hits
        .is_empty());
}

#[test]
fn search_query_is_never_interpreted_as_an_expression() {
    let t = Tmp::new("expression");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    s.put_message(&mut message("ses_a", "msg_a", 0, "un texte ordinaire"))
        .unwrap();
    // These queries would crash FTS5 if passed as they are, or would widen the search.
    for hostile in [
        "\"",
        "un OR rien",
        "NEAR(un texte)",
        "search:un",
        "un AND",
        "*",
        "(",
        "un\"",
        "^un",
        "-un",
        "'",
        "\u{0}",
        "a\"b\" OR \"c",
        "un NOT texte",
    ] {
        let got = s.search(&SearchRequest::text(hostile));
        assert!(got.is_ok(), "{hostile:?} made the query fail: {got:?}");
    }
    assert!(
        s.search(&SearchRequest::text("rien OR un"))
            .unwrap()
            .hits
            .is_empty(),
        "OR is not an operator here"
    );
    assert!(
        s.search(&SearchRequest::text("texte NOT rien"))
            .unwrap()
            .hits
            .is_empty(),
        "NOT is not an operator here"
    );
}

#[test]
fn search_scope_kinds_and_paging() {
    let t = Tmp::new("portee");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    shown_session(&mut s, "ses_b");
    for i in 0..25 {
        s.put_message(&mut message("ses_a", &format!("msg_{i}"), i, "mot commun"))
            .unwrap();
    }
    s.put_message(&mut message("ses_b", "msg_z", 0, "mot commun"))
        .unwrap();
    let mut req = SearchRequest::text("commun");
    req.session_id = Some("ses_b".into());
    assert_eq!(s.search(&req).unwrap().hits.len(), 1);
    let mut req = SearchRequest::text("commun");
    req.limit = 10;
    let first = s.search(&req).unwrap();
    assert_eq!(first.hits.len(), 10);
    let cursor = first.next_cursor.clone().expect("next page");
    req.cursor = Some(cursor);
    let second = s.search(&req).unwrap();
    assert_eq!(second.hits.len(), 10);
    assert_ne!(first.hits[0].message_id, second.hits[0].message_id);
    req.cursor = Some("pas un curseur".into());
    assert!(s.search(&req).is_err());
}

// --- Sessions, rooms, the rest -------------------------------------------------------------------

#[test]
fn rooms_keep_their_place_across_restarts() {
    let t = Tmp::new("salles");
    let room = Room {
        id: "rom_a".into(),
        project_id: Some("prj_a".into()),
        kind: RoomKind::Project,
        name: shelltown_core::label::LocalText::raw("atlas"),
        name_is_custom: false,
        theme: "loft".into(),
        theme_is_custom: false,
        row: 2,
        order: 7,
        seats: 8,
        active_sessions: 3,
        created_at: 5,
    };
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.save_room(&room, true).unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    let rooms = s.rooms().unwrap();
    assert_eq!(rooms.len(), 1);
    assert_eq!((rooms[0].room.row, rooms[0].room.order), (2, 7));
    assert_eq!(rooms[0].room.theme, "loft");
    assert!(rooms[0].visible);
    assert_eq!(
        s.room_for_project("prj_a").unwrap().map(|r| r.room.id),
        Some("rom_a".to_string())
    );
}

#[test]
fn transcript_cursor_is_saved_with_its_state() {
    let t = Tmp::new("curseur");
    let mut s = Store::open(&t.data()).unwrap();
    let key = "06e96aee-9c02-4528-8ad5-f8fea6e1f6ff";
    s.cursor_put(&shelltown_store::Cursor {
        key: key.into(),
        session_id: "ses_a".into(),
        offset: 42,
        dev: 1,
        ino: 2,
        size: 42,
        mtime: 3,
        state: "{\"next_ordinal\":3}".into(),
    })
    .unwrap();
    let c = s.cursor_get(key).unwrap().unwrap();
    assert_eq!(c.offset, 42);
    assert_eq!(c.state, "{\"next_ordinal\":3}");
    assert_eq!(s.cursors().unwrap().len(), 1);
}

#[test]
fn settings_survive_and_garbage_values_are_returned_as_they_are_for_validation() {
    let t = Tmp::new("reglages");
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.setting_put("engine", "", "breakAfterMs", &serde_json::json!(120_000))
            .unwrap();
        s.setting_put("principal", "prn_a", "locale", &serde_json::json!("en"))
            .unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    let all = s.settings().unwrap();
    assert_eq!(
        all.iter().find(|r| r.key == "breakAfterMs").unwrap().value,
        serde_json::json!(120_000)
    );
    let locale = all.iter().find(|r| r.key == "locale").unwrap();
    assert_eq!(locale.principal, "prn_a");
}

#[test]
fn media_are_stored_with_their_description() {
    let t = Tmp::new("media");
    let mut s = Store::open(&t.data()).unwrap();
    let media = MediaRef {
        id: "med_a".into(),
        mime: "image/png".into(),
        size: 3,
        sha256: None,
        name: None,
        width: None,
        height: None,
        origin: MediaRefOrigin::TranscriptInline,
        expires_at: None,
    };
    s.media_put(&media, "ses_a", Some(&[1, 2, 3]), None)
        .unwrap();
    let got = s.media_get("med_a").unwrap().unwrap();
    assert_eq!(got.media.mime, "image/png");
    assert_eq!(got.bytes.as_deref(), Some(&[1u8, 2, 3][..]));
    assert_eq!(got.session_id, "ses_a");
    assert!(s.media_get("med_inconnu").unwrap().is_none());
}

#[test]
fn idempotency_answers_once_for_a_day() {
    let t = Tmp::new("idem");
    let mut s = Store::open(&t.data()).unwrap();
    assert_eq!(
        s.idempotent_get("session.send", "cle-12345", 1_000)
            .unwrap(),
        None
    );
    s.idempotent_put("session.send", "cle-12345", "{\"ok\":1}", 1_000)
        .unwrap();
    assert_eq!(
        s.idempotent_get("session.send", "cle-12345", 2_000)
            .unwrap()
            .as_deref(),
        Some("{\"ok\":1}")
    );
    assert_eq!(
        s.idempotent_get("session.create", "cle-12345", 2_000)
            .unwrap(),
        None,
        "other method, other key"
    );
    let day = 86_400_000;
    assert_eq!(
        s.idempotent_get("session.send", "cle-12345", 1_000 + day + 1)
            .unwrap(),
        None,
        "plus de 24 h"
    );
}

#[test]
fn session_rows_survive_with_aliases() {
    let t = Tmp::new("sessions");
    let session = example_session();
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.save_session(
            &session,
            Some("5c4f50fb-aca6-464f-a394-68ab697dcf51"),
            false,
        )
        .unwrap();
        s.session_alias("6c4f50fb-aca6-464f-a394-68ab697dcf51", &session.id)
            .unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    let active = s.active_sessions().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].session.id, session.id);
    assert_eq!(
        s.session_for_provider("5c4f50fb-aca6-464f-a394-68ab697dcf51")
            .unwrap()
            .as_deref(),
        Some(session.id.as_str())
    );
    assert_eq!(
        s.session_for_provider("6c4f50fb-aca6-464f-a394-68ab697dcf51")
            .unwrap()
            .as_deref(),
        Some(session.id.as_str()),
        "/clear keeps the session"
    );
    assert_eq!(s.archived_count().unwrap(), 0);
    let mut archived = session.clone();
    archived.archived = true;
    archived.archived_at = Some(9);
    let mut s = s;
    s.save_session(
        &archived,
        Some("5c4f50fb-aca6-464f-a394-68ab697dcf51"),
        false,
    )
    .unwrap();
    assert_eq!(s.archived_count().unwrap(), 1);
    assert!(s.active_sessions().unwrap().is_empty());
    let page = s.list_sessions(true, None, None, 10).unwrap();
    assert_eq!(page.sessions.len(), 1);
    assert_eq!(page.total, Some(1));
    assert_eq!(page.next_cursor, None);
}

#[test]
fn hidden_sessions_leave_every_listing_but_keep_their_row() {
    let t = Tmp::new("masquees");
    let session = example_session();
    let uuid = "5c4f50fb-aca6-464f-a394-68ab697dcf51";
    let mut s = Store::open(&t.data()).unwrap();
    let mut archived = session.clone();
    archived.archived = true;
    s.save_session(&archived, Some(uuid), false).unwrap();
    s.put_message(&mut message(&archived.id, "msg_h", 0, "motsecret"))
        .unwrap();
    assert_eq!(s.archived_count().unwrap(), 1);
    s.set_hidden(&archived.id, true).unwrap();
    assert_eq!(s.archived_count().unwrap(), 0);
    assert!(s
        .list_sessions(true, None, None, 10)
        .unwrap()
        .sessions
        .is_empty());
    assert!(s.active_sessions().unwrap().is_empty());
    let hits = s.search(&SearchRequest::text("motsecret")).unwrap();
    assert!(hits.hits.is_empty(), "a hidden session is not searched");
    // The row and its messages stay, and a new save does not show it again.
    s.save_session(&archived, Some(uuid), false).unwrap();
    let rows = s.visibility_rows(None).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].hidden);
    assert!(s.hidden_providers().unwrap().contains(uuid));
    assert_eq!(s.message_count(&archived.id).unwrap(), 1);
    s.set_hidden(&archived.id, false).unwrap();
    assert_eq!(s.archived_count().unwrap(), 1);
    assert_eq!(s.visibility_rows(Some("ses_inconnue")).unwrap().len(), 0);
}

/// What the history indexer does with a transcript, step by step (`local/history.rs`): its messages are written slice by slice,
/// its session row only once the whole file is read, then the rules say whether it is shown. Between the two, the search (which
/// runs on a reader connection, at any moment) must not find the messages of a session that has no verdict yet: the rules may
/// hide it (decision 0016). A shown session's messages are found as soon as its row is saved.
#[test]
fn a_message_is_searched_only_once_its_session_row_says_it_is_shown() {
    let t = Tmp::new("sans-ligne");
    let mut s = Store::open(&t.data()).unwrap();
    // The search runs on a reader connection, as in the engine.
    let reader = shelltown_store::Reader::open(&t.data()).unwrap();
    let search = |q: &str| reader.search(&SearchRequest::text(q)).unwrap().hits;
    // A transcript the rules will hide (another instance's discussion): a slice of its messages is written, no row yet.
    let mut hidden = example_session();
    hidden.id = "ses_cachee".into();
    hidden.title = Some("banc".into());
    s.put_message(&mut message(&hidden.id, "msg_c1", 0, "banc d'essai"))
        .unwrap();
    assert!(
        search("essai").is_empty(),
        "a message without its session row"
    );
    // The whole file is read: the row is saved, then the verdict hides it, in the same turn of the engine.
    s.save_session(&hidden, Some("11111111-2222-4333-8444-555555555551"), false)
        .unwrap();
    s.set_hidden(&hidden.id, true).unwrap();
    assert!(search("essai").is_empty(), "a hidden session");
    // A transcript the rules show: its messages are found once its row is saved.
    let mut shown = example_session();
    shown.id = "ses_montree".into();
    s.put_message(&mut message(
        &shown.id,
        "msg_m1",
        0,
        "pagination par curseur",
    ))
    .unwrap();
    assert!(search("curseur").is_empty(), "no row yet");
    s.save_session(&shown, Some("11111111-2222-4333-8444-555555555552"), false)
        .unwrap();
    let hits = search("curseur");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].session_id.as_deref(), Some("ses_montree"));
    assert_eq!(hits[0].title, shown.title.clone().unwrap_or_default());
    // Scoped to a session or a project: the same rule.
    for scoped in [
        SearchRequest {
            session_id: Some(hidden.id.clone()),
            ..SearchRequest::text("essai")
        },
        SearchRequest {
            project_id: hidden.project_id.clone(),
            ..SearchRequest::text("essai")
        },
    ] {
        assert!(
            reader.search(&scoped).unwrap().hits.is_empty(),
            "{scoped:?}"
        );
    }
}

#[test]
fn files_and_daily_counters_round_trip() {
    let t = Tmp::new("divers");
    let mut s = Store::open(&t.data()).unwrap();
    s.file_touched("ses_a", "src/a.rs").unwrap();
    s.file_touched("ses_a", "src/a.rs").unwrap();
    s.file_touched("ses_a", "src/b.rs").unwrap();
    assert_eq!(s.files_touched_count("ses_a").unwrap(), 2);
    assert_eq!(s.files_touched("ses_a", 1).unwrap().len(), 1);

    s.daily_put(
        "2026-11-07",
        "tool",
        "tol_bash",
        &serde_json::json!({"count": 3}),
    )
    .unwrap();
    s.daily_put(
        "2026-11-07",
        "tool",
        "tol_bash",
        &serde_json::json!({"count": 4}),
    )
    .unwrap();
    s.daily_put(
        "2026-11-06",
        "tool",
        "tol_bash",
        &serde_json::json!({"count": 9}),
    )
    .unwrap();
    assert_eq!(
        s.daily_all("2026-11-07", "tool").unwrap(),
        vec![("tol_bash".to_string(), serde_json::json!({"count": 4}))]
    );
}

#[test]
fn deleting_a_session_messages_also_empties_their_index() {
    let t = Tmp::new("effacer");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    shown_session(&mut s, "ses_b");
    s.put_message(&mut message("ses_a", "msg_a", 0, "mot unique"))
        .unwrap();
    s.put_message(&mut message("ses_b", "msg_b", 0, "mot unique"))
        .unwrap();
    s.delete_messages("ses_a").unwrap();
    assert_eq!(s.message_count("ses_a").unwrap(), 0);
    let hits = s.search(&SearchRequest::text("unique")).unwrap().hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].session_id.as_deref(), Some("ses_b"));
}

#[test]
fn the_conversation_count_leaves_out_shelltowns_own_notices() {
    let mut s = Store::open_memory().unwrap();
    let mut notice = message("ses_a", "msg_n", 0, "notice");
    notice.role = MessageRole::System;
    s.put_message(&mut notice).unwrap();
    assert_eq!(s.message_count("ses_a").unwrap(), 1);
    assert_eq!(s.conversation_message_count("ses_a").unwrap(), 0);
    s.put_message(&mut message("ses_a", "msg_a", 1, "reply"))
        .unwrap();
    assert_eq!(s.conversation_message_count("ses_a").unwrap(), 1);
}

#[test]
fn memory_store_writes_nothing_on_disk() {
    let mut s = Store::open_memory().unwrap();
    s.put_message(&mut message("ses_a", "msg_a", 0, "x"))
        .unwrap();
    assert_eq!(s.message_count("ses_a").unwrap(), 1);
    assert!(s.connection().path().is_none_or(str::is_empty));
}

#[test]
fn search_finds_sessions_rooms_and_projects_by_name_with_hostile_wildcards() {
    let t = Tmp::new("noms");
    let mut s = Store::open(&t.data()).unwrap();
    let mut session = example_session();
    session.title = Some("Refonte du cache".into());
    s.save_session(&session, None, false).unwrap();
    let hits = s.search(&SearchRequest::text("cache")).unwrap().hits;
    assert_eq!(hits[0].kind, SearchHitKind::Session);
    assert_eq!(hits[0].session_id.as_deref(), Some(session.id.as_str()));
    assert!(hits[0]
        .snippet
        .iter()
        .any(|p| p.match_ && p.text == "cache"));
    assert!(
        s.search(&SearchRequest::text("%")).unwrap().hits.is_empty(),
        "% is not a wildcard"
    );
    assert!(
        s.search(&SearchRequest::text("_")).unwrap().hits.is_empty(),
        "_ is not a wildcard"
    );
}

// --- Migrations ----------------------------------------------------------------------------------

#[test]
fn migrates_an_older_base_and_keeps_its_data() {
    let t = Tmp::new("migration");
    fs::create_dir_all(t.data()).unwrap();
    let db = t.data().join("shelltown.db");
    {
        // A database written by the first version of the schema.
        let raw = rusqlite::Connection::open(&db).unwrap();
        raw.execute_batch(MIGRATIONS[0]).unwrap();
        raw.execute_batch("PRAGMA user_version=1").unwrap();
        raw.execute(
            "INSERT INTO meta(key, value) VALUES('stream_id', 'str_ancien')",
            [],
        )
        .unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    assert!(s.quarantined().is_none());
    assert_eq!(s.stream_id(), "str_ancien", "data kept");
    let version: i64 = s
        .connection()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, MIGRATIONS.len() as i64);
}

#[test]
fn a_newer_base_is_set_aside_rather_than_damaged() {
    let t = Tmp::new("avenir");
    {
        let _s = Store::open(&t.data()).unwrap();
    }
    {
        let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
        raw.execute_batch("PRAGMA user_version=9999").unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    assert!(s.quarantined().is_some());
    let version: i64 = s
        .connection()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, MIGRATIONS.len() as i64);
}

#[test]
fn reader_connection_searches_committed_data_and_cannot_write() {
    let t = Tmp::new("lecteur");
    let mut s = Store::open(&t.data()).unwrap();
    shown_session(&mut s, "ses_a");
    s.put_message(&mut message("ses_a", "msg_a", 0, "mot lisible"))
        .unwrap();
    let reader = shelltown_store::Reader::open(&t.data()).unwrap();
    assert_eq!(
        reader
            .search(&SearchRequest::text("lisible"))
            .unwrap()
            .hits
            .len(),
        1
    );
    assert!(reader
        .connection()
        .execute("DELETE FROM messages", [])
        .is_err());
}

#[test]
fn tool_messages_come_back_in_order_and_alone_for_the_review() {
    let tmp = Tmp::new("revue");
    let mut store = Store::open(&tmp.data()).unwrap();
    let tool = |id: &str, ordinal: u64, session: &str| {
        let mut m = message(session, id, ordinal, "");
        m.blocks = vec![Block::ToolBlock(ToolBlock {
            kind: LitTool,
            tool_use_id: Some(id.into()),
            tool_id: None,
            label: shelltown_core::label::LocalText::tool("Edit"),
            icon: ToolIcon::FileEdit,
            mcp_server: None,
            name: "Edit".into(),
            status: ToolBlockStatus::Done,
            started_at: Some(1),
            ended_at: Some(2),
            duration_ms: Some(1),
            output_timing: ToolBlockOutputTiming::FinalOnly,
            input: ToolBlockInput {
                summary: None,
                blocks: vec![],
            },
            result: None,
        })];
        m
    };
    let mut msgs = vec![
        message("ses_a", "msg_t0", 0, "just words"),
        tool("msg_e1", 1, "ses_a"),
        message(
            "ses_a",
            "msg_t2",
            2,
            "a tool is named in this text: \"kind\":\"tool\" but it is not one",
        ),
        tool("msg_e3", 3, "ses_a"),
        tool("msg_other", 4, "ses_b"),
    ];
    for m in &mut msgs {
        store.put_message(m).unwrap();
    }
    let mut seen = Vec::new();
    let partial = store
        .for_each_tool_message("ses_a", 10, |m| seen.push(m.id))
        .unwrap();
    assert_eq!(
        seen,
        vec!["msg_e1", "msg_e3"],
        "only the tool calls of this session, even when a text writes the word"
    );
    assert!(!partial);
    // Bounded: only the most recent are read, and the answer says older ones were left out.
    let mut recent = Vec::new();
    let partial = store
        .for_each_tool_message("ses_a", 1, |m| recent.push(m.id))
        .unwrap();
    assert!(partial);
    assert_eq!(recent, vec!["msg_e3"]);
    let mut exact = Vec::new();
    let partial = store
        .for_each_tool_message("ses_a", 2, |m| exact.push(m.id))
        .unwrap();
    assert!(!partial);
    assert_eq!(exact, vec!["msg_e1", "msg_e3"]);
}

#[test]
fn the_notes_version_of_a_session_is_kept_with_the_session_and_notes_go_with_the_project() {
    let t = Tmp::new("knowledge");
    let mut session = example_session();
    session.project_id = Some("prj_notes".into());
    {
        let mut s = Store::open(&t.data()).unwrap();
        // An unknown session: nothing happens.
        s.set_session_knowledge("ses_unknown", Some(3)).unwrap();
        s.save_session(&session, None, false).unwrap();
        assert!(s.knowledge_revs("prj_notes").unwrap().is_empty());
        s.set_session_knowledge(&session.id, Some(7)).unwrap();
        // Saving the session again (it happens on every change) keeps the version.
        s.save_session(&session, None, false).unwrap();
        s.set_meta("knowledge:prj_notes", "{}").unwrap();
    }
    let mut s = Store::open(&t.data()).unwrap();
    assert_eq!(
        s.knowledge_revs("prj_notes").unwrap(),
        vec![(session.id.clone(), 7)]
    );
    assert!(s.knowledge_revs("prj_other").unwrap().is_empty());
    s.set_session_knowledge(&session.id, None).unwrap();
    assert!(s.knowledge_revs("prj_notes").unwrap().is_empty());
    assert!(s.meta("knowledge:prj_notes").unwrap().is_some());
    s.forget_project("prj_notes").unwrap();
    assert!(s.meta("knowledge:prj_notes").unwrap().is_none());
}

#[test]
fn the_goals_of_a_removed_feature_leave_the_database_and_the_notes_stay() {
    let t = Tmp::new("goals-removed");
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.set_meta("knowledge:prj_a", "{}").unwrap();
    }
    // As the database stood before the migration: the goals the person kept for two projects.
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    raw.execute(
        "INSERT INTO meta(key, value) VALUES('goals:prj_a', '{}'), ('goals:prj_b', '{}')",
        [],
    )
    .unwrap();
    rewind(&raw, "goals:");
    drop(raw);

    let s = Store::open(&t.data()).unwrap();
    assert!(s.meta("goals:prj_a").unwrap().is_none());
    assert!(s.meta("goals:prj_b").unwrap().is_none());
    assert!(s.meta("knowledge:prj_a").unwrap().is_some());
    assert!(s.meta("stream_id").unwrap().is_some());
}

#[test]
fn the_commons_and_the_discussions_rooms_become_one_hot_desks_room_and_no_session_is_lost() {
    let t = Tmp::new("hot-desks");
    // As the database stood before the migration: both rooms, and a session in each, one archived.
    let raw = rooms_before_hot_desks(
        &t,
        &[
            (
                "rom_commun",
                r#"{"id":"rom_commun","kind":"commons","name":"@room.commons","row":1,"order":0}"#,
            ),
            (
                "rom_discussions",
                r#"{"id":"rom_discussions","kind":"discussions","name":"@room.discussions","row":2,"order":0}"#,
            ),
        ],
    );
    for (id, room, archived) in [
        ("ses_a", "rom_commun", 0),
        ("ses_b", "rom_discussions", 1),
        ("ses_c", "rom_other", 0),
    ] {
        raw.execute(
            "INSERT INTO sessions(id, source, archived, room_id, title_custom, data) VALUES(?1, 'cli', ?2, ?3, 0, ?4)",
            rusqlite::params![id, archived, room, format!(r#"{{"id":"{id}","roomId":"{room}"}}"#)],
        )
        .unwrap();
    }
    drop(raw);

    let (raw, rooms) = rooms_after_hot_desks(&t);
    assert_eq!(rooms.len(), 1, "{rooms:?}");
    let room: serde_json::Value = serde_json::from_str(&rooms[0].1).unwrap();
    assert_eq!(
        (
            rooms[0].0.as_str(),
            room["kind"].as_str(),
            room["name"].as_str(),
            room["row"].as_u64()
        ),
        (
            "rom_hotdesks",
            Some("hotdesks"),
            Some("@room.hotdesks"),
            Some(1)
        )
    );
    let seat = |id: &str| -> (String, String) {
        raw.query_row(
            "SELECT room_id, json_extract(data, '$.roomId') FROM sessions WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    for id in ["ses_a", "ses_b"] {
        assert_eq!(
            seat(id),
            ("rom_hotdesks".to_string(), "rom_hotdesks".to_string())
        );
    }
    assert_eq!(seat("ses_c").0, "rom_other");
}

#[test]
fn the_hot_desks_keep_a_name_the_person_gave_and_never_come_from_a_broken_row() {
    let t = Tmp::new("hot-desks-custom");
    drop(rooms_before_hot_desks(
        &t,
        &[
            ("rom_commun", "not json"),
            (
                "rom_discussions",
                r#"{"id":"rom_discussions","kind":"discussions","name":"Scratch","nameIsCustom":true,"row":2,"order":0}"#,
            ),
        ],
    ));
    let (_raw, rooms) = rooms_after_hot_desks(&t);
    assert_eq!(rooms.len(), 1, "{rooms:?}");
    let room: serde_json::Value = serde_json::from_str(&rooms[0].1).unwrap();
    assert_eq!(
        (
            rooms[0].0.as_str(),
            room["kind"].as_str(),
            room["name"].as_str(),
            room["row"].as_u64()
        ),
        ("rom_hotdesks", Some("hotdesks"), Some("Scratch"), Some(2))
    );
}

/// A database as it stood before the Hot desks: these room rows (id, raw data), the migration not yet run.
fn rooms_before_hot_desks(t: &Tmp, rooms: &[(&str, &str)]) -> rusqlite::Connection {
    drop(Store::open(&t.data()).unwrap());
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    rewind(&raw, "rom_hotdesks");
    for (id, data) in rooms {
        raw.execute(
            "INSERT INTO rooms(id, project_id, floor_id, visible, data) VALUES(?1, NULL, 'flr_projets', 1, ?2)",
            rusqlite::params![id, data],
        )
        .unwrap();
    }
    raw
}

/// The store opened (the migration run), then its room rows (id, data).
fn rooms_after_hot_desks(t: &Tmp) -> (rusqlite::Connection, Vec<(String, String)>) {
    drop(Store::open(&t.data()).unwrap());
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    let rooms = raw
        .prepare("SELECT id, data FROM rooms ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    (raw, rooms)
}

/// A room as the engine wrote it before issue #135: its level in its content (`floorId`) as in its column.
fn room_on_level(id: &str, kind: RoomKind, level: &str, (row, order): (u64, u64)) -> String {
    let room = Room {
        id: id.into(),
        project_id: None,
        kind,
        name: shelltown_core::label::LocalText::raw(id),
        name_is_custom: false,
        theme: "bois".into(),
        theme_is_custom: false,
        row,
        order,
        seats: 4,
        active_sessions: 1,
        created_at: 1,
    };
    let mut value = serde_json::to_value(room).unwrap();
    value["floorId"] = level.into();
    value.to_string()
}

#[test]
fn the_rooms_of_the_old_levels_find_a_free_place_and_no_level_is_left() {
    let t = Tmp::new("levels");
    let mut s = Store::open(&t.data()).unwrap();
    let mut active = example_session();
    active.id = "ses_active".into();
    let mut archived = example_session();
    archived.id = "ses_archived".into();
    archived.archived = true;
    s.save_session(&active, None, false).unwrap();
    s.save_session(&archived, None, false).unwrap();
    drop(s);
    // As the database stood before the migration: each level had its own rows from row 0, order 0.
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    rewind(&raw, "DROP COLUMN floor_id");
    for (id, kind, level, slot, visible) in [
        ("rom_pause", RoomKind::Break, "flr_projets", (0, 0), 1),
        ("rom_atlas", RoomKind::Project, "flr_projets", (0, 1), 1),
        ("rom_hidden", RoomKind::Project, "flr_projets", (0, 2), 0),
        ("rom_quai", RoomKind::Project, "flr_discussions", (1, 0), 1),
        (
            "rom_hotdesks",
            RoomKind::Hotdesks,
            "flr_discussions",
            (0, 0),
            1,
        ),
    ] {
        raw.execute(
            "INSERT INTO rooms(id, floor_id, visible, data) VALUES(?1, ?2, ?3, ?4)",
            rusqlite::params![id, level, visible, room_on_level(id, kind, level, slot)],
        )
        .unwrap();
    }
    raw.execute(
        "INSERT INTO rooms(id, floor_id, visible, data) VALUES('rom_broken', 'flr_discussions', 1, 'not json')",
        [],
    )
    .unwrap();
    for (id, level) in [
        ("ses_active", "flr_discussions"),
        ("ses_archived", "flr_projets"),
    ] {
        raw.execute(
            "UPDATE sessions SET floor_id=?2, data=json_set(data, '$.floorId', ?2) WHERE id=?1",
            [id, level],
        )
        .unwrap();
    }
    raw.execute(
        "INSERT INTO sessions(id, source, archived, title_custom, data, floor_id) VALUES('ses_junk', 'claude-local', 0, 0, 'not json', 'flr_discussions')",
        [],
    )
    .unwrap();
    drop(raw);

    let s = Store::open(&t.data()).unwrap();
    assert!(
        s.quarantined().is_none(),
        "the migrated schema is the expected one"
    );
    let mut slots: Vec<(String, u64, u64)> = s
        .rooms()
        .unwrap()
        .into_iter()
        .map(|r| (r.room.id, r.room.row, r.room.order))
        .collect();
    slots.sort();
    // The rooms of the kept level stay where they were, a hidden one included; the others follow them, in their old order.
    assert_eq!(
        slots,
        [
            ("rom_atlas".to_string(), 0, 1),
            ("rom_hidden".to_string(), 0, 2),
            ("rom_hotdesks".to_string(), 0, 3),
            ("rom_pause".to_string(), 0, 0),
            ("rom_quai".to_string(), 0, 4),
        ]
    );
    let raw = s.connection();
    let left: i64 = raw
        .query_row(
            "SELECT (SELECT count(*) FROM rooms WHERE instr(data, 'floorId') > 0) + (SELECT count(*) FROM sessions WHERE instr(data, 'floorId') > 0)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0, "no row keeps a level");
    for table in ["rooms", "sessions"] {
        assert!(
            raw.prepare(&format!("SELECT floor_id FROM {table}"))
                .is_err(),
            "{table} keeps its level column"
        );
    }
    let broken: String = raw
        .query_row("SELECT data FROM rooms WHERE id='rom_broken'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(broken, "not json");
    let junk: String = raw
        .query_row("SELECT data FROM sessions WHERE id='ses_junk'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(junk, "not json");
    assert_eq!(s.active_sessions().unwrap().len(), 1);
    assert_eq!(s.archived_count().unwrap(), 1);
    assert!(s.session("ses_archived").unwrap().is_some());
    drop(s);
    assert!(Store::open(&t.data()).unwrap().quarantined().is_none());
}

#[test]
fn the_conversations_of_scheduled_tasks_and_cloud_sessions_leave_the_database_and_the_others_stay()
{
    let t = Tmp::new("tasks-cloud-removed");
    let mut s = Store::open(&t.data()).unwrap();
    for id in ["ses_run", "ses_cloud", "ses_keep"] {
        let text = format!("words of {id}");
        s.put_message(&mut message(id, &format!("msg_{id}"), 0, &text))
            .unwrap();
    }
    drop(s);
    // As the database stood before the migration: a task run, a cloud session and a conversation, each with a message; the
    // tasks' room; an image of the run, a handover from the cloud session, feedback on the run.
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    rewind(&raw, "'task', 'claude-cloud'");
    for (id, source) in [
        ("ses_run", "task"),
        ("ses_cloud", "claude-cloud"),
        ("ses_keep", "claude-spawned"),
    ] {
        raw.execute(
            "INSERT INTO sessions(id, source, archived, title_custom, data) VALUES(?1, ?2, 0, 0, '{}')",
            [id, source],
        )
        .unwrap();
    }
    raw.execute_batch(
        "INSERT INTO rooms(id, floor_id, visible, data) VALUES('rom_taches', 'flr_projets', 1, '{\"kind\":\"tasks\"}'), ('rom_atlas', 'flr_projets', 1, '{\"kind\":\"project\"}');
         INSERT INTO media(id, session_id, data) VALUES('med_run', 'ses_run', '{}'), ('med_keep', 'ses_keep', '{}');
         INSERT INTO handovers(from_id, to_id, at, from_agent, to_agent) VALUES('ses_cloud', 'ses_keep', 0, 'claude', 'claude');
         INSERT INTO handover_feedback(session_id, item_id, state, at) VALUES('ses_run', 'i1', 'sent', 0), ('ses_keep', 'i1', 'sent', 0);",
    )
    .unwrap();
    drop(raw);

    drop(Store::open(&t.data()).unwrap());
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    let ids = |sql: &str| -> Vec<String> {
        let mut stmt = raw.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    assert_eq!(ids("SELECT id FROM sessions ORDER BY id"), ["ses_keep"]);
    assert_eq!(ids("SELECT session_id FROM messages"), ["ses_keep"]);
    assert_eq!(ids("SELECT id FROM rooms"), ["rom_atlas"]);
    assert_eq!(ids("SELECT session_id FROM media"), ["ses_keep"]);
    assert_eq!(
        ids("SELECT session_id FROM handover_feedback"),
        ["ses_keep"]
    );
    assert!(ids("SELECT from_id FROM handovers").is_empty());
    // The search index forgot the words of the conversations that went, and still finds the others.
    let found = |w: &str| -> i64 {
        raw.query_row(
            "SELECT count(*) FROM messages_fts WHERE messages_fts MATCH ?1",
            [w],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        (found("ses_run"), found("ses_cloud"), found("ses_keep")),
        (0, 0, 1)
    );
}

#[test]
fn a_handover_is_one_row_read_from_either_side_and_survives_a_restart() {
    let t = Tmp::new("handover");
    let row = |from: &str, to: &str, at: u64| shelltown_store::HandoverRow {
        from_id: from.into(),
        to_id: to.into(),
        at,
        from_agent: "claude".into(),
        to_agent: "codex".into(),
        from_title: Some("Cache".into()),
        to_title: None,
    };
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.add_handover(&row("ses_a", "ses_b", 10)).unwrap();
        // The same pair again changes nothing, even with other values.
        s.add_handover(&row("ses_a", "ses_b", 99)).unwrap();
        s.add_handover(&row("ses_b", "ses_c", 20)).unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    let of_a = s.handovers_of("ses_a").unwrap();
    assert_eq!(of_a, vec![row("ses_a", "ses_b", 10)]);
    // The middle conversation took part in two, most recent first.
    let of_b = s.handovers_of("ses_b").unwrap();
    assert_eq!(of_b.iter().map(|r| r.at).collect::<Vec<_>>(), vec![20, 10]);
    assert!(s.handovers_of("ses_z").unwrap().is_empty());
}

#[test]
fn handovers_whose_conversations_are_gone_are_pruned() {
    let t = Tmp::new("handover-prune");
    let mut session = example_session();
    let mut s = Store::open(&t.data()).unwrap();
    session.id = "ses_kept_a".into();
    s.save_session(&session, None, false).unwrap();
    session.id = "ses_kept_b".into();
    s.save_session(&session, None, false).unwrap();
    let row = |from: &str, to: &str| shelltown_store::HandoverRow {
        from_id: from.into(),
        to_id: to.into(),
        at: 1,
        from_agent: "claude".into(),
        to_agent: "codex".into(),
        from_title: None,
        to_title: None,
    };
    s.add_handover(&row("ses_kept_a", "ses_kept_b")).unwrap();
    s.add_handover(&row("ses_kept_a", "ses_gone")).unwrap();
    assert_eq!(s.prune_handovers().unwrap(), 1);
    assert_eq!(s.handovers_of("ses_kept_a").unwrap().len(), 1);
}

#[test]
fn exact_pending_sends_and_child_identities_survive_reopen_without_entering_search() {
    let tmp = Tmp::new("continuity");
    {
        let store = Store::open(&tmp.data()).unwrap();
        store
            .send_put("ses_one", "same-key", "{\"text\":\"private unsent draft\"}")
            .unwrap();
        store
            .send_put("ses_two", "same-key", "another draft")
            .unwrap();
        store.child_put(12345, 98765).unwrap();
    }
    let store = Store::open(&tmp.data()).unwrap();
    assert_eq!(
        store.send_get("ses_one", "same-key").unwrap().as_deref(),
        Some("{\"text\":\"private unsent draft\"}")
    );
    assert_eq!(store.sends().unwrap().len(), 2);
    assert_eq!(store.children().unwrap(), vec![(12345, 98765)]);
    assert!(store
        .search(&SearchRequest::text("private unsent draft"))
        .unwrap()
        .hits
        .is_empty());
    store.child_delete(12345).unwrap();
    store.send_delete("ses_one", "same-key").unwrap();
    assert!(store.children().unwrap().is_empty());
    assert_eq!(store.sends().unwrap().len(), 1);
}

#[test]
fn the_state_of_a_point_of_feedback_is_kept_changed_cleared_and_pruned_with_its_conversation() {
    let t = Tmp::new("feedback-state");
    let mut session = example_session();
    let ids = |v: &[&str]| {
        v.iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>()
    };
    {
        let mut s = Store::open(&t.data()).unwrap();
        session.id = "ses_review".into();
        s.save_session(&session, None, false).unwrap();
        s.set_feedback_state("ses_review", &ids(&["a", "b"]), Some("sent"), 10)
            .unwrap();
        // Another state replaces the first; clearing makes a point open again (the row goes).
        s.set_feedback_state("ses_review", &ids(&["b"]), Some("resolved"), 20)
            .unwrap();
        s.set_feedback_state("ses_review", &ids(&["a"]), None, 30)
            .unwrap();
        // The state of a conversation that is not in the database is pruned.
        s.set_feedback_state("ses_gone", &ids(&["z"]), Some("sent"), 40)
            .unwrap();
        s.prune_handovers().unwrap();
    }
    let s = Store::open(&t.data()).unwrap();
    assert_eq!(
        s.feedback_states("ses_review").unwrap(),
        vec![("b".to_string(), "resolved".to_string())]
    );
    assert!(s.feedback_states("ses_gone").unwrap().is_empty());
}

#[test]
fn rows_written_with_retired_chat_values_still_read() {
    // A database from before 11 November 2026: a session seen through the rebuilt terminal and the stream driver, a message with
    // a question block, the mailbox's `held` delivery and an unfinished stream. They must keep reading, or the person's history
    // would vanish.
    let t = Tmp::new("retired");
    let mut session = example_session();
    session.archived = false;
    let mut m = message(&session.id, "msg_old", 0, "bonjour");
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.save_session(&session, None, false).unwrap();
        s.put_message(&mut m).unwrap();
    }
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    let data: String = raw
        .query_row(
            "SELECT data FROM sessions WHERE id=?1",
            [&session.id],
            |r| r.get(0),
        )
        .unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&data).unwrap();
    old["stateSource"] = "stream".into();
    old["context"] = serde_json::json!({"usedTokens": 1, "maxTokens": 2, "percent": 50.0, "exact": true, "source": "host", "asOf": 1});
    old["cost"] = serde_json::json!({"usd": 0.1, "estimated": true, "source": "result", "asOf": 1});
    old["capabilities"]["canAnswer"] = old["capabilities"]["canRead"].clone();
    old["terminal"] = serde_json::json!({"available": true, "level": "reconstructed", "reason": {"code": "term.final_only"},
        "commandActive": false, "queued": 0, "external": {"mode": "none", "reason": null}});
    raw.execute(
        "UPDATE sessions SET data=?2 WHERE id=?1",
        rusqlite::params![session.id, old.to_string()],
    )
    .unwrap();
    let data: String = raw
        .query_row("SELECT data FROM messages WHERE id='msg_old'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&data).unwrap();
    old["delivery"] = "held".into();
    old["status"] = "streaming".into();
    old["deltaSeq"] = 3.into();
    old["blocks"].as_array_mut().unwrap().push(serde_json::json!({"kind": "question", "questionId": "qst_1", "state": "pending",
        "questions": [], "answers": null, "answerable": {"allowed": false, "modes": [], "reason": null}}));
    raw.execute(
        "UPDATE messages SET data=?1 WHERE id='msg_old'",
        [old.to_string()],
    )
    .unwrap();
    // As the database stood before the migration that retired these values.
    raw.execute_batch(
        "CREATE TABLE drafts(principal TEXT NOT NULL, session_id TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(principal, session_id)) WITHOUT ROWID;
         CREATE TABLE commands(session_id TEXT NOT NULL, id TEXT NOT NULL, started_at INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY(session_id, id)) WITHOUT ROWID;
         CREATE INDEX commands_recent ON commands(session_id, started_at);",
    )
    .unwrap();
    rewind(&raw, "DROP TABLE drafts");
    drop(raw);

    let s = Store::open(&t.data()).unwrap();
    // The rows were rewritten once, by the migration, not upgraded at every read.
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    let data: String = raw
        .query_row(
            "SELECT data FROM sessions WHERE id=?1",
            [&session.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&data).unwrap()["terminal"]["level"],
        "none"
    );
    drop(raw);
    let read = s
        .session(&session.id)
        .unwrap()
        .expect("the old row reads")
        .session;
    assert_eq!(read.terminal.level, TerminalLevel::None);
    assert!(!read.terminal.available && read.terminal.reason.is_none());
    assert_eq!(read.state_source, StateSource::Transcript);
    assert!(read.context.is_none() && read.cost.is_none());
    assert_eq!(s.active_sessions().unwrap().len(), 1);
    let read = s
        .message("msg_old")
        .unwrap()
        .expect("the old message reads");
    assert_eq!(read.delivery, Some(Delivery::Started));
    assert_eq!(read.status, MessageStatus::Interrupted);
    assert_eq!(text_of(&read), "bonjour");
    match &read.blocks[1] {
        Block::UnsupportedBlock(u) => assert_eq!(u.source_type.as_deref(), Some("question")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_empty_desk_stored_before_the_draw_is_read_as_never_touched() {
    // Issue #79: before, `desk: []` meant both "never chosen" and "emptied". A persona stored then with an empty desk gets the
    // objects drawn from the seed; a chosen desk keeps its objects, and a bare desk chosen after the migration stays bare.
    let t = Tmp::new("desk");
    let mut old = example_session();
    old.id = "ses_old".into();
    old.persona = Some(Persona {
        role: Some("Architect".into()),
        look: None,
        desk: Some(Vec::new()),
    });
    let mut kept = example_session();
    kept.id = "ses_kept".into();
    kept.persona = Some(Persona {
        role: None,
        look: None,
        desk: Some(vec![DeskItem::Plant, DeskItem::Mug]),
    });
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.save_session(&old, None, false).unwrap();
        s.save_session(&kept, None, false).unwrap();
    }
    let raw = rusqlite::Connection::open(t.data().join("shelltown.db")).unwrap();
    raw.execute(
        "INSERT INTO sessions(id, source, archived, title_custom, data) VALUES('ses_junk', 'claude-local', 0, 0, 'not json')",
        [],
    )
    .unwrap();
    rewind(&raw, "$.persona.desk");
    drop(raw);

    let mut s = Store::open(&t.data()).unwrap();
    let read = |s: &Store, id: &str| {
        s.session(id)
            .unwrap()
            .expect("the row reads")
            .session
            .persona
    };
    let p = read(&s, "ses_old").expect("the role stays");
    assert_eq!(p.role.as_deref(), Some("Architect"));
    assert_eq!(p.desk, None, "an old empty desk is the draw");
    assert_eq!(
        read(&s, "ses_kept").unwrap().desk,
        Some(vec![DeskItem::Plant, DeskItem::Mug])
    );
    let mut bare = example_session();
    bare.id = "ses_bare".into();
    bare.persona = Some(Persona {
        role: None,
        look: None,
        desk: Some(Vec::new()),
    });
    s.save_session(&bare, None, false).unwrap();
    drop(s);
    let s = Store::open(&t.data()).unwrap();
    assert_eq!(read(&s, "ses_bare").unwrap().desk, Some(Vec::new()));
}

#[test]
fn a_meta_key_outlives_a_reopen_until_it_is_deleted() {
    let t = Tmp::new("meta-cle");
    {
        let mut s = Store::open(&t.data()).unwrap();
        s.set_meta("codex.exec_filed.a", "1").unwrap();
        s.delete_meta("absent").unwrap();
    }
    let mut s = Store::open(&t.data()).unwrap();
    assert_eq!(s.meta("codex.exec_filed.a").unwrap().as_deref(), Some("1"));
    s.delete_meta("codex.exec_filed.a").unwrap();
    assert_eq!(s.meta("codex.exec_filed.a").unwrap(), None);
}

#[test]
fn a_busy_base_fails_to_open_and_is_kept_as_it_is() {
    // Issue #142: a database another process holds (an engine still ending, a disk that does not answer) says nothing about its
    // content. It is never set aside for a fresh, empty one: the opening fails and the next one finds every conversation.
    let t = Tmp::new("occupee");
    {
        let s = Store::open(&t.data()).unwrap();
        assert!(s.quarantined().is_none());
    }
    let db = t.data().join("shelltown.db");
    let holder = rusqlite::Connection::open(&db).unwrap();
    holder
        .execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; INSERT INTO meta(key, value) VALUES('held', '1');")
        .unwrap();
    assert!(
        Store::open(&t.data()).is_err(),
        "a busy database must not open"
    );
    let aside = fs::read_dir(t.data())
        .unwrap()
        .filter(|f| {
            f.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("suspect")
        })
        .count();
    assert_eq!(aside, 0, "nothing set aside");
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);
    let s = Store::open(&t.data()).unwrap();
    assert!(s.quarantined().is_none(), "the same database, kept");
}
