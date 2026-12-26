//! Rooms in the office: the spot a new one takes, when it shows and when it hides, its seats.
use super::{Audience, Emptied, Engine, RoomEntry, ROOM_HOTDESKS};
use crate::util::{log, now_ms};
use shelltown_core::label::LocalText;
use shelltown_core::layout::{next_room_slot, seats_for, smallest_free_seat, RoomSlot};
use shelltown_core::protocol::*;
use shelltown_core::theme::theme_for;

impl Engine {
    /// Next spot in the office. Spots already assigned stay reserved, even for invisible rooms.
    pub fn free_slot(&self) -> RoomSlot {
        let taken: Vec<RoomSlot> = self
            .rooms
            .values()
            .map(|r| RoomSlot {
                row: r.room.row,
                order: r.room.order,
            })
            .collect();
        next_room_slot(&taken)
    }

    /// A project's room, created as needed. It returns to its place if it already existed.
    pub fn room_for_project(&mut self, project_id: &str, name: &str) -> String {
        let id = format!("rom_{}", project_id.trim_start_matches("prj_"));
        if self.rooms.contains_key(&id) {
            return id;
        }
        let slot = self.free_slot();
        let used: Vec<&str> = self
            .rooms
            .values()
            .filter(|r| r.room.kind == RoomKind::Project)
            .map(|r| r.room.theme.as_str())
            .collect();
        let theme = theme_for(project_id, &used).to_string();
        let room = Room {
            id: id.clone(),
            project_id: Some(project_id.to_string()),
            kind: RoomKind::Project,
            name: LocalText::raw(name),
            name_is_custom: false,
            theme,
            theme_is_custom: false,
            row: slot.row,
            order: slot.order,
            seats: 4,
            active_sessions: 0,
            created_at: now_ms(),
        };
        if let Err(e) = self.store.save_room(&room, false) {
            log("store.save_room", &e.to_string());
        }
        self.rooms.insert(
            id.clone(),
            RoomEntry {
                room,
                visible: false,
                demo: false,
                empty_since: None,
            },
        );
        id
    }

    /// The Hot desks room, made the first time it is needed: the one room of every session with no project.
    pub fn hotdesks_room(&mut self) -> String {
        if !self.rooms.contains_key(ROOM_HOTDESKS) {
            let slot = self.free_slot();
            let room = Room {
                id: ROOM_HOTDESKS.to_string(),
                project_id: None,
                kind: RoomKind::Hotdesks,
                name: LocalText::code("room.hotdesks"),
                name_is_custom: false,
                theme: "bois".to_string(),
                theme_is_custom: false,
                row: slot.row,
                order: slot.order,
                seats: 4,
                active_sessions: 0,
                created_at: now_ms(),
            };
            let _ = self.store.save_room(&room, false);
            self.rooms.insert(
                ROOM_HOTDESKS.to_string(),
                RoomEntry {
                    room,
                    visible: false,
                    demo: false,
                    empty_since: None,
                },
            );
        }
        ROOM_HOTDESKS.to_string()
    }

    /// A room receives someone: it shows itself before the character.
    pub fn show_room(&mut self, room_id: &str) {
        // Someone arrives in the room of an archived project (a new conversation in its folder): the project comes back
        // by itself, the conversations archived with it stay in the archives (issue #129).
        let archived = self
            .projects
            .iter()
            .find(|(_, p)| {
                p.project.room_id.as_deref() == Some(room_id) && p.project.archived == Some(true)
            })
            .map(|(id, _)| id.clone());
        if let Some(id) = archived {
            self.set_project_archived(&id, None);
        }
        let Some(entry) = self.rooms.get_mut(room_id) else {
            return;
        };
        entry.empty_since = None;
        if entry.visible {
            return;
        }
        entry.visible = true;
        let room = entry.room.clone();
        if !entry.demo {
            let _ = self.store.save_room(&room, true);
        }
        self.emit("room.added", Audience::All, None, &RoomAddedEvent { room });
    }

    /// A room leaves the office: hidden, it keeps its place and theme until a conversation comes back to it (a resume, Undo).
    /// `announce`: the clients are told (`room.removed`); not at startup, where nobody saw it.
    pub(super) fn hide_room(&mut self, room_id: &str, announce: bool) {
        let Some(entry) = self.rooms.get_mut(room_id) else {
            return;
        };
        entry.visible = false;
        entry.empty_since = None;
        if !entry.demo {
            let room = entry.room.clone();
            let _ = self.store.save_room(&room, false);
        }
        if announce {
            self.emit(
                "room.removed",
                Audience::All,
                None,
                &RoomRemovedEvent {
                    room_id: room_id.to_string(),
                },
            );
        }
    }

    pub fn free_seat(&self, room_id: &str) -> u64 {
        let taken: Vec<u64> = self
            .sessions
            .values()
            .filter(|e| e.session.room_id == room_id && !e.session.archived)
            .map(|e| e.session.seat)
            .collect();
        smallest_free_seat(&taken)
    }

    /// At startup: an empty room is hidden at once, nothing is announced.
    pub(super) fn recount_all_rooms(&mut self) {
        let ids: Vec<String> = self.rooms.keys().cloned().collect();
        for id in ids {
            self.recount_room_inner(&id, Emptied::Hide);
        }
    }

    pub fn recount_room(&mut self, room_id: &str) {
        self.recount_room_inner(room_id, Emptied::Linger);
    }

    pub(super) fn recount_room_inner(&mut self, room_id: &str, emptied: Emptied) {
        let announce = emptied != Emptied::Hide;
        let mut active = 0;
        let mut highest = None;
        for e in self
            .sessions
            .values()
            .filter(|e| e.session.room_id == room_id && !e.session.archived)
        {
            active += 1;
            highest = Some(highest.map_or(e.session.seat, |h: u64| h.max(e.session.seat)));
        }
        let Some(entry) = self.rooms.get_mut(room_id) else {
            return;
        };
        let seats = seats_for(active, highest);
        let changed = entry.room.active_sessions != active || entry.room.seats != seats;
        entry.room.active_sessions = active;
        entry.room.seats = seats;
        if active > 0 {
            entry.empty_since = None;
        } else if entry.visible && entry.room.kind != RoomKind::Break {
            if emptied != Emptied::Linger {
                // Nobody comes back to it: it goes at once.
                return self.hide_room(room_id, announce);
            }
            if entry.empty_since.is_none() {
                entry.empty_since = Some(now_ms());
            }
        }
        if changed {
            let room = entry.room.clone();
            let visible = entry.visible;
            let demo = entry.demo;
            if !demo {
                let _ = self.store.save_room(&room, visible);
            }
            if announce && visible {
                self.emit(
                    "room.updated",
                    Audience::All,
                    None,
                    &RoomUpdatedEvent { room },
                );
            }
        }
    }
}
