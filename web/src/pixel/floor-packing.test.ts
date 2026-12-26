// Real replay fixtures, layout and walking only: no application launch or canvas rendering.
import { describe, expect, it } from 'vitest';
import { Client } from '../core/client.ts';
import { createReplayTransport, REPLAY_LOAD, REPLAY_SMALL } from '../core/replay.ts';
import { teamOf } from '../core/team.ts';
import { intentOf } from '../sim/truth.ts';
import { CORRIDOR, LOBBY_W, WALKWAY, layoutFloor, roomSizes, type RoomSpec } from '../sim/layout.ts';
import { findPath } from '../sim/astar.ts';
import { buildPlan, freeCellNear } from './plan.ts';
import { DIRECTIONS, type Theme } from './directions.ts';

function check(specs: RoomSpec[]): { width: number; depth: number; rows: number; empty: number } {
  const l = layoutFloor(specs, 1.5, { width: 1500, height: 1000, dpr: 2 });
  let empty = 0, shelfArea = 0;
  const sizes = roomSizes(specs);
  for (let k = 0; k < l.rowZ.length; k++) {
    const rooms = [...l.rooms.values()].filter((r) => r.row === k).sort((a, b) => a.x - b.x);
    expect(rooms[0].x).toBe(0);
    expect(rooms.at(-1)!.x + rooms.at(-1)!.w).toBe(l.width - LOBBY_W);
    for (let i = 1; i < rooms.length; i++) expect(rooms[i].x - rooms[i - 1].x - rooms[i - 1].w).toBe(CORRIDOR);
    for (const r of rooms) {
      const base = sizes[specs.findIndex((s) => s.id === r.id)];
      expect(r.w).toBeGreaterThanOrEqual(base.w); expect(r.w).toBeLessThanOrEqual(base.w + Math.max(3, Math.floor(base.w / 4)));
      expect(r.d).toBe(base.d); expect(r.pairs).toBe(base.pairs);
      empty += r.w * (l.rowDepth[k] - r.d); shelfArea += r.w * l.rowDepth[k];
    }
  }
  // Only shallow differences in room depth may remain, not a bare half-floor or a final orphan shelf.
  expect(empty / shelfArea).toBeLessThan(0.3);
  expect(l.depth).toBe(Math.max(...[...l.rooms.values()].map((r) => r.z + r.d)) + CORRIDOR);
  expect(l.rowZ[0]).toBe(WALKWAY);
  const T = JSON.parse(JSON.stringify(DIRECTIONS['1a'])) as Theme;
  const p = buildPlan(T, l, new Map(specs.map((s) => [s.id, { ...s, name: s.id, theme: 'bois' }])));
  const cell = (x: number, z: number) => ({ i: Math.floor((x - p.x0) * 2), j: Math.floor(z * 2) });
  const from = cell(p.elevator.x, p.elevator.z);
  for (const r of p.rooms.values()) {
    for (const door of [r.door, ...r.cabins.map((c) => c.door)])
      expect(findPath(p.grid, from, cell((door.x0 + door.x1) / 2, door.z - 0.25)), `${r.id} door`).not.toBeNull();
    for (const s of r.seats) expect(findPath(p.grid, from, freeCellNear(p, s.approach.x, s.approach.z)), `${r.id} desk`).not.toBeNull();
    for (const c of r.cabins) {
      expect(c).toMatchObject({ w: 3.5, d: 3.5 });
      expect(c.door.side === 'S' ? c.z === r.z + 1 : c.door.side === 'W' ? c.x + c.w === r.x + r.w - 1 : c.x === r.x + 1).toBe(true);
    }
  }
  // Every place of the break room, a chair, a lounge seat or the counter, is reachable from the elevator (#137).
  for (const sp of p.spots) { const at = sp.approach ?? sp; expect(findPath(p.grid, from, freeCellNear(p, at.x, at.z)), sp.id).not.toBeNull(); }
  return { width: l.width, depth: l.depth, rows: l.rowZ.length, empty: empty / shelfArea };
}

describe('filled floor packing', () => {
  for (const [name, options] of [['small', REPLAY_SMALL], ['load', REPLAY_LOAD]] as const) {
    it(`fills every row using the actual replay=${name} snapshot, with every door and desk reachable`, async () => {
      const client = new Client(createReplayTransport({ ...options, script: false }), 'en');
      try {
        await new Promise<void>((resolve) => { const off = client.bus.on('snapshot', () => { off(); resolve(); }); });
        const sessions = [...client.model.sessions.values()].filter((s) => !s.archived && intentOf(s, Date.now()).kind !== 'leave');
        const specs = [...client.model.rooms.values()].map((r): RoomSpec => {
          const members = sessions.filter((s) => s.roomId === r.id);
          const assistants = members.reduce((sum, s) => sum + teamOf(s.subagents).running.length, 0);
          const seats = r.kind === 'break' ? sessions.filter((s) => intentOf(s, Date.now()).kind === 'pause').length
            : r.kind === 'project' ? assistants : members.length;
          return { ...r, seats, managers: r.kind === 'project' ? members.map((s) => s.id).sort() : [] };
        });
        const result = check(specs);
        // The small office mixes its 6-deep shared rooms with project studios that grow down, towards a square: one of its rows
        // keeps them beside a deeper studio (about a fifth of the shelves is floor in front of the shallow rooms; none when studios
        // grew to the right).
        expect(result.empty).toBeLessThan(name === 'small' ? 0.22 : 0.15);
        expect(result.rows).toBeGreaterThan(1);
        if (name === 'small') expect(result.rows).toBeLessThanOrEqual(3);
      } finally { client.close(); }
    });
  }
  for (const n of [1, 3, 8]) {
    it(`fills rows for ${n} projects with assistants and the shared rooms`, () => {
      const specs: RoomSpec[] = Array.from({ length: n }, (_, i) => ({ id: `p${i}`, kind: 'project', row: 0, order: i + 1,
        seats: i % 3 === 0 ? 3 : 0, managers: Array.from({ length: 1 + i % 5 }, (_, j) => `m${i}-${j}`) }));
      specs.unshift({ id: 'break', kind: 'break', row: 0, order: 0, seats: 4 });
      specs.push(...['hotdesks', 'meeting'].map((kind, i) => ({ id: kind, kind, row: 1, order: n + i, seats: 4 })));
      check(specs);
    });
  }
});
