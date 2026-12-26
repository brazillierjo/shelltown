// Where each character goes: an agent's own cabin, an assistant's open desk nearest its agent's door, a spot of the break room, the
// elevator to leave. Apart from world.ts because these are the rules of the places, read again at every new plan and every frame.
import { hashString } from '../art/pixel.ts';
import { parseAssistantId, type Team } from '../core/team.ts';
import type { Office, PxAgent } from './agent.ts';
import type { PixelPlan, Seat, Spot } from './plan.ts';
import { go } from './walking.ts';

/** Every running assistant gets a real desk; hidden assistants ("Show assistants" off) take none. */
export function deskSubs(team: Team, show: boolean): Team['running'] {
  return show ? team.running : [];
}

/** The room whose desks an agent uses: its session's, its parent's. Null if the plan has no such room. */
function homeRoom(o: Office, a: PxAgent): string | null {
  const sub = parseAssistantId(a.id);
  const id = o.model.sessions.get(sub !== null ? sub.sessionId : a.id)?.roomId;
  return id !== undefined && o.plan?.rooms.has(id) === true ? id : null;
}

/** The seat an agent holds in the current plan. Cabin desks are reserved even while their owner is on break. */
function seatOf(plan: PixelPlan | null, a: PxAgent): Seat | null {
  if (a.deskRoom === null) return null;
  return plan?.rooms.get(a.deskRoom)?.seats[a.deskIdx] ?? null;
}

/** A manager takes its own cabin; an assistant the nearest free open desk to its manager's door (lower index on a tie).
 *  No invented seat indexes: if capacity is catching up, wait for the scheduled rebuild. */
export function claimSeat(o: Office, a: PxAgent): Seat | null {
  const roomId = homeRoom(o, a), room = roomId === null ? undefined : o.plan?.rooms.get(roomId);
  if (room === undefined) return null;
  const held = seatOf(o.plan, a);
  if (a.deskRoom === roomId && held !== null && (held.owner === undefined || held.owner === a.id)) return held;
  releaseDesk(a);
  let best: Seat | undefined;
  if (a.kind === 'session' && room.kind === 'project') best = room.cabins.find((c) => c.owner === a.id)?.seat;
  else {
    const used = new Set<number>();
    for (const other of o.agents.values()) if (other !== a && other.deskRoom === roomId && !other.gone) used.add(other.deskIdx);
    const sub = parseAssistantId(a.id), cabin = sub === null ? undefined : room.cabins.find((c) => c.owner === sub.sessionId);
    // From its manager's office door, else its manager's desk; anyone else takes the first free desk.
    const origin = cabin !== undefined ? { x: (cabin.door.x0 + cabin.door.x1) / 2, z: cabin.door.z } : sub === null ? null : o.agents.get(sub.sessionId)?.seat ?? null;
    let bestCost = Infinity;
    for (const seat of room.seats) {
      if (seat.owner !== undefined || used.has(seat.index)) continue;
      const cost = origin === null ? seat.index : Math.hypot(seat.x - origin.x, seat.z - origin.z);
      if (cost < bestCost - 1e-6) { best = seat; bestCost = cost; }
    }
  }
  if (best === undefined) return null;
  a.deskRoom = room.id; a.deskIdx = best.index;
  return best;
}

/** An assistant whose work is over: its manager gone, left or archived, or no row of its subagent running any more. */
export function assistantDone(o: Office, a: PxAgent): boolean {
  const id = parseAssistantId(a.id);
  if (id === null) return true;
  const owner = o.model.sessions.get(id.sessionId), lead = o.agents.get(id.sessionId);
  return owner === undefined || owner.archived || lead === undefined || lead.gone || !owner.subagents.some((s) => s.id === id.subagentId && s.state === 'running');
}

export function releaseDesk(a: PxAgent): void { a.deskRoom = null; a.deskIdx = -1; a.seat = null; }

/** A free spot of the break room (never anywhere else: the floor has no other place to rest): a chair or a lounge seat first, a
 *  standing place at the counter only when every seat is taken (#137). The couch's reading place goes first, so a quiet room still
 *  has its reader; then one agent in two, by its id, sits facing someone already at a table, so tables talk; otherwise a seat drawn
 *  from its id. Instant on load, otherwise it walks to the free cell before the spot, then the last step straight. The spot taken,
 *  or null when none is free. */
export function takeSpot(plan: PixelPlan | null, a: PxAgent, instant: boolean): Spot | null {
  if (plan === null) return null;
  // No array while nothing is free: an agent without a spot asks every frame.
  if (!plan.spots.some((p) => p.taken === null)) return null;
  const taken = new Set<string>();
  for (const p of plan.spots) if (p.taken !== null) taken.add(p.id);
  const free = plan.spots.filter((p) => p.taken === null), seats = free.filter((p) => p.pose !== 'stand');
  const joins = seats.filter((p) => p.mate !== undefined && taken.has(p.mate)), h = hashString(a.id), k = h >>> 1;
  const sp = seats.find((p) => p.kind === 'sofa' && p.act === 'read')
    ?? (joins.length > 0 && h % 2 === 1 ? joins[k % joins.length] : seats.length > 0 ? seats[k % seats.length] : free[k % free.length]);
  sp.taken = a.id; a.spot = sp; releaseDesk(a); a.arriving = undefined;
  if (instant) { a.ux = sp.x; a.uy = sp.z; a.pose = sp.pose; a.face = sp.face; a.cur = sp.act; a.path = []; a.goal = null; a.moving = false; }
  else go(plan, a, sp.approach ?? { x: sp.x, z: sp.z }, 'spot', { x: sp.x, z: sp.z });
  return sp;
}

/** Where an agent on break waits when the break room has no free spot yet (capacity catches up at the next plan): inside the break
 *  room, just within its door, never in the lobby or the walkway. Spread along the room by the agent's phase. Null: no break room. */
export function breakQueue(plan: PixelPlan | null, a: PxAgent): { x: number; z: number } | null {
  if (plan === null) return null;
  for (const r of plan.rooms.values()) {
    if (r.style !== 'pause') continue;
    const x = r.x + 1 + ((a.ph * 0.618) % 1) * Math.max(0, r.w - 2);
    return { x, z: r.door.z - 0.75 };
  }
  return null;
}

export function placeAtSeat(a: PxAgent): void {
  const st = a.seat;
  if (st === null) return;
  a.ux = st.x; a.uy = st.z; a.pose = 'sit'; a.face = st.face; a.moving = false; a.path = []; a.goal = null; a.final = null; a.arriving = undefined;
}

/** The character leaves: its spot and its desk are free again, and it walks to the elevator. */
export function leave(plan: PixelPlan | null, a: PxAgent): void {
  if (a.gone) return;
  a.gone = true; a.errand = undefined; a.run = undefined;
  if (a.spot !== null) { a.spot.taken = null; a.spot = null; }
  releaseDesk(a);
  go(plan, a, plan?.elevator ?? { x: 0, z: 0 }, 'exit', null);
}
