//! Rooms renamed or given another theme, and the sessions behind a tool of the tool bar.
use super::{bad_request, not_found, ReqError, Res};
use crate::conn::ConnId;
use crate::engine::{Audience, Engine};
use crate::util::log;
use shelltown_core::label::LocalText;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use shelltown_core::theme::is_known_theme;

impl Engine {
    fn room_saved(&mut self, conn: ConnId, room_id: &str) -> Room {
        let (room, visible, demo) = {
            let entry = &self.rooms[room_id];
            (entry.room.clone(), entry.visible, entry.demo)
        };
        if !demo {
            if let Err(e) = self.store.save_room(&room, visible) {
                log("store.save_room", &e.to_string());
            }
        }
        if visible {
            let actor = self.actor(conn);
            self.emit(
                "room.updated",
                Audience::All,
                Some(&actor),
                &RoomUpdatedEvent { room: room.clone() },
            );
        }
        room
    }

    pub(super) fn h_room_rename(
        &mut self,
        conn: ConnId,
        p: RoomRenameParams,
    ) -> Res<RoomRenameResult> {
        let name = neutralize_line(&p.name, 80);
        if name.is_empty() {
            return Err(bad_request());
        }
        let Some(entry) = self.rooms.get_mut(&p.room_id) else {
            return Err(not_found());
        };
        entry.room.name = LocalText::raw(name);
        entry.room.name_is_custom = true;
        Ok(RoomRenameResult {
            room: self.room_saved(conn, &p.room_id),
        })
    }

    pub(super) fn h_room_set_theme(
        &mut self,
        conn: ConnId,
        p: RoomSetThemeParams,
    ) -> Res<RoomSetThemeResult> {
        if !self.rooms.contains_key(&p.room_id) {
            return Err(not_found());
        }
        if !is_known_theme(&p.theme) {
            return Err(ReqError::new(ErrorCode::ThemeUnknown));
        }
        if let Some(entry) = self.rooms.get_mut(&p.room_id) {
            entry.room.theme = p.theme;
            entry.room.theme_is_custom = true;
        }
        Ok(RoomSetThemeResult {
            room: self.room_saved(conn, &p.room_id),
        })
    }

    pub(super) fn h_toolstat_sessions(
        &mut self,
        _conn: ConnId,
        p: ToolstatSessionsParams,
    ) -> Res<ToolstatSessionsResult> {
        let Some(tool) = self.tools.get(&p.tool_id) else {
            return Err(not_found());
        };
        Ok(ToolstatSessionsResult {
            active: tool.active.keys().cloned().collect(),
            recent: tool.recent.iter().cloned().collect(),
        })
    }
}
