//! Search: the names of sessions, rooms and projects first, then the messages through the full-text index. A query is
//! never read as an FTS5 expression.
use super::{to_i64, to_u64, Result, SearchOutcome, SearchRequest, Store, StoreError};
use rusqlite::{params, Connection};
use shelltown_core::protocol::{Project, Room, SearchHit, SearchHitKind, SearchHitSnippet};

impl Store {
    pub fn search(&self, r: &SearchRequest) -> Result<SearchOutcome> {
        search_on(&self.conn, r)
    }
}

/// Each word becomes a quoted string: the query is never interpreted as an expression. The last
/// word counts as a prefix. Inner quotes are doubled (FTS5 documentation).
fn fts_query(query: &str) -> Option<String> {
    let mut parts = Vec::new();
    for word in query.split_whitespace() {
        let clean: String = word.chars().filter(|c| !c.is_control()).collect();
        if clean.chars().any(char::is_alphanumeric) {
            parts.push(format!("\"{}\"", clean.replace('"', "\"\"")));
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut text = parts.join(" ");
    text.push_str(" *");
    Some(text)
}

const MARK_OPEN: char = '\u{e000}';
const MARK_CLOSE: char = '\u{e001}';

fn snippet_pieces(marked: &str) -> Vec<SearchHitSnippet> {
    let mut pieces = Vec::new();
    let mut rest = marked;
    while let Some(start) = rest.find(MARK_OPEN) {
        if start > 0 {
            pieces.push(SearchHitSnippet {
                text: rest[..start].to_string(),
                match_: false,
            });
        }
        let after = &rest[start + MARK_OPEN.len_utf8()..];
        let end = after.find(MARK_CLOSE).unwrap_or(after.len());
        pieces.push(SearchHitSnippet {
            text: after[..end].to_string(),
            match_: true,
        });
        rest = after.get(end + MARK_CLOSE.len_utf8()..).unwrap_or("");
    }
    if !rest.is_empty() {
        pieces.push(SearchHitSnippet {
            text: rest.to_string(),
            match_: false,
        });
    }
    pieces
}

fn name_pieces(name: &str, query: &str) -> Vec<SearchHitSnippet> {
    let lower = name.to_lowercase();
    let needle = query.trim().to_lowercase();
    match lower.find(&needle) {
        Some(at) if lower.len() == name.len() && !needle.is_empty() => {
            let end = at + needle.len();
            let mut out = Vec::new();
            if at > 0 {
                out.push(SearchHitSnippet {
                    text: name[..at].to_string(),
                    match_: false,
                });
            }
            out.push(SearchHitSnippet {
                text: name[at..end].to_string(),
                match_: true,
            });
            if end < name.len() {
                out.push(SearchHitSnippet {
                    text: name[end..].to_string(),
                    match_: false,
                });
            }
            out
        }
        _ => vec![SearchHitSnippet {
            text: name.to_string(),
            match_: false,
        }],
    }
}

fn like_pattern(query: &str) -> String {
    let mut out = String::with_capacity(query.len() + 2);
    out.push('%');
    for c in query.trim().chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// A search on the engine's connection or a reader's: names on the first page, then messages, `r.limit` hits in all.
pub(super) fn search_on(conn: &Connection, r: &SearchRequest) -> Result<SearchOutcome> {
    let limit = r.limit.clamp(1, 100);
    let offset = match &r.cursor {
        Some(c) => c
            .strip_prefix("c:")
            .and_then(|d| d.parse::<u64>().ok())
            .ok_or(StoreError::BadCursor)?,
        None => 0,
    };
    let mut hits: Vec<SearchHit> = Vec::new();
    let like = like_pattern(&r.query);
    // Names: first page only.
    if offset == 0 && !r.query.trim().is_empty() {
        if r.wants(SearchHitKind::Session) {
            session_name_hits(conn, r, &like, limit, &mut hits)?;
        }
        if r.wants(SearchHitKind::Room) && r.session_id.is_none() {
            room_name_hits(conn, r, &like, limit, &mut hits)?;
        }
        if r.wants(SearchHitKind::Project) && r.session_id.is_none() {
            project_name_hits(conn, r, &like, limit, &mut hits)?;
        }
    }
    hits.truncate(limit as usize);
    let mut next_cursor = None;
    if r.wants(SearchHitKind::Message) && (hits.len() as u64) < limit {
        if let Some(query) = fts_query(&r.query) {
            let wanted = limit - hits.len() as u64;
            next_cursor = message_hits(conn, r, &query, wanted, offset, &mut hits)?;
        }
    }
    Ok(SearchOutcome { hits, next_cursor })
}

/// Sessions whose title holds the query. A hidden session never comes out.
fn session_name_hits(
    conn: &Connection,
    r: &SearchRequest,
    like: &str,
    limit: u64,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, title, project_id, room_id FROM sessions WHERE hidden=0 AND title LIKE ?1 ESCAPE '\\' AND (?2 IS NULL OR id=?2) AND (?3 IS NULL OR project_id=?3) ORDER BY archived, rowid DESC LIMIT ?4",
    )?;
    let rows = stmt.query_map(
        params![like, r.session_id, r.project_id, to_i64(limit)],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        },
    )?;
    for row in rows {
        let (id, title, project_id, room_id) = row?;
        hits.push(SearchHit {
            kind: SearchHitKind::Session,
            score: 5.0,
            snippet: name_pieces(&title, &r.query),
            title,
            at: None,
            session_id: Some(id),
            message_id: None,
            role: None,
            room_id,
            project_id,
        });
    }
    Ok(())
}

/// Rooms shown in the world whose name holds the query.
fn room_name_hits(
    conn: &Connection,
    r: &SearchRequest,
    like: &str,
    limit: u64,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let mut stmt = conn.prepare_cached("SELECT id, data FROM rooms WHERE visible=1 AND json_extract(data, '$.name') LIKE ?1 ESCAPE '\\' LIMIT ?2")?;
    let rows = stmt.query_map(params![like, to_i64(limit)], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (id, data) = row?;
        if let Ok(room) = serde_json::from_str::<Room>(&data) {
            if r.project_id
                .as_ref()
                .is_some_and(|p| room.project_id.as_ref() != Some(p))
            {
                continue;
            }
            let name = room.name.0.clone();
            hits.push(SearchHit {
                kind: SearchHitKind::Room,
                score: 4.0,
                snippet: name_pieces(&name, &r.query),
                title: name,
                at: None,
                session_id: None,
                message_id: None,
                role: None,
                room_id: Some(id),
                project_id: room.project_id,
            });
        }
    }
    Ok(())
}

/// Projects whose name holds the query.
fn project_name_hits(
    conn: &Connection,
    r: &SearchRequest,
    like: &str,
    limit: u64,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "SELECT data FROM projects WHERE json_extract(data, '$.name') LIKE ?1 ESCAPE '\\' LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![like, to_i64(limit)], |row| row.get::<_, String>(0))?;
    for row in rows {
        if let Ok(project) = serde_json::from_str::<Project>(&row?) {
            if r.project_id.as_ref().is_some_and(|p| *p != project.id) {
                continue;
            }
            hits.push(SearchHit {
                kind: SearchHitKind::Project,
                score: 3.0,
                snippet: name_pieces(&project.name, &r.query),
                title: project.name,
                at: None,
                session_id: None,
                message_id: None,
                role: None,
                room_id: project.room_id,
                project_id: Some(project.id),
            });
        }
    }
    Ok(())
}

/// Messages, through the full-text index, best first: `wanted` of them from `offset`. Returns the cursor of the next page
/// when there is one. Only the messages of a session whose row exists and is not hidden: the history indexer writes a
/// transcript's messages before its row and the rules' verdict (decision 0016), and a search may run in between.
fn message_hits(
    conn: &Connection,
    r: &SearchRequest,
    query: &str,
    wanted: u64,
    offset: u64,
    hits: &mut Vec<SearchHit>,
) -> Result<Option<String>> {
    let mut next_cursor = None;
    let mut stmt = conn.prepare_cached(
        "SELECT m.id, m.session_id, m.created_at, -bm25(messages_fts), snippet(messages_fts, 0, ?2, ?3, '…', 24), s.title, s.project_id, s.room_id, json_extract(m.data, '$.role')
         FROM messages_fts JOIN messages m ON m.pk=messages_fts.rowid JOIN sessions s ON s.id=m.session_id
         WHERE messages_fts MATCH ?1 AND s.hidden=0 AND (?4 IS NULL OR m.session_id=?4) AND (?5 IS NULL OR s.project_id=?5)
         ORDER BY bm25(messages_fts) LIMIT ?6 OFFSET ?7",
    )?;
    let rows = stmt.query_map(
        params![
            query,
            MARK_OPEN.to_string(),
            MARK_CLOSE.to_string(),
            r.session_id,
            r.project_id,
            to_i64(wanted + 1),
            to_i64(offset)
        ],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, f64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        },
    );
    // A query that FTS5 refuses despite the quotes gives zero results, not an error for the client.
    if let Ok(rows) = rows {
        for (taken, row) in rows.flatten().enumerate() {
            if taken as u64 == wanted {
                next_cursor = Some(format!("c:{}", offset + wanted));
                break;
            }
            let (id, session_id, created_at, score, snippet, title, project_id, room_id, role) =
                row;
            hits.push(SearchHit {
                kind: SearchHitKind::Message,
                score,
                title: title.unwrap_or_default(),
                snippet: snippet_pieces(&snippet),
                at: Some(to_u64(created_at)),
                session_id: Some(session_id),
                message_id: Some(id),
                // Who wrote it, so that a list of hits needs no read of each message.
                role: role.and_then(|r| serde_json::from_value(serde_json::Value::String(r)).ok()),
                room_id,
                project_id,
            });
        }
    }
    Ok(next_cursor)
}
