// Pixel plan: every seat is reachable from the elevator, every room has enough seats, the break room has its spots,
// every project room has its plate, no door is blocked, at most one lounge corner per floor, a ring of circulation around the rooms.
import { describe, expect, it } from 'vitest';
import { findPath } from '../sim/astar.ts';
import { CORRIDOR, LOBBY_W, WALKWAY, layoutFloor } from '../sim/layout.ts';
import { DIRECTIONS, type Theme } from './directions.ts';
import * as N from './nyc.ts';
import { buildPlan, freeCellNear, plaqueTextMax, type PixelPlan, type RoomSource } from './plan.ts';
import { breakQueue, takeSpot } from './desks.ts';
import { makeAgent, type PxAgent } from './agent.ts';
import { lookOf } from '../sim/persona.ts';
import { LANGS } from '../core/catalog.ts';
import { uiTables } from '../locales/ui.ts';

const T = (): Theme => JSON.parse(JSON.stringify(DIRECTIONS['1a'])) as Theme;
const LONG = 'scratch-2026-11-07-b59f9a-une-session-au-nom-interminable';

function plan(seats: number[], opts: { pause?: boolean; names?: string[]; idle?: number } = {}) {
  const specs = seats.map((n, i) => ({ id: `r${i}`, row: i < 3 ? 0 : 1, order: i, seats: n, kind: 'project' }));
  if (opts.pause !== false) specs.push({ id: 'pause', row: 0, order: 99, seats: opts.idle ?? 0, kind: 'break' });
  const layout = layoutFloor(specs);
  const sources = new Map<string, RoomSource>(specs.map((s, i) => [s.id, { id: s.id, name: opts.names?.[i] ?? (s.kind === 'break' ? 'Salle de pause' : `Projet ${s.id}`), kind: s.kind, theme: ['bois', 'studio', 'bistrot', 'asie'][s.order % 4], seats: s.seats }]));
  return buildPlan(T(), layout, sources);
}
const cellOf = (p: PixelPlan, x: number, z: number) => ({ i: Math.floor((x - p.x0) / 0.5), j: Math.floor(z / 0.5) });
const open = (p: PixelPlan, c: { i: number; j: number }): boolean => p.grid.data[c.j * p.grid.cols + c.i] !== 0;

describe('pixel plan', () => {
  for (const seats of [[4], [4, 8, 12], [4, 4, 8, 16, 4, 12]]) {
    it(`seats reachable and in sufficient number (${seats.join(', ')})`, () => {
      const p = plan(seats, { idle: 20 });
      const from = cellOf(p, p.elevator.x, p.elevator.z);
      expect(open(p, from)).toBe(true);
      seats.forEach((n, i) => {
        const room = p.rooms.get(`r${i}`);
        expect(room).toBeDefined();
        expect(room!.seats.length).toBeGreaterThanOrEqual(n);
        expect(room!.seats.map((x) => x.index)).toEqual(room!.seats.map((_, k) => k));
        for (const s of room!.seats) expect(findPath(p.grid, from, cellOf(p, s.approach.x, s.approach.z)), `seat ${i}:${s.index}`).not.toBeNull();
      });
      expect(p.spots.length).toBeGreaterThan(2);
      for (const s of p.spots) expect(findPath(p.grid, from, freeCellNear(p, s.x, s.z)), `spot ${s.kind}`).not.toBeNull();
    });
  }

  it('the meeting room has four seats around its table, all reachable, two on each side', () => {
    const specs = [{ id: 'proj', row: 0, order: 0, seats: 4, kind: 'project' }, { id: 'rom_reunion', row: 0, order: 1, seats: 4, kind: 'meeting' }];
    const layout = layoutFloor(specs);
    const sources = new Map<string, RoomSource>(specs.map((s) => [s.id, { id: s.id, name: s.id === 'proj' ? 'Projet' : 'Salle de réunion', kind: s.kind, theme: 'deco', seats: s.seats }]));
    const p = buildPlan(T(), layout, sources);
    const room = p.rooms.get('rom_reunion')!;
    expect(room.seats).toHaveLength(4);
    expect(room.seats.map((s) => s.face)).toEqual(['S', 'S', 'N', 'N']);
    expect(room.seats.map((s) => s.index)).toEqual([0, 1, 2, 3]);
    expect(room.plaque).not.toBeNull();
    const from = cellOf(p, p.elevator.x, p.elevator.z);
    for (const s of room.seats) expect(findPath(p.grid, from, cellOf(p, s.approach.x, s.approach.z)), `seat ${s.index}`).not.toBeNull();
    // The two rows of seats face each other on either side of the table, inside the room.
    const north = room.seats[0], south = room.seats[2];
    expect(south.z).toBeGreaterThan(north.z + 1.5);
    for (const s of room.seats) { expect(s.x).toBeGreaterThan(room.x); expect(s.x).toBeLessThan(room.x + room.w); expect(s.z).toBeLessThan(room.z + room.d); }
  });

  it('no blocked door: each room is entered through its door', () => {
    for (const idle of [0, 20, 60]) {
      const p = plan([4, 4, 8, 16, 4, 12], { idle });
      const from = cellOf(p, p.elevator.x, p.elevator.z);
      for (const r of p.rooms.values()) {
        const mid = (r.door.x0 + r.door.x1) / 2;
        for (const dx of [-0.5, 0.25]) for (const dz of [-0.75, -0.25, 0.25, 0.75]) expect(open(p, cellOf(p, mid + dx, r.door.z + dz)), `${r.id} door ${dx},${dz}`).toBe(true);
        expect(findPath(p.grid, from, cellOf(p, mid, r.door.z - 1)), `${r.id} interior`).not.toBeNull();
      }
    }
  });

  it('side corridors keep the oak floor clear, join the aisles and preserve every room wall and route to a desk', () => {
    const specs = ['project', 'break', 'project', 'hotdesks', 'project', 'meeting', 'project']
      .map((kind, order) => ({ id: `r${order}`, row: 0, order, seats: kind === 'break' ? 20 : 8, kind }));
    for (const aspect of [1.2, 3]) {
      const layout = layoutFloor(specs, aspect);
      const sources = new Map(specs.map((s) => [s.id, { ...s, name: s.id, theme: 'bois' }]));
      const p = buildPlan(T(), layout, sources), rooms = [...p.rooms.values()];
      const from = cellOf(p, p.elevator.x, p.elevator.z);
      for (const r of rooms) {
        // Four sides, with the front wall split by the door; no side is omitted for a neighbour. The back wall is one picture,
        // the side walls and the front (its door between two panes) another.
        expect(p.objects.filter((o) => o.kind === 'wall' && o.room === r.id)).toHaveLength(2);
        expect(p.walls).toContainEqual([r.x, r.z, r.x, r.z + r.d]);
        expect(p.walls).toContainEqual([r.x + r.w, r.z, r.x + r.w, r.z + r.d]);
        for (let z = r.z + 0.25; z < r.z + r.d; z += 0.5) {
          expect(open(p, cellOf(p, r.x + 0.25, z)), `${r.id} west wall`).toBe(false);
          expect(open(p, cellOf(p, r.x + r.w - 0.25, z)), `${r.id} east wall`).toBe(false);
        }
        for (let x = r.x + 0.25; x < r.x + r.w; x += 0.5) {
          expect(open(p, cellOf(p, x, r.z + 0.25)), `${r.id} back wall`).toBe(false);
          expect(open(p, cellOf(p, x, r.door.z - 0.25)), `${r.id} front wall or door`).toBe(x >= r.door.x0 && x < r.door.x1);
        }
        const door = cellOf(p, (r.door.x0 + r.door.x1) / 2, r.door.z - 0.25);
        expect(open(p, door)).toBe(true);
        expect(findPath(p.grid, from, door)).not.toBeNull();
        for (const s of r.seats) {
          // Match the walker: approach the nearest free cell when a chair or corner plant occupies the requested one.
          const dest = freeCellNear(p, s.approach.x, s.approach.z);
          expect(open(p, dest), `${r.id}:${s.index} approach`).toBe(true);
          const path = findPath(p.grid, from, dest);
          expect(path, `${r.id}:${s.index} route`).not.toBeNull();
          for (const c of path!) expect(open(p, c)).toBe(true);
          expect(path!.some((c) => c.j === door.j && c.i >= cellOf(p, r.door.x0, r.door.z).i && c.i < cellOf(p, r.door.x1, r.door.z).i), `${r.id}:${s.index} enters through door`).toBe(true);
        }
      }
      let passages = 0;
      for (let i = 1; i < rooms.length; i++) {
        const a = rooms[i - 1], b = rooms[i];
        if (a.z !== b.z) continue;
        const left = a.x + a.w, mid = left + CORRIDOR / 2;
        expect(b.x - left).toBe(CORRIDOR);
        // The gap is only the underlying circulation zone, never a rug or furniture.
        for (let z = a.z + 0.25; z < a.z + a.d; z += 0.5) for (let x = left + 0.25; x < b.x; x += 0.5) {
          expect(open(p, cellOf(p, x, z)), `passage ${a.id} / ${b.id}`).toBe(true);
          expect(p.zones.filter(([zx, zz, w, d]) => x >= zx && x < zx + w && z >= zz && z < zz + d).map((q) => q[4])).toEqual(['circ']);
        }
        const start = cellOf(p, mid, a.z - 0.25), end = cellOf(p, mid, a.z + a.d + 0.25);
        const path = findPath(p.grid, start, end);
        expect(path).not.toBeNull();
        for (const c of path!) { expect(c.i).toBe(start.i); expect(open(p, c)).toBe(true); }
        expect(findPath(p.grid, from, start)).not.toBeNull();
        expect(findPath(p.grid, from, end)).not.toBeNull();
        passages++;
      }
      expect(passages).toBeGreaterThan(0);
      expect(p.width).toBe(layout.width); expect(p.depth).toBe(layout.depth);
      expect(p.fw).toBe(N.WX0 + (LOBBY_W + layout.width) * N.U + 8);
      expect(p.fh).toBe(N.FY + layout.depth * N.D + 12);
    }
  });

  it('one plate per project room and for the break room', () => {
    const p = plan([4, 4, 8, 16, 4, 12], { idle: 20, names: ['Atlas', 'Écluse', LONG] });
    for (const r of p.rooms.values()) {
      expect(r.plaque, r.id).not.toBeNull();
      const q = r.plaque!;
      expect(q.text.length).toBeGreaterThan(0);
      expect(q.h).toBe(N.PLAQUE_H);
      // On the back wall, within the room's width, never more than half of the wall.
      expect(q.x).toBeGreaterThan(N.sx(r.x));
      expect(q.x + q.w).toBeLessThan(N.sx(r.x + r.w));
      expect(q.w).toBeLessThanOrEqual(r.w * N.U * 0.5 + 8);
      expect(q.y + q.h).toBeLessThanOrEqual(N.sy(r.z));
    }
    expect(p.rooms.get('r0')!.plaque!.text).toBe('ATLAS');
    expect(p.rooms.get('r1')!.plaque!.text).toBe('ECLUSE');
    expect(p.rooms.get('pause')!.plaque!.text).toBe('SALLE DE PAUSE');
    const long = p.rooms.get('r2')!;
    expect(long.plaque!.text.endsWith('…')).toBe(true);
    expect(N.textW(long.plaque!.text)).toBeLessThanOrEqual(plaqueTextMax(long.w));
    expect(p.objects.filter((o) => o.kind === 'wall' && o.room !== undefined).length).toBeGreaterThan(0);
  });

  it('the floor is its rooms and their ring: no open space, no island of furniture, one lounge corner, in the break room', () => {
    const p = plan([4, 8, 12, 4, 4, 16], { idle: 30 });
    const sofas = p.objects.filter((o) => o.kind === 'sofa');
    expect(sofas.length / 2).toBe(1);
    for (const o of sofas) expect(o.room).toBe('pause');
    const kinds = new Set(p.objects.map((o) => o.kind).filter((k) => k !== undefined));
    for (const k of ['bench', 'printer', 'shelf', 'water', 'lockers', 'board']) expect(kinds.has(k), k).toBe(false);
    // Every object that is not a wall or a plate belongs to a room, except the elevator and its plant in the spine and the plant at
    // the end of the east corridor.
    const loose = p.objects.filter((o) => o.room === undefined);
    expect(loose).toHaveLength(3);
    for (const o of loose) { const x = (o.fp as number[])[0]; expect(x < 0 || x >= p.width - LOBBY_W, `loose object at ${x}`).toBe(true); }
    // The break room's spots are all in the break room.
    for (const s of p.spots) expect([...p.rooms.values()].some((r) => r.kind === 'break' && s.x >= r.x && s.x <= r.x + r.w && s.z >= r.z && s.z <= r.z + r.d), `${s.kind} spot outside the break room`).toBe(true);
  });

  it('a ring of circulation runs around the rooms: spine, walkway, east and bottom corridors, walkable and joined end to end', () => {
    for (const seats of [[4], [4, 8, 12], [4, 4, 8, 16, 4, 12]]) {
      const p = plan(seats, { idle: 20 });
      const rooms = [...p.rooms.values()];
      expect(Math.min(...rooms.map((r) => r.x))).toBe(0);
      expect(Math.min(...rooms.map((r) => r.z))).toBe(WALKWAY);
      expect(p.width - Math.max(...rooms.map((r) => r.x + r.w))).toBe(LOBBY_W);
      expect(p.depth - Math.max(...rooms.map((r) => r.z + r.d))).toBe(CORRIDOR);
      // One line along each side of the ring, clear of the elevator (top of the spine) and of the two corner plants.
      const line: { x: number; z: number }[] = [];
      for (let x = 0.25; x < p.width; x += 0.5) line.push({ x, z: 1.25 });
      for (let x = p.x0 + 0.25; x < p.width; x += 0.5) line.push({ x, z: p.depth - 1.75 });
      for (let z = 2.75; z < p.depth; z += 0.5) line.push({ x: p.x0 + 1.75, z });
      for (let z = 0.75; z < p.depth; z += 0.5) line.push({ x: p.width - 1.75, z });
      const from = cellOf(p, p.elevator.x, p.elevator.z);
      for (const pt of line) {
        const c = cellOf(p, pt.x, pt.z);
        expect(open(p, c), `${seats.join(',')}: ${pt.x},${pt.z}`).toBe(true);
        expect(findPath(p.grid, from, c), `${seats.join(',')}: ${pt.x},${pt.z}`).not.toBeNull();
      }
    }
  });

  it('no break spot lies outside the walls of the break room (nobody stands in the walkway for no reason)', () => {
    for (const idle of [0, 6, 40]) {
      const p = plan([4], { idle }), room = p.rooms.get('pause')!;
      expect(room.z).toBe(WALKWAY);
      for (const s of p.spots) {
        expect(s.x, s.id).toBeGreaterThan(room.x); expect(s.x, s.id).toBeLessThan(room.x + room.w);
        expect(s.z, s.id).toBeGreaterThan(room.z); expect(s.z, s.id).toBeLessThan(room.z + room.d);
      }
    }
  });

  it('the queue point of the break room is inside it and reachable', () => {
    const p = plan([4], { idle: 7 }), room = p.rooms.get('pause')!;
    for (const ph of [0, 5, 22]) {
      const q = breakQueue(p, { ph } as PxAgent)!;
      expect(q.x).toBeGreaterThan(room.x); expect(q.x).toBeLessThan(room.x + room.w);
      expect(q.z).toBeGreaterThan(room.z); expect(q.z).toBeLessThan(room.z + room.d);
      expect(findPath(p.grid, cellOf(p, p.elevator.x, p.elevator.z), freeCellNear(p, q.x, q.z))).not.toBeNull();
    }
  });

  it('the break room offers a spot for each agent on break, whatever their number', () => {
    for (const idle of [0, 6, 7, 20, 40, 100]) {
      const p = plan([4, 4], { idle });
      expect(p.spots.length, `${idle} on break`).toBeGreaterThanOrEqual(idle);
      const from = cellOf(p, p.elevator.x, p.elevator.z);
      for (const s of p.spots) expect(findPath(p.grid, from, freeCellNear(p, s.x, s.z)), `spot at ${s.x},${s.z}`).not.toBeNull();
    }
  });

  it('the break room is a lounge, a kitchen and café tables of 2 or 4 chairs, each sitter with a mug, a book or a mate (#137)', () => {
    const p = plan([4], { idle: 20 });
    const tags = new Set(p.objects.map((o) => o.kind));
    for (const k of ['fridge', 'coffee', 'tv', 'tv-screen', 'armchair', 'sofa', 'cafe-table']) expect(tags.has(k), k).toBe(true);
    // Only the steam and the TV picture move; the rest is still and cached.
    for (const o of p.objects.filter((o) => o.room === 'pause' && o.moves === true)) expect(['coffee', 'tv-screen']).toContain(o.kind);
    expect(p.zones.some((z) => z[4] === 'rug')).toBe(true);
    const cafe = p.spots.filter((s) => s.kind === 'cafe'), byId = new Map(p.spots.map((s) => [s.id, s]));
    for (const s of cafe) {
      expect(s.pose).toBe('sit'); expect(['mug', 'read']).toContain(s.act);
      const m = byId.get(s.mate!)!;
      expect(m.mate, s.id).toBe(s.id); expect(m.x).toBe(s.x); expect(m.face).not.toBe(s.face);
    }
    // Tables seat 2 (one place) or 4 (two places), a chair on each side.
    const tables = p.objects.filter((o) => o.kind === 'cafe-table').map((o) => (o.fp as number[])[2]);
    expect(new Set(tables)).toEqual(new Set([1, 2]));
    expect(cafe.length).toBe(tables.reduce((a, w) => a + 2 * w, 0));
    expect(p.spots.filter((s) => s.kind === 'sofa').map((s) => s.act)).toContain('read');
    expect(p.spots.filter((s) => s.pose === 'stand').every((s) => s.kind === 'coffee')).toBe(true);
  });

  it('agents on break take the seats first and stand at the counter only once every seat is taken, walking there (#137)', () => {
    for (const idle of [6, 20, 40]) {
      const p = plan([4], { idle }), seats = p.spots.filter((s) => s.pose !== 'stand').length;
      const agents = Array.from({ length: p.spots.length + 2 }, (_, i) => makeAgent(`ses_${i}`, 'session', [], i * 37, p.elevator));
      const got = agents.map((a) => takeSpot(p, a, false));
      // The first ones sit, the rest stand, then there is no spot left.
      got.slice(0, seats).forEach((s, i) => expect(s?.pose, `${idle}: agent ${i}`).not.toBe('stand'));
      got.slice(seats, p.spots.length).forEach((s) => expect(s?.pose).toBe('stand'));
      expect(got.slice(p.spots.length)).toEqual([null, null]);
      expect(new Set(got.filter((s) => s !== null).map((s) => s.id)).size).toBe(p.spots.length);
      expect(Math.min(idle, seats) / idle, `${idle} on break: most seated`).toBeGreaterThan(0.5);
      // Not a teleport: a walk to the side of the chair, then into it.
      for (const [i, s] of got.entries()) {
        if (s === null) continue;
        const a = agents[i];
        expect(a.spot).toBe(s); expect(s.taken).toBe(a.id);
        expect(a.goal).toBe('spot'); expect(a.moving).toBe(true); expect(a.final).toEqual({ x: s.x, z: s.z });
        expect(a.ux).toBe(p.elevator.x);
      }
    }
  });

  it('the couch reader sits first, then tables fill by pairs that face each other (#137)', () => {
    const p = plan([4], { idle: 20 }), byId = new Map(p.spots.map((s) => [s.id, s]));
    const got = Array.from({ length: 12 }, (_, i) => takeSpot(p, makeAgent(`ses_${i}`, 'session', [], i * 37, p.elevator), false)!);
    expect(got[0]).toMatchObject({ kind: 'sofa', act: 'read' });
    // Chairs taken whose opposite chair is taken too: tables where two agents can talk.
    const facing = got.filter((s) => s.mate !== undefined && got.includes(byId.get(s.mate)!)).length;
    expect(facing).toBeGreaterThanOrEqual(4);
  });

  it('a box holds the desks it was sized for, by pairs, and grows by columns without moving the desks it has', () => {
    const small = plan([4]).rooms.get('r0')!, big = plan([8]).rooms.get('r0')!;
    expect(small.seats.length).toBeGreaterThanOrEqual(4);
    expect(big.seats.length).toBeGreaterThanOrEqual(8);
    expect(big.seats[0].face).toBe('S'); expect(big.seats[1].face).toBe('N');
    expect(big.seats[0].x - big.x).toBeGreaterThan(0);
  });
});

describe('plate text', () => {
  it('capitals without accents, clean cut with an ellipsis', () => {
    expect(N.normText('Écluse  du   Nord')).toBe('ECLUSE DU NORD');
    expect(N.fitText('Atlas', 100)).toBe('ATLAS');
    const cut = N.fitText('SCRATCH-2026-11-07-B59F9A', 50);
    expect(cut.endsWith('…')).toBe(true);
    expect(N.textW(cut)).toBeLessThanOrEqual(50);
    expect(cut).not.toMatch(/-…$/);
  });
  it('writes "Assistant" in each of the eight languages, on 7 rows in Japanese, Chinese and Korean', () => {
    for (const lang of LANGS) {
      const word = (uiTables[lang] ?? {})['team.assistant'] ?? '';
      const text = N.normText(word);
      // Every letter has a glyph: nothing of the word is dropped (a hangul syllable is not split into its letters).
      expect([...text].length, lang).toBe([...word].length);
      expect(N.textH(text), lang).toBe(/^[A-Z]+$/.test(text) ? 5 : 7);
    }
  });
});

describe('look', () => {
  it('is stable and matches the notch helper (Swift)', () => {
    expect(lookOf(12345)).toEqual(lookOf(12345));
    // Values read from PixelLook.from(seed:) in native/Notch/CharacterView.swift.
    expect(JSON.stringify([lookOf(7), lookOf(12345), lookOf(4294967295)])).toMatchSnapshot();
  });
});
