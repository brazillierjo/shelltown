//! Old data with legacy levels (issue #135): a database written before the levels were retired, with rooms and sessions on the
//! old "Discussions" level and on the projects one, opens with every room in its own place and every conversation kept.
mod common;
use common::*;
use serde_json::{json, Value};
use shelltown_store::{DB_NAME, MIGRATIONS};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The migration that retires the levels: the database below stands just before it.
fn levels_migration() -> usize {
    MIGRATIONS
        .iter()
        .position(|m| m.contains("DROP COLUMN floor_id"))
        .expect("the migration that retires the levels")
}

/// A session of the protocol's examples, as an old engine stored it: on a level, in a room.
fn old_session(id: &str, level: &str, room: &str, archived: bool) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../shared/protocol/examples/client.evt.session.added.json");
    let example: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut session = example["data"]["session"].clone();
    session["id"] = id.into();
    session["floorId"] = level.into();
    session["roomId"] = room.into();
    session["archived"] = archived.into();
    session["archivedAt"] = if archived { json!(5) } else { Value::Null };
    session
}

/// A room as an old engine stored it: each level had its rooms from row 0, order 0.
fn old_room(id: &str, level: &str, kind: &str, (row, order): (u64, u64)) -> Value {
    json!({
        "id": id, "floorId": level, "projectId": null, "kind": kind, "name": id, "nameIsCustom": false, "theme": "bois",
        "themeIsCustom": false, "row": row, "order": order, "seats": 4, "activeSessions": 0, "createdAt": 1,
    })
}

#[test]
fn old_data_on_legacy_levels_loads_with_no_room_over_another() {
    let b = Bench::new("legacy-levels");
    {
        std::fs::create_dir_all(&b.data).unwrap();
        let raw = rusqlite::Connection::open(b.data.join(DB_NAME)).unwrap();
        let before = levels_migration();
        for sql in &MIGRATIONS[..before] {
            raw.execute_batch(sql).unwrap();
        }
        raw.pragma_update(None, "user_version", before as i64)
            .unwrap();
        let rooms = [
            old_room("rom_hotdesks", "flr_discussions", "hotdesks", (0, 0)),
            old_room("rom_a", "flr_projets", "project", (0, 1)),
            old_room("rom_b", "flr_projets", "project", (0, 2)),
            old_room("rom_c", "flr_projets", "project", (0, 3)),
        ];
        for room in rooms {
            raw.execute(
                "INSERT INTO rooms(id, project_id, floor_id, visible, data) VALUES(?1, NULL, ?2, 1, ?3)",
                rusqlite::params![
                    room["id"].as_str(),
                    room["floorId"].as_str(),
                    room.to_string()
                ],
            )
            .unwrap();
        }
        // Someone works in each project room (an empty room is not shown), one more in the Hot desks, and two are archived,
        // one per level.
        let sessions = [
            old_session("ses_old_a", "flr_projets", "rom_a", false),
            old_session("ses_old_b", "flr_projets", "rom_b", false),
            old_session("ses_old_c", "flr_projets", "rom_c", false),
            old_session(
                "ses_old_discussion",
                "flr_discussions",
                "rom_hotdesks",
                false,
            ),
            old_session("ses_old_archived", "flr_discussions", "rom_hotdesks", true),
            old_session("ses_old_archived_project", "flr_projets", "rom_a", true),
        ];
        for s in sessions {
            raw.execute(
                "INSERT INTO sessions(id, source, archived, archived_at, project_id, room_id, floor_id, title, title_custom, data)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
                rusqlite::params![
                    s["id"].as_str(),
                    s["source"].as_str(),
                    i64::from(s["archived"].as_bool().unwrap()),
                    s["archivedAt"].as_i64(),
                    s["projectId"].as_str(),
                    s["roomId"].as_str(),
                    s["floorId"].as_str(),
                    s["title"].as_str(),
                    s.to_string()
                ],
            )
            .unwrap();
        }
    }
    let mut e = b.start(&[]);
    let mut c = e.client();
    let (_, snapshot) = c.hello();
    let data = &snapshot["data"];
    assert!(
        !data["storeSetAside"].as_bool().unwrap(),
        "the old database is used, not set aside"
    );
    assert!(data.get("floors").is_none(), "no level announced");
    assert!(
        !snapshot.to_string().contains("floorId"),
        "a level left in the snapshot: {snapshot}"
    );

    let rooms = data["rooms"].as_array().unwrap();
    let mut slots = BTreeSet::new();
    for r in rooms {
        let slot = (r["row"].as_u64().unwrap(), r["order"].as_u64().unwrap());
        assert!(
            slots.insert(slot),
            "two rooms at the slot {slot:?}: {rooms:?}"
        );
    }
    // Project rooms keep their place.
    for (name, order) in [("rom_a", 1), ("rom_b", 2), ("rom_c", 3)] {
        let r = rooms.iter().find(|r| r["id"] == name).unwrap();
        assert_eq!(
            (r["row"].as_u64(), r["order"].as_u64()),
            (Some(0), Some(order))
        );
    }
    assert!(
        rooms.iter().any(|r| r["kind"] == "hotdesks"),
        "the hot desks are there"
    );

    let sessions = data["sessions"].as_array().unwrap();
    for id in ["ses_old_a", "ses_old_b", "ses_old_c", "ses_old_discussion"] {
        assert!(
            sessions.iter().any(|s| s["id"] == id),
            "{id} is in the office"
        );
    }
    let archived = c.ok("session.list", json!({"archived": true, "limit": 10}));
    assert!(!archived.to_string().contains("floorId"), "{archived}");
    let listed: BTreeSet<&str> = archived["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["id"].as_str())
        .collect();
    assert_eq!(
        listed,
        BTreeSet::from(["ses_old_archived", "ses_old_archived_project"])
    );
}
