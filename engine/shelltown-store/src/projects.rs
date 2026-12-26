//! Projects and their rooms. A project's root stays on the engine side; an empty room stays in the database, it keeps its
//! slot.
use super::{to_u64, ProjectRow, ProjectUsage, Result, RoomRow, Store, StoreError};
use rusqlite::{params, OptionalExtension};
use shelltown_core::protocol::{Project, Room};
use std::collections::HashMap;

impl Store {
    pub fn save_project(&mut self, project: &Project, root: Option<&str>) -> Result<()> {
        // `ghRead` is derived from a sealed record when the engine loads, `listed` from the sessions: neither is stored.
        let mut stored = project.clone();
        stored.gh_read = None;
        stored.listed = None;
        let data = serde_json::to_string(&stored).map_err(|_| StoreError::NotFound)?;
        self.conn
            .prepare_cached("INSERT INTO projects(id, root, data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET root=excluded.root, data=excluded.data")?
            .execute(params![project.id, root, data])?;
        Ok(())
    }

    /// Forgets a project deduced from a path that the real read contradicted, with its room. Never called for a project
    /// that has sessions.
    pub fn forget_project(&mut self, project_id: &str) -> Result<()> {
        // The notes the person kept for the project (decision 0027) go with it.
        self.conn
            .prepare_cached("DELETE FROM meta WHERE key=?1")?
            .execute(params![format!("knowledge:{project_id}")])?;
        self.conn
            .prepare_cached("DELETE FROM rooms WHERE project_id=?1")?
            .execute(params![project_id])?;
        self.conn
            .prepare_cached("DELETE FROM projects WHERE id=?1")?
            .execute(params![project_id])?;
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<ProjectRow>> {
        let mut stmt = self.conn.prepare("SELECT root, data FROM projects")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (root, data) = row?;
            if let Ok(project) = serde_json::from_str::<Project>(&data) {
                out.push(ProjectRow { project, root });
            }
        }
        Ok(out)
    }

    /// Per project that has sessions: how many are not hidden, and when one of those was last used. A single query.
    pub fn project_usage(&self) -> Result<HashMap<String, ProjectUsage>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT project_id, sum(hidden=0),
                    max(CASE WHEN hidden=0 THEN max(coalesce(json_extract(data,'$.lastSignalAt'),0),
                        coalesce(json_extract(data,'$.endedAt'),0), coalesce(json_extract(data,'$.startedAt'),0)) END)
             FROM sessions WHERE project_id IS NOT NULL GROUP BY project_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ProjectUsage {
                    shown: to_u64(r.get(1)?),
                    last_used: r.get::<_, Option<i64>>(2)?.filter(|at| *at > 0).map(to_u64),
                },
            ))
        })?;
        rows.collect::<rusqlite::Result<HashMap<_, _>>>()
            .map_err(Into::into)
    }

    pub fn save_room(&mut self, room: &Room, visible: bool) -> Result<()> {
        let data = serde_json::to_string(room).map_err(|_| StoreError::NotFound)?;
        self.conn
            .prepare_cached("INSERT INTO rooms(id, project_id, visible, data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET project_id=excluded.project_id, visible=excluded.visible, data=excluded.data")?
            .execute(params![room.id, room.project_id, i64::from(visible), data])?;
        Ok(())
    }

    pub fn rooms(&self) -> Result<Vec<RoomRow>> {
        let mut stmt = self.conn.prepare("SELECT visible, data FROM rooms")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (visible, data) = row?;
            if let Ok(room) = serde_json::from_str::<Room>(&data) {
                out.push(RoomRow {
                    room,
                    visible: visible != 0,
                });
            }
        }
        Ok(out)
    }

    pub fn room_for_project(&self, project_id: &str) -> Result<Option<RoomRow>> {
        let row: Option<(i64, String)> = self
            .conn
            .prepare_cached("SELECT visible, data FROM rooms WHERE project_id=?1 LIMIT 1")?
            .query_row([project_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row.and_then(|(visible, data)| {
            serde_json::from_str::<Room>(&data)
                .ok()
                .map(|room| RoomRow {
                    room,
                    visible: visible != 0,
                })
        }))
    }
}
