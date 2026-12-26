import { describe, expect, it } from 'vitest';
import { BREAK_FIXED_SPOTS, BREAK_TOP, CAFE_ROW, CORRIDOR, LOBBY_W, WALKWAY, breakSpots, cafeRow, cafeRows, coverage, fitScale, layoutFloor, roomSizes, sizeFor } from './layout.ts';

const proj = (id: string, order: number, seats: number, row = 0) => ({ id, row, order, seats, kind: 'project' });
const many = (n: number, seats = 4) => Array.from({ length: n }, (_, i) => proj(`r${i}`, i, seats, Math.floor(i / 5)));
const noOverlap = (l: ReturnType<typeof layoutFloor>): void => {
  const placed = [...l.rooms.values()];
  for (const a of placed) for (const b of placed) {
    if (a.id >= b.id) continue;
    const apart = a.x + a.w <= b.x + 1e-6 || b.x + b.w <= a.x + 1e-6 || a.z + a.d <= b.z + 1e-6 || b.z + b.d <= a.z + 1e-6;
    expect(apart, `${a.id} / ${b.id}`).toBe(true);
  }
};

describe('layoutFloor', () => {
  it('a floor with a few rooms is one row inside the ring: after the spine, under the walkway, before the east and bottom corridors', () => {
    const l = layoutFloor([proj('a', 0, 4), proj('b', 1, 4), proj('c', 2, 4)], 3);
    expect(l.rooms.get('a')).toMatchObject({ x: 0, z: WALKWAY });
    expect(l.rooms.get('b')?.x).toBe(l.rooms.get('a')!.w + CORRIDOR);
    const c = l.rooms.get('c')!;
    expect(l.width).toBe(c.x + c.w + LOBBY_W);
    expect(l.depth).toBe(WALKWAY + 6 + CORRIDOR);
    expect(l.lobby).toMatchObject({ x0: -LOBBY_W, x1: 0, z0: 0, z1: l.depth });
  });
  it('every row spans the ring without overlapping or leaving an empty right margin', () => {
    for (const n of [1, 3, 7, 12, 30]) {
      const l = layoutFloor(many(n, 4 + (n % 3) * 4));
      noOverlap(l);
      const byRow = new Map<number, { x0: number; x1: number }>();
      for (const r of l.rooms.values()) { const e = byRow.get(r.row) ?? { x0: Infinity, x1: -Infinity }; e.x0 = Math.min(e.x0, r.x); e.x1 = Math.max(e.x1, r.x + r.w); byRow.set(r.row, e); }
      for (const [k, e] of byRow) { expect(e.x1, `row ${k} right edge`).toBe(l.width - LOBBY_W); expect(e.x0, `row ${k} left edge`).toBe(0); }
      expect(l.rowZ[0]).toBe(WALKWAY);
      const last = l.rowZ.length - 1;
      expect(l.depth).toBe(l.rowZ[last] + l.rowDepth[last] + CORRIDOR);
    }
  });
  it('neighbouring rooms never share a wall: a 2-unit corridor separates them, including special rooms and different windows', () => {
    const rooms = ['project', 'break', 'project', 'hotdesks', 'project', 'meeting', 'project']
      .map((kind, order) => ({ id: `r${order}`, row: 0, order, seats: kind === 'project' ? 4 + order * 4 : 4, kind }));
    for (const aspect of [1.2, 2.4, 8]) for (const view of [undefined, { width: 1600, height: 1000, dpr: 2 }]) {
      const l = layoutFloor(rooms, aspect, view), placed = [...l.rooms.values()];
      let neighbours = 0;
      for (let i = 1; i < placed.length; i++) {
        const a = placed[i - 1], b = placed[i];
        if (a.row !== b.row) {
          expect(b.z - (a.z + a.d)).toBeGreaterThanOrEqual(CORRIDOR);
          continue;
        }
        expect(b.x - (a.x + a.w), `${a.id} / ${b.id}`).toBe(2);
        neighbours++;
      }
      expect(neighbours).toBeGreaterThan(0);
      noOverlap(l);
    }
  });
  it('a box grows with its desks and keeps its place in the order', () => {
    const base = [proj('a', 0, 4), proj('b', 1, 4), proj('c', 2, 4)];
    const small = layoutFloor(base, 8), big = layoutFloor(base.map((r) => (r.id === 'a' ? { ...r, seats: 16 } : r)), 8);
    const area = (l: typeof small, id: string): number => (l.rooms.get(id)!.w * l.rooms.get(id)!.d);
    expect(area(big, 'a')).toBeGreaterThan(area(small, 'a'));
    noOverlap(big);
    const order = (l: typeof small): string[] => [...l.rooms.values()].sort((p, q) => p.row - q.row || p.x - q.x).map((r) => r.id);
    expect(order(big)).toEqual(['a', 'b', 'c']);
  });
  it('a studio grows down first, towards a square on screen: one office on the back wall, the next below it on the right wall', () => {
    const shape = (managers: number) => {
      const ids = Array.from({ length: managers }, (_, i) => `manager${i}`);
      const r = layoutFloor([{ ...proj('team', 0, 0), managers: ids }]).rooms.get('team')!;
      const on = (side: string): string[] => r.cabins.filter((c) => c.door.side === side).map((c) => c.owner);
      return { r, ids, back: on('S'), right: on('W'), left: on('E') };
    };
    // Before (all on the back wall up to three): 6 x 6.5, 10 x 6.5, 14 x 6.5, then 14 x 11.5, 15 x 11.5, 15 x 15.
    const sizes = [[6, 6.5], [8, 11.5], [10, 11.5], [10, 15], [14, 15], [14, 18.5]];
    const walls = [[1, 0, 0], [1, 1, 0], [2, 1, 0], [2, 2, 0], [3, 2, 0], [3, 3, 0], [3, 3, 1], [3, 4, 1]];
    for (let managers = 1; managers <= 16; managers++) {
      const { r, ids, back, right, left } = shape(managers);
      expect(r.cabins.map((c) => c.owner).sort()).toEqual([...ids].sort());
      if (managers <= sizes.length) expect([r.w, r.d], `${managers} offices`).toEqual(sizes[managers - 1]);
      if (managers <= walls.length) expect([back.length, right.length, left.length], `${managers} offices`).toEqual(walls[managers - 1]);
      // From two offices on, never more than a third wider or taller than a square on screen (16 pixels a unit across, 12 deep).
      const aspect = (16 * r.w) / (12 * r.d);
      if (managers > 1) { expect(aspect, `${managers} offices`).toBeGreaterThan(0.75); expect(aspect, `${managers} offices`).toBeLessThan(1.35); }
      // The back offices, then the aisle their doors open onto; the side columns start below it.
      expect(new Set(r.cabins.filter((c) => c.door.side === 'S').map((c) => c.z)).size).toBe(1);
      expect(r.officeZ - Math.max(...r.cabins.filter((c) => c.door.side === 'S').map((c) => c.z + c.d))).toBe(CORRIDOR);
      for (const c of r.cabins) { expect(c.x).toBeGreaterThan(r.x); expect(c.x + c.w).toBeLessThan(r.x + r.w); expect(c.z).toBeGreaterThan(r.z); expect(c.z + c.d).toBeLessThan(r.z + r.d); }
      // One more office never moves the others to another wall.
      if (managers > 1) {
        const before = shape(managers - 1);
        expect(back.slice(0, before.back.length)).toEqual(before.back);
        expect(right.slice(0, before.right.length)).toEqual(before.right);
        expect(left.slice(0, before.left.length)).toEqual(before.left);
      }
    }
  });
  it('benches hold four computers a side at most, and take one more row while that keeps the studio narrower and squarer', () => {
    for (const managers of [0, 1, 2, 3, 4, 6]) for (let assistants = 1; assistants <= 40; assistants++) {
      const s = sizeFor(assistants, 'project', managers), pairs = Math.ceil(assistants / 2);
      expect(s.cols).toBeLessThanOrEqual(4); expect(s.rows * s.cols).toBeGreaterThanOrEqual(pairs); expect((s.rows - 1) * s.cols).toBeLessThan(pairs);
      expect(s.d).toBeGreaterThanOrEqual(sizeFor(0, 'project', managers).d);
    }
    // One office: one bench row up to eight assistants, as before. Two offices and six assistants: two rows of two pairs, 12 x 16.5
    // (one row of three pairs would make it 14 x 11.5).
    expect(sizeFor(8, 'project', 1)).toMatchObject({ w: 10, d: 11.5, rows: 1, cols: 4 });
    expect(sizeFor(6, 'project', 2)).toMatchObject({ w: 12, d: 16.5, rows: 2, cols: 2 });
    expect(sizeFor(2, 'project', 2)).toMatchObject({ w: 10, d: 11.5, rows: 1, cols: 1 });
  });
  it('compact benches add rows as needed, while special rooms keep their furniture sizes', () => {
    expect(sizeFor(1, 'project')).toMatchObject({ w: 6, d: 6, cols: 1 });
    expect(sizeFor(4, 'project')).toMatchObject({ w: 6, d: 6 });
    expect(sizeFor(16, 'project').d).toBeGreaterThanOrEqual(sizeFor(8, 'project').d);
    expect(sizeFor(32, 'project').d).toBeGreaterThan(sizeFor(16, 'project').d);
    // An open space grows down as soon as a second row makes it narrower and squarer: before, eight pairs stood in one row (20 x 6).
    expect([4, 8, 12, 16, 20].map((seats) => { const g = sizeFor(seats, 'hotdesks'); return [g.rows, g.cols, g.w, g.d]; }))
      .toEqual([[1, 2, 8, 6], [2, 2, 8, 11], [2, 3, 8, 11], [2, 4, 10, 11], [3, 4, 10, 15]]);
    expect(sizeFor(0, 'break')).toMatchObject({ w: 13, d: 9 });
    const a = sizeFor(30, 'break'), b = sizeFor(80, 'break');
    expect(a.w * a.d).toBeGreaterThan(60);
    expect(b.w * b.d).toBeGreaterThan(a.w * a.d);
  });
  it('many small offices follow the back and side walls, never an interior grid', () => {
    const room = layoutFloor([{ ...proj('team', 0, 1), managers: Array.from({ length: 11 }, (_, i) => `m${i}`) }]).rooms.get('team')!;
    expect(room.cabins).toHaveLength(11);
    const back = room.cabins.filter((c) => c.door.side === 'S'), right = room.cabins.filter((c) => c.door.side === 'W'), left = room.cabins.filter((c) => c.door.side === 'E');
    expect([back.length, right.length, left.length]).toEqual([4, 5, 2]);
    expect(new Set(back.map((c) => c.z)).size).toBe(1);
    for (const c of right) expect(c.x + c.w).toBe(room.x + room.w - 1);
    for (const c of left) expect(c.x).toBe(room.x + 1);
    // The side columns start below the back offices' aisle, one office against the next.
    for (const column of [right, left]) column.forEach((c, i) => expect(c.z).toBe(room.officeZ + i * 3.5));
    for (const c of room.cabins) expect(c).toMatchObject({ w: 3.5, d: 3.5 });
  });
  it('a large team keeps a room close to a square, wherever its assistants sit', () => {
    for (let managers = 4; managers <= 16; managers++) for (const assistants of [0, 1, 6]) {
      const room = layoutFloor([{ ...proj('team', 0, assistants), managers: Array.from({ length: managers }, (_, i) => `m${i}`) }]).rooms.get('team')!;
      // In pixels: 16 a unit across, 12 deep. Eleven offices on the back wall alone made a strip five times wider than deep.
      const aspect = (16 * room.w) / (12 * room.d);
      expect(aspect, `${managers} managers, ${assistants} assistants`).toBeGreaterThan(0.75);
      expect(aspect, `${managers} managers, ${assistants} assistants`).toBeLessThan(1.5);
      // Which wall an office lines depends on the team, never on its assistants.
      const sides = (a: number): string => layoutFloor([{ ...proj('team', 0, a), managers: Array.from({ length: managers }, (_, i) => `m${i}`) }]).rooms.get('team')!.cabins.map((c) => c.door.side).join();
      expect(sides(assistants)).toBe(sides(0));
    }
  });
  it('the benches sit in the open space between the offices, under the managers whose assistants sit there', () => {
    const managers = Array.from({ length: 11 }, (_, i) => `m${i}`);
    for (const owner of managers) {
      const room = layoutFloor([{ ...proj('team', 0, 2), managers, assistantOwners: [owner] }]).rooms.get('team')!;
      const cabin = room.cabins.find((c) => c.owner === owner)!, bench = room.benches[0];
      expect(room.benches).toHaveLength(1); expect(bench.pairs).toBe(1);
      // Between the side columns and their aisles, below the back aisle.
      expect(bench.x).toBeGreaterThanOrEqual(room.x + 6.5); expect(bench.x + 2).toBeLessThanOrEqual(room.x + room.w - 6.5);
      expect(bench.z).toBe(room.officeZ + 1);
      const door = cabin.door.side === 'S' ? cabin.x + cabin.w / 2 : cabin.door.side === 'W' ? cabin.x : cabin.x + cabin.w;
      const nearest = Math.max(room.x + 6.5 + 1, Math.min(room.x + room.w - 6.5 - 1, door));
      expect(Math.abs(bench.x + 1 - nearest)).toBeLessThanOrEqual(0.5);
    }
  });
  it('three managers and four assistants fit a 10 by 16.5 unit room, a bench of one pair a row beside the right offices', () => {
    const room = layoutFloor([{ ...proj('team', 0, 4), managers: ['a', 'b', 'c'], assistantOwners: ['a', 'a', 'b', 'c'] }]).rooms.get('team')!;
    expect(room).toMatchObject({ w: 10, d: 16.5, pairs: 2, rows: 2 });
    expect(room.benches.map((b) => b.pairs)).toEqual([1, 1]);
  });
  it('the width follows the aspect of the window', () => {
    const rooms = many(12);
    const wide = layoutFloor(rooms, 2.4), tall = layoutFloor(rooms, 1.2);
    expect(wide.width).toBeGreaterThan(tall.width);
    expect(wide.depth).toBeLessThan(tall.depth);
  });
  it('fits filled rows to different windows with bounded width adjustments and no extra desks', () => {
    for (const [w, h, dpr] of [[1600, 1000, 2], [1600, 1000, 1], [640, 420, 2], [1200, 800, 2]] as const) {
      const view = { width: w, height: h, dpr };
      for (const n of [1, 2, 3, 4, 6, 9, 14]) {
        const rooms = many(n, 4 + (n % 3) * 4), l = layoutFloor(rooms, w / h, view);
        for (const spec of rooms) {
          const r = l.rooms.get(spec.id)!, base = sizeFor(spec.seats, spec.kind);
          expect(r.d).toBe(base.d); expect(r.pairs).toBe(base.pairs);
          expect(r.w).toBeGreaterThanOrEqual(base.w); expect(r.w).toBeLessThanOrEqual(base.w + Math.max(3, Math.floor(base.w / 4)));
        }
        const fw = 80 + l.width * 16, fh = 104 + l.depth * 12, scale = fitScale(fw, fh, w, h, dpr);
        expect(fw * scale).toBeLessThanOrEqual(w); expect(fh * scale).toBeLessThanOrEqual(h);
        expect(coverage(fw, fh, view)).toBeGreaterThan(0);
        noOverlap(l);
      }
    }
  });
  it('special rooms retain their compact furniture size beside a taller project', () => {
    const rooms = [
      { ...proj('team', 0, 6), managers: ['a', 'b', 'c', 'd'] },
      ...['break', 'hotdesks', 'meeting'].map((kind, i) => ({ id: kind, kind, seats: 4, row: 0, order: i + 1 })),
    ];
    const l = layoutFloor(rooms, 8), project = l.rooms.get('team')!;
    for (const kind of ['hotdesks', 'meeting']) {
      const room = l.rooms.get(kind)!;
      const width = kind === 'meeting' ? 10 : 8;
      expect(room.w).toBeGreaterThanOrEqual(width); expect(room.w).toBeLessThanOrEqual(width + Math.max(3, Math.floor(width / 4)));
      expect(room.d).toBe(6);
      expect(room.d).toBeLessThan(project.d);
    }
    // The break room is the floor's living room: as deep as the tallest room and at least as wide (#137).
    const pause = l.rooms.get('break')!;
    expect(pause.d).toBe(project.d); expect(pause.w).toBeGreaterThanOrEqual(sizeFor(6, 'project', 4).w);
    noOverlap(l);
  });
  for (const managers of [1, 2, 4]) for (const assistants of [0, 3, 6]) {
    it(`${managers} managers and ${assistants} assistants keep the same compact size at every viewport`, () => {
      const room = { ...proj('team', 0, assistants), managers: Array.from({ length: managers }, (_, i) => `manager${i}`) };
      for (const view of [undefined, { width: 1500, height: 1000, dpr: 2 }, { width: 640, height: 420, dpr: 2 }]) {
        const placed = layoutFloor([room], 1.5, view).rooms.get(room.id)!;
        // Two offices: one on the back wall, one below it on the right wall; four: two and two.
        expect(placed).toMatchObject({ ...sizeFor(assistants, 'project', managers), pairs: Math.ceil(assistants / 2) });
        expect(placed.w).toBe(({ 1: { 0: 6, 3: 6, 6: 8 }, 2: { 0: 8, 3: 10, 6: 12 }, 4: { 0: 10, 3: 12, 6: 12 } } as Record<number, Record<number, number>>)[managers][assistants]);
        expect(new Set(placed.cabins.map((c) => c.z)).size).toBe(({ 1: 1, 2: 2, 4: 3 } as Record<number, number>)[managers]);
      }
    });
  }
  it('open spaces, meeting room and break room are rooms like the others, none overlaps', () => {
    const l = layoutFloor([
      { id: 'pause', row: 0, order: 0, seats: 12, kind: 'break' }, proj('p1', 1, 4), proj('p2', 2, 8),
      { id: 'desks', row: 0, order: 3, seats: 5, kind: 'hotdesks' }, { id: 'reunion', row: 0, order: 5, seats: 4, kind: 'meeting' },
    ]);
    expect(l.rooms.size).toBe(5);
    noOverlap(l);
  });
  it('is stable: same rooms, same plan', () => {
    const rooms = many(12);
    expect(JSON.stringify([...layoutFloor(rooms).rooms])).toBe(JSON.stringify([...layoutFloor(rooms).rooms]));
  });
});

describe('the break room (#137)', () => {
  it('café tables of 2 and 1 units fill a row, a unit apart, a unit of margin on each side', () => {
    expect(cafeRow(13)).toEqual([2, 1, 2, 1]);
    expect(cafeRow(15)).toEqual([2, 1, 2, 1, 2]);
    for (const w of [13, 15, 18, 21, 30]) {
      const row = cafeRow(w), used = row.reduce((a, b) => a + b, 0) + row.length - 1;
      expect(used, `width ${w}`).toBeLessThanOrEqual(w - 2);
      expect(used + 1 + (row.length % 2 === 0 ? 2 : 1), `width ${w}: one more table fits`).toBeGreaterThan(w - 2);
    }
  });
  it('grows by rows of café tables, the fewest that seat everyone, and widens as it deepens', () => {
    expect(sizeFor(0, 'break')).toMatchObject({ w: 13, d: 9 });
    expect(breakSpots(13, 9)).toBe(BREAK_FIXED_SPOTS + 12);
    let last = sizeFor(0, 'break');
    // The engine asks for spots by steps of 6 (capacity.ts).
    for (let seats = 6; seats <= 120; seats += 6) {
      const s = sizeFor(seats, 'break'), rows = cafeRows(s.d);
      expect(breakSpots(s.w, s.d), `${seats} on break`).toBeGreaterThanOrEqual(seats);
      expect(s.d).toBe(Math.ceil(BREAK_TOP + rows * CAFE_ROW));
      // One row fewer would not seat them all.
      if (rows > 1) { const d = Math.ceil(BREAK_TOP + (rows - 1) * CAFE_ROW); expect(breakSpots(Math.min(30, Math.max(13, Math.ceil(d * 0.75))), d)).toBeLessThan(seats); }
      expect(s.d).toBeGreaterThanOrEqual(last.d); expect(s.w).toBeGreaterThanOrEqual(last.w); expect(s.w).toBeLessThanOrEqual(30);
      last = s;
    }
  });
  it('is never smaller than the largest other room, and leaves the others as they are', () => {
    const specs = [{ ...proj('team', 0, 6), managers: ['a', 'b', 'c', 'd'] }, { id: 'pause', kind: 'break', seats: 6, row: 0, order: 1 }, proj('small', 2, 2)];
    const [team, pause, small] = roomSizes(specs);
    expect(team).toEqual(sizeFor(6, 'project', 4)); expect(small).toEqual(sizeFor(2, 'project'));
    expect(pause.w).toBeGreaterThanOrEqual(team.w); expect(pause.d).toBe(team.d);
    // Without another room, its own size.
    expect(roomSizes([{ id: 'pause', kind: 'break', seats: 40, row: 0, order: 0 }])[0]).toEqual(sizeFor(40, 'break'));
  });
});
