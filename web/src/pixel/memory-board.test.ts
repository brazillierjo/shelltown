// The memory cabinet: one per given project room, clear of the seats and of the name plate, off the walking grid,
// and every seat stays reachable.
import { describe, expect, it } from 'vitest';
import { findPath } from '../sim/astar.ts';
import { layoutFloor } from '../sim/layout.ts';
import { DIRECTIONS, type Theme } from './directions.ts';
import { addMemoryCabinets, cabinetSpot } from './memory-board.ts';
import * as N from './nyc.ts';
import { buildPlan, type RoomSource } from './plan.ts';

const T = (): Theme => JSON.parse(JSON.stringify(DIRECTIONS['1a'])) as Theme;
const LONG = 'a-project-with-a-rather-long-name-indeed';

function build(seats: number[], names: string[] = []) {
  const specs = seats.map((n, i) => ({ id: `r${i}`, row: i < 3 ? 0 : 1, order: i, seats: n, kind: 'project' }));
  specs.push({ id: 'pause', row: 0, order: 99, seats: 0, kind: 'break' });
  const layout = layoutFloor(specs);
  const sources = new Map<string, RoomSource>(specs.map((s, i) => [s.id, { id: s.id, name: names[i] ?? (s.kind === 'break' ? 'Break' : `Project ${s.id}`), kind: s.kind, theme: 'bois', seats: s.seats }]));
  const plan = buildPlan(T(), layout, sources);
  return plan;
}
const cell = (p: ReturnType<typeof build>, x: number, z: number) => ({ i: Math.floor((x - p.x0) / 0.5), j: Math.floor(z / 0.5) });

describe('cabinet', () => {
  for (const seats of [[4], [4, 8, 12], [4, 4, 8, 16, 4, 12]]) {
    it(`one per room, clear of seats and plate, seats still reachable (${seats.join(', ')})`, () => {
      const p = build(seats, [LONG, 'x', LONG]);
      const ids = seats.map((_, i) => `r${i}`);
      const before = p.objects.length;
      const cabs = addMemoryCabinets(p, T(), ids, () => ({ count: 3, latestAt: null }));
      expect(cabs.map((c) => c.roomId)).toEqual(ids);
      expect(p.objects.length).toBe(before + ids.length);
      const from = cell(p, p.elevator.x, p.elevator.z);
      for (const id of ids) {
        const room = p.rooms.get(id)!;
        const { x } = cabinetSpot(room);
        expect(x).toBeGreaterThanOrEqual(room.x);
        expect(x + 1.1).toBeLessThanOrEqual(room.x + room.w);
        for (const s of room.seats) expect(findPath(p.grid, from, cell(p, s.approach.x, s.approach.z)), `seat ${id}:${s.index}`).not.toBeNull();
        const cab = cabs.find((c) => c.roomId === id)!;
        // Its own pixels (the hit box has 2 px of slack each side) never cover the plate on the back wall, every row included.
        if (room.plaque !== null) expect(cab.x1 - 2 <= room.plaque.x || cab.x0 + 2 >= room.plaque.x + room.plaque.w, `${id}: the cabinet hides the plate`).toBe(true);
        // The cabinet's own cells are off the walking grid.
        const c = cell(p, x + 0.2, room.z + 0.2);
        expect(p.grid.data[c.j * p.grid.cols + c.i]).toBe(0);
      }
    });
  }

  it('draws without error for every count, recent or not', () => {
    const p = build([4]);
    const cabs = addMemoryCabinets(p, T(), ['r0'], () => ({ count: 120, latestAt: Date.now() - 1000 }));
    const o = p.objects.find((x) => x.kind === 'memory')!;
    const calls: string[] = [];
    const ctx = new Proxy({}, { get: (_t, k) => (typeof k === 'string' ? (...a: unknown[]) => { calls.push(`${k}${a.length}`); } : undefined), set: () => true }) as unknown as CanvasRenderingContext2D;
    o.draw(ctx, 1);
    expect(calls.length).toBeGreaterThan(10);
    expect(cabs[0].y1).toBeGreaterThan(cabs[0].y0);
    expect(N.sx(1)).toBeGreaterThan(0);
  });
});
