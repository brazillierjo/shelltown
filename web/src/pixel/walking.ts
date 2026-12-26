// Walking on the floor's grid: the cell under a point, the free cells, a route to a place and the steps along it. Apart from world.ts
// because it reads the plan's grid alone and moves one character at a time, whoever asks (the agents, the avatar, the cat).
import { findPath, type Cell } from '../sim/astar.ts';
import type { PxAgent, Pt } from './agent.ts';
import { freeCellNear, type PixelPlan } from './plan.ts';

/** What walking reads of a plan: its grid and where the grid starts. */
export type Walkable = Pick<PixelPlan, 'x0' | 'grid'>;

/** A walk that found no way is not looked for again before this long (ms), unless the plan changes. */
const NO_WAY_MS = 2000;

const clamp = (v: number, a: number, b: number): number => Math.max(a, Math.min(b, v));

/** The cell under a point, kept on the grid. */
export function cellOf(plan: Walkable, p: Pt): Cell {
  return { i: clamp(Math.floor((p.x - plan.x0) / 0.5), 0, plan.grid.cols - 1), j: clamp(Math.floor(p.z / 0.5), 0, plan.grid.rows - 1) };
}
export function freeCell(plan: Walkable, c: Cell): boolean { const g = plan.grid; return g.data[c.j * g.cols + c.i] !== 0; }
/** The cell itself when it is free, else the nearest free one within 7 cells (the cell itself when there is none). */
export function nearestFree(plan: Walkable, c: Cell): Cell {
  if (freeCell(plan, c)) return c;
  const g = plan.grid;
  for (let r = 1; r < 8; r++) for (let dj = -r; dj <= r; dj++) for (let di = -r; di <= r; di++) {
    const q = { i: c.i + di, j: c.j + dj };
    if (q.i >= 0 && q.j >= 0 && q.i < g.cols && q.j < g.rows && freeCell(plan, q)) return q;
  }
  return c;
}
/** A character standing on a blocked cell (the plan changed under it) moves to the centre of the nearest free one. */
export function unstick(plan: Walkable, a: PxAgent): void {
  const c = cellOf(plan, { x: a.ux, z: a.uy });
  if (freeCell(plan, c)) return;
  const q = nearestFree(plan, c);
  a.ux = plan.x0 + (q.i + 0.5) * 0.5; a.uy = (q.j + 0.5) * 0.5;
}
/** Route to `to` (free cell), then a last straight step to `final` (the seat). */
export function go(plan: Walkable | null, a: PxAgent, to: Pt, goal: PxAgent['goal'], final: Pt | null): boolean {
  if (plan === null) return false;
  const from = nearestFree(plan, cellOf(plan, { x: a.ux, z: a.uy })), dest = freeCellNear(plan, to.x, to.z);
  // A way not found is not searched for again every frame: the same destination waits a while, or the next plan.
  const cell = dest.j * plan.grid.cols + dest.i, now = performance.now();
  const cells = a.noWay !== undefined && a.noWay.cell === cell && now < a.noWay.until ? null : findPath(plan.grid, from, dest);
  if (cells === null) {
    if (a.noWay?.cell !== cell || now >= a.noWay.until) a.noWay = { cell, until: now + NO_WAY_MS };
    a.path = []; a.goal = null; a.final = null; a.moving = false; return false;
  }
  a.noWay = undefined;
  const pts: Pt[] = cells.slice(1).map((c) => ({ x: plan.x0 + (c.i + 0.5) * 0.5, z: (c.j + 0.5) * 0.5 }));
  // Smooths: removes collinear points.
  const out: Pt[] = [];
  for (let i = 0; i < pts.length; i++) {
    const p = pts[i], q = pts[i + 1], o = out[out.length - 1] ?? { x: a.ux, z: a.uy };
    if (q !== undefined && Math.abs((p.x - o.x) * (q.z - p.z) - (p.z - o.z) * (q.x - p.x)) < 1e-6) continue;
    out.push(p);
  }
  if (final !== null) out.push(final);
  a.path = out; a.goal = goal; a.final = final; a.pose = 'stand'; a.moving = out.length > 0;
  return true;
}
/** The length of the way a character has left to walk (units). */
export function wayLeft(a: PxAgent): number {
  let d = 0, x = a.ux, z = a.uy;
  for (const p of a.path) { d += Math.hypot(p.x - x, p.z - z); x = p.x; z = p.z; }
  return d;
}
/** Walks `speed` units a second along the path for `dt` seconds, facing where it goes; it stops moving at the path's end. */
export function step(a: PxAgent, dt: number, speed: number): void {
  let left = speed * dt;
  while (left > 0 && a.path.length > 0) {
    const p = a.path[0], dx = p.x - a.ux, dz = p.z - a.uy, d = Math.hypot(dx, dz);
    if (d > 1e-3) a.face = Math.abs(dx) > Math.abs(dz) ? (dx > 0 ? 'E' : 'W') : dz > 0 ? 'S' : 'N';
    if (d <= left) { a.ux = p.x; a.uy = p.z; a.path.shift(); left -= d; }
    else { a.ux += (dx / d) * left; a.uy += (dz / d) * left; left = 0; }
  }
  a.moving = a.path.length > 0;
}
