import { describe, expect, it } from 'vitest';
import { findPath, simplify, nearestFree, type Grid } from './astar.ts';

const grid = (rows: string[]): Grid => ({ cols: rows[0].length, rows: rows.length, data: Uint8Array.from(rows.join('').split('').map((c) => (c === '#' ? 0 : 1))) });

describe('A*', () => {
  it('finds the shortest path in a straight line', () => {
    const p = findPath(grid(['.....']), { i: 0, j: 0 }, { i: 4, j: 0 });
    expect(p?.length).toBe(5);
  });
  it('goes around a wall', () => {
    const rows = ['.#...', '.#.#.', '...#.', '.###.', '.....'];
    const p = findPath(grid(rows), { i: 0, j: 0 }, { i: 4, j: 0 });
    expect(p).not.toBeNull();
    for (const c of p!) expect(rows[c.j][c.i]).toBe('.');
  });
  it('returns null when everything is closed', () => {
    expect(findPath(grid(['.#.']), { i: 0, j: 0 }, { i: 2, j: 0 })).toBeNull();
  });
  it('does not cut corners', () => {
    const p = findPath(grid(['.#', '#.']), { i: 0, j: 0 }, { i: 1, j: 1 });
    expect(p).toBeNull();
  });
  it('accepts a blocked destination (a seat)', () => {
    expect(findPath(grid(['..#']), { i: 0, j: 0 }, { i: 2, j: 0 })?.length).toBe(3);
  });
  it('simplifies while keeping the turns', () => {
    const p = findPath(grid(['.....', '.....']), { i: 0, j: 0 }, { i: 4, j: 1 })!;
    expect(simplify(p).length).toBeLessThanOrEqual(p.length);
    expect(simplify(p)[0]).toEqual(p[0]);
  });
  it('finds the nearest free cell', () => {
    expect(nearestFree(grid(['#.#']), { i: 0, j: 0 })).toEqual({ i: 1, j: 0 });
  });
});
