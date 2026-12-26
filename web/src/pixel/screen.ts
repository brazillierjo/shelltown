// Where the floor's things are for the interface: on the window (floor pixels to CSS pixels at the camera's centre and scale, the boxes
// it lays buttons over, the agent, the room or the cat under the pointer) and on the minimap's plan. Apart from world.ts because it is
// the camera's geometry applied to the floor: it reads, it moves nothing.
import type { Session } from '../core/client.ts';
import type { FloorLayout } from '../sim/layout.ts';
import type { PxAgent } from './agent.ts';
import type { MemoryCabinet } from './memory-board.ts';
import * as N from './nyc.ts';
import type { PixelPlan } from './plan.ts';
import type { PixelRig } from './rig.ts';
import type { LabelHit } from './tags.ts';
import type { FloorView } from './world.ts';

/** A box on the window (CSS px). */
export interface ScreenBox { x: number; y: number; w: number; h: number }

/** Internal pixels → CSS points. */
export function toScreen(rig: PixelRig, px: number, py: number): { x: number; y: number } {
  const s = rig.s, g = rig.geom;
  const pcx = g.ox + rig.cx.x * N.U, pcy = N.FY + rig.cz.x * N.D;
  return { x: (px - pcx) * s + rig.width / 2, y: (py - pcy) * s + rig.height / 2 };
}
/** CSS points → internal pixels. */
export function toFloor(rig: PixelRig, x: number, y: number): { px: number; py: number } {
  const s = rig.s, g = rig.geom;
  const pcx = g.ox + rig.cx.x * N.U, pcy = N.FY + rig.cz.x * N.D;
  return { px: (x - rig.width / 2) / s + pcx, py: (y - rig.height / 2) / s + pcy };
}
/** A box of the floor (internal pixels, corner to corner) on the window. */
function boxOnScreen(rig: PixelRig, x0: number, y0: number, x1: number, y1: number): ScreenBox {
  const a = toScreen(rig, x0, y0), b = toScreen(rig, x1, y1);
  return { x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y };
}

/** Screen frames of the rooms' painted plates: bubbles keep clear of them so as never to hide a name, and a button lies over each. */
export function plaqueRects(plan: PixelPlan | null, rig: PixelRig): ({ roomId: string } & ScreenBox)[] {
  const out: ({ roomId: string } & ScreenBox)[] = [];
  if (plan === null) return out;
  for (const r of plan.rooms.values()) {
    const q = r.plaque;
    if (q === null) continue;
    out.push({ roomId: r.id, ...boxOnScreen(rig, q.x, q.y, q.x + q.w, q.y + q.h) });
  }
  return out;
}
/** Screen box of a room of the office, its back wall included (the guided tour frames it); null out in the city. */
export function roomScreen(plan: PixelPlan | null, rig: PixelRig, roomId: string): ScreenBox | null {
  const r = plan?.rooms.get(roomId);
  if (r === undefined || rig.inCity) return null;
  return boxOnScreen(rig, N.sx(r.x), N.sy(r.z) - N.WALL_F, N.sx(r.x + r.w), N.sy(r.z + r.d));
}
/** Screen boxes of the memory cabinets, for the buttons laid over them. */
export function memoryScreens(cabinets: readonly MemoryCabinet[], rig: PixelRig): ({ roomId: string } & ScreenBox)[] {
  return cabinets.map((c) => ({ roomId: c.roomId, ...boxOnScreen(rig, c.x0, c.y0, c.x1, c.y1) }));
}
/** The part of the floor in the window (units). */
export function viewRect(rig: PixelRig): { x0: number; z0: number; x1: number; z1: number } {
  const a = toFloor(rig, 0, 0), b = toFloor(rig, rig.width, rig.height), ox = rig.geom.ox;
  return { x0: (a.px - ox) / N.U, z0: (a.py - N.FY) / N.D, x1: (b.px - ox) / N.U, z1: (b.py - N.FY) / N.D };
}

/** The agent or assistant under a point of the window (the front one where they overlap), else the assistant whose "Assistant"
 *  label is there; none out in the city. */
export function agentAt(agents: ReadonlyMap<string, PxAgent>, labels: readonly LabelHit[], rig: PixelRig, clientX: number, clientY: number): string | null {
  if (rig.inCity) return null;
  const q = toFloor(rig, clientX, clientY);
  let best: { id: string; y: number } | null = null;
  for (const a of agents.values()) {
    if (a.gone) continue;
    // An assistant is three quarters of an agent: a narrower box, its top 4 pixels lower.
    const small = a.kind === 'sub', X = N.sx(a.ux), Y = N.sy(a.uy), h = (a.pose === 'sit' || a.pose === 'sofa' ? 22 : 25) - (small ? 4 : 0), half = small ? 5 : 6;
    if (q.px >= X - half && q.px <= X + half && q.py >= Y - h && q.py <= Y + 2 && (best === null || Y > best.y)) best = { id: a.id, y: Y };
  }
  if (best !== null) return best.id;
  // The "Assistant" label above an assistant's head is the most visible part of it: pointed at, it is that assistant.
  const label = labels.find((l) => q.px >= l.box.x0 && q.px <= l.box.x1 && q.py >= l.box.y0 && q.py <= l.box.y1);
  return label !== undefined && agents.get(label.id)?.gone === false ? label.id : null;
}
/** The room under a point of the window; none out in the city. */
export function roomAtPoint(plan: PixelPlan | null, rig: PixelRig, clientX: number, clientY: number): string | null {
  if (rig.inCity) return null;
  const q = toFloor(rig, clientX, clientY), ox = rig.geom.ox;
  const x = (q.px - ox) / N.U, z = (q.py - N.FY) / N.D;
  for (const r of plan?.rooms.values() ?? []) if (x >= r.x && x <= r.x + r.w && z >= r.z && z <= r.z + r.d) return r.id;
  return null;
}
/** The cat under a point of the window (a pat); never out in the city. */
export function catAt(cat: PxAgent | null, rig: PixelRig, clientX: number, clientY: number): boolean {
  if (cat === null || rig.inCity) return false;
  const q = toFloor(rig, clientX, clientY), X = N.sx(cat.ux), Y = N.sy(cat.uy);
  return q.px >= X - 6 && q.px <= X + 6 && q.py >= Y - 12 && q.py <= Y + 2;
}
/** Where the agents and their assistants stand on screen (their feet) this frame, from `screenOf`. */
export function agentScreens(screenOf: ReadonlyMap<string, { x: number; y: number; scale: number }>, agents: ReadonlyMap<string, PxAgent>): { id: string; sub: boolean; x: number; y: number; scale: number }[] {
  const out: { id: string; sub: boolean; x: number; y: number; scale: number }[] = [];
  for (const [id, sc] of screenOf) {
    const kind = agents.get(id)?.kind;
    if (kind === 'session' || kind === 'sub') out.push({ id, sub: kind === 'sub', ...sc });
  }
  return out;
}

/** The floor as the minimap draws it: its bounds (units), and each room with how many agents it has and how many of them wait. */
export function floorView(plan: PixelPlan | null, layout: FloorLayout | null, sessions: Iterable<Session>): FloorView {
  const out: FloorView = { x0: plan?.x0 ?? 0, width: (plan?.width ?? layout?.width ?? 0) - (plan?.x0 ?? 0), depth: plan?.depth ?? layout?.depth ?? 0, rooms: [], sign: 0 };
  if (plan === null) return out;
  const all = [...sessions];
  for (const r of plan.rooms.values()) {
    const list = all.filter((s) => s.roomId === r.id && !s.archived);
    out.rooms.push({ id: r.id, name: r.name, x: r.x, z: r.z, w: r.w, d: r.d, kind: r.kind, sessions: list.length, wait: list.filter((s) => s.waiting !== null).length, x2: r.x + r.w });
  }
  return out;
}
/** The whole floor is in `v`, the view (at the fit, or farther): a map of it would only repeat the scene. */
export function wholeFloorInView(plan: PixelPlan | null, v: { x0: number; z0: number; x1: number; z1: number }): boolean {
  if (plan === null) return true;
  return v.x0 <= plan.x0 + 0.5 && v.x1 >= plan.width - 0.5 && v.z0 <= 0.5 && v.z1 >= plan.depth - 0.5;
}
/** The minimap's dots: each agent where it stands (units) and what it does, then the avatar. */
export function agentPositions(agents: Iterable<PxAgent>, player: PxAgent | null): { id: string; x: number; z: number; state: string }[] {
  const out: { id: string; x: number; z: number; state: string }[] = [];
  for (const a of agents) if (a.kind === 'session') out.push({ id: a.id, x: a.ux, z: a.uy, state: a.intent.kind });
  if (player !== null) out.push({ id: player.id, x: player.ux, z: player.uy, state: 'player' });
  return out;
}
