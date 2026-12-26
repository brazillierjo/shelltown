import { describe, expect, it } from 'vitest';
import type { Session } from '../core/client.ts';
import { P, type PKey } from './page-strings.ts';
import { wallGrid, wallOrder, wallPage } from './wall-model.ts';

const s = (id: string, hosted: boolean, archived = false): Session =>
  ({ id, archived, terminal: { hosted, screen: hosted ? 'idle' : null } }) as unknown as Session;

describe('terminals wall', () => {
  it('shows every conversation running in a terminal, and nothing else', () => {
    expect(wallOrder([], [s('a', true), s('b', false), s('c', true), s('d', true, true)])).toEqual(['a', 'c']);
  });
  it('keeps the panes where they are: a new one goes at the end, a gone one leaves its place to the next', () => {
    expect(wallOrder(['c', 'a'], [s('a', true), s('b', true), s('c', true)])).toEqual(['c', 'a', 'b']);
    expect(wallOrder(['c', 'a', 'b'], [s('a', true), s('b', true)])).toEqual(['a', 'b']);
  });
  it('puts up to three side by side, then splits each column in two', () => {
    expect(wallGrid(1)).toEqual({ cols: 1, rows: 1 });
    expect(wallGrid(3)).toEqual({ cols: 3, rows: 1 });
    expect(wallGrid(4)).toEqual({ cols: 2, rows: 2 });
    expect(wallGrid(5)).toEqual({ cols: 3, rows: 2 });
    expect(wallGrid(8)).toEqual({ cols: 4, rows: 2 });
    expect(wallGrid(40)).toEqual({ cols: 4, rows: 2 });
    expect(wallGrid(Number.NaN)).toEqual({ cols: 1, rows: 1 });
  });
  it('pages the terminals, every page with the grid of a full one', () => {
    // Ten terminals four by four: three pages, the last one with two, in the same two-by-two grid.
    expect(wallPage(10, 4, 0)).toEqual({ pages: 3, page: 0, from: 0, to: 4, grid: { cols: 2, rows: 2 } });
    expect(wallPage(10, 4, 2)).toEqual({ pages: 3, page: 2, from: 8, to: 10, grid: { cols: 2, rows: 2 } });
    // A page out of reach (terminals went away) comes back to the last one.
    expect(wallPage(5, 4, 7).page).toBe(1);
    // One page: the grid of what there is.
    expect(wallPage(2, 8, 0)).toEqual({ pages: 1, page: 0, from: 0, to: 2, grid: { cols: 2, rows: 1 } });
    expect(wallPage(0, 4, 3)).toEqual({ pages: 1, page: 0, from: 0, to: 0, grid: { cols: 1, rows: 1 } });
  });
  it('has all its words', () => {
    const keys: PKey[] = ['wallTitle', 'wallPerPage', 'wallPerPageN', 'wallPrev', 'wallNext', 'wallPageOf', 'wallEmpty', 'wallOpen', 'wallClose'];
    for (const k of keys) expect(P(k, { n: 2, p: 1 }), k).toBeTruthy();
  });
});
