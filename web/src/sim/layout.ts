// Layout of a floor (#48, decision 0033). The rooms form one block inside a ring of circulation: on the west side a narrow spine with
// the elevator at its top left, on the east side a corridor of the same width, a walkway along the bay window at the top and the
// corridor in front of the last row's doors at the bottom. Inside the block the rooms stand in rows (project boxes, meeting room, open
// spaces, break room), with a corridor between neighbours and an aisle in front of each row's doors. The ring, corridors and aisles
// connect every door to the elevator; every room keeps its own four walls.
// Project rooms hold small manager offices on their perimeter and continuous double-sided assistant benches; other rooms keep their furniture. Each room is sized by
// what it holds (cabins and desks for a box, spots for the break room), so it grows and shrinks with its agents, towards a square on
// screen: a new office or row of desks goes below once the room would be wider than tall (the conversation takes the right of the
// window, the office keeps its height). The rooms
// use persisted order to break packing ties. Rooms may be regrouped to fill every row, widening by at most 3 units or 25% without adding
// empty desks. Depth stays content-sized; the next row starts after the deepest room and its door aisle. Pure: tested by layout.test.ts.

export interface RoomSpec {
  id: string; row: number; order: number; seats: number; kind: string;
  /** Project conversations, including those on break: each keeps a private office. `seats` counts open-plan assistant desks. */
  managers?: readonly string[];
  /** One owner ID per visible running assistant, used to place benches near the offices that need them. */
  assistantOwners?: readonly string[];
}
/** A door in a south wall (x0 to x1, at z), or in a west or east wall (z0 to z1, at x0 = x1; z: its middle). */
export type Door = { side: 'S'; x0: number; x1: number; z: number }
  | { side: 'W' | 'E'; x0: number; x1: number; z: number; z0: number; z1: number };
/** A manager's office; its door is in the south wall on the back row, the west wall on the right wall, the east wall on the left. */
interface PlacedCabin { owner: string; x: number; z: number; w: number; d: number; door: Door }
interface PlacedBench { x: number; z: number; pairs: number }
/** A placed room. Project benches contain up to four opposing desk pairs per row; special rooms keep their desk grids. */
interface Placed {
  id: string; x: number; z: number; w: number; d: number; row: number; cols: number; rows: number; pairs: number;
  cabins: PlacedCabin[]; benches: PlacedBench[];
  /** Back edge of the open-plan bench area, after the back offices and their access aisle. */
  officeZ: number;
}
export interface FloorLayout {
  rooms: Map<string, Placed>;
  /** Right edge of the floor (units), from x = 0: the rooms, then the east corridor. The floor starts at x = -LOBBY_W. */
  width: number;
  /** Depth of the floor (units): the walkway, the rows and their aisles, the last one being the corridor at the bottom. */
  depth: number;
  rowZ: number[]; rowDepth: number[];
  /** Elevator lobby and spine: the west column, as deep as the floor; the elevator is at its top. */
  lobby: { x0: number; x1: number; z0: number; z1: number };
}

/** Clear space between neighbouring rooms and in front of each row's doors; the last aisle is the bottom corridor.
 *  Two units give side passages 32 internal pixels of oak floor without widening the plan as much as the 3-unit ring sides. */
export const CORRIDOR = 2;
/** Width of the two sides of the ring: the spine on the west side (the elevator lobby at its top) and the corridor on the east side. */
export const LOBBY_W = 3;
/** Depth of the walkway between the bay window and the first row: the top of the ring. */
export const WALKWAY = 3;
const MIN_W = 8;
/** Desk columns per row of desks, at most. */
const MAX_COLS = 8;
/** Break room (#137): the back strip (counter, lounge, TV) is BREAK_TOP deep, then rows of café tables CAFE_ROW deep each. */
export const BREAK_TOP = 5.5;
export const CAFE_ROW = 3.5;
const BREAK_MIN_W = 13;
/** Lounge seats (couch and armchairs) and standing spots at the counter, at any width. */
export const BREAK_FIXED_SPOTS = 8;

/** Depth of a box with `rows` rows of desk pairs: 6 for one (the old 4-desk room), 4.4 more for each other. */
const boxDepth = (rows: number): number => (rows <= 1 ? 6 : Math.ceil(6 + 4.4 * (rows - 1)));
/** Width taken by `cols` desk columns: pods of two columns (4 units) a unit apart, half a unit of margin on each side. */
const gridWidth = (cols: number): number => Math.max(MIN_W, Math.ceil((cols % 2 === 0 ? (5 * cols) / 2 - 1 : (5 * (cols - 1)) / 2 + 2) + 1));

/** Café table widths of a row at room width `w`: 2 and 1 units alternately, a unit apart, a unit of margin on each side. */
export function cafeRow(w: number): number[] {
  const out: number[] = [];
  for (let used = 0; ;) {
    const tw = out.length % 2 === 0 ? 2 : 1, next = used + (out.length > 0 ? 1 : 0) + tw;
    if (next > w - 2) return out;
    out.push(tw); used = next;
  }
}
/** Rows of café tables a break room `d` deep holds. */
export const cafeRows = (d: number): number => Math.max(1, Math.floor((d - BREAK_TOP) / CAFE_ROW + 1e-6));
/** Places a break room `w` × `d` offers: the lounge and the counter, then a chair on each side of every unit of café table. */
export const breakSpots = (w: number, d: number): number => BREAK_FIXED_SPOTS + cafeRows(d) * 2 * cafeRow(w).reduce((a, b) => a + b, 0);

const CABIN_W = 3.5, CABIN_D = 3.5, CABIN_GAP = 0.5, CABIN_BACK = 1, CABIN_STEP = CABIN_W + CABIN_GAP;
/** Offices along a side wall share their partitions: one glass wall between two of them, not a double band. */
const SIDE_STEP = CABIN_D;
/** A bench row: its north chairs and approach, the back-to-back desks, its south chairs and approach. */
const BENCH_ROW = 5;
/** The back offices and the aisle their doors open onto: the side offices and the open space start below. */
const OFFICE_TOP = CABIN_BACK + CABIN_D + CORRIDOR;
/** From a side wall to the open space: a gap, a side office and the aisle its door opens onto. */
const SIDE_W = 1 + CABIN_W + CORRIDOR;
/** How far a room of `w` by `d` units is from a square on screen (in pixels: 16 a unit across, 12 deep), the shape a room grows towards. */
const offSquare = (w: number, d: number): number => Math.abs(Math.log((16 * w) / (12 * d)));

/** How many offices line each wall: the back first, then the right wall and the left wall, their doors facing the open space. */
interface Walls { back: number; left: number; right: number }
interface Size { w: number; d: number; cols: number; rows: number; pairs: number }

/** The room `shape` gives for `rows` rows of desks, then for one more row while that makes it narrower and closer to a square on
 *  screen (never more rows than `pairs`). */
function squarest(rows: number, pairs: number, shape: (rows: number) => Size): Size {
  let s = shape(rows);
  while (s.rows < pairs) {
    const next = shape(s.rows + 1);
    if (!(next.w < s.w && offSquare(next.w, next.d) < offSquare(s.w, s.d))) break;
    s = next;
  }
  return s;
}

/** A project room: its offices around the open space, the benches (four computers a side at most) in it, in as few rows as that
 *  allows, then one more row while that makes the room narrower and closer to a square on screen. */
function projectSize(o: Walls, pairs: number): Size {
  const back = o.back === 0 ? 0 : o.back * CABIN_STEP - CABIN_GAP + 2;
  const sides = (o.left > 0 ? SIDE_W : 1) + (o.right > 0 ? SIDE_W : 1);
  const column = Math.max(o.left, o.right) * SIDE_STEP;
  const top = o.back > 0 ? OFFICE_TOP : CABIN_BACK;
  const shape = (rows: number): Size => {
    const cols = rows === 0 ? 0 : Math.ceil(pairs / rows);
    // Between two columns of side offices there is at least a passage, even with no bench; one column opens onto its own aisle.
    const open = cols > 0 ? 2 * cols : o.left > 0 && o.right > 0 ? CORRIDOR : 0;
    return { w: Math.ceil(Math.max(6, back, sides + open)), d: Math.max(6, top + Math.max(rows * BENCH_ROW, column > 0 ? column + 1.5 : 0)), cols, rows, pairs };
  };
  return squarest(Math.ceil(pairs / 4), pairs, shape);
}

/** The offices of `n` managers, grown one at a time: the first lines the back wall, each next one the wall that keeps the room
 *  closest to a square on screen (the right wall, below the back aisle, on a near tie, then the back, then the left). So the
 *  offices of `n` are those of `n - 1` and one more: an office never changes wall when another arrives. Depends on the managers
 *  only, so an assistant starting or finishing never sends an office to another wall either. */
const grown: Walls[] = [{ back: 0, left: 0, right: 0 }];
/** The wall each office went to, in order of arrival: `added[k]` is the wall of the manager of rank `k`, once `walls(k + 1)` ran. */
const added: (keyof Walls)[] = [];
function walls(n: number): Walls {
  for (let k = grown.length; k <= n; k++) {
    const o = grown[k - 1];
    const sides: (keyof Walls)[] = k === 1 ? ['back'] : ['right', 'back', 'left'];
    let best = sides[0], cost = Infinity;
    for (const side of sides) {
      const s = projectSize({ ...o, [side]: o[side] + 1 }, 0), c = offSquare(s.w, s.d);
      if (c < cost - 0.02) { best = side; cost = c; }
    }
    grown.push({ ...o, [best]: o[best] + 1 });
    added.push(best);
  }
  return grown[n];
}

/** Offices and benches of a project room placed at (x, z), `w` wide (its width after the row's adjustment). */
function arrange(spec: RoomSpec, x: number, z: number, w: number, s: Size): Pick<Placed, 'cabins' | 'benches' | 'officeZ'> {
  const managers = spec.managers ?? [], o = walls(managers.length), cabins: PlacedCabin[] = [];
  // A 1.5 u door: in the middle of a back office's front, at the open space's side of a side office.
  const cabin = (owner: string, cx: number, cz: number, side: Door['side']): void => {
    const door: Door = side === 'S' ? { side, x0: cx + 1, x1: cx + 2.5, z: cz + CABIN_D }
      : { side, x0: side === 'W' ? cx : cx + CABIN_W, x1: side === 'W' ? cx : cx + CABIN_W, z: cz + CABIN_D / 2, z0: cz + 1, z1: cz + 2.5 };
    cabins.push({ owner, x: cx, z: cz, w: CABIN_W, d: CABIN_D, door });
  };
  // The back row is centred on the back wall; the side columns stand against the side walls, below the back aisle.
  const bx = x + Math.floor(w - (o.back * CABIN_STEP - CABIN_GAP)) / 2, top = z + (o.back > 0 ? OFFICE_TOP : CABIN_BACK);
  // Each manager takes the office its arrival added (`walls`), in that wall's order: the others keep their wall when one comes.
  const on: Record<keyof Walls, string[]> = { back: [], right: [], left: [] };
  managers.forEach((id, k) => on[added[k]].push(id));
  for (let c = 0; c < o.back; c++) cabin(on.back[c], bx + c * CABIN_STEP, z + CABIN_BACK, 'S');
  for (let c = 0; c < o.right; c++) cabin(on.right[c], x + w - 1 - CABIN_W, top + c * SIDE_STEP, 'W');
  for (let c = 0; c < o.left; c++) cabin(on.left[c], x + 1, top + c * SIDE_STEP, 'E');
  const benches: PlacedBench[] = [];
  if (s.pairs > 0) {
    // Under the offices, at the median door of the managers whose assistants sit there, within the open space.
    const lo = x + (o.left > 0 ? SIDE_W : 1), hi = x + w - (o.right > 0 ? SIDE_W : 1);
    const doors = (spec.assistantOwners ?? []).map((id) => cabins.find((c) => c.owner === id)).filter((c) => c !== undefined)
      .map((c) => (c.door.x0 + c.door.x1) / 2).sort((a, b) => a - b);
    const centre = doors.length > 0 ? doors[Math.floor(doors.length / 2)] : (lo + hi) / 2;
    for (let row = 0, left = s.pairs; row < s.rows; row++) {
      const count = Math.min(s.cols, left), bw = count * 2;
      benches.push({ x: Math.round(Math.max(lo, Math.min(hi - bw, centre - bw / 2)) * 2) / 2, z: top + 1 + row * BENCH_ROW, pairs: count });
      left -= count;
    }
  }
  return { cabins, benches, officeZ: top };
}

/** Project benches contain only the needed opposing seat pairs; special rooms keep their original furniture. */
export function sizeFor(seats: number, kind: string, managers = 0): Size {
  if (kind === 'break') {
    // One more row of café tables at a time; the room widens once it is deeper than wide on screen.
    for (let rows = 1; ; rows++) {
      const d = Math.ceil(BREAK_TOP + rows * CAFE_ROW), w = Math.min(30, Math.max(BREAK_MIN_W, Math.ceil(d * 0.75)));
      if (breakSpots(w, d) >= seats) return { w, d, cols: 0, rows: 0, pairs: 0 };
    }
  }
  if (kind === 'meeting') return { w: 10, d: 6, cols: 0, rows: 0, pairs: 0 };
  if (kind !== 'project') {
    // As few rows as eight pairs a row allow, then one more while that makes the room narrower and closer to a square on screen.
    const pairs = Math.max(2, Math.ceil(seats / 2));
    return squarest(Math.ceil(pairs / MAX_COLS), pairs, (rows) => { const cols = Math.ceil(pairs / rows); return { w: gridWidth(cols), d: boxDepth(rows), cols, rows, pairs }; });
  }
  return projectSize(walls(managers), Math.ceil(Math.max(0, seats) / 2));
}

interface Packed { rooms: Map<string, Placed>; width: number; depth: number; rowZ: number[]; rowDepth: number[] }

/** Room widths may absorb a small remainder, never an orphan row's whole missing half. */
const widthAllowance = (w: number): number => Math.max(3, Math.floor(w / 4));

/** The rooms to pack: each one's size and persisted rank, and the order shelves take them in. Depends on the rooms only, never on
 *  the row width tried, so `bestPack` builds it once per order. */
interface Shelving { nominal: Map<string, Size>; order: Map<string, number>; sorted: readonly RoomSpec[] }

/** Best-fit shelves, large rooms first. Every shelf reaches the same right edge with bounded width adjustments. `place`: also lay
 *  out the offices and benches inside the project rooms (only the plan kept needs them). */
function pack({ nominal, order, sorted }: Shelving, W: number, place: boolean): Packed | null {
  const rows: { specs: RoomSpec[]; w: number; d: number }[] = [];
  for (const spec of sorted) {
    const s = nominal.get(spec.id) as Size;
    let best = -1, cost = Infinity;
    rows.forEach((r, i) => {
      const remaining = W - r.w - CORRIDOR - s.w;
      if (remaining < 0) return;
      const gap = Math.abs(r.d - s.d);
      const score = remaining + gap * 0.5;
      if (score < cost) { best = i; cost = score; }
    });
    if (best < 0) rows.push({ specs: [spec], w: s.w, d: s.d });
    else { const r = rows[best]; r.specs.push(spec); r.w += CORRIDOR + s.w; r.d = Math.max(r.d, s.d); }
  }
  const right = Math.max(...rows.map((r) => r.w));
  // Reject underfilled rows instead of turning them into broad empty circulation or enormous rooms.
  if (rows.some((r) => right - r.w > r.specs.reduce((sum, q) => sum + widthAllowance((nominal.get(q.id) as Size).w), 0))) return null;
  rows.forEach((r) => r.specs.sort((a, b) => (order.get(a.id) as number) - (order.get(b.id) as number)));
  rows.sort((a, b) => (order.get(a.specs[0].id) as number) - (order.get(b.specs[0].id) as number));
  const placed = new Map<string, Placed>();
  const rowZ: number[] = [], rowDepth: number[] = [];
  let z = WALKWAY;
  rows.forEach((row, k) => {
    const widths = row.specs.map((r) => (nominal.get(r.id) as Size).w);
    let extra = right - row.w;
    for (let i = 0; extra > 0; i = (i + 1) % widths.length) {
      const base = (nominal.get(row.specs[i].id) as Size).w;
      if (widths[i] < base + widthAllowance(base)) { widths[i]++; extra--; }
    }
    let x = 0;
    row.specs.forEach((spec, i) => {
      const s = nominal.get(spec.id) as Size, w = widths[i];
      const inside = place && spec.kind === 'project' ? arrange(spec, x, z, w, s) : { cabins: [], benches: [], officeZ: z };
      placed.set(spec.id, { id: spec.id, x, z, ...s, w, row: k, ...inside });
      x += w + CORRIDOR;
    });
    rowZ.push(z); rowDepth.push(row.d);
    z += row.d + CORRIDOR;
  });
  return { rooms: placed, width: right + LOBBY_W, depth: z, rowZ, rowDepth };
}

/** Share (0..1) of the window covered by a floor of `fw` × `fh` internal pixels at the largest whole-device-pixel scale that fits. */
export function coverage(fw: number, fh: number, view: { width: number; height: number; dpr: number }): number {
  const kd = fitScale(fw, fh, view.width, view.height, view.dpr);
  return Math.min(1, (fw * kd * fh * kd) / (view.width * view.height));
}

/** Largest scale (CSS pixels per internal pixel, a whole number of device pixels) at which `fw` × `fh` fits a `width` × `height` window. */
export function fitScale(fw: number, fh: number, width: number, height: number, dpr: number): number {
  return Math.max(1, Math.floor(Math.min(width / fw, height / fh) * dpr + 1e-6)) / dpr;
}

const planPx = (width: number, depth: number): { fw: number; fh: number } => ({ fw: 80 + width * 16, fh: 104 + depth * 12 });

/** Choose filled floor rows for the window; only bounded width adjustments may exceed the office-and-bench content size. */
export function layoutFloor(rooms: readonly RoomSpec[], aspect = 1.6, view?: { width: number; height: number; dpr: number }): FloorLayout {
  const list = [...rooms].sort((a, b) => a.row - b.row || a.order - b.order || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  const p: Packed = list.length === 0
    ? { rooms: new Map(), width: MIN_W + LOBBY_W, depth: WALKWAY + 6 + CORRIDOR, rowZ: [WALKWAY], rowDepth: [6] }
    : bestPack(list, aspect, view);
  return { ...p, lobby: { x0: -LOBBY_W, x1: 0, z0: 0, z1: p.depth } };
}

/** Each room's nominal size. The break room is at least as wide and as deep as the largest other room (#137): the floor's living
 *  room, never a corner. */
export function roomSizes(list: readonly RoomSpec[]): Size[] {
  const sizes = list.map((r) => sizeFor(r.seats, r.kind, r.managers?.length));
  let big: Size | null = null;
  for (let i = 0; i < list.length; i++) if (list[i].kind !== 'break' && (big === null || sizes[i].w * sizes[i].d > big.w * big.d)) big = sizes[i];
  if (big === null) return sizes;
  const { w, d } = big;
  return sizes.map((s, i) => (list[i].kind === 'break' ? { ...s, w: Math.max(s.w, w), d: Math.max(s.d, d) } : s));
}

/** The candidate plan with the best score (see `layoutFloor`). */
function bestPack(list: readonly RoomSpec[], aspect: number, view?: { width: number; height: number; dpr: number }): Packed {
  const seen = new Set<string>();
  const sizes = roomSizes(list);
  const widest = Math.max(...sizes.map((s) => s.w));
  const total = sizes.reduce((a, s) => a + s.w, 0) + (list.length - 1) * CORRIDOR;
  const nominal = new Map(list.map((r, i) => [r.id, sizes[i]])), order = new Map(list.map((r, i) => [r.id, i]));
  // Deepest rooms first, or widest first; the persisted order breaks ties.
  const shelvings = [false, true].map((byWidth): Shelving => ({ nominal, order, sorted: list.map((spec, i) => ({ spec, s: sizes[i], i }))
    .sort((a, b) => (byWidth ? b.s.w - a.s.w || b.s.d - a.s.d : b.s.d - a.s.d || b.s.w - a.s.w) || a.i - b.i).map((e) => e.spec) }));
  // Every room on one shelf always fits: the plan kept when nothing scores better.
  let best = { W: total, shelving: shelvings[0] }, bestScore = Infinity;
  for (let W = widest; W <= total; W++) for (const shelving of shelvings) {
    const p = pack(shelving, W, false);
    if (p === null) continue;
    const cut = [...p.rooms.values()].map((r) => `${r.id}:${r.row}:${r.w}:${r.d}`).join();
    if (seen.has(cut)) continue;
    seen.add(cut);
    const { fw, fh } = planPx(p.width, p.depth);
    const area = [...p.rooms.values()].reduce((sum, r) => sum + r.w * r.d, 0);
    const waste = 1 - area / ((p.width - LOBBY_W) * (p.depth - WALKWAY));
    const scale = view === undefined ? 1 : fitScale(fw, fh, view.width, view.height, view.dpr);
    const overflow = view === undefined ? 0 : Math.max(0, fw * scale / view.width - 1) + Math.max(0, fh * scale / view.height - 1);
    // Compact filled rows come before covering more pixels of the window. Never reward a clipped floor.
    const score = (view === undefined ? Math.abs(Math.log(fw / fh / aspect)) : 1 - coverage(fw, fh, view))
      + waste + (overflow > 1e-6 ? 10 + overflow : 0) + 1e-7 * fw * fh;
    if (score < bestScore - 1e-9) { best = { W, shelving }; bestScore = score; }
  }
  // Only the plan kept gets its offices and benches laid out.
  return pack(best.shelving, best.W, true) as Packed;
}
