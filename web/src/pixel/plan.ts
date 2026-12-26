// Plan of the office for the pixel engine (nyc.ts): floors, partitions, plates, furniture, seats, break spots and walking grid.
// World frame: x towards the east (the elevator spine starts at -LOBBY_W), z towards the south, the bay window at z = 0. One unit is
// 16 pixels wide, 12 deep and 11 high (camera due north, tilted 47°), on a single grid.
//
// Reading the floor (#48, decision 0033): the rooms and a ring of circulation around them. Oak boards everywhere, a rug in each room
// (glazed partitions on a solid apron, contact shadow at the foot of the walls, door with brass threshold, plate on the back wall), the
// elevator lobby at the top left of the ring, corridors between neighbouring rooms and an aisle in front of each row's doors. No open
// space, no island of furniture: every agent is in a box or in the break room. Project boxes contain private manager cabins and
// open-plan assistant desks; the other room kinds keep their existing furniture.
import { BREAK_TOP, CAFE_ROW, LOBBY_W, cafeRow, cafeRows, type Door, type FloorLayout } from '../sim/layout.ts';
import type { Grid } from '../sim/astar.ts';
import * as N from './nyc.ts';
import { hashString as hashStr, rng } from '../art/pixel.ts';
import { drawWindowDecor, NO_SEASON, type Piece, type Season } from './seasonal.ts';

/** A drawn object, sorted by `key` (depth) with the characters. `fp`: x, z, width, depth, height (units). */
interface PxObj {
  key: number; fp?: number[]; draw: (c: CanvasRenderingContext2D, t: number) => void; room?: string; x0: number; x1: number; y0: number; y1: number; solid?: boolean;
  /** Not animated: drawn once, then copied. */ still?: boolean;
  /** Nature of the object (partition, sofa, table…): used for counting and tests. */ kind?: string;
  /** Casts no shadow on the floor (a seasonal piece: its picture has its own base). */ airy?: boolean;
  /** Animated life (the TV, the coffee machine's steam): frozen with reduced motion (#137). */ moves?: boolean;
}
/** What a seat's screen knows about its occupant: the current gesture, the phase, the look. */
interface Occupant { cur: string; ph: number; ux: number; uy: number; look: unknown[]; /** The occupant's desk objects (chosen or drawn); undefined: the room's decor. */ deco?: readonly string[];
  /** Empty mugs of a long session without a break (#82, P5), 0 to 3. */ mugs?: number }
export interface Seat { room: string; index: number; x: number; z: number; face: 'N' | 'S'; approach: { x: number; z: number }; occ: Occupant; /** Reserved cabin desk. */ owner?: string }
/** A place in the break room: a café chair or a lounge seat (`pose` sit or sofa), or a standing place at the counter (overflow).
 *  `approach`: the free cell it is walked to from, the last step straight; `mate`: the chair across the table, for a chat (#137). */
export interface Spot { id: string; kind: 'coffee' | 'sofa' | 'cafe'; x: number; z: number; face: 'N' | 'S' | 'E' | 'W'; pose: 'stand' | 'sofa' | 'sit'; act: string; taken: string | null;
  approach?: { x: number; z: number }; mate?: string }
type RoomStyle = 'open' | 'lib' | 'work' | 'meet' | 'pause';
export interface RoomSource { id: string; name: string; kind: string; theme: string; seats: number }
/** Plate with a room's name, in internal pixels: top-left corner, size, text as painted (cut if needed). */
interface Plaque { x: number; y: number; w: number; h: number; text: string }
interface Cabin { owner: string; x: number; z: number; w: number; d: number; door: Door; seat: Seat }
interface PlanRoom { id: string; name: string; kind: string; style: RoomStyle; x: number; z: number; w: number; d: number; door: Door; seats: Seat[]; cabins: Cabin[]; plaque: Plaque | null }
export interface PixelPlan {
  fw: number; fh: number; ox: number;
  x0: number; width: number; depth: number;
  zones: [number, number, number, number, string][];
  objects: PxObj[];
  rooms: Map<string, PlanRoom>;
  spots: Spot[];
  grid: Grid;
  elevator: { x: number; z: number };
  sideWins: number[][];
  /** Foot of each partition (x0, z0, x1, z1), for the contact shadow baked into the floor. */
  walls: number[][];
  /** The seasonal decorations laid out on this floor (Seasonal events). */
  season: Season;
  /** Pixel x left of which the window's sill stays clear (the elevator, the lobby's centrepiece). */
  sillFrom: number;
}

const CELL = 0.5;

/** Room style from its theme: each style has its floor and its furniture from the mockup. */
function styleOf(src: RoomSource): RoomStyle {
  if (src.kind === 'break') return 'pause';
  if (src.kind === 'hotdesks') return 'lib';
  if (src.kind === 'meeting') return 'meet';
  switch (src.theme) {
    case 'bois': case 'trattoria': return 'open';
    case 'studio': case 'loft': return 'work';
    case 'bistrot': case 'deco': return 'meet';
    case 'asie': case 'nuit': return 'lib';
    default: return (['open', 'work', 'meet', 'lib'] as const)[hashStr(src.id) % 4];
  }
}
const FLOOR_KEY: Record<RoomStyle, string> = { open: 'main', lib: 'lib', work: 'work', meet: 'meet', pause: 'pause' };

/** A box gets its second corner plant, at the right end of its back wall, from this width (units). */
export const RIGHT_PLANT_W = 9;

/** Text width allowed on the plate: less than half the wall, with space for the memory cabinet beside the corner plants.
 *  A room with two plants needs a wider clear strip on each side, including when row justification makes it exactly 9 units wide. */
export const plaqueTextMax = (w: number): number => Math.round(Math.min((w - (w >= RIGHT_PLANT_W ? 5 : w < 8 ? 3.5 : 3)) * N.U - 8, Math.max(48, w * N.U * 0.45)));

/** Pixel bounds of an object set on a footprint (units) and `h` units high: used for sorting and clipping. */
function bounds(x: number, z: number, w: number, d: number, h: number): Pick<PxObj, 'x0' | 'x1' | 'y0' | 'y1'> {
  return { x0: N.sx(x) - 8, x1: N.sx(x + w) + 8, y0: N.sy(z) - Math.round(h * N.H) - 30, y1: N.sy(z + d) + 12 };
}
type Draft = { key: number; fp?: number[]; draw: PxObj['draw']; still?: boolean; kind?: string; airy?: boolean; moves?: boolean };
function wrap(o: Draft, room?: string, solid = true): PxObj {
  const fp = o.fp ?? [0, 0, 0, 0, 0];
  const b = bounds(fp[0], fp[1], fp[2], fp[3], fp[4] ?? 1);
  return { ...o, room, solid, x0: Math.floor(b.x0), x1: Math.ceil(b.x1), y0: Math.floor(b.y0), y1: Math.ceil(b.y1) };
}
/** Objects without animation: chairs, plants, partitions, plates, shelves, sofas. */
const still = <O extends Draft>(o: O): O & { still: true } => Object.assign(o, { still: true as const });
const tag = <O extends Draft>(o: O, kind: string): O => Object.assign(o, { kind });

export function buildPlan(T: any, layout: FloorLayout, sources: Map<string, RoomSource>, season: Season = NO_SEASON): PixelPlan {
  const x0 = -LOBBY_W, { width, depth } = layout;
  const ox = N.WX0 + LOBBY_W * N.U;
  const fw = ox + width * N.U + 8, fh = N.FY + depth * N.D + 12;
  N.setGeom(fw, fh, ox);
  T.books = T.books || [T.shirts[0], T.shirts[1], T.shirts[3], T.shirts[6], T.fabric[0], T.fabric2[0], T.cream, T.wains[0]];
  const cols = Math.round((width - x0) / CELL), rows = Math.round(depth / CELL);
  const grid: Grid = { cols, rows, data: new Uint8Array(cols * rows).fill(1) };
  const cells = (bx: number, bz: number, bw: number, bd: number, v: number): void => {
    const i0 = Math.max(0, Math.floor((bx - x0) / CELL + 1e-6)), i1 = Math.min(cols, Math.ceil((bx + bw - x0) / CELL - 1e-6));
    const j0 = Math.max(0, Math.floor(bz / CELL + 1e-6)), j1 = Math.min(rows, Math.ceil((bz + bd) / CELL - 1e-6));
    for (let j = j0; j < j1; j++) for (let i = i0; i < i1; i++) grid.data[j * cols + i] = v;
  };
  const block = (bx: number, bz: number, bw: number, bd: number): void => cells(bx, bz, bw, bd, 0);
  const free = (bx: number, bz: number, bw: number, bd: number): void => cells(bx, bz, bw, bd, 1);
  const objects: PxObj[] = [];
  const zones: PixelPlan['zones'] = [];
  const spots: Spot[] = [];
  const rooms = new Map<string, PlanRoom>();
  const walls: number[][] = [];
  const put: Put = (o, room, solid = true) => {
    objects.push(wrap(o, room, solid));
    if (solid && o.fp !== undefined && (o.fp[4] ?? 0) > 0) block(o.fp[0], o.fp[1], o.fp[2], o.fp[3]);
  };
  // The same static steel-and-glass partitions enclose rooms and private offices. Collision cells stay inside each footprint.
  const partitions = (p: { x: number; z: number; w: number; d: number }, door: Door, roomId: string, kind: string,
    plaque?: { label: string; kind: string; cx: number }): void => {
    const fz = p.z + p.d;
    // The back wall stands behind whoever is inside, the side walls and the front before them: two pictures, each drawn once.
    // Every partition's foot casts the contact shadow.
    const front: Draft[] = [];
    const pane = (o: Draft, x0: number, z0: number, x1: number, z1: number): void => { front.push(o); walls.push([x0, z0, x1, z1]); };
    // A side wall, split by its door if it has one; its cells are blocked inside the footprint, the door's opened again.
    const side = (x: number, cx: number, s: 'W' | 'E'): void => {
      block(cx, p.z, CELL, p.d);
      if (door.side !== s) { pane(N.wallNS(T, x, p.z, fz), x, p.z, x, fz); return; }
      pane(N.wallNS(T, x, p.z, door.z0), x, p.z, x, door.z0); pane(N.wallNS(T, x, door.z1, fz), x, door.z1, x, fz);
      free(cx, door.z0, CELL, door.z1 - door.z0);
    };
    side(p.x, p.x, 'W');
    side(p.x + p.w, p.x + p.w - CELL, 'E');
    put(tag(still(N.wallEW(T, p.x, p.x + p.w, p.z, { postL: 1, postR: 1, plaque })), kind), roomId, false);
    walls.push([p.x, p.z, p.x + p.w, p.z]);
    block(p.x, p.z, p.w, CELL); block(p.x, fz - CELL, p.w, CELL);
    if (door.side === 'S') {
      pane(N.wallEW(T, p.x, door.x0, fz, { postL: 1, postR: 'door' }), p.x, fz, door.x0, fz);
      pane(N.wallEW(T, door.x1, p.x + p.w, fz, { postL: 'door', postR: 1 }), door.x1, fz, p.x + p.w, fz);
      free(door.x0, fz - CELL, door.x1 - door.x0, CELL);
    } else pane(N.wallEW(T, p.x, p.x + p.w, fz, { postL: 1, postR: 1 }), p.x, fz, p.x + p.w, fz);
    put(tag(still({ key: fz + 0.25, fp: [p.x, p.z, p.w, p.d, N.WALL_H], draw: (c, t) => { for (const o of front) o.draw(c, t); } }), kind), roomId, false);
  };

  // The whole floor is one material (`circ`: oak boards with barely visible seams); the rooms lay a rug on it. Nothing else:
  // the rooms, the ring around them (spine, walkway, east and bottom corridors), the passages between rooms and the row aisles.
  zones.push([x0, 0, width - x0, depth, 'circ']);
  block(x0, 0, width - x0, CELL); // bay window apron

  // Rooms: own rug, glazed partitions on an apron, door in the middle of the facade, plate with the room's name on the back wall.
  for (const p of layout.rooms.values()) {
    const src = sources.get(p.id) ?? { id: p.id, name: '', kind: 'project', theme: 'bois', seats: 4 };
    const style = styleOf(src);
    const hsh = hashStr(p.id);
    zones.push([p.x, p.z, p.w, p.d, src.kind === 'hotdesks' ? 'hotdesks' : FLOOR_KEY[style]]);
    const doorW = 2, doorX = Math.round(p.x + p.w / 2 - doorW / 2), fz = p.z + p.d;
    const door: Door = { side: 'S', x0: doorX, x1: doorX + doorW, z: fz };
    const room: PlanRoom = { id: p.id, name: src.name, kind: src.kind, style, x: p.x, z: p.z, w: p.w, d: p.d, door, seats: [], cabins: [], plaque: null };
    rooms.set(p.id, room);
    const label = N.fitText(src.name, plaqueTextMax(p.w));
    const plaque = label === '' ? undefined : { label, kind: src.kind === 'break' ? 'break' : 'project', cx: p.x + p.w / 2 };
    if (plaque !== undefined) {
      const w = N.plaqueW(label);
      room.plaque = { x: Math.round(N.sx(plaque.cx) - w / 2), y: N.sy(p.z) - N.WALL_F, w, h: N.PLAQUE_H, text: label };
    }
    partitions(p, door, p.id, 'wall', plaque);
    for (const c of p.cabins) {
      const x = c.x + c.w / 2, z = c.z + 2;
      // Its seat faces the desk; it is reached from just inside the door.
      const approach = c.door.side === 'S' ? { x, z: c.z + 2.75 } : { x: c.door.x0 + (c.door.side === 'W' ? 0.5 : -0.5), z };
      const seat: Seat = { room: p.id, index: room.seats.length, owner: c.owner, x, z, face: 'N', approach,
        occ: { cur: 'off', ph: hsh % 17, ux: x, uy: z, look: [] } };
      const cabin: Cabin = { ...c, seat };
      partitions(c, c.door, p.id, 'cabin-wall');
      put(N.desk(T, x - 1, c.z + 0.75, 2, { kind: 'monitor', occ: seat.occ }), p.id);
      put(still(N.chair(T, x, z + 0.1, false, undefined)), p.id);
      room.seats.push(seat); room.cabins.push(cabin);
    }
    const top = p.officeZ + 0.5;
    if (style === 'pause') furnishBreak(T, room, top, put, spots, zones, hsh, season.lounge === null ? [] : [season.lounge, ...season.room]);
    else if (src.kind === 'meeting') furnishMeeting(T, room, top, put, hsh);
    else if (src.kind === 'project') { furnishBenches(T, room, p.benches, put, hsh); decorate(T, room, p.benches, { grid, x0 }, put, zones, season.room); }
    else furnishOffice(T, room, top, p.cols, p.rows, p.pairs, put, hsh);
  }

  // Elevator lobby, at the top left: block of two cars, brushed-metal doors, floor dial. Agents arrive and leave here.
  const ex = x0 + 0.3, ez = 0.9, ew = LOBBY_W - 0.6, ed = 1.2;
  put({ key: ez + ed, fp: [ex, ez, ew, ed, 2.6], draw(cx, t) {
    const b = N.box(cx, T, ex, ez, ew, ed, 2.6, T.stone[1], T.stone[0]);
    const fy = b.y + b.td, n = Math.max(1, Math.floor((b.w - 2) / 22)), dw = Math.floor((b.w - 2 - (n - 1) * 2) / n);
    for (let k = 0; k < n; k++) {
      const dx = b.x + 1 + k * (dw + 2);
      N.R(cx, dx, fy + 4, dw, b.fh - 4, T.steel[0]); N.R(cx, dx + 1, fy + 5, dw - 2, b.fh - 5, T.stone[1]);
      N.R(cx, dx + Math.floor(dw / 2), fy + 5, 1, b.fh - 5, T.steel[2]); N.R(cx, dx + 1, fy + 5, 1, b.fh - 5, T.stone[2]);
      N.R(cx, dx + 3, fy + 1, dw - 6, 2, T.ink); N.P(cx, dx + 3 + Math.floor((t * 0.5 + k) % Math.max(1, dw - 6)), fy + 1, T.brass[2]);
    }
    N.R(cx, b.x, fy + 3, b.w, 1, T.brass[2]);
  } });
  const elevator = { x: x0 + LOBBY_W / 2, z: ez + ed + 0.6 };
  // The season's centrepiece greets whoever leaves the lift: in the walkway's corner beside it, against the bay window, the rest of
  // the walkway (1.5 u, three cells) left free; not over a place someone stands at the window.
  let sillFrom = N.sx(0);
  const lobby = season.lobby, lobbyW = lobby === null ? 0 : pieceW(lobby);
  if (lobby !== null && !spots.some((p) => p.z < 1.75 && p.x < 0.3 + lobbyW + 0.5)) { piecePut(T, lobby, 0.3, 0.5, 1, put); sillFrom = N.sx(0.3 + lobbyW) + 2; }
  // A tall plant at the foot of each side of the ring: the spine and the east corridor end alike.
  put(still(N.plant(T, x0 + 0.3, depth - 1.1, 'tall', 77)));
  put(still(N.plant(T, width - 1.1, depth - 1.1, 'tall', 31)));

  // Side windows (east or west sun): one every 4.4 u over the whole depth.
  const sideWins: number[][] = [];
  for (let z = 0.6; z + 2 < depth; z += 4.4) sideWins.push([z, z + 2]);
  return { fw, fh, ox, x0, width, depth, zones, objects, rooms, spots, grid, elevator, sideWins, walls, season, sillFrom };
}

/** Footprint width (units) a seasonal piece stands on: its picture's width, by half units. */
const pieceW = (p: Piece): number => Math.max(0.8, Math.ceil((p.w / N.U) * 2) / 2);
/** A seasonal piece standing on (x, z, its width, `fd` deep), its picture centred on it, its foot on the footprint's front edge.
 *  Static, drawn once; its lights (a tree's bulbs) are a second object drawn each frame. Returns the width taken. */
function piecePut(T: any, p: Piece, x: number, z: number, fd: number, put: Put, room?: string): number {
  const fw = pieceW(p), X = N.sx(x) + Math.round((fw * N.U - p.w) / 2), Y = N.sy(z + fd) - p.h;
  // Its footprint blocks the way but casts no shadow box: the picture stands on its own base.
  const fp = [x, z, fw, fd, Math.max(1, Math.round(p.h / N.H / 2))];
  put(tag(still({ key: z + fd, fp, airy: true, draw: (c) => p.draw(c, T, X, Y, 0) }), 'season'), room);
  const frame = p.frame;
  if (frame !== undefined) put(tag({ key: z + fd + 0.001, fp, draw: (c, t) => frame(c, T, X, Y, t) }, 'season-lights'), room, false);
  return fw;
}

/** Nearest free cell to a point (units), preferably to the south (camera side), to approach a spot
 *  (sofa, seat) whose cell is occupied by the furniture. */
export function freeCellNear(plan: Pick<PixelPlan, 'grid' | 'x0'>, x: number, z: number): { i: number; j: number } {
  const g = plan.grid, cl = (v: number, n: number): number => Math.max(0, Math.min(n - 1, v));
  const c = { i: cl(Math.floor((x - plan.x0) / CELL), g.cols), j: cl(Math.floor(z / CELL), g.rows) };
  if (g.data[c.j * g.cols + c.i] !== 0) return c;
  let best: { i: number; j: number } | null = null, bestCost = Infinity;
  for (let dj = -6; dj <= 6; dj++) for (let di = -6; di <= 6; di++) {
    const i = c.i + di, j = c.j + dj;
    if (i < 0 || j < 0 || i >= g.cols || j >= g.rows || g.data[j * g.cols + i] === 0) continue;
    const cost = Math.hypot(di, dj) + (dj < 0 ? 3 : 0);
    if (cost < bestCost) { bestCost = cost; best = { i, j }; }
  }
  return best ?? c;
}

type Put = (o: Draft, room?: string, solid?: boolean) => void;
type Ctx = CanvasRenderingContext2D;

/* ---------- Small reused furniture ---------- */

/** Whiteboard on two steel feet; `live`: a hand keeps adding a line (animated), otherwise its notes stay as they are. */
const whiteboard = (T: any, wx: number, wz: number, ww: number, live: boolean): Draft => ({ key: wz + 0.2, fp: [wx, wz, ww, 0.2, 2], kind: 'whiteboard', draw(c: Ctx, t: number) {
  const x = N.sx(wx), tp = N.sy(wz) - 22, w = Math.round(ww * N.U);
  N.R(c, x + 2, tp + 20, 1, 6, T.steel[1]); N.R(c, x + w - 3, tp + 20, 1, 6, T.steel[1]); N.R(c, x, tp, w, 18, T.steel[0]); N.R(c, x + 1, tp + 1, w - 2, 16, T.paper); N.R(c, x, tp + 17, w, 1, T.brass[0]);
  N.R(c, x + 4, tp + 4, 8, 5, T.code[3]); N.R(c, x + 5, tp + 5, 6, 3, T.paper); N.R(c, x + 13, tp + 6, 5, 1, T.steel[1]); if (w > 30) { N.R(c, x + 19, tp + 4, 8, 5, T.code[0]); N.R(c, x + 20, tp + 5, 6, 3, T.paper); }
  const n = live ? Math.floor(t * 2) % 5 : 3; for (let i = 0; i < n; i++) N.R(c, x + 5 + i * 4, tp + 12, 3, 1, T.steel[1]);
} });
/** Low oak sideboard: books and a small lamp on it. */
const credenza = (T: any, cx: number, cz: number, cw: number): Draft => ({ key: cz + 0.6, fp: [cx, cz, cw, 0.6, 0.9], kind: 'credenza', draw(c: Ctx) {
  const b = N.box(c, T, cx, cz, cw, 0.6, 0.8, T.wood[0], T.wood[2]);
  for (let x = b.x + 2; x + 8 < b.x + b.w; x += 10) N.R(c, x, b.y + b.td + 2, 8, b.fh - 4, T.wood[3]);
  N.R(c, b.x + 3, b.y - 3, 2, 5, T.books[1]); N.R(c, b.x + 5, b.y - 4, 2, 6, T.books[3]); N.R(c, b.x + 7, b.y - 2, 3, 4, T.books[5]);
  N.R(c, b.x + b.w - 9, b.y - 3, 7, 2, T.lamp); N.R(c, b.x + b.w - 6, b.y - 1, 1, 3, T.brass[1]);
} });
/** Floor lamp: brass foot and pole, cream shade. */
const floorLamp = (T: any, lx: number, lz: number): Draft => ({ key: lz + 0.3, fp: [lx, lz, 0.4, 0.4, 2.2], kind: 'lamp', draw(c: Ctx) {
  const X = N.sx(lx + 0.2), Y = N.sy(lz + 0.3);
  N.R(c, X - 2, Y - 1, 5, 1, T.brass[1]); N.R(c, X, Y - 24, 1, 23, T.brass[0]); N.R(c, X - 4, Y - 28, 9, 4, T.cream); N.R(c, X - 3, Y - 29, 7, 1, T.cream); N.R(c, X - 4, Y - 25, 9, 1, T.stone[1]);
} });
/** Office printer on a graphite cabinet: a pale body, the paper tray, one green light. */
const printer = (T: any, px: number, pz: number): Draft => ({ key: pz + 0.7, fp: [px, pz, 1.2, 0.7, 1.3], kind: 'printer', draw(c: Ctx) {
  const b = N.box(c, T, px, pz, 1.2, 0.7, 0.75, T.steel[0], T.steel[1]);
  N.R(c, b.x + 2, b.y + b.td + 2, b.w - 4, 1, T.steel[2]);
  const top = b.y - 7;
  N.R(c, b.x + 1, top, b.w - 2, 7, T.stone[1]); N.R(c, b.x + 1, top, b.w - 2, 2, T.stone[0]);
  N.R(c, b.x + 4, top + 3, b.w - 8, 1, T.steel[1]); N.R(c, b.x + 5, top - 2, b.w - 10, 2, T.paper);
  N.P(c, b.x + b.w - 4, top + 4, T.code[0]);
} });
/** Small coffee corner: an oak counter, a black steel machine with brass trim, two mugs and a jar. */
const coffeeCorner = (T: any, kx: number, kz: number): Draft => ({ key: kz + 0.7, fp: [kx, kz, 2, 0.7, 1.4], kind: 'coffee', draw(c: Ctx) {
  const b = N.box(c, T, kx, kz, 2, 0.7, 0.9, T.wood[0], T.wood[2]);
  N.R(c, b.x, b.y + b.td, b.w, 1, T.brass[0]);
  for (let x = b.x + 2; x + 12 < b.x + b.w; x += 15) N.R(c, x, b.y + b.td + 3, 12, b.fh - 6, T.wood[3]);
  const mx = b.x + 4; N.R(c, mx, b.y - 7, 10, 10, T.steel[0]); N.R(c, mx, b.y - 7, 10, 1, T.brass[0]); N.R(c, mx + 3, b.y - 2, 4, 1, T.ink); N.P(c, mx + 7, b.y - 5, T.code[1]);
  N.mugPx(c, T, b.x + 18, b.y + 1); N.mugPx(c, T, b.x + 22, b.y + 2);
  N.R(c, b.x + b.w - 7, b.y - 3, 4, 5, T.glass[0]); N.R(c, b.x + b.w - 7, b.y - 4, 4, 1, T.wood[2]);
} });

/* ---------- Room furnishing ---------- */

/** Continuous double-sided benches: at most four computers per side, with their monitors back to back at the centre seam. */
function furnishBenches(T: any, r: PlanRoom, benches: readonly { x: number; z: number; pairs: number }[], put: Put, seed: number): void {
  for (const b of benches) for (let c = 0; c < b.pairs; c++) {
    const x = b.x + c * 2, z = b.z;
    for (const face of ['S', 'N'] as const) {
      const north = face === 'S', index = r.seats.length;
      const sz = z + (north ? -0.35 : 2.4);
      const occ: Occupant = { cur: 'off', ph: (seed + index * 3) % 17, ux: x + 1, uy: sz, look: [] };
      put(tag(N.desk(T, x, z + (north ? 0 : 1), 2, { kind: north ? 'monitorBack' : 'monitor', occ }), 'bench-desk'), r.id);
      put(still(N.chair(T, x + 1, sz + (north ? -0.05 : 0.15), north, undefined)), r.id);
      r.seats.push({ room: r.id, index, x: x + 1, z: sz, face,
        approach: { x: x + 1, z: z + (north ? -1.25 : 3.05) }, occ });
    }
  }
}

/** Floor keys the open space's rug can take, never its room's own. */
const OPEN_RUGS = ['meet', 'work', 'lib', 'pause'] as const;
type Decor = 'tall' | 'snake' | 'bush' | 'shelf' | 'board' | 'lamp' | 'printer' | 'coffee' | 'credenza';
/** Footprint (units) each decoration needs clear: its furniture's, the whiteboard's feet with a little room. */
const DECOR_FP: Record<Decor, readonly [number, number]> = {
  tall: [0.8, 0.6], snake: [0.8, 0.6], bush: [0.8, 0.6], shelf: [2, 0.6], board: [1.8, 0.4], lamp: [0.4, 0.4], printer: [1.2, 0.7], coffee: [2, 0.7], credenza: [2, 0.6],
};
const PLANTS: readonly Decor[] = ['tall', 'snake', 'bush'];
const FURNITURE: readonly Decor[] = ['shelf', 'board', 'lamp', 'printer', 'coffee', 'credenza'];
function decorDraft(T: any, kind: Decor, x: number, z: number, seed: number): Draft {
  switch (kind) {
    case 'shelf': return N.shelf(T, x, z, 2, 1.8, seed % 50);
    case 'board': return whiteboard(T, x, z, 1.8, false);
    case 'lamp': return floorLamp(T, x, z);
    case 'printer': return printer(T, x, z);
    case 'coffee': return coffeeCorner(T, x, z);
    case 'credenza': return credenza(T, x, z, 2);
    default: return N.plant(T, x, z, kind, seed % 97);
  }
}

/**
 * What makes a project room its own (DESIGN.md, "Decorations"): a rug under the open space's benches, then two to four things by
 * the room's size (one plant at least), drawn from the room's id: the same room at every launch, rarely the same as its neighbour.
 * Each stands against a wall or a piece of furniture, never inside an office or in front of one, on a seat or just in front of one,
 * nor where it would narrow a way from the room's door to a seat or an office door to one cell. Static: drawn once, like the partitions.
 */
function decorate(T: any, r: PlanRoom, benches: readonly { x: number; z: number; pairs: number }[], plan: Pick<PixelPlan, 'grid' | 'x0'>, put: Put, zones: PixelPlan['zones'], touches: readonly Piece[]): void {
  // What the room has is drawn first, from its id alone; where each thing stands then depends on the room's current plan.
  const pick = rng(hashStr(`${r.id}:decor`)), jitter = rng(hashStr(`${r.id}:place`));
  const rugs = OPEN_RUGS.filter((k) => k !== FLOOR_KEY[r.style]), rug = rugs[Math.floor(pick() * rugs.length)];
  const pool = [...FURNITURE];
  const kinds: Decor[] = [PLANTS[Math.floor(pick() * PLANTS.length)]];
  pool.push(...PLANTS.filter((k) => k !== kinds[0]));
  while (pool.length > 0) kinds.push(pool.splice(Math.floor(pick() * pool.length), 1)[0]);
  if (benches.length > 0) {
    const bx0 = Math.min(...benches.map((b) => b.x)) - 0.5, bx1 = Math.max(...benches.map((b) => b.x + 2 * b.pairs)) + 0.5;
    const bz0 = Math.min(...benches.map((b) => b.z)) - 1, bz1 = Math.max(...benches.map((b) => b.z)) + 3;
    zones.push([bx0, bz0, bx1 - bx0, bz1 - bz0, rug]);
  }
  const g = plan.grid, ci = (x: number): number => Math.floor((x - plan.x0) / CELL + 1e-6), cj = (z: number): number => Math.floor(z / CELL + 1e-6);
  const i0 = ci(r.x), i1 = ci(r.x + r.w), j0 = cj(r.z), j1 = cj(r.z + r.d), W = i1 - i0;
  const inside = (i: number, j: number): boolean => i >= i0 && i < i1 && j >= j0 && j < j1;
  const open = (i: number, j: number): boolean => inside(i, j) && g.data[j * g.cols + i] !== 0;
  const at = (i: number, j: number): number => (j - j0) * W + (i - i0);
  const keep = new Uint8Array(W * (j1 - j0));
  const mark = (i: number, j: number, ri: number, rj0: number, rj1: number): void => {
    for (let dj = rj0; dj <= rj1; dj++) for (let di = -ri; di <= ri; di++) if (inside(i + di, j + dj)) keep[at(i + di, j + dj)] = 1;
  };
  // Where people go: inside the room's door, every seat's approach, every office's door. Nothing stands there.
  const start = { i: ci((r.door.x0 + r.door.x1) / 2), j: cj(r.door.z - 0.25) }, goals = [start];
  mark(start.i, start.j, 3, -4, 0);
  for (const s of r.seats) {
    const a = freeCellNear(plan, s.approach.x, s.approach.z);
    goals.push(a); mark(a.i, a.j, 1, -1, 1);
    // Nothing on a chair, beside it or just in front of it, where it would hide the person sitting there.
    mark(ci(s.x), cj(s.z), 2, -1, 4);
  }
  for (const c of r.cabins) {
    const d = c.door;
    if (d.side !== 'S') { const i = ci(d.x0 + (d.side === 'W' ? -0.25 : 0.25)); goals.push({ i, j: cj(d.z) }); mark(i, cj(d.z), 2, -3, 3); }
    else goals.push({ i: ci((d.x0 + d.x1) / 2), j: cj(d.z + 0.25) });
    // Nothing inside an office, against its glass or in front of it, where it would hide its front.
    // Nor just behind it, where its glass would cut through something tall.
    for (let j = cj(c.z) - 3; j <= cj(c.z + c.d) + 2; j++) for (let i = ci(c.x) - 1; i <= ci(c.x + c.w); i++) if (inside(i, j)) keep[at(i, j)] = 1;
  }
  // Every goal still reached from the door with a footprint (cells a to b, c to d) taken and one more cell around it: a way never
  // narrows to one cell. Breadth-first over the room's cells, by index.
  const seen = new Uint8Array(keep.length), queue = new Int32Array(keep.length);
  const reachable = (a: number, b: number, c: number, d: number): boolean => {
    seen.fill(0);
    let head = 0, tail = 0;
    const visit = (i: number, j: number): void => {
      if (!open(i, j) || (i >= a - 1 && i <= b && j >= c - 1 && j <= d) || seen[at(i, j)] === 1) return;
      seen[at(i, j)] = 1; queue[tail++] = at(i, j);
    };
    visit(start.i, start.j);
    while (head < tail) {
      const k = queue[head++], i = i0 + (k % W), j = j0 + Math.floor(k / W);
      visit(i + 1, j); visit(i - 1, j); visit(i, j + 1); visit(i, j - 1);
    }
    return goals.every((p) => !open(p.i, p.j) || seen[at(p.i, p.j)] === 1);
  };
  // The room's own partitions (its outer cells), what a sideboard, a shelf or a counter stands against.
  const wall = (i: number, j: number): boolean => !inside(i, j) || i === i0 || i === i1 - 1 || j === j0 || j === j1 - 1;
  const along = (is: number, js: number, n: number, di: number, dj: number, by: (i: number, j: number) => boolean): boolean => {
    for (let k = 0; k < n; k++) if (!by(is + k * di, js + k * dj)) return false;
    return true;
  };
  // Cells nothing may take (furniture, walls, the ways above), summed over the room: a footprint is free when its sum is 0.
  const H = j1 - j0, sum = new Int32Array((W + 1) * (H + 1));
  for (let j = 0; j < H; j++) for (let i = 0; i < W; i++) {
    const bad = !open(i0 + i, j0 + j) || keep[j * W + i] === 1 ? 1 : 0;
    sum[(j + 1) * (W + 1) + i + 1] = bad + sum[j * (W + 1) + i + 1] + sum[(j + 1) * (W + 1) + i] - sum[j * (W + 1) + i];
  }
  const taken = (a: number, b: number, c: number, d: number): number => {
    const [x0, x1, y0, y1] = [a - i0, b - i0, c - j0, d - j0];
    return sum[y1 * (W + 1) + x1] - sum[y0 * (W + 1) + x1] - sum[y1 * (W + 1) + x0] + sum[y0 * (W + 1) + x0];
  };
  // Two to four things by the room's size; one that finds no place gives its turn to the next.
  const n = r.w * r.d < 100 ? 2 : r.w * r.d < 220 ? 3 : 4;
  const placed: { x: number; z: number }[] = [];
  /** No furniture on these cells, the things placed so far included. */
  const clear = (a: number, b: number, c: number, d: number): boolean => {
    for (let j = c; j < d; j++) for (let i = a; i < b; i++) if (!open(i, j)) return false;
    return true;
  };
  /** The best free place for a footprint fw × fd, `gap` units at least from what is already placed. `small` (the season's touch):
   *  low enough to stand by furniture whatever its width, and placed closer, so checked against what this room just received. */
  const spotFor = (fw: number, fd: number, gap: number, small = false): { x: number; z: number } | undefined => {
    // Its back or a side against something: a plant or a lamp may stand by furniture, anything wider against the room's walls.
    const by = fw > 1 && !small ? wall : (i: number, j: number): boolean => !open(i, j);
    const spots: { x: number; z: number; a: number; b: number; c: number; d: number; score: number }[] = [];
    // Cells across and deep; below the back strip (the plate and the memory cabinet stand there), inside the walls.
    const cw = Math.ceil(fw / CELL - 1e-6), cd = Math.ceil(fd / CELL - 1e-6);
    for (let c = cj(r.z + 1.5); c + cd < j1; c++) for (let a = i0 + 1; a + cw < i1; a++) {
      const b = a + cw, d = c + cd, x = plan.x0 + a * CELL, z = c * CELL;
      if (taken(a, b, c, d) > 0 || (small && !clear(a, b, c, d))) continue;
      // Apart from each other, more so one behind the other (a tall plant rises over what stands behind it).
      let near = false;
      for (const p of placed) if (Math.hypot(p.x - (x + fw / 2), (p.z - (z + fd / 2)) * 0.75) < gap) near = true;
      if (near) continue;
      let tucked = 0;
      for (let j = c - 1; j <= d; j++) for (let i = a - 1; i <= b; i++) if ((i < a || i >= b || j < c || j >= d) && !open(i, j)) tucked++;
      const sides = Number(along(a, c - 1, b - a, 1, 0, by)) + Number(along(a, d, b - a, 1, 0, by)) + Number(along(a - 1, c, d - c, 0, 1, by)) + Number(along(b, c, d - c, 0, 1, by));
      // A corner first, then the most tucked in, then the room's own draw.
      if (sides > 0) spots.push({ x, z, a, b, c, d, score: sides * 4 + tucked + jitter() * 2 });
    }
    spots.sort((p, q) => q.score - p.score);
    return spots.find((p) => reachable(p.a, p.b, p.c, p.d));
  };
  for (const kind of kinds) {
    if (placed.length >= n) break;
    const [fw, fd] = DECOR_FP[kind], best = spotFor(fw, fd, 3);
    if (best === undefined) continue;
    put(tag(still(decorDraft(T, kind, best.x, best.z, hashStr(r.id) + placed.length)), 'decor'), r.id);
    placed.push({ x: best.x + fw / 2, z: best.z + fd / 2 });
  }
  // The season's touch, one per room, drawn from the room's id like its things; placed after them, so it never moves them.
  if (touches.length > 0) {
    const piece = touches[hashStr(`${r.id}:season`) % touches.length], fw = pieceW(piece), best = spotFor(fw, 0.6, 2, true) ?? spotFor(fw, 0.6, 1, true);
    if (best !== undefined) piecePut(T, piece, best.x, best.z, 0.6, put, r.id);
  }
}

/** Desks of the Hot desks: `pairs` pairs of desks back to back (the north one facing us, the south one with its
 *  back turned in front of its screen), `cols` pairs per row, in pods of two columns. Pair `p` is row `p / cols`, column `p % cols`;
 *  its desks are seats `2p` (north) and `2p + 1` (south). A new row adds 4.4 units; a change of `cols` moves the seats. */
function furnishOffice(T: any, r: PlanRoom, top: number, cols: number, rowsN: number, pairs: number, put: Put, hsh: number): void {
  const gw = cols % 2 === 0 ? (5 * cols) / 2 - 1 : (5 * (cols - 1)) / 2 + 2, gx = r.x + (r.w - gw) / 2;
  for (let k = 0; k < rowsN; k++) for (let c = 0; c < cols; c++) {
    const p = k * cols + c, x = Math.round((gx + Math.floor(c / 2) * 5 + (c % 2) * 2) * 2) / 2, y = top + 1.15 + k * 4.4;
    if (p >= pairs) continue;
    const north = 2 * p, south = 2 * p + 1;
    const nocc: Occupant = { cur: 'off', ph: (hsh + north * 3) % 17, ux: x + 1, uy: y - 0.15, look: [0, 0, 'short', 0, 0, 0, 0] };
    const socc: Occupant = { cur: 'off', ph: (hsh + south * 3) % 17, ux: x + 1, uy: y + 2.45, look: [0, 0, 'short', 0, 0, 0, 0] };
    put(still(N.chair(T, x + 1, y - 0.45, true, undefined)), r.id);
    put(N.desk(T, x, y, 2, { kind: 'laptopBack', occ: nocc, lamp: p === 0 && hsh % 3 === 0 ? 'L' : 0, mug: p === 1 && hsh % 2 ? 'R' : 0 }), r.id);
    r.seats.push({ room: r.id, index: north, x: x + 1, z: y - 0.15, face: 'S', approach: { x: x + 1, z: y - 0.85 }, occ: nocc });
    put(N.desk(T, x, y + 1, 2, { kind: 'monitor', occ: socc, paper: p === 2 && hsh % 2 === 0 }), r.id);
    put(still(N.chair(T, x + 1, y + 2.55, false, undefined)), r.id);
    r.seats.push({ room: r.id, index: south, x: x + 1, z: y + 2.45, face: 'N', approach: { x: x + 1, z: y + 3.15 }, occ: socc });
  }
  // Plants in the corners and, in the space left free on one side of the desks, a bookshelf.
  const spare = (r.w - gw) / 2 - 0.5;
  put(still(N.plant(T, r.x + 0.55, top + 0.05, hsh % 2 ? 'tall' : 'snake', hsh % 97)), r.id);
  if (r.w >= RIGHT_PLANT_W) put(still(N.plant(T, r.x + r.w - 1.4, top + 0.05, hsh % 3 ? 'bush' : 'tall', (hsh >>> 3) % 97)), r.id);
  if (spare < 2.2) return;
  const sw = Math.min(2.6, spare - 0.4), sideX = hsh % 2 ? r.x + 0.8 : r.x + r.w - 0.5 - sw - 0.3;
  put(still(N.shelf(T, sideX, top + 2.0, sw, 1.8, hsh % 50)), r.id);
}


/** The sessions' meeting room (decision 0015): a 4 u table, two armchairs per side, each one a seat
 *  (north left, north right, south left, south right). */
function furnishMeeting(T: any, r: PlanRoom, top: number, put: Put, hsh: number): void {
  const tw = 4, tx = r.x + (r.w - tw) / 2, tz = top + Math.min(2.2, (r.d - 2.5) / 2);
  const xs: number[] = [];
  for (let x = tx + 0.8; x < tx + tw - 0.3; x += 1.6) xs.push(x);
  const sit = (index: number, x: number, z: number, face: 'N' | 'S', approachZ: number): void => {
    r.seats.push({ room: r.id, index, x, z, face, approach: { x, z: approachZ }, occ: { cur: 'off', ph: (hsh + index * 3) % 17, ux: x, uy: z, look: [0, 0, 'short', 0, 0, 0, 0] } });
  };
  xs.forEach((x, i) => { put(still(N.chair(T, x, tz - 0.3, true, T.fabric2)), r.id); sit(i, x, tz, 'S', tz - 0.7); });
  put(still({ key: tz + 1.6, fp: [tx, tz, tw, 1.6, 0.75], draw(c: Ctx) { const b = N.tableTop(c, T, tx, tz, tw, 1.6, 0.75); N.R(c, b.x + 2, b.y + 4, b.w - 4, 1, N.mix(T.wood[0], T.wood[1], 0.5)); N.R(c, b.x + 10, b.y + 6, 12, 6, T.paper); N.mugPx(c, T, b.x + b.w - 14, b.y + 8); } }), r.id);
  xs.forEach((x, i) => { put(still(N.chair(T, x, tz + 2.05, false, T.fabric2)), r.id); sit(xs.length + i, x, tz + 1.95, 'N', tz + 2.65); });
  put(still(N.plant(T, r.x + 0.55, top + 0.05, hsh % 2 ? 'tall' : 'bush', hsh % 89)), r.id);
}

/** Break room (#137). Along the back wall: the fridge, the kitchen counter (coffee machine with steam, jars, a fruit bowl), the TV on its
 *  console and the season's centrepiece in a back corner. Before them, the lounge corner on its rug: a couch between two armchairs, turned
 *  to the TV, and a floor lamp. Below, rows of café tables (`cafeRow`) with two or four chairs, one more row every `CAFE_ROW` units as the
 *  layout deepens the room. Every chair and lounge seat is a spot, walked to from the free cell before it (`approach`); three standing
 *  places at the counter take the overflow. The two chairs across a table are `mate`s, for a chat. */
function furnishBreak(T: any, r: PlanRoom, top: number, put: Put, spots: Spot[], zones: PixelPlan['zones'], hsh: number, centrepieces: readonly Piece[]): void {
  const right = r.x + r.w, back = top + 0.1, aisle = r.z + 2.25, plate = r.plaque;
  const hides = (x0: number, x1: number): boolean => plate !== null && N.sx(x1) + 2 > plate.x && N.sx(x0) - 2 < plate.x + plate.w;
  const spot = (id: string, kind: Spot['kind'], x: number, z: number, face: Spot['face'], pose: Spot['pose'], act: string, approach?: Spot['approach']): Spot => {
    const s: Spot = { id: `${r.id}:${id}`, kind, x, z, face, pose, act, taken: null, approach };
    spots.push(s);
    return s;
  };
  // Kitchen: the fridge in the corner, then the counter. Only its steam moves (frozen with reduced motion); its jars stand left of the plate.
  put(tag(still(N.fridge(T, r.x + 0.6, back)), 'fridge'), r.id);
  const cx = r.x + 1.7;
  put({ key: back + 1, fp: [cx, back, 4, 1, 1], kind: 'coffee', moves: true, draw(c, t) {
    const b = N.box(c, T, cx, back, 4, 1, 1, T.stone[0], T.wains[0]); N.R(c, b.x, b.y + b.td, b.w, 1, T.brass[0]);
    for (let x = b.x + 3; x < b.x + b.w - 4; x += 16) N.R(c, x, b.y + b.td + 3, 12, 6, T.wains[1]);
    const ex = b.x + 4; N.R(c, ex, b.y - 6, 12, 10, T.steel[0]); N.R(c, ex, b.y - 6, 12, 2, T.brass[0]); N.R(c, ex + 2, b.y - 2, 3, 2, T.ink); N.R(c, ex + 7, b.y - 2, 3, 2, T.ink); N.mugPx(c, T, ex + 3, b.y + 1);
    const f = Math.floor(t * 8); c.globalAlpha = 0.6; N.P(c, ex + 4, b.y - 8 - (f % 3), T.cream); N.P(c, ex + 6, b.y - 10 - ((f + 1) % 3), T.cream); c.globalAlpha = 1;
    for (let i = 0; i < 3; i++) { N.R(c, b.x + 20 + i * 5, b.y - 4, 4, 6, i === 1 ? T.brass[0] : T.cream); N.R(c, b.x + 20 + i * 5, b.y - 5, 4, 1, T.wood[2]); }
    // The fruit bowl, low enough to pass under the plate.
    const fx = b.x + b.w - 14; N.R(c, fx, b.y + 2, 9, 2, T.wood[2]); N.R(c, fx + 1, b.y + 4, 7, 1, T.wood[3]);
    N.R(c, fx + 1, b.y, 3, 2, T.shirts[0]); N.R(c, fx + 4, b.y - 1, 3, 3, T.brass[3]); N.R(c, fx + 6, b.y + 1, 2, 1, T.plant[1]);
  } }, r.id);
  for (let i = 0; i < 3; i++) spot(`coffee:${i}`, 'coffee', cx + 0.6 + i * 1.4, aisle, 'N', 'stand', 'mug');
  // The TV against the back wall, a shorter screen where it would reach the plate; only its picture moves, and not with reduced motion.
  const tvX = right - 4.3;
  const [stand, screen] = N.tv(T, tvX, back, 2, hides(tvX, tvX + 2));
  put(tag(still(stand), 'tv'), r.id);
  put(tag(Object.assign(screen, { moves: true }), 'tv-screen'), r.id, false);
  // The season's centrepiece in the corner past the TV, else between the counter and the TV clear of the plate; a smaller one when the
  // larger does not fit.
  for (const piece of centrepieces) {
    const fw = pieceW(piece);
    let x = Math.floor((right - 0.6 - fw) * 2) / 2;
    if (x < tvX + 2.1 || hides(x, x + fw)) {
      x = Math.floor((tvX - 0.1 - fw) * 2) / 2;
      while (x >= cx + 4.4 && hides(x, x + fw)) x -= 0.5;
      if (x < cx + 4.4) continue;
    }
    piecePut(T, piece, x, back, 0.8, put, r.id);
    break;
  }
  // Lounge corner: an armchair, the couch and an armchair facing the TV, on a rug, a lamp at its side. One reads on the couch.
  const lz = r.z + 3;
  zones.push([right - 6, r.z + 1.5, 5.4, 2.9, 'rug']);
  put(still(floorLamp(T, right - 6.5, r.z + 3.3)), r.id);
  let n = 0;
  for (const [x, w, armW, kind, seats] of [[right - 5.8, 1, 0.2, 'armchair', [0.5]], [right - 4.6, 2.6, 0.25, 'sofa', [0.6, 1.3, 2]], [right - 1.8, 1, 0.2, 'armchair', [0.5]]] as const) {
    for (const o of N.couch(T, x, lz, w, T.fabric, armW)) put(still(tag(o, kind)), r.id);
    for (const dx of seats) { spot(`sofa:${n}`, 'sofa', x + dx, lz + 0.35, 'N', 'sofa', n === 2 ? 'read' : 'mug', { x: x + dx, z: aisle }); n++; }
  }
  // Café tables, row after row: a chair on each side of each place, the north one facing us. Each sitter has a mug or a book.
  const row = cafeRow(r.w), used = row.reduce((s, w) => s + w + 1, -1), x0 = r.x + (r.w - used) / 2, rowsN = cafeRows(r.d);
  zones.push([x0 - 0.6, r.z + BREAK_TOP - 1, used + 1.2, rowsN * CAFE_ROW, 'mingle']);
  n = 0;
  for (let k = 0; k < rowsN; k++) {
    const tz = r.z + BREAK_TOP + k * CAFE_ROW;
    let tx = x0;
    row.forEach((tw, i) => {
      const at = tx, xs = tw === 2 ? [at + 0.5, at + 1.5] : [at + 0.5], vase = (hsh + k + i) % 3 === 0;
      for (const x of xs) put(still(N.chair(T, x, tz - 0.3, true, T.fabric2)), r.id);
      put(tag(still({ key: tz + 1, fp: [at, tz, tw, 1, 0.75], draw(c: Ctx) {
        const b = N.tableTop(c, T, at, tz, tw, 1, 0.75), m = b.x + Math.round(b.w / 2);
        if (vase) { N.R(c, m - 1, b.y + 3, 3, 3, T.glass); N.P(c, m, b.y + 1, T.plant[1]); N.P(c, m - 1, b.y + 2, T.plant[0]); N.P(c, m + 1, b.y + 2, T.shirts[0]); }
        else N.mugPx(c, T, m - 1, b.y + 4);
      } }), 'cafe-table'), r.id);
      for (const x of xs) put(still(N.chair(T, x, tz + 1.45, false, T.fabric2)), r.id);
      for (const x of xs) {
        const north = spot(`cafe:${n}`, 'cafe', x, tz, 'S', 'sit', (hsh + n) % 2 ? 'read' : 'mug', { x, z: tz - 0.7 });
        const south = spot(`cafe:${n + 1}`, 'cafe', x, tz + 1.35, 'N', 'sit', (hsh + n) % 2 ? 'mug' : 'read', { x, z: tz + 2.05 });
        north.mate = south.id; south.mate = north.id; n += 2;
      }
      tx += tw + 1;
    });
  }
  if (x0 - r.x >= 1.5) put(still(N.plant(T, r.x + 0.4, r.z + r.d - 1.3, 'tall', 9)), r.id);
}

/** Floor of the level: materials per zone, sun patches and cast shadows (after the mockup's bakeFloor), contact shadow
 *  at the foot of the partitions, door thresholds, side walls. */
export function bakePlan(c: CanvasRenderingContext2D, T: any, plan: PixelPlan, LM: any): void {
  const W = plan.fw, Hh = plan.fh, floorBot = N.FY + plan.depth * N.D;
  N.R(c, 0, 0, W, Hh, T.ink);
  N.drawBaie(c, T, { snow: plan.season.snow });
  drawWindowDecor(c, T, plan.season, N.mullions(), plan.sillFrom);
  const patch = new Uint8Array(W * Hh), shadow = new Uint8Array(W * Hh), contact = new Uint8Array(W * Hh), zone = new Int16Array(W * Hh).fill(-1);
  const onFloor = (x: number, y: number): boolean => x >= 0 && x < W && y >= N.FY && y < floorBot;
  for (const q of LM.q) {
    const xs = q.map((p: number[]) => p[0]), ys = q.map((p: number[]) => p[1]);
    for (let y = Math.max(N.FY, Math.floor(Math.min(...ys))); y < Math.min(floorBot, Math.ceil(Math.max(...ys))); y++)
      for (let x = Math.max(N.WX0, Math.floor(Math.min(...xs))); x < Math.min(N.WX1, Math.ceil(Math.max(...xs))); x++)
        if (N.inQuad(q, x + 0.5, y + 0.5)) { const u = LM.along(x, y), v = u < LM.len - LM.fade ? 1 : Math.max(0, (LM.len - u) / LM.fade); if (v > N.bay(x, y)) patch[y * W + x] = 1; }
  }
  const [vx, vy] = T.shadowVec;
  for (const o of plan.objects) {
    if (!o.fp || !o.solid || o.airy) continue; const [ux, uz, w, d, h] = o.fp;
    const fx = N.sx(ux), fy = N.sy(uz), fwp = w * N.U, fd = d * N.D;
    for (let y = Math.floor(fy - 1); y < fy + fd + 2; y++) for (let x = Math.floor(fx - 1); x < fx + fwp + 1; x++) if (onFloor(x, y)) contact[y * W + x] = 1;
    if (h > 0) { const n = Math.ceil(h * Math.max(Math.abs(vx), Math.abs(vy))); for (let i = 0; i <= n; i++) { const k = (i / n) * h, ox = k * vx, oy = k * vy; for (let y = Math.floor(fy + oy); y < fy + fd + oy; y++) for (let x = Math.floor(fx + ox); x < fx + fwp + ox; x++) if (onFloor(x, y)) shadow[y * W + x] = 1; } }
  }
  // Foot of the partitions: a contact shadow on both sides, which draws each room's outline on the floor.
  for (const [ax, az, bx, bz] of plan.walls) {
    if (az === bz) { for (let y = N.sy(az); y < N.sy(az) + 3; y++) for (let x = N.sx(ax); x < N.sx(bx); x++) if (onFloor(x, y)) contact[y * W + x] = 1; }
    else { const X = N.sx(ax); for (let y = N.sy(az); y < N.sy(bz); y++) for (const x of [X - 4, X - 3, X + 2, X + 3]) if (onFloor(x, y)) contact[y * W + x] = 1; }
  }
  for (let x = N.WX0; x < N.WX1; x++) for (let y = N.FY; y < N.FY + 3; y++) contact[y * W + x] = 1;
  const Z = plan.zones;
  Z.forEach((z, k) => { const zx0 = Math.max(N.WX0, N.sx(z[0])), zx1 = Math.min(N.WX1, N.sx(z[0] + z[2])), zy0 = Math.max(N.FY, N.sy(z[1])), zy1 = Math.min(floorBot, N.sy(z[1] + z[3])); for (let y = zy0; y < zy1; y++) zone.fill(k, y * W + zx0, y * W + zx1); });
  const rects = Z.map((z) => [N.sx(z[0]), N.sy(z[1]), Math.round(z[2] * N.U), Math.round(z[3] * N.D)]);
  N.pix(c, N.WX0, N.FY, N.WX1 - N.WX0, floorBot - N.FY, (x: number, y: number) => {
    const i = y * W + x, k = zone[i], key = k >= 0 ? Z[k][4] : 'circ', lit = patch[i] === 1 && shadow[i] === 0;
    // The background is circulation (hall, corridors, aisles): `circ`. The open spaces and the rooms have their own material.
    let col: string = N.mat(T, key, x, y, lit, rects[k]);
    if (contact[i]) col = N.mix(col, T.shadow, 0.3);
    else if (patch[i] && shadow[i]) col = N.mix(col, T.shadow, 0.08);
    return col;
  });
  // Door thresholds: steel bar and brass trim, in the facade opening.
  const threshold = (d: Door): void => {
    if (d.side !== 'S') {
      const x = N.sx(d.x0), y = N.sy(d.z0), h = N.sy(d.z1) - y;
      N.R(c, x - 1, y, 2, h, T.steel[1]); N.R(c, x - 1, y, 1, h, T.brass[0]);
    } else {
      const xa = N.sx(d.x0), w = N.sx(d.x1) - xa, y = N.sy(d.z);
      N.R(c, xa, y - 1, w, 2, T.steel[1]); N.R(c, xa, y - 1, w, 1, T.brass[0]);
    }
  };
  for (const r of plan.rooms.values()) { threshold(r.door); for (const c of r.cabins) threshold(c.door); }
  N.sideWall(c, T, 0, T.sun === 'L' ? plan.sideWins : []);
  N.sideWall(c, T, N.WX1, T.sun === 'R' ? plan.sideWins : []);
  // Edge of the slab: brass, then brick, across the full width.
  N.R(c, N.WX0, floorBot, N.WX1 - N.WX0, 1, T.brass[2]); N.R(c, N.WX0, floorBot + 1, N.WX1 - N.WX0, 1, T.brass[0]);
  N.pix(c, N.WX0, floorBot + 2, N.WX1 - N.WX0, Hh - floorBot - 2, (x: number, y: number) => { const row = Math.floor((y - floorBot - 2) / 3), off = (row % 2) * 4; if ((y - floorBot - 2) % 3 === 2 || (x + off) % 8 === 0) return T.brick[3]; return N.hash(Math.floor((x + off) / 8), row, 21) < 0.15 ? T.brick[1] : N.mix(T.brick[0], T.shadow, 0.25); });
}
