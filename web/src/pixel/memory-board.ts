// The memory cabinet (issue #31): a small wooden filing cabinet against the back wall of each project room. Its top label
// shows how many memories Claude Code and Codex kept for the project; a sheet sticks out and a lamp blinks when one was
// written recently. Drawn by code in the floor's own palette, added to a built plan from the outside so the room layouts in
// plan.ts stay untouched.
import * as N from './nyc.ts';
import type { Theme } from './directions.ts';
import type { Project, Room } from '../../../shared/protocol/protocol.d.ts';
import { RIGHT_PLANT_W, type PixelPlan } from './plan.ts';

type PlanRoom = NonNullable<ReturnType<PixelPlan['rooms']['get']>>;
type PxObj = PixelPlan['objects'][number];

/** Footprint in world units: width, depth, height. */
const CAB = { w: 1.1, d: 0.5, h: 1.45 } as const;
const CELL = 0.5;

export interface MemoryLook { count: number; latestAt: number | null }

/** A memory written or changed within the last day gets the "recent" mark on the cabinet. */
export const RECENT_MS = 24 * 60 * 60 * 1000;
export const isRecent = (at: number | null, now: number): boolean => at !== null && now - at < RECENT_MS;
/** The number on the label: "99+" past two digits, so the label stays small. */
export const countLabel = (n: number): string => (n > 99 ? '99+' : String(n));

/**
 * Does this room get a memory cabinet? Project rooms only: not the hot desks, not the break
 * room, and not projects without a folder (`virtual`), except the demo, whose invented projects have invented memories.
 */
export function hasMemoryCabinet(room: Pick<Room, 'kind' | 'projectId'>, project: Pick<Project, 'kind'> | undefined, demoActive: boolean): boolean {
  if (room.kind !== 'project' || room.projectId === null || project === undefined) return false;
  return project.kind !== 'virtual' || demoActive;
}
export interface MemoryCabinet {
  roomId: string;
  /** Hit box in internal pixels, for the screen button laid over it. */
  x0: number; y0: number; x1: number; y1: number;
}

/**
 * Where the cabinet stands: flush against the back wall, in the strip the walking grid already keeps closed, so no seat or
 * path is affected. Left to right, the first spot clear of the room's name plate and of the two corner plants; failing that,
 * the spot that hides the plate least.
 */
export function cabinetSpot(room: PlanRoom): { x: number; z: number } {
  const { plaque } = room;
  const hidden = (x: number): number => {
    if (plaque === null) return 0;
    return Math.max(0, Math.min(N.sx(x + CAB.w), plaque.x + plaque.w + 3) - Math.max(N.sx(x), plaque.x - 3));
  };
  // The usual spots, half a unit apart with a margin from the plants; then, for a narrow room whose plate leaves no such spot,
  // every quarter unit from plant to plant (a narrow box has no right-hand plant).
  const spots: number[] = [];
  for (let x = room.x + 1.7; x + CAB.w <= room.x + room.w - 1.6; x += 0.5) spots.push(x);
  for (let x = room.x + 1.4; x + CAB.w <= room.x + room.w - (room.w >= RIGHT_PLANT_W ? 1.5 : 0.5); x += 0.25) spots.push(x);
  let best = { x: room.x + 1.7, hid: Infinity };
  for (const x of spots) {
    const hid = hidden(x);
    if (hid === 0) return { x, z: room.z };
    if (hid < best.hid) best = { x, hid };
  }
  return { x: best.x, z: room.z };
}

function drawCabinet(c: CanvasRenderingContext2D, T: Theme, x: number, z: number, look: () => MemoryLook, t: number): void {
  const { count, latestAt } = look();
  const recent = isRecent(latestAt, Date.now());
  const b = N.box(c, T, x, z, CAB.w, CAB.d, CAB.h, T.wood[1], T.wood[2]);
  const fy = b.y + b.td;
  // Two drawers, brass pulls.
  N.R(c, b.x + 1, fy + 1, b.w - 2, 9, T.wood[0]);
  N.R(c, b.x + 1, fy + 11, b.w - 2, b.fh - 12, T.wood[0]);
  N.R(c, b.x + 1, fy + 10, b.w - 2, 1, T.wood[3]);
  N.R(c, b.x + Math.floor(b.w / 2) - 2, fy + 13, 4, 1, T.brass[0]);
  // Label card on the upper drawer: the count.
  const label = countLabel(count);
  const w = N.textW(label) + 3, lx = b.x + Math.floor((b.w - w) / 2);
  N.R(c, lx, fy + 2, w, 7, T.paper);
  N.R(c, lx, fy + 8, w, 1, T.stone[1]);
  N.pxText(c, lx + 2, fy + 3, label, count > 0 ? T.ink : T.steel[1]);
  // Recent: a sheet sticks out of the top and a lamp blinks.
  if (recent) {
    N.R(c, b.x + 3, b.y - 2, 7, 3, T.paper);
    N.R(c, b.x + 4, b.y - 1, 4, 1, T.steel[1]);
    if (Math.floor(t * 2) % 2 === 0) N.P(c, b.x + b.w - 3, fy + 4, T.lamp);
    else N.P(c, b.x + b.w - 3, fy + 4, T.brass[1]);
  }
}

/**
 * Adds one cabinet to each given room of an already built plan. `look` is read at draw time, so counters follow the engine
 * without rebuilding the floor. Returns where each cabinet is, for the screen buttons.
 */
export function addMemoryCabinets(plan: PixelPlan, T: Theme, roomIds: readonly string[], look: (roomId: string) => MemoryLook): MemoryCabinet[] {
  const out: MemoryCabinet[] = [];
  for (const id of roomIds) {
    const room = plan.rooms.get(id);
    if (room === undefined) continue;
    const { x, z } = cabinetSpot(room);
    const x0 = N.sx(x) - 2, x1 = N.sx(x + CAB.w) + 2;
    const y1 = N.sy(z + CAB.d) + 2, y0 = y1 - Math.round(CAB.h * N.H) - Math.round(CAB.d * N.D) - 6;
    const obj: PxObj = { key: z + CAB.d, fp: [x, z, CAB.w, CAB.d, CAB.h], draw: (c, t) => drawCabinet(c, T, x, z, () => look(id), t), room: id, x0, x1, y0, y1, solid: false, kind: 'memory' };
    plan.objects.push(obj);
    // Nobody walks through it: its cells leave the walking grid.
    const g = plan.grid;
    for (let j = Math.floor(z / CELL + 1e-6); j < Math.ceil((z + CAB.d) / CELL - 1e-6); j++) {
      for (let i = Math.floor((x - plan.x0) / CELL + 1e-6); i < Math.ceil((x + CAB.w - plan.x0) / CELL - 1e-6); i++) {
        if (i >= 0 && j >= 0 && i < g.cols && j < g.rows) g.data[j * g.cols + i] = 0;
      }
    }
    out.push({ roomId: id, x0, y0, x1, y1 });
  }
  return out;
}
