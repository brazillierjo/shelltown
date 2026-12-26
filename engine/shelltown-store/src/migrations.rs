//! The schema's migrations, in order, and the one-off rewrite of the rows a migration retired. A shipped migration never
//! changes: a database that ran it would no longer match the expected schema, and would be set aside at opening.
use rusqlite::{params, Connection};
use shelltown_core::layout::{next_room_slot, RoomSlot};
use shelltown_core::protocol::{Block, LitUnsupported, Message, Room, Session, UnsupportedBlock};

/// Migrations, in order. `PRAGMA user_version` says how many have run.
pub const MIGRATIONS: &[&str] = &[
    r"
    CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE projects(id TEXT PRIMARY KEY, root TEXT UNIQUE, data TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE rooms(id TEXT PRIMARY KEY, project_id TEXT, floor_id TEXT NOT NULL, visible INTEGER NOT NULL, data TEXT NOT NULL) WITHOUT ROWID;
    CREATE INDEX rooms_project ON rooms(project_id);
    CREATE TABLE sessions(
      id TEXT PRIMARY KEY, provider_id TEXT, source TEXT NOT NULL, archived INTEGER NOT NULL, archived_at INTEGER,
      project_id TEXT, room_id TEXT, floor_id TEXT, title TEXT, title_custom INTEGER NOT NULL, data TEXT NOT NULL);
    CREATE INDEX sessions_archived ON sessions(archived);
    CREATE TABLE session_aliases(provider_id TEXT PRIMARY KEY, session_id TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE messages(
      pk INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, session_id TEXT NOT NULL, subagent TEXT NOT NULL,
      ordinal INTEGER NOT NULL, rev INTEGER NOT NULL, created_at INTEGER NOT NULL, search TEXT NOT NULL, data TEXT NOT NULL);
    CREATE INDEX messages_page ON messages(session_id, subagent, ordinal);
    CREATE INDEX messages_rev ON messages(session_id, rev);
    CREATE VIRTUAL TABLE messages_fts USING fts5(search, content='messages', content_rowid='pk', tokenize='unicode61 remove_diacritics 2');
    CREATE TABLE transcripts(key TEXT PRIMARY KEY, session_id TEXT NOT NULL, offset INTEGER NOT NULL, dev INTEGER NOT NULL, ino INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, state TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE drafts(principal TEXT NOT NULL, session_id TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(principal, session_id)) WITHOUT ROWID;
    CREATE TABLE settings(scope TEXT NOT NULL, principal TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(scope, principal, key)) WITHOUT ROWID;
    CREATE TABLE journal(id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, kind TEXT NOT NULL, code TEXT NOT NULL, session_id TEXT, detail TEXT NOT NULL, prev TEXT NOT NULL, hash TEXT NOT NULL);
    CREATE TABLE media(id TEXT PRIMARY KEY, session_id TEXT NOT NULL, data TEXT NOT NULL, bytes BLOB, file TEXT) WITHOUT ROWID;
    CREATE TABLE idempotency(method TEXT NOT NULL, key TEXT NOT NULL, response TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(method, key)) WITHOUT ROWID;
    ",
    r"
    CREATE TABLE commands(session_id TEXT NOT NULL, id TEXT NOT NULL, started_at INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY(session_id, id)) WITHOUT ROWID;
    CREATE INDEX commands_recent ON commands(session_id, started_at);
    CREATE TABLE session_files(session_id TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(session_id, path)) WITHOUT ROWID;
    CREATE TABLE daily(day TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(day, kind, key)) WITHOUT ROWID;
    ",
    // Decision 0016: a hidden session is neither in the world, nor in the archives, nor in the search. The row stays.
    "ALTER TABLE sessions ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;",
    // Decision 0027: the version of a project's notes a session received when Shelltown started or resumed it.
    "ALTER TABLE sessions ADD COLUMN knowledge_rev INTEGER;",
    // Decision 0028: the handovers the person made from one conversation to the other agent's. One row per pair.
    "CREATE TABLE handovers(from_id TEXT NOT NULL, to_id TEXT NOT NULL, at INTEGER NOT NULL, from_agent TEXT NOT NULL, to_agent TEXT NOT NULL, from_title TEXT, to_title TEXT, PRIMARY KEY(from_id, to_id)) WITHOUT ROWID;
     CREATE INDEX handovers_to ON handovers(to_id);",
    // Issue #39: exact user sends are private drafts until delivery, never reconstructed from a notice.
    "CREATE TABLE pending_sends(session_id TEXT NOT NULL, key TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(session_id, key)) WITHOUT ROWID;
     CREATE TABLE hosted_children(pid INTEGER PRIMARY KEY, started_at INTEGER NOT NULL);",
    // Decision 0028: what became of the points of feedback of a reviewing conversation (handed back, or settled by the person).
    "CREATE TABLE handover_feedback(session_id TEXT NOT NULL, item_id TEXT NOT NULL, state TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(session_id, item_id)) WITHOUT ROWID;",
    RETIRE_CHAT,
    // Issue #79: a desk never chosen is now `null` (objects drawn from the seed) and an empty list a bare desk the person chose.
    // Before, an empty list meant both: a persona stored then with one is read as never touched. `CASE` keeps a row that is not
    // JSON from failing the migration.
    "UPDATE sessions SET data = json_set(data, '$.persona.desk', NULL)
     WHERE CASE WHEN json_valid(data) THEN json_extract(data, '$.persona.desk') = '[]' ELSE 0 END;",
    // The goals feature was removed (13 November 2026): the goals kept per project (`meta` rows `goals:<project>`) go with it.
    "DELETE FROM meta WHERE key GLOB 'goals:*';",
    RETIRE_TASKS_AND_CLOUD,
    HOT_DESKS,
    RETIRE_LEVELS,
];

/// Issue #135: the office has no levels any more (one since decision 0014). Before this runs, `merge_levels` gives each room
/// still on an old level its place among the others; then the level goes from every room and session, content and column. `CASE`
/// keeps a row that is not JSON from failing the migration.
const RETIRE_LEVELS: &str = "UPDATE rooms SET data=json_remove(data, '$.floorId')
       WHERE CASE WHEN json_valid(data) THEN json_type(data, '$.floorId') IS NOT NULL ELSE 0 END;
     UPDATE sessions SET data=json_remove(data, '$.floorId')
       WHERE CASE WHEN json_valid(data) THEN json_type(data, '$.floorId') IS NOT NULL ELSE 0 END;
     ALTER TABLE rooms DROP COLUMN floor_id;
     ALTER TABLE sessions DROP COLUMN floor_id;";

/// The level the rooms were brought onto at every start since decision 0014 (the projects one).
const KEPT_LEVEL: &str = "flr_projets";

/// Issue #134: the Commons and the Discussions rooms become ONE "Hot desks" room (`rom_hotdesks`, kind `hotdesks`). The Commons
/// row, or else the Discussions row, keeps its place in the office and becomes the new room; the other goes. Every session of
/// either room moves to it (column and content). A name the person gave the room stays; a row that is not JSON never becomes the
/// new room, and `CASE` keeps a session row that is not JSON from failing the migration.
const HOT_DESKS: &str = "UPDATE rooms SET id='rom_hotdesks', data=json_set(data, '$.id', 'rom_hotdesks', '$.kind', 'hotdesks',
         '$.name', CASE WHEN json_extract(data, '$.nameIsCustom') THEN json_extract(data, '$.name') ELSE '@room.hotdesks' END)
       WHERE id = (SELECT id FROM rooms WHERE id IN ('rom_commun', 'rom_discussions') AND json_valid(data) ORDER BY id = 'rom_commun' DESC LIMIT 1)
         AND NOT EXISTS (SELECT 1 FROM rooms WHERE id='rom_hotdesks');
     DELETE FROM rooms WHERE id IN ('rom_commun', 'rom_discussions');
     UPDATE sessions SET room_id='rom_hotdesks', data=CASE WHEN json_valid(data) THEN json_set(data, '$.roomId', 'rom_hotdesks') ELSE data END
       WHERE room_id IN ('rom_commun', 'rom_discussions');";

/// Scheduled tasks and cloud sessions were removed (13 November 2026): their conversations go with everything kept for them
/// (messages, out of the search index too; images; handovers and feedback), and so does the tasks' room. Rows the engine could
/// no longer read, never shown again. The security journal keeps its lines: they are chained.
const RETIRE_TASKS_AND_CLOUD: &str = "CREATE TEMP TABLE retired AS SELECT id FROM sessions WHERE source IN ('task', 'claude-cloud');
     INSERT INTO messages_fts(messages_fts, rowid, search)
       SELECT 'delete', pk, search FROM messages WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM messages WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM session_aliases WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM transcripts WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM session_files WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM pending_sends WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM media WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM handover_feedback WHERE session_id IN (SELECT id FROM retired);
     DELETE FROM handovers WHERE from_id IN (SELECT id FROM retired) OR to_id IN (SELECT id FROM retired);
     DELETE FROM sessions WHERE id IN (SELECT id FROM retired);
     DROP TABLE retired;
     DELETE FROM rooms WHERE CASE WHEN json_valid(data) THEN json_extract(data, '$.kind') = 'tasks' ELSE 0 END;";

/// The conversation is the CLI's terminal (11 November 2026): no Shelltown composer, so no drafts, and no screen rebuilt from the
/// commands of a transcript. With this migration, the rows written before are rewritten once (`upgrade_retired_rows`).
const RETIRE_CHAT: &str = "DROP TABLE drafts;
     DROP INDEX commands_recent;
     DROP TABLE commands;";

pub(super) fn apply_migrations(conn: &Connection, from: i64) -> rusqlite::Result<()> {
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(from.max(0) as usize) {
        let step = || {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            // The rooms move while their level is still known.
            if *sql == RETIRE_LEVELS {
                merge_levels(conn)?;
            }
            conn.execute_batch(sql)?;
            if *sql == RETIRE_CHAT {
                upgrade_retired_rows(conn)?;
            }
            conn.execute_batch(&format!("PRAGMA user_version={}; COMMIT;", i + 1))
        };
        step().inspect_err(|_| {
            let _ = conn.execute_batch("ROLLBACK");
        })?;
    }
    Ok(())
}

/// Each room the engine reads that is on another level than the kept one takes the next free slot after the rooms already
/// there, in its old (row, order) order: none overlaps another, and a room of the kept level keeps its place. Slots stay
/// reserved for hidden rooms too, as in the engine (`free_slot`).
fn merge_levels(conn: &Connection) -> rusqlite::Result<()> {
    let mut taken = Vec::new();
    let mut moving = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id, floor_id, data FROM rooms")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (id, level, data) = row?;
            let Ok(room) = serde_json::from_str::<Room>(&data) else {
                continue;
            };
            let slot = RoomSlot {
                row: room.row,
                order: room.order,
            };
            if level.as_deref() == Some(KEPT_LEVEL) {
                taken.push(slot);
            } else {
                moving.push((slot, id));
            }
        }
    }
    moving.sort();
    let mut write = conn
        .prepare("UPDATE rooms SET data=json_set(data, '$.row', ?2, '$.order', ?3) WHERE id=?1")?;
    for (_, id) in moving {
        let slot = next_room_slot(&taken);
        taken.push(slot);
        write.execute(params![
            id,
            crate::to_i64(slot.row),
            crate::to_i64(slot.order)
        ])?;
    }
    Ok(())
}

/// Rewrites the session and message rows that hold a retired value. Only rows the current types refuse are touched, and only
/// when the rewrite makes them read; anything else that does not read stays as it was.
fn upgrade_retired_rows(conn: &Connection) -> rusqlite::Result<()> {
    rewrite_rows::<Session>(
        conn,
        "SELECT rowid, data FROM sessions",
        "UPDATE sessions SET data=?2 WHERE rowid=?1",
        upgrade_session,
    )?;
    // Messages are many: only those that can hold a retired value are read.
    rewrite_rows::<Message>(
        conn,
        "SELECT pk, data FROM messages WHERE instr(data, '\"question\"') > 0 OR instr(data, '\"held\"') > 0 OR instr(data, '\"streaming\"') > 0",
        "UPDATE messages SET data=?2 WHERE pk=?1",
        upgrade_message,
    )
}

fn rewrite_rows<T: serde::de::DeserializeOwned>(
    conn: &Connection,
    select: &str,
    update: &str,
    upgrade: fn(&mut serde_json::Value),
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(select)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut changed = Vec::new();
    for row in rows {
        let (key, data) = row?;
        if serde_json::from_str::<T>(&data).is_ok() {
            continue;
        }
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&data) else {
            continue;
        };
        upgrade(&mut value);
        if serde_json::from_value::<T>(value.clone()).is_ok() {
            changed.push((key, value.to_string()));
        }
    }
    let mut write = conn.prepare(update)?;
    for (key, data) in changed {
        write.execute(params![key, data])?;
    }
    Ok(())
}

/// The retired values of a stored session.
fn upgrade_session(v: &mut serde_json::Value) {
    use serde_json::Value;
    // The screen rebuilt from a transcript (`reconstructed`, `live_output`) is gone: no screen, the page shows a placard.
    if let Some(t) = v.get_mut("terminal").and_then(Value::as_object_mut) {
        if !matches!(
            t.get("level").and_then(Value::as_str),
            Some("none" | "live_screen")
        ) {
            t.insert("level".into(), "none".into());
            t.insert("available".into(), false.into());
            t.insert("reason".into(), Value::Null);
        }
    }
    // The stream-json driver was the only `stream` source; its context and cost figures (`host`, `result`) went with it.
    if v.get("stateSource").and_then(Value::as_str) == Some("stream") {
        v["stateSource"] = "transcript".into();
    }
    for (key, retired) in [("context", "host"), ("cost", "result")] {
        if v.get(key)
            .and_then(|c| c.get("source"))
            .and_then(Value::as_str)
            == Some(retired)
        {
            v[key] = Value::Null;
        }
    }
}

/// The retired values of a stored message: a question block (the chat answered it) becomes unsupported content, the mailbox's
/// `held` delivery reads as `started`, and a text that never finished streaming as `interrupted`.
fn upgrade_message(v: &mut serde_json::Value) {
    use serde_json::Value;
    if v.get("delivery").and_then(Value::as_str) == Some("held") {
        v["delivery"] = "started".into();
    }
    if v.get("status").and_then(Value::as_str) == Some("streaming") {
        v["status"] = "interrupted".into();
    }
    if let Some(blocks) = v.get_mut("blocks").and_then(Value::as_array_mut) {
        for block in blocks {
            if block.get("kind").and_then(Value::as_str) == Some("question") {
                let unsupported = Block::UnsupportedBlock(UnsupportedBlock {
                    kind: LitUnsupported,
                    source_type: Some("question".to_string()),
                    label: shelltown_core::label::Label::new("block.unsupported"),
                });
                if let Ok(replaced) = serde_json::to_value(unsupported) {
                    *block = replaced;
                }
            }
        }
    }
}
