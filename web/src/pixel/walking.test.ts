// Walking on the grid, on small grids written by hand: the cell under a point, the free cells, a route, the steps along it.
import { describe, expect, it } from 'vitest';
import { makeAgent } from './agent.ts';
import { cellOf, freeCell, go, nearestFree, step, unstick, wayLeft, type Walkable } from './walking.ts';

/** A grid from rows of text: '.' free, '#' blocked; one character a cell (half a unit), the grid starting at `x0`. */
function grid(rows: string[], x0 = 0): Walkable {
  const cols = rows[0].length, data = new Uint8Array(cols * rows.length);
  rows.forEach((row, j) => { for (let i = 0; i < cols; i++) data[j * cols + i] = row[i] === '#' ? 0 : 1; });
  return { x0, grid: { cols, rows: rows.length, data } };
}
const open = grid(['.....', '.....', '.....', '.....']);

describe('the cells of the floor', () => {
  it('finds the cell under a point, kept on the grid', () => {
    expect(cellOf(open, { x: 0.2, z: 0.2 })).toEqual({ i: 0, j: 0 });
    expect(cellOf(open, { x: 1.6, z: 1.1 })).toEqual({ i: 3, j: 2 });
    expect(cellOf(grid(['...'], -1), { x: -0.75, z: 0 })).toEqual({ i: 0, j: 0 });
    expect(cellOf(open, { x: -5, z: 99 })).toEqual({ i: 0, j: 3 });
  });
  it('tells a free cell from a blocked one, and finds the nearest free one', () => {
    const g = grid(['###..', '###..', '###..']);
    expect(freeCell(g, { i: 3, j: 0 })).toBe(true);
    expect(freeCell(g, { i: 1, j: 1 })).toBe(false);
    expect(nearestFree(g, { i: 3, j: 2 })).toEqual({ i: 3, j: 2 });
    expect(nearestFree(g, { i: 2, j: 1 })).toEqual({ i: 3, j: 0 });
    // Nothing free within 7 cells: the cell itself.
    expect(nearestFree(grid(['#########']), { i: 0, j: 0 })).toEqual({ i: 0, j: 0 });
  });
  it('moves a character off a blocked cell to the centre of the nearest free one', () => {
    const g = grid(['##.', '##.']), a = makeAgent('a', 'session', [], 0, { x: 0.3, z: 0.3 });
    unstick(g, a);
    expect([a.ux, a.uy]).toEqual([1.25, 0.25]);
    const b = makeAgent('b', 'session', [], 0, { x: 1.1, z: 0.6 });
    unstick(g, b);
    expect([b.ux, b.uy]).toEqual([1.1, 0.6]);
  });
});

describe('a walk', () => {
  it('takes the smoothed route to the place, then a last straight step to the seat', () => {
    const a = makeAgent('a', 'session', [], 0, { x: 0.25, z: 0.25 });
    expect(go(open, a, { x: 2.25, z: 0.25 }, 'seat', { x: 2.3, z: 0.1 })).toBe(true);
    // Collinear cells are dropped: one point at the end of the row, then the seat.
    expect(a.path).toEqual([{ x: 2.25, z: 0.25 }, { x: 2.3, z: 0.1 }]);
    expect([a.goal, a.pose, a.moving]).toEqual(['seat', 'stand', true]);
  });
  it('says when there is no way, and does not look for the same one again at once', () => {
    const walled = grid(['.#.', '.#.', '.#.']), a = makeAgent('a', 'session', [], 0, { x: 0.25, z: 0.25 });
    a.path = [{ x: 9, z: 9 }];
    expect(go(walled, a, { x: 1.25, z: 0.25 }, 'free', null)).toBe(false);
    expect([a.path, a.goal, a.moving]).toEqual([[], null, false]);
    expect(a.noWay?.cell).toBe(2);
    // The same destination is not searched for again while it waits: the grid opening in the meantime changes nothing.
    walled.grid.data.fill(1);
    expect(go(walled, a, { x: 1.25, z: 0.25 }, 'free', null)).toBe(false);
    expect(go(null, a, { x: 0, z: 0 }, 'free', null)).toBe(false);
  });
  it('measures the way left, from where the character stands', () => {
    const a = makeAgent('a', 'session', [], 0, { x: 0, z: 0 });
    expect(wayLeft(a)).toBe(0);
    a.path = [{ x: 3, z: 4 }, { x: 3, z: 6 }];
    expect(wayLeft(a)).toBe(7);
  });
  it('walks along the path at its speed, facing where it goes, and stops at its end', () => {
    const a = makeAgent('a', 'session', [], 0, { x: 0, z: 0 });
    a.path = [{ x: 1, z: 0 }, { x: 1, z: 2 }]; a.moving = true;
    step(a, 0.5, 1);
    expect([a.ux, a.uy, a.face, a.moving]).toEqual([0.5, 0, 'E', true]);
    step(a, 1, 1);
    expect([a.ux, a.uy, a.face, a.path.length]).toEqual([1, 0.5, 'S', 1]);
    step(a, 5, 1);
    expect([a.ux, a.uy, a.moving, a.path]).toEqual([1, 2, false, []]);
  });
});
