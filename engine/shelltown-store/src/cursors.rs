//! Read cursors of the transcripts, written in the same transaction as their messages. A key is a strict UUID, or
//! `uuid:agent` for a subagent: never a path.
use super::{to_i64, to_u64, Cursor, Result, Store, StoreError};
use rusqlite::{params, OptionalExtension};
use shelltown_core::sessionfile::is_strict_uuid;

impl Store {
    pub fn cursor_put(&mut self, c: &Cursor) -> Result<()> {
        if !valid_cursor_key(&c.key) {
            return Err(StoreError::BadCursor);
        }
        self.conn
            .prepare_cached("INSERT INTO transcripts(key, session_id, offset, dev, ino, size, mtime, state) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(key) DO UPDATE SET session_id=excluded.session_id, offset=excluded.offset, dev=excluded.dev, ino=excluded.ino, size=excluded.size, mtime=excluded.mtime, state=excluded.state")?
            .execute(params![c.key, c.session_id, to_i64(c.offset), to_i64(c.dev), to_i64(c.ino), to_i64(c.size), to_i64(c.mtime), c.state])?;
        Ok(())
    }

    /// A cursor whose key is not a UUID does not exist: no path will come out of it.
    pub fn cursor_get(&self, key: &str) -> Result<Option<Cursor>> {
        if !valid_cursor_key(key) {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached("SELECT key, session_id, offset, dev, ino, size, mtime, state FROM transcripts WHERE key=?1")?
            .query_row([key], cursor_from_row)
            .optional()?)
    }

    /// Forgets the cursor of a transcript: it will be read again from the start (its messages are rewritten identically).
    pub fn cursor_forget(&mut self, key: &str) -> Result<()> {
        if valid_cursor_key(key) {
            self.conn
                .prepare_cached("DELETE FROM transcripts WHERE key=?1")?
                .execute([key])?;
        }
        Ok(())
    }

    pub fn cursors(&self) -> Result<Vec<Cursor>> {
        let mut stmt = self.conn.prepare(
            "SELECT key, session_id, offset, dev, ino, size, mtime, state FROM transcripts",
        )?;
        let rows = stmt.query_map([], cursor_from_row)?;
        let mut out = Vec::new();
        for row in rows {
            let c = row?;
            if valid_cursor_key(&c.key) {
                out.push(c);
            }
        }
        Ok(out)
    }
}

fn valid_cursor_key(key: &str) -> bool {
    let (uuid, agent) = match key.split_once(':') {
        Some((u, a)) => (u, Some(a)),
        None => (key, None),
    };
    is_strict_uuid(uuid)
        && agent.is_none_or(|a| {
            !a.is_empty()
                && a.len() <= 120
                && a.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        })
}

fn cursor_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Cursor> {
    Ok(Cursor {
        key: r.get(0)?,
        session_id: r.get(1)?,
        offset: to_u64(r.get(2)?),
        dev: to_u64(r.get(3)?),
        ino: to_u64(r.get(4)?),
        size: to_u64(r.get(5)?),
        mtime: to_u64(r.get(6)?),
        state: r.get(7)?,
    })
}
