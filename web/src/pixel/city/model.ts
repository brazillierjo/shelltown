// The city in metres (map frame of geo.ts): its streets by system, seeded and built once; only the rasterisation depends on the
// picture's resolution.
import * as G from './geo.ts';
import type { Pt } from './geo.ts';
import { inside, bounds } from './raster.ts';
import { rng } from '../../art/pixel.ts';

/** Street systems. A street of a system is only laid where its own zone is (the old city keeps its own streets). */
export const SYS = { ANY: 0, GRID: 1, DOWN: 2, VILLAGE: 3, CORE: 4 } as const;
export interface Street { a: Pt; b: Pt; w: number; sys: number; kind: 'avenue' | 'street' | 'named' | 'shore' }

/** Which street system a map point belongs to (only meaningful on Manhattan). */
export function zoneOf(p: Pt): number {
  if (inside(G.FIDI_CORE, p.x, p.y)) return SYS.CORE;
  if (inside(G.VILLAGE, p.x, p.y)) return SYS.VILLAGE;
  const g = G.gridOf(p);
  return G.gridStreetAt(g.u + 24, g.n) ? SYS.GRID : SYS.DOWN;
}

/** Seeded positions from `from` to `to`, spaced between `min` and `max`. */
function spread(r: () => number, from: number, to: number, min: number, max: number): number[] {
  const out: number[] = [];
  for (let x = from; x <= to; x += min + r() * (max - min)) out.push(x);
  return out;
}
/** Seeded positions spreading out from fixed ones (the streets around our block). */
function outward(r: () => number, lo: number, hi: number, fixed: number[], gap: readonly [number, number]): number[] {
  const out = [...fixed].sort((a, b) => a - b);
  for (let x = out[0]; x > lo;) { x -= gap[0] + r() * (gap[1] - gap[0]); out.unshift(x); }
  for (let x = out[out.length - 1]; x < hi;) { x += gap[0] + r() * (gap[1] - gap[0]); out.push(x); }
  return out;
}

/** An old street system: long streets one way, short cross streets that change from one column to the next (T-junctions). */
interface OldSystem { cols: number[]; colW: number[]; rows: number[][]; rowW: number[][] }
function oldSystem(r: () => number, x0: number, x1: number, y0: number, y1: number, col: readonly [number, number], row: readonly [number, number], width: readonly [number, number], fixed?: { cols: number[]; rows: number[] }): OldSystem {
  const wOf = (v: number, keep: number[] | undefined): number => (keep?.includes(v) === true ? 14 : width[0] + Math.round(r() * (width[1] - width[0])));
  const cols = fixed === undefined ? spread(r, x0, x1, col[0], col[1]) : outward(r, x0, x1, fixed.cols, col);
  const colW = cols.map((x) => wOf(x, fixed?.cols));
  const rows: number[][] = [], rowW: number[][] = [];
  for (let k = 0; k + 1 < cols.length; k++) {
    const home = fixed !== undefined && fixed.cols.includes(cols[k]) && fixed.cols.includes(cols[k + 1]);
    const own = home ? outward(r, y0, y1, fixed.rows, row) : spread(r, y0 - r() * row[1], y1, row[0], row[1]);
    rows.push(own); rowW.push(own.map((y) => wOf(y, home ? fixed.rows : undefined)));
  }
  return { cols, colW, rows, rowW };
}

let cached: Street[] | null = null;
/** Every street of the map: the grid, the old systems below it, the named streets laid over all of them. */
export function cityStreets(): readonly Street[] {
  if (cached !== null) return cached;
  const streets: Street[] = [];
  const add = (a: Pt, b: Pt, w: number, sys: number, kind: Street['kind']): void => { streets.push({ a, b, w, sys, kind }); };
  // The grid: avenues and numbered streets.
  for (const av of G.AVENUES) add(G.gridPt(av.u, av.from - 0.6), G.gridPt(av.u, av.to + 0.6), av.wide ? 32 : 26, SYS.GRID, 'avenue');
  for (let n = 1; n <= 220; n++) add(G.gridPt(n < 8 ? 390 : n < 14 ? -320 : -2700, n), G.gridPt(2700, n), G.WIDE_STREETS.has(n) ? 30 : 18, SYS.GRID, 'street');
  const r = rng(1811);
  const lay = (s: OldSystem, sys: number, map: (x: number, y: number) => Pt, y0: number, y1: number): void => {
    s.cols.forEach((x, k) => add(map(x, y0), map(x, y1), s.colW[k], sys, 'avenue'));
    s.rows.forEach((ys, k) => ys.forEach((y, j) => add(map(s.cols[k] - 2, y), map(s.cols[k + 1] + 2, y), s.rowW[k][j], sys, 'street')));
  };
  const axis = (x: number, y: number): Pt => ({ x, y });
  const grid = (u: number, v: number): Pt => G.gridPt(u, 59 + v / G.STREET_PITCH);
  // Old streets below the grid, on the grid's angle: long ones uptown, short cross streets.
  const v0 = -120 * G.STREET_PITCH, v1 = -44 * G.STREET_PITCH;
  const down = oldSystem(r, -2700, 2700, v0, v1, [90, 170], [60, 130], [12, 18]);
  lay(down, SYS.DOWN, grid, v0, v1);
  // Greenwich Village and the old Financial District: square to the screen. Our block has 14 m streets on its four sides.
  const vb = bounds(G.VILLAGE), village = oldSystem(r, vb.x0, vb.x1, vb.y0, vb.y1, [60, 110], [45, 90], [11, 15]);
  lay(village, SYS.VILLAGE, axis, vb.y0, vb.y1);
  const cb = bounds(G.FIDI_CORE), hx = G.HOME.w / 2 + 15, hy = G.HOME.d / 2 + 15;
  const core = oldSystem(r, cb.x0 - 40, cb.x1 + 40, cb.y0 - 40, cb.y1 + 40, [55, 100], [42, 85], [10, 14], { cols: [-hx, hx], rows: [-hy, hy] });
  lay(core, SYS.CORE, axis, cb.y0 - 40, cb.y1 + 40);
  // Named streets, laid on every system of Manhattan.
  for (let i = 1; i < G.BROADWAY.length; i++) add(G.BROADWAY[i - 1], G.BROADWAY[i], 30, SYS.ANY, 'named');
  for (const s of G.OLD_STREETS) for (let i = 1; i < s.path.length; i++) add(s.path[i - 1], s.path[i], s.w, SYS.ANY, 'named');
  for (const s of G.SHORE_ROADS) for (let i = 1; i < s.path.length; i++) add(s.path[i - 1], s.path[i], s.w, SYS.ANY, 'shore');
  cached = streets;
  return cached;
}
