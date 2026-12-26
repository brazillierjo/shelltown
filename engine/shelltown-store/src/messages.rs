//! Messages of a conversation: written masked and indexed, read one at a time, by what changed since a `rev`, or by pages.
use super::{to_i64, to_u64, Changes, PageRequest, PageResult, Result, Store, StoreError};
use rusqlite::{params, Connection, OptionalExtension};
use shelltown_core::protocol::Message;
use shelltown_core::transcript::{mask_message, search_text};

/// Text indexed per message.
const MAX_INDEXED_BYTES: usize = 64 * 1024;

impl Store {
    /// Writes or replaces a message. Detected secrets are masked here, before the database and before the index; the message
    /// received in return is the one to send to clients.
    pub fn put_message(&mut self, message: &mut Message) -> Result<()> {
        mask_message(message);
        let mut search = search_text(message).replace(['\u{e000}', '\u{e001}'], "");
        if search.len() > MAX_INDEXED_BYTES {
            let mut end = MAX_INDEXED_BYTES;
            while !search.is_char_boundary(end) {
                end -= 1;
            }
            search.truncate(end);
        }
        let data = serde_json::to_string(message).map_err(|_| StoreError::NotFound)?;
        let subagent = message.subagent_id.as_deref().unwrap_or("");
        let existing: Option<(i64, String)> = self
            .conn
            .prepare_cached("SELECT pk, search FROM messages WHERE id=?1")?
            .query_row([&message.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let pk = match existing {
            Some((pk, old)) => {
                self.conn.prepare_cached("INSERT INTO messages_fts(messages_fts, rowid, search) VALUES('delete', ?1, ?2)")?.execute(params![pk, old])?;
                self.conn
                    .prepare_cached(
                        "UPDATE messages SET ordinal=?2, rev=?3, search=?4, data=?5 WHERE pk=?1",
                    )?
                    .execute(params![
                        pk,
                        to_i64(message.ordinal),
                        to_i64(message.rev),
                        search,
                        data
                    ])?;
                pk
            }
            None => {
                self.conn
                    .prepare_cached("INSERT INTO messages(id, session_id, subagent, ordinal, rev, created_at, search, data) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?
                    .execute(params![message.id, message.session_id, subagent, to_i64(message.ordinal), to_i64(message.rev), to_i64(message.created_at), search, data])?;
                self.conn.last_insert_rowid()
            }
        };
        self.conn
            .prepare_cached("INSERT INTO messages_fts(rowid, search) VALUES(?1, ?2)")?
            .execute(params![pk, search])?;
        Ok(())
    }

    /// Reads a message.
    pub fn message(&self, id: &str) -> Result<Option<Message>> {
        let row: Option<(i64, String)> = self
            .conn
            .prepare_cached("SELECT rev, data FROM messages WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row.and_then(|(rev, data)| parse_message(rev, &data)))
    }

    /// A page of the conversation.
    pub fn page(&self, r: &PageRequest) -> Result<PageResult> {
        page_on(&self.conn, r)
    }

    /// Messages modified since `since`. Beyond `max`, the client rereads by pages.
    pub fn messages_since(&self, session_id: &str, since: u64, max: u64) -> Result<Changes> {
        let head_rev = head_rev(&self.conn, session_id)?;
        let count: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM messages WHERE session_id=?1 AND rev>?2")?
            .query_row(params![session_id, to_i64(since)], |r| r.get(0))?;
        if to_u64(count) > max {
            return Ok(Changes {
                messages: Vec::new(),
                resync_required: true,
                head_rev,
            });
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT rev, data FROM messages WHERE session_id=?1 AND rev>?2 ORDER BY rev",
        )?;
        let rows = stmt.query_map(params![session_id, to_i64(since)], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut messages = Vec::new();
        for row in rows {
            let (rev, data) = row?;
            if let Some(m) = parse_message(rev, &data) {
                messages.push(m);
            }
        }
        Ok(Changes {
            messages,
            resync_required: false,
            head_rev,
        })
    }

    /// The messages of a session that hold a tool call, in the order they were made (subagents included), one at a time:
    /// the review reads edits and shell commands without loading the whole conversation. Only the `max` most recent are read;
    /// the answer says whether older ones were left out.
    pub fn for_each_tool_message(
        &self,
        session_id: &str,
        max: u64,
        mut visit: impl FnMut(Message),
    ) -> Result<bool> {
        const IS_TOOL: &str = "instr(data, '\"kind\":\"tool\"')>0";
        let boundary: Option<(i64, i64)> = self
            .conn
            .prepare_cached(&format!(
                "SELECT created_at, pk FROM messages WHERE session_id=?1 AND {IS_TOOL} ORDER BY created_at DESC, pk DESC LIMIT 1 OFFSET ?2"
            ))?
            .query_row(params![session_id, to_i64(max.saturating_sub(1))], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()?;
        let (from_at, from_pk) = boundary.unwrap_or((0, 0));
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT rev, data FROM messages WHERE session_id=?1 AND {IS_TOOL} AND (created_at, pk) >= (?2, ?3) ORDER BY created_at, pk"
        ))?;
        let rows = stmt.query_map(params![session_id, from_at, from_pk], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (rev, data) = row?;
            if let Some(m) = parse_message(rev, &data) {
                visit(m);
            }
        }
        // The boundary is the max-th most recent: one older exists if the (max+1)-th does.
        let older: Option<i64> = self
            .conn
            .prepare_cached(&format!(
                "SELECT pk FROM messages WHERE session_id=?1 AND {IS_TOOL} AND (created_at, pk) < (?2, ?3) LIMIT 1"
            ))?
            .query_row(params![session_id, from_at, from_pk], |r| r.get(0))
            .optional()?;
        Ok(boundary.is_some() && older.is_some())
    }

    /// Last `rev` of a session.
    pub fn head_rev(&self, session_id: &str) -> Result<u64> {
        head_rev(&self.conn, session_id)
    }

    /// Erases the messages of a session: its transcript was replaced, it is read again.
    pub fn delete_messages(&mut self, session_id: &str) -> Result<()> {
        let rows: Vec<(i64, String)> = {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT pk, search FROM messages WHERE session_id=?1")?;
            let mapped = stmt.query_map([session_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            mapped.collect::<rusqlite::Result<_>>()?
        };
        for (pk, search) in rows {
            self.conn.prepare_cached("INSERT INTO messages_fts(messages_fts, rowid, search) VALUES('delete', ?1, ?2)")?.execute(params![pk, search])?;
        }
        self.conn
            .prepare_cached("DELETE FROM messages WHERE session_id=?1")?
            .execute([session_id])?;
        Ok(())
    }

    /// Number of messages of a session (main conversation).
    pub fn message_count(&self, session_id: &str) -> Result<u64> {
        let n: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM messages WHERE session_id=?1 AND subagent=''")?
            .query_row([session_id], |r| r.get(0))?;
        Ok(to_u64(n))
    }

    /// Number of messages of a session's main conversation that the person or the agent wrote: Shelltown's own notices
    /// (system lines) are not counted. What says whether a conversation ever got as far as its transcript.
    pub fn conversation_message_count(&self, session_id: &str) -> Result<u64> {
        let n: i64 = self
            .conn
            .prepare_cached(
                "SELECT count(*) FROM messages WHERE session_id=?1 AND subagent='' AND json_valid(data) \
                 AND json_extract(data, '$.role') IN ('human', 'assistant')",
            )?
            .query_row([session_id], |r| r.get(0))?;
        Ok(to_u64(n))
    }
}

fn parse_message(rev: i64, data: &str) -> Option<Message> {
    let mut m: Message = serde_json::from_str(data).ok()?;
    m.rev = to_u64(rev);
    Some(m)
}

fn head_rev(conn: &Connection, session_id: &str) -> Result<u64> {
    let v: Option<i64> = conn
        .prepare_cached("SELECT max(rev) FROM messages WHERE session_id=?1")?
        .query_row([session_id], |r| r.get(0))?;
    Ok(v.map_or(0, to_u64))
}

fn parse_cursor(cursor: &str) -> Result<u64> {
    let digits = cursor.strip_prefix("o:").ok_or(StoreError::BadCursor)?;
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return Err(StoreError::BadCursor);
    }
    let value: u64 = digits.parse().map_err(|_| StoreError::BadCursor)?;
    if value > i64::MAX as u64 {
        return Err(StoreError::BadCursor);
    }
    Ok(value)
}

pub(super) fn page_on(conn: &Connection, r: &PageRequest) -> Result<PageResult> {
    let sub = r.subagent.as_deref().unwrap_or("");
    let limit = r.limit.max(1);
    let select_older = "SELECT ordinal, rev, data FROM messages WHERE session_id=?1 AND subagent=?2 AND ordinal<?3 ORDER BY ordinal DESC LIMIT ?4";
    let select_newer = "SELECT ordinal, rev, data FROM messages WHERE session_id=?1 AND subagent=?2 AND ordinal>?3 ORDER BY ordinal ASC LIMIT ?4";
    let fetch = |sql: &str, anchor: i64, count: u64| -> Result<Vec<(i64, i64, String)>> {
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map(params![r.session_id, sub, anchor, to_i64(count)], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    // Lines in the order in which they are kept first.
    let (rows, ascending_priority): (Vec<(i64, i64, String)>, bool) =
        if let Some(around) = &r.around {
            let target: Option<i64> = conn
                .prepare_cached(
                    "SELECT ordinal FROM messages WHERE id=?1 AND session_id=?2 AND subagent=?3",
                )?
                .query_row(params![around, r.session_id, sub], |row| row.get(0))
                .optional()?;
            let target = target.ok_or(StoreError::NotFound)?;
            let mut older = fetch(select_older, target, limit / 2)?;
            older.reverse();
            let mut rows = older;
            rows.extend(fetch(select_newer, target - 1, limit - rows.len() as u64)?);
            (rows, true)
        } else {
            match &r.cursor {
                Some(cursor) => {
                    let anchor = parse_cursor(cursor)?;
                    if r.newer {
                        (fetch(select_newer, to_i64(anchor), limit)?, true)
                    } else {
                        (fetch(select_older, to_i64(anchor), limit)?, false)
                    }
                }
                None => (fetch(select_older, i64::MAX, limit)?, false),
            }
        };
    let mut kept: Vec<(i64, i64, String)> = Vec::with_capacity(rows.len());
    let mut bytes = 0usize;
    for row in rows {
        bytes = bytes.saturating_add(row.2.len());
        if !kept.is_empty() && bytes > r.max_bytes {
            break;
        }
        kept.push(row);
    }
    if !ascending_priority {
        kept.reverse();
    }
    let first = kept.first().map(|k| k.0);
    let last = kept.last().map(|k| k.0);
    let exists = |sql: &str, anchor: i64| -> Result<bool> {
        let found: Option<i64> = conn
            .prepare_cached(sql)?
            .query_row(params![r.session_id, sub, anchor], |row| row.get(0))
            .optional()?;
        Ok(found.is_some())
    };
    let older_cursor = match first {
        Some(f)
            if exists(
                "SELECT 1 FROM messages WHERE session_id=?1 AND subagent=?2 AND ordinal<?3 LIMIT 1",
                f,
            )? =>
        {
            Some(format!("o:{f}"))
        }
        _ => None,
    };
    let newer_cursor = match last {
        Some(l)
            if exists(
                "SELECT 1 FROM messages WHERE session_id=?1 AND subagent=?2 AND ordinal>?3 LIMIT 1",
                l,
            )? =>
        {
            Some(format!("o:{l}"))
        }
        _ => None,
    };
    let messages: Vec<Message> = kept
        .iter()
        .filter_map(|(_, rev, data)| parse_message(*rev, data))
        .collect();
    let total: i64 = conn
        .prepare_cached("SELECT count(*) FROM messages WHERE session_id=?1 AND subagent=?2")?
        .query_row(params![r.session_id, sub], |row| row.get(0))?;
    Ok(PageResult {
        messages,
        older_cursor,
        newer_cursor,
        total: to_u64(total),
        head_rev: head_rev(conn, &r.session_id)?,
    })
}
