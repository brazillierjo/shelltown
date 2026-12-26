// Geometry and walking only; no canvas pixels or real-app rendering.
import { describe, expect, it } from 'vitest';
import { layoutFloor, sizeFor } from '../sim/layout.ts';
import { findPath, type Cell } from '../sim/astar.ts';
import { buildPlan, freeCellNear, type PixelPlan } from './plan.ts';
import { addMemoryCabinets } from './memory-board.ts';
import { DIRECTIONS, type Theme } from './directions.ts';

const cell = (p: PixelPlan, x: number, z: number): Cell => ({ i: Math.floor((x - p.x0) * 2), j: Math.floor(z * 2) });
const open = (p: PixelPlan, c: Cell): boolean => p.grid.data[c.j * p.grid.cols + c.i] !== 0;

describe('project cabins', () => {
  for (const count of [1, 2, 3, 5, 11]) for (const assistants of [0, 1, 3, 6, 20, 49]) {
    it(`${count} managers and ${assistants} assistants: separate cabins, every door and desk reachable`, () => {
      const specs = [
        { id: 'project', row: 0, order: 0, kind: 'project', seats: assistants, managers: Array.from({ length: count }, (_, i) => `manager${i}`), assistantOwners: Array(assistants).fill(`manager${count === 11 && assistants > 6 ? count - 1 : 0}`) },
        ...['break', 'hotdesks', 'meeting'].map((kind, i) => ({ id: kind, row: 0, order: i + 1, kind, seats: 4, managers: ['ignored'] })),
      ];
      const T = JSON.parse(JSON.stringify(DIRECTIONS['1a'])) as Theme;
      const p = buildPlan(T, layoutFloor(specs), new Map(specs.map((s) => [s.id, { ...s, name: s.id, theme: 'bois' }])));
      // The existing cabinet must not obstruct a cabin, desk or route.
      addMemoryCabinets(p, T, ['project'], () => ({ count: 3, latestAt: null }));
      const room = p.rooms.get('project')!, from = cell(p, p.elevator.x, p.elevator.z);
      expect(room.cabins).toHaveLength(count);
      for (const cabin of room.cabins) {
        if (cabin.door.side === 'S') expect(cabin.z).toBe(room.z + 1);
        else if (cabin.door.side === 'W') expect(cabin.x + cabin.w).toBe(room.x + room.w - 1);
        else expect(cabin.x).toBe(room.x + 1);
      }
      const desks = room.seats.filter((s) => s.owner === undefined);
      expect(desks).toHaveLength(2 * Math.ceil(assistants / 2));
      // Two desk rows (north and south) a bench row; as many bench rows as the layout gives (squarer studios take more).
      if (assistants > 0) expect(new Set(desks.map((s) => s.z)).size).toBe(2 * sizeFor(assistants, 'project', count).rows);
      // Every open desk has its opposite-facing partner; no extra desks fill an incomplete last row.
      for (let i = 0; i < desks.length; i += 2) {
        expect(desks[i].x).toBe(desks[i + 1].x);
        expect(desks[i].face).toBe('S'); expect(desks[i + 1].face).toBe('N');
        expect(desks[i + 1].z - desks[i].z).toBeCloseTo(2.75);
      }
      for (const r of p.rooms.values()) if (r.kind !== 'project') expect(r.cabins).toHaveLength(0);
      const insideDoor = cell(p, (room.door.x0 + room.door.x1) / 2, room.door.z - 0.25);
      expect(findPath(p.grid, from, insideDoor)).not.toBeNull();
      const route = (to: Cell): Cell[] => {
        expect(open(p, to)).toBe(true);
        const path = findPath(p.grid, insideDoor, to);
        expect(path).not.toBeNull();
        for (const c of path!) {
          expect(open(p, c)).toBe(true);
          const x = p.x0 + (c.i + 0.5) / 2, z = (c.j + 0.5) / 2;
          expect(x).toBeGreaterThan(room.x); expect(x).toBeLessThan(room.x + room.w);
          expect(z).toBeGreaterThan(room.z); expect(z).toBeLessThan(room.z + room.d);
        }
        return path!;
      };
      for (const cabin of room.cabins) {
        expect(cabin).toMatchObject({ w: 3.5, d: 3.5 });
        expect(cabin.seat.owner).toBe(cabin.owner);
        const d = cabin.door;
        const door = d.side === 'S' ? cell(p, (d.x0 + d.x1) / 2, d.z - 0.25) : cell(p, d.x0 + (d.side === 'W' ? 0.25 : -0.25), d.z);
        route(door);
        const path = route(cell(p, cabin.seat.approach.x, cabin.seat.approach.z));
        expect(path.some((c) => d.side === 'S'
          ? c.j === door.j && c.i >= cell(p, d.x0, 0).i && c.i < cell(p, d.x1, 0).i
          : c.i === door.i && c.j >= cell(p, 0, d.z0).j && c.j < cell(p, 0, d.z1).j)).toBe(true);
        for (let z = cabin.z + 0.25; z < cabin.z + cabin.d; z += 0.5) {
          const opening = d.side !== 'S' && z >= d.z0 && z < d.z1;
          expect(open(p, cell(p, cabin.x + 0.25, z))).toBe(d.side === 'W' && opening);
          expect(open(p, cell(p, cabin.x + cabin.w - 0.25, z))).toBe(d.side === 'E' && opening);
        }
        for (let x = cabin.x + 0.25; x < cabin.x + cabin.w; x += 0.5) {
          expect(open(p, cell(p, x, cabin.z + 0.25))).toBe(false);
          expect(open(p, cell(p, x, cabin.z + cabin.d - 0.25))).toBe(d.side === 'S' && x >= d.x0 && x < d.x1);
        }
        // Offices may share a partition along a side wall, never overlap.
        for (const other of room.cabins) if (other !== cabin) {
          expect(cabin.x + cabin.w <= other.x || other.x + other.w <= cabin.x || cabin.z + cabin.d <= other.z || other.z + other.d <= cabin.z).toBe(true);
        }
      }
      for (const s of room.seats) {
        route(freeCellNear(p, s.approach.x, s.approach.z));
        // A* accepts a reserved chair as the last cell; the approach itself must already be reachable on free floor.
        const seated = findPath(p.grid, insideDoor, cell(p, s.x, s.z));
        expect(seated, `${room.id}:${s.index} reserved seat`).not.toBeNull();
        for (const c of seated!) {
          expect(p.x0 + (c.i + 0.5) / 2).toBeGreaterThan(room.x);
          expect(p.x0 + (c.i + 0.5) / 2).toBeLessThan(room.x + room.w);
          expect((c.j + 0.5) / 2).toBeGreaterThan(room.z); expect((c.j + 0.5) / 2).toBeLessThan(room.z + room.d);
        }
      }
      const northRows = [...new Set(desks.filter((s) => s.face === 'S').map((s) => s.z))];
      for (const z of northRows) {
        const side = desks.filter((s) => s.face === 'S' && s.z === z).sort((a, b) => a.x - b.x);
        expect(side.length).toBeLessThanOrEqual(4);
        for (let i = 1; i < side.length; i++) expect(side[i].x - side[i - 1].x).toBe(2);
      }
      expect(p.objects.filter((o) => o.room === room.id && o.kind === 'bench-desk')).toHaveLength(desks.length);
      const partitions = p.objects.filter((o) => o.kind === 'cabin-wall');
      expect(partitions).toHaveLength(2 * count);
      for (const wall of partitions) expect(wall.still).toBe(true);
    });
  }
});

describe('project decorations', () => {
  const build = (ids: string[], managers: number, assistants: number): PixelPlan => {
    const specs = ids.map((id, order) => ({ id, row: 0, order, kind: 'project', seats: assistants,
      managers: Array.from({ length: managers }, (_, i) => `${id}-m${i}`), assistantOwners: Array(assistants).fill(`${id}-m0`) }));
    const T = JSON.parse(JSON.stringify(DIRECTIONS['1a'])) as Theme;
    return buildPlan(T, layoutFloor(specs), new Map(specs.map((s) => [s.id, { ...s, name: s.id, theme: 'bois' }])));
  };
  const decor = (p: PixelPlan, id: string) => p.objects.filter((o) => o.room === id && o.kind === 'decor');
  it('each room draws its own from its id: the same at every build, rarely the same as another room', () => {
    const ids = Array.from({ length: 12 }, (_, i) => `rom_${i}`);
    const a = build(ids, 3, 4), b = build(ids, 3, 4);
    const looks = new Set<string>();
    for (const id of ids) {
      const look = decor(a, id).map((o) => o.fp!.join(':')).join('|');
      expect(decor(b, id).map((o) => o.fp!.join(':')).join('|')).toBe(look);
      looks.add(decor(a, id).map((o) => `${o.fp![0] - a.rooms.get(id)!.x}:${o.fp![1] - a.rooms.get(id)!.z}:${o.fp![2]}`).join('|'));
      // Two to four things by size, all drawn once (static).
      expect(decor(a, id).length).toBeGreaterThanOrEqual(2); expect(decor(a, id).length).toBeLessThanOrEqual(4);
      for (const o of decor(a, id)) expect(o.still).toBe(true);
    }
    expect(looks.size).toBeGreaterThan(8);
  });
  for (const [managers, assistants] of [[1, 0], [1, 3], [1, 6], [3, 4], [5, 2], [11, 1], [11, 12]]) {
    it(`${managers} managers and ${assistants} assistants: nothing stands on a way, a door, a seat or in an office`, () => {
      const p = build(['rom_a', 'rom_b', 'rom_c'], managers, assistants);
      for (const id of ['rom_a', 'rom_b', 'rom_c']) {
        const room = p.rooms.get(id)!, items = decor(p, id);
        if (room.w * room.d >= 100) expect(items.length).toBeGreaterThanOrEqual(2);
        for (const o of items) {
          const [x, z, w, d] = o.fp!;
          expect(x).toBeGreaterThanOrEqual(room.x + 0.5); expect(x + w).toBeLessThanOrEqual(room.x + room.w - 0.5);
          expect(z).toBeGreaterThanOrEqual(room.z + 1.5); expect(z + d).toBeLessThanOrEqual(room.z + room.d - 0.5);
          for (const c of room.cabins) expect(x + w <= c.x || c.x + c.w <= x || z + d <= c.z || c.z + c.d <= z, `${id} decor in an office`).toBe(true);
          for (const s of room.seats) expect(Math.abs(s.x - (x + w / 2)) > 1 || z + d <= s.z - 0.5 || z > s.z + 2, `${id} decor before a seat`).toBe(true);
        }
        // The doors and seats stay reachable from inside the room's door (the walking grid holds the decorations).
        const from = cell(p, (room.door.x0 + room.door.x1) / 2, room.door.z - 0.25);
        for (const s of room.seats) expect(findPath(p.grid, from, freeCellNear(p, s.approach.x, s.approach.z)), `${id}:${s.index}`).not.toBeNull();
        // The open space has its own rug under the benches, in another hue than the room's.
        const rugs = p.zones.filter((zn) => zn[0] > room.x && zn[0] < room.x + room.w && zn[1] > room.z && zn[1] < room.z + room.d);
        expect(rugs).toHaveLength(assistants > 0 ? 1 : 0);
        if (assistants > 0) expect(rugs[0][4]).not.toBe(p.zones.find((zn) => zn[0] === room.x && zn[1] === room.z)![4]);
      }
    });
  }
});
