// How many desks or spots each room of the floor needs now, who owns its cabins, and the floor laid out for that. Apart from world.ts
// because it is a rule of its own (rooms grow at once and shrink only after a while), kept in one book across frames.
import type { Room } from '../core/client.ts';
import { t, type Key } from '../core/i18n.ts';
import { teamOf } from '../core/team.ts';
import { layoutFloor, type FloorLayout } from '../sim/layout.ts';
import { intentOf } from '../sim/truth.ts';
import type { Office } from './agent.ts';
import { deskSubs } from './desks.ts';
import type { RoomSource } from './plan.ts';

/** Special rooms shrink only once their need has stayed lower for this long; project benches follow active assistants. */
const SHRINK_MS = 12000;

/** Per room: its capacity, since when its need has been lower (null: it is not), its cabins' owners and the agents whose running
 *  assistants need a desk (one entry per assistant). */
export type CapBook = Map<string, { cap: number; lowSince: number | null; managers: string[]; assistantOwners: string[] }>;

/** Project cabins stay reserved during breaks; their open desks follow the running assistants, rounded to pairs, including zero.
 *  Other rooms keep their capacity rules and SHRINK_MS delay. A change in cabin owners also rebuilds the plan: says whether the book
 *  changed. `showAssistants`: hidden assistants take no desk. */
export function refreshCaps(book: CapBook, o: Office, showAssistants: boolean, now: number): boolean {
  const model = o.model, wall = Date.now();
  const need = new Map<string, number>(), held = new Map<string, number>();
  const managers = new Map<string, string[]>(), assistantOwners = new Map<string, string[]>();
  const push = (m: Map<string, string[]>, room: string, id: string): void => { const l = m.get(room); if (l === undefined) m.set(room, [id]); else l.push(id); };
  let idle = 0;
  for (const s of model.sessions.values()) {
    if (s.archived) continue;
    const k = intentOf(s, wall).kind;
    if (k === 'leave') continue;
    if (k === 'pause') idle++;
    const subs = deskSubs(teamOf(s.subagents), showAssistants).length;
    if (model.rooms.get(s.roomId)?.kind === 'project') {
      // Its office stays its own on a break; each running assistant needs a desk near it.
      push(managers, s.roomId, s.id);
      for (let i = 0; i < subs; i++) push(assistantOwners, s.roomId, s.id);
    } else need.set(s.roomId, (need.get(s.roomId) ?? 0) + (k === 'pause' ? 0 : 1) + subs);
  }
  for (const a of o.agents.values()) if (a.deskRoom !== null && !a.gone) held.set(a.deskRoom, Math.max(held.get(a.deskRoom) ?? 0, a.deskIdx + 1));
  const same = (a: readonly string[], b: readonly string[]): boolean => a.length === b.length && a.every((id, i) => id === b[i]);
  let changed = false;
  for (const r of model.rooms.values()) {
    const b = book.get(r.id);
    if (r.kind === 'project') {
      // Desks for the running assistants only, rounded to one pair: empty rows go as soon as their assistants finish.
      // The offices in the order the conversations started: a new one takes the next office, the others keep theirs.
      const started = (id: string): number => model.sessions.get(id)?.startedAt ?? 0;
      const owners = (managers.get(r.id) ?? []).sort((a, b) => started(a) - started(b) || (a < b ? -1 : a > b ? 1 : 0)), helpers = (assistantOwners.get(r.id) ?? []).sort();
      const cap = Math.ceil(helpers.length / 2) * 2;
      // A manager gaining its first assistant or losing its last moves the benches; one more for the same manager waits for
      // the next pair of desks, so a burst of short subagents does not rebuild the floor at each one.
      const team = (l: readonly string[]): string => [...new Set(l)].join();
      if (b === undefined || b.cap !== cap || !same(b.managers, owners) || team(b.assistantOwners) !== team(helpers)) {
        book.set(r.id, { cap, lowSince: null, managers: owners, assistantOwners: helpers }); changed = true;
      }
      continue;
    }
    const step = r.kind === 'break' ? 6 : 4, br = r.kind === 'break';
    const grow = br ? idle : Math.max(need.get(r.id) ?? 0, held.get(r.id) ?? 0), shrink = br ? idle : need.get(r.id) ?? 0;
    const up = Math.max(step, Math.ceil(grow / step) * step), down = Math.max(step, Math.ceil(shrink / step) * step);
    if (b === undefined) { book.set(r.id, { cap: up, lowSince: null, managers: [], assistantOwners: [] }); changed = true; }
    else if (up > b.cap) { b.cap = up; b.lowSince = null; changed = true; }
    else if (down < b.cap) {
      if (b.lowSince === null) b.lowSince = now;
      else if (now - b.lowSince > SHRINK_MS) { b.cap = down; b.lowSince = null; changed = true; }
    } else b.lowSince = null;
  }
  return changed;
}

/** The floor laid out for the view `fitIn` (CSS px): each room sized by the book (4 until it is known), with its cabins' owners; and the
 *  rooms as the plan names them. */
export function layFloor(rooms: readonly Room[], book: CapBook, fitIn: { width: number; height: number }, dpr: number): { layout: FloorLayout; sources: Map<string, RoomSource> } {
  // Each room is sized by what it holds right now (desks for a box, spots for the break room), the floor by its rooms: nothing else is drawn.
  const capOf = (r: { id: string }): number => book.get(r.id)?.cap ?? 4;
  // Laid out for the view (the window less the sidebar and the top bar), in steps of 16 CSS pixels, rounded down: a plan grown for a
  // view taller or wider than that would miss its scale.
  const aspect = Math.round((fitIn.width / fitIn.height) * 8) / 8;
  const vw = Math.floor(fitIn.width / 16) * 16, vh = Math.floor(fitIn.height / 16) * 16;
  const view = vw > 0 && vh > 0 ? { width: vw, height: vh, dpr } : undefined;
  const layout = layoutFloor(rooms.map((r) => ({ id: r.id, row: r.row, order: r.order, seats: capOf(r), kind: r.kind,
    managers: book.get(r.id)?.managers, assistantOwners: book.get(r.id)?.assistantOwners })), aspect, view);
  const sources = new Map<string, RoomSource>();
  // The special rooms' plates carry their everyday name, like the interface, unless a person renamed the room.
  for (const r of rooms) {
    const keys = r.nameIsCustom ? undefined : SPECIAL_ROOMS.get(r.kind);
    sources.set(r.id, { id: r.id, name: keys === undefined ? r.name : t(keys[0]), kind: r.kind, theme: r.theme, seats: capOf(r) });
  }
  return { layout, sources };
}

/** The rooms that are not a project's: the catalog keys of their everyday name and of what they hold. */
const SPECIAL_ROOMS = new Map<string, readonly [name: Key, hint: Key]>([
  ['hotdesks', ['room.hotdesks', 'room.hotdesks.t']],
  ['break', ['room.break', 'room.break.t']],
  ['meeting', ['room.meeting', 'room.meeting.t']],
]);

/** What a special room holds, in one line (the hover card of its plate); null for a project room. */
export function specialRoomHint(kind: string): string | null {
  const keys = SPECIAL_ROOMS.get(kind);
  return keys === undefined ? null : t(keys[1]);
}
