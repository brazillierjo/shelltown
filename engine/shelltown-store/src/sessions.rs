//! Sessions: their rows and source aliases, the handovers between conversations and the state of their feedback, the
//! version of the project's notes they received, what decides their visibility, and the paginated list.
use super::{
    to_i64, to_u64, HandoverRow, Result, SessionPage, SessionRow, Store, StoreError, VisibilityRow,
};
use rusqlite::{params, OptionalExtension};
use shelltown_core::protocol::Session;
use shelltown_core::sessionfile::is_strict_uuid;
use std::collections::HashSet;

impl Store {
    pub fn save_session(
        &mut self,
        session: &Session,
        provider_id: Option<&str>,
        title_is_custom: bool,
    ) -> Result<()> {
        let data = serde_json::to_string(session).map_err(|_| StoreError::NotFound)?;
        self.conn
            .prepare_cached(
                "INSERT INTO sessions(id, provider_id, source, archived, archived_at, project_id, room_id, title, title_custom, data) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(id) DO UPDATE SET provider_id=excluded.provider_id, archived=excluded.archived, archived_at=excluded.archived_at, project_id=excluded.project_id, room_id=excluded.room_id, title=excluded.title, title_custom=excluded.title_custom, data=excluded.data",
            )?
            .execute(params![
                session.id,
                provider_id,
                session.source.as_str(),
                i64::from(session.archived),
                session.archived_at.map(to_i64),
                session.project_id,
                session.room_id,
                session.title,
                i64::from(title_is_custom),
                data
            ])?;
        if let Some(provider) = provider_id {
            self.session_alias(provider, &session.id)?;
        }
        Ok(())
    }

    /// `/clear` changes the source identifier: both lead to the same session.
    pub fn session_alias(&mut self, provider_id: &str, session_id: &str) -> Result<()> {
        self.conn
            .prepare_cached("INSERT INTO session_aliases(provider_id, session_id) VALUES(?1,?2) ON CONFLICT(provider_id) DO UPDATE SET session_id=excluded.session_id")?
            .execute([provider_id, session_id])?;
        Ok(())
    }

    /// `Session.id` of a source identifier. Only a strict UUID is looked up.
    pub fn session_for_provider(&self, provider_id: &str) -> Result<Option<String>> {
        if !is_strict_uuid(provider_id) {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached("SELECT session_id FROM session_aliases WHERE provider_id=?1")?
            .query_row([provider_id], |r| r.get(0))
            .optional()?)
    }

    pub fn active_sessions(&self) -> Result<Vec<SessionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT provider_id, title_custom, data FROM sessions WHERE archived=0 AND hidden=0",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (provider, custom, data) = row?;
            if let Ok(session) = serde_json::from_str::<Session>(&data) {
                out.push(SessionRow {
                    session,
                    provider_id: provider.filter(|p| is_strict_uuid(p)),
                    title_is_custom: custom != 0,
                });
            }
        }
        Ok(out)
    }

    /// A session, archived or not.
    pub fn session(&self, id: &str) -> Result<Option<SessionRow>> {
        let row: Option<(Option<String>, i64, String)> = self
            .conn
            .prepare_cached("SELECT provider_id, title_custom, data FROM sessions WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        Ok(row.and_then(|(provider, custom, data)| {
            serde_json::from_str::<Session>(&data)
                .ok()
                .map(|session| SessionRow {
                    session,
                    provider_id: provider.filter(|p| is_strict_uuid(p)),
                    title_is_custom: custom != 0,
                })
        }))
    }

    /// Records a handover from one conversation to another. Recording the same pair again changes nothing.
    pub fn add_handover(&mut self, r: &HandoverRow) -> Result<()> {
        self.conn
            .prepare_cached("INSERT OR IGNORE INTO handovers(from_id, to_id, at, from_agent, to_agent, from_title, to_title) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)")?
            .execute(params![r.from_id, r.to_id, to_i64(r.at), r.from_agent, r.to_agent, r.from_title, r.to_title])?;
        Ok(())
    }

    /// Drops the handovers whose conversations are no longer in the database (a link to nothing opens nothing), and the states of
    /// feedback of conversations that are gone. Returns how many handovers.
    pub fn prune_handovers(&mut self) -> Result<usize> {
        self.conn.execute(
            "DELETE FROM handover_feedback WHERE session_id NOT IN (SELECT id FROM sessions)",
            [],
        )?;
        Ok(self.conn.execute(
            "DELETE FROM handovers WHERE from_id NOT IN (SELECT id FROM sessions) OR to_id NOT IN (SELECT id FROM sessions)",
            [],
        )?)
    }

    /// Sets the state (`sent` or `resolved`) of points of feedback of a conversation; `None` makes them open again (the row goes).
    pub fn set_feedback_state(
        &mut self,
        session_id: &str,
        item_ids: &[String],
        state: Option<&str>,
        at: u64,
    ) -> Result<()> {
        for id in item_ids {
            match state {
                Some(state) => self
                    .conn
                    .prepare_cached("INSERT INTO handover_feedback(session_id, item_id, state, at) VALUES(?1, ?2, ?3, ?4) ON CONFLICT(session_id, item_id) DO UPDATE SET state=?3, at=?4")?
                    .execute(params![session_id, id, state, to_i64(at)])?,
                None => self
                    .conn
                    .prepare_cached("DELETE FROM handover_feedback WHERE session_id=?1 AND item_id=?2")?
                    .execute(params![session_id, id])?,
            };
        }
        self.trim_feedback_states(session_id)
    }

    /// The states a conversation keeps are bounded: past 500 the oldest go.
    fn trim_feedback_states(&mut self, session_id: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM handover_feedback WHERE session_id=?1 AND item_id NOT IN (SELECT item_id FROM handover_feedback WHERE session_id=?1 ORDER BY at DESC, item_id LIMIT 500)")?
            .execute(params![session_id])?;
        Ok(())
    }

    /// `(item id, state)` of the points of feedback of a conversation that are not open.
    pub fn feedback_states(&self, session_id: &str) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT item_id, state FROM handover_feedback WHERE session_id=?1 LIMIT 500",
        )?;
        let rows = stmt
            .query_map(params![session_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The handovers a conversation took part in (either side), most recent first.
    pub fn handovers_of(&self, session_id: &str) -> Result<Vec<HandoverRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT from_id, to_id, at, from_agent, to_agent, from_title, to_title FROM handovers WHERE from_id=?1 OR to_id=?1 ORDER BY at DESC, to_id LIMIT 50",
        )?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok(HandoverRow {
                    from_id: r.get(0)?,
                    to_id: r.get(1)?,
                    at: to_u64(r.get::<_, i64>(2)?),
                    from_agent: r.get(3)?,
                    to_agent: r.get(4)?,
                    from_title: r.get(5)?,
                    to_title: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Records the version of the project's notes a session received (`None`: it receives none now). Does nothing for an unknown session.
    pub fn set_session_knowledge(&mut self, id: &str, rev: Option<u64>) -> Result<()> {
        self.conn
            .prepare_cached("UPDATE sessions SET knowledge_rev=?2 WHERE id=?1")?
            .execute(params![id, rev.map(to_i64)])?;
        Ok(())
    }

    /// `(session id, version)` of the sessions of a project that received notes.
    pub fn knowledge_revs(&self, project_id: &str) -> Result<Vec<(String, u64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, knowledge_rev FROM sessions WHERE project_id=?1 AND knowledge_rev IS NOT NULL",
        )?;
        let rows = stmt
            .query_map(params![project_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(id, rev)| (id, rev.max(0) as u64))
            .collect())
    }

    /// Hides (or shows again) a session without touching its content.
    pub fn set_hidden(&mut self, id: &str, hidden: bool) -> Result<()> {
        self.conn
            .prepare_cached("UPDATE sessions SET hidden=?2 WHERE id=?1")?
            .execute(params![id, i64::from(hidden)])?;
        Ok(())
    }

    /// Source identifiers of the hidden sessions.
    pub fn hidden_providers(&self) -> Result<HashSet<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT provider_id FROM sessions WHERE hidden=1 AND provider_id IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<HashSet<_>>>()
            .map_err(Into::into)
    }

    /// What must be known about each session to decide what is shown of it (decision 0016): a single query,
    /// without reading the message content. `entrypoint`, `cwd` and `first_prompt` come from the transcript's read state.
    pub fn visibility_rows(&self, only: Option<&str>) -> Result<Vec<VisibilityRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.provider_id, s.source, s.hidden, s.title, s.title_custom,
                    json_extract(s.data, '$.provider.entry'),
                    json_extract(t.state, '$.entrypoint'), json_extract(t.state, '$.cwd'), json_extract(t.state, '$.first_prompt'),
                    t.mtime
             FROM sessions s LEFT JOIN transcripts t ON t.key=s.provider_id
             WHERE s.provider_id IS NOT NULL AND (?1 IS NULL OR s.id=?1)",
        )?;
        let rows = stmt.query_map([only], |r| {
            Ok(VisibilityRow {
                id: r.get(0)?,
                provider_id: r.get(1)?,
                source: r.get(2)?,
                hidden: r.get::<_, i64>(3)? != 0,
                title: r.get(4)?,
                title_is_custom: r.get::<_, i64>(5)? != 0,
                entry: r.get(6)?,
                entrypoint: r.get(7)?,
                cwd: r.get(8)?,
                first_prompt: r.get(9)?,
                transcript_read_at: r.get::<_, Option<i64>>(10)?.map(to_u64),
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    pub fn archived_count(&self) -> Result<u64> {
        let n: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM sessions WHERE archived=1 AND hidden=0")?
            .query_row([], |r| r.get(0))?;
        Ok(to_u64(n))
    }

    /// Paginated list, from the most recent to the oldest.
    pub fn list_sessions(
        &self,
        archived: bool,
        project_id: Option<&str>,
        cursor: Option<&str>,
        limit: u64,
    ) -> Result<SessionPage> {
        let before = match cursor {
            Some(c) => {
                let digits = c.strip_prefix("s:").ok_or(StoreError::BadCursor)?;
                digits.parse::<i64>().map_err(|_| StoreError::BadCursor)?
            }
            None => i64::MAX,
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT rowid, data FROM sessions WHERE archived=?1 AND hidden=0 AND rowid<?2 AND (?3 IS NULL OR project_id=?3) ORDER BY rowid DESC LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![i64::from(archived), before, project_id, to_i64(limit + 1)],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )?;
        let mut sessions = Vec::new();
        let mut next_cursor = None;
        let mut last_rowid = None;
        for (i, row) in rows.enumerate() {
            let (rowid, data) = row?;
            if i as u64 == limit {
                next_cursor = last_rowid.map(|r: i64| format!("s:{r}"));
                break;
            }
            last_rowid = Some(rowid);
            if let Ok(s) = serde_json::from_str::<Session>(&data) {
                sessions.push(s);
            }
        }
        let total: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM sessions WHERE archived=?1 AND hidden=0 AND (?2 IS NULL OR project_id=?2)")?
            .query_row(params![i64::from(archived), project_id], |r| r.get(0))?;
        Ok(SessionPage {
            sessions,
            next_cursor,
            total: Some(to_u64(total)),
        })
    }
}
