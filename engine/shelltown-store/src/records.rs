//! The small keyed tables: settings, media, the private records kept across a restart (pending sends, hosted children),
//! idempotent responses, files touched and daily counters.
use super::{to_i64, to_u64, MediaRow, Result, SettingRow, Store, StoreError};
use rusqlite::{params, OptionalExtension};
use shelltown_core::protocol::MediaRef;

const DAY_MS: u64 = 86_400_000;

impl Store {
    // --- Settings --------------------------------------------------------------------------------

    pub fn setting_put(
        &mut self,
        scope: &str,
        principal: &str,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<()> {
        self.conn
            .prepare_cached("INSERT INTO settings(scope, principal, key, value) VALUES(?1,?2,?3,?4) ON CONFLICT(scope, principal, key) DO UPDATE SET value=excluded.value")?
            .execute([scope, principal, key, &value.to_string()])?;
        Ok(())
    }

    /// All the written values. An unreadable value is discarded; the engine validates the rest before use.
    pub fn settings(&self) -> Result<Vec<SettingRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT scope, principal, key, value FROM settings")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (scope, principal, key, value) = row?;
            if let Ok(value) = serde_json::from_str(&value) {
                out.push(SettingRow {
                    scope,
                    principal,
                    key,
                    value,
                });
            }
        }
        Ok(out)
    }

    // --- Media -----------------------------------------------------------------------------------

    pub fn media_put(
        &mut self,
        media: &MediaRef,
        session_id: &str,
        bytes: Option<&[u8]>,
        file: Option<&str>,
    ) -> Result<()> {
        let data = serde_json::to_string(media).map_err(|_| StoreError::NotFound)?;
        self.conn
            .prepare_cached("INSERT INTO media(id, session_id, data, bytes, file) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET session_id=excluded.session_id, data=excluded.data, bytes=excluded.bytes, file=excluded.file")?
            .execute(params![media.id, session_id, data, bytes, file])?;
        Ok(())
    }

    pub fn media_get(&self, id: &str) -> Result<Option<MediaRow>> {
        type Row = (String, String, Option<Vec<u8>>, Option<String>);
        let row: Option<Row> = self
            .conn
            .prepare_cached("SELECT session_id, data, bytes, file FROM media WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        Ok(row.and_then(|(session_id, data, bytes, file)| {
            serde_json::from_str::<MediaRef>(&data)
                .ok()
                .map(|media| MediaRow {
                    media,
                    session_id,
                    bytes,
                    file,
                })
        }))
    }

    // --- Pending sends, hosted children ----------------------------------------------------------

    /// Private continuity records. Unlike indexed transcript messages, these preserve the person's exact draft.
    pub fn send_put(&self, session: &str, key: &str, data: &str) -> Result<()> {
        self.conn.execute("INSERT INTO pending_sends VALUES(?1,?2,?3) ON CONFLICT(session_id,key) DO UPDATE SET data=excluded.data", params![session,key,data])?;
        Ok(())
    }

    pub fn send_get(&self, session: &str, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT data FROM pending_sends WHERE session_id=?1 AND key=?2",
                [session, key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn sends(&self) -> Result<Vec<String>> {
        let mut q = self
            .conn
            .prepare("SELECT data FROM pending_sends ORDER BY session_id,key")?;
        let rows = q
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn sends_for(&self, session: &str) -> Result<Vec<String>> {
        let mut q = self
            .conn
            .prepare("SELECT data FROM pending_sends WHERE session_id=?1 ORDER BY key")?;
        let rows = q
            .query_map([session], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn send_delete(&self, session: &str, key: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM pending_sends WHERE session_id=?1 AND key=?2",
            [session, key],
        )?;
        Ok(())
    }

    pub fn child_put(&self, pid: i32, started: u64) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO hosted_children VALUES(?1,?2)",
            params![pid, to_i64(started)],
        )?;
        Ok(())
    }

    pub fn children(&self) -> Result<Vec<(i32, u64)>> {
        let mut q = self
            .conn
            .prepare("SELECT pid,started_at FROM hosted_children")?;
        let rows = q
            .query_map([], |r| Ok((r.get(0)?, to_u64(r.get(1)?))))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn child_delete(&self, pid: i32) -> Result<()> {
        self.conn
            .execute("DELETE FROM hosted_children WHERE pid=?1", [pid])?;
        Ok(())
    }

    // --- Idempotency -----------------------------------------------------------------------------

    /// Response already given to this method and this key, less than 24 h ago.
    pub fn idempotent_get(&self, method: &str, key: &str, now: u64) -> Result<Option<String>> {
        let row: Option<(String, i64)> = self
            .conn
            .prepare_cached("SELECT response, at FROM idempotency WHERE method=?1 AND key=?2")?
            .query_row([method, key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row
            .filter(|(_, at)| now.saturating_sub(to_u64(*at)) <= DAY_MS)
            .map(|(response, _)| response))
    }

    pub fn idempotent_delete(&self, method: &str, key: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM idempotency WHERE method=?1 AND key=?2",
            [method, key],
        )?;
        Ok(())
    }

    pub fn idempotent_put(
        &mut self,
        method: &str,
        key: &str,
        response: &str,
        now: u64,
    ) -> Result<()> {
        self.conn
            .prepare_cached("INSERT INTO idempotency(method, key, response, at) VALUES(?1,?2,?3,?4) ON CONFLICT(method, key) DO UPDATE SET response=excluded.response, at=excluded.at")?
            .execute(params![method, key, response, to_i64(now)])?;
        self.conn
            .prepare_cached("DELETE FROM idempotency WHERE at<?1")?
            .execute([to_i64(now.saturating_sub(DAY_MS))])?;
        Ok(())
    }

    // --- Files, daily counters --------------------------------------------------------------------

    pub fn file_touched(&mut self, session_id: &str, path: &str) -> Result<()> {
        self.conn
            .prepare_cached("INSERT OR IGNORE INTO session_files(session_id, path) VALUES(?1,?2)")?
            .execute([session_id, path])?;
        Ok(())
    }

    pub fn files_touched(&self, session_id: &str, limit: u64) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT path FROM session_files WHERE session_id=?1 LIMIT ?2")?;
        let rows = stmt.query_map(params![session_id, to_i64(limit)], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn files_touched_count(&self, session_id: &str) -> Result<u64> {
        let n: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM session_files WHERE session_id=?1")?
            .query_row([session_id], |r| r.get(0))?;
        Ok(to_u64(n))
    }

    /// Counter of the day: tool bar, usage.
    pub fn daily_put(
        &mut self,
        day: &str,
        kind: &str,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<()> {
        self.conn
            .prepare_cached("INSERT INTO daily(day, kind, key, data) VALUES(?1,?2,?3,?4) ON CONFLICT(day, kind, key) DO UPDATE SET data=excluded.data")?
            .execute([day, kind, key, &value.to_string()])?;
        Ok(())
    }

    pub fn daily_all(&self, day: &str, kind: &str) -> Result<Vec<(String, serde_json::Value)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, data FROM daily WHERE day=?1 AND kind=?2")?;
        let rows = stmt.query_map([day, kind], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (key, data) = row?;
            if let Ok(value) = serde_json::from_str(&data) {
                out.push((key, value));
            }
        }
        Ok(out)
    }
}
