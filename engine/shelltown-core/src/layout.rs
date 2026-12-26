//! Persistent room layout. A room keeps its row and its order: a room that grows pushes the others on the client
//! side, without ever reordering them. A freed slot is not reassigned.

/// Rooms per row before opening the next one.
pub const ROOMS_PER_ROW: u64 = 10;

/// Slot of a room in the office.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RoomSlot {
    pub row: u64,
    pub order: u64,
}

/// Slot of the next room. It goes after the greatest known slot of the last row.
pub fn next_room_slot(taken: &[RoomSlot]) -> RoomSlot {
    let Some(last) = taken.iter().max() else {
        return RoomSlot { row: 0, order: 0 };
    };
    if last.order + 1 >= ROOMS_PER_ROW {
        RoomSlot {
            row: last.row + 1,
            order: 0,
        }
    } else {
        RoomSlot {
            row: last.row,
            order: last.order + 1,
        }
    }
}

/// Seats of a room, in modules of 4. `highest_seat` prevents shrinking below an occupied seat.
pub fn seats_for(active_sessions: u64, highest_seat: Option<u64>) -> u64 {
    let needed = active_sessions
        .max(highest_seat.map_or(0, |s| s + 1))
        .max(1);
    needed.div_ceil(4) * 4
}

/// Smallest free seat.
pub fn smallest_free_seat(taken: &[u64]) -> u64 {
    let mut seat = 0;
    while taken.contains(&seat) {
        seat += 1;
    }
    seat
}
