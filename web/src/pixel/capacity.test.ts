// The floor laid out for the rooms' capacities: each room as big as the book says, the break room under its everyday name. How the
// book follows the sessions (rooms that grow at once and shrink later, cabins, benches) is driven in world.test.ts.
import { describe, expect, it } from 'vitest';
import type { Room } from '../core/client.ts';
import { t } from '../core/i18n.ts';
import { layoutFloor } from '../sim/layout.ts';
import { layFloor, type CapBook } from './capacity.ts';

const room = (id: string, kind: string, order: number): Room => ({ id, kind, order, row: 0, name: `name of ${id}`, projectId: null, theme: 'bois' }) as unknown as Room;

describe('the floor laid out for the book', () => {
  const rooms = [room('p', 'project', 0), room('b', 'break', 1), room('d', 'hotdesks', 2)];
  const book: CapBook = new Map([['p', { cap: 2, lowSince: null, managers: ['s1'], assistantOwners: ['s1', 's1'] }], ['b', { cap: 12, lowSince: null, managers: [], assistantOwners: [] }]]);
  it('sizes each room as the book says (4 for a room it does not know yet), and names the special rooms as the interface does', () => {
    const { sources } = layFloor(rooms, book, { width: 1280, height: 720 }, 2);
    expect([...sources.values()].map((s) => [s.id, s.seats, s.name])).toEqual([['p', 2, 'name of p'], ['b', 12, t('room.break')], ['d', 4, t('room.hotdesks')]]);
  });
  it('lays the rooms out for the view, rounded down to 16 CSS pixels, with their cabins\' owners', () => {
    const { layout } = layFloor(rooms, book, { width: 1290, height: 729 }, 2);
    const same = layoutFloor([
      { id: 'p', row: 0, order: 0, seats: 2, kind: 'project', managers: ['s1'], assistantOwners: ['s1', 's1'] },
      { id: 'b', row: 0, order: 1, seats: 12, kind: 'break', managers: [], assistantOwners: [] },
      { id: 'd', row: 0, order: 2, seats: 4, kind: 'hotdesks', managers: undefined, assistantOwners: undefined },
    ], 1.75, { width: 1280, height: 720, dpr: 2 });
    expect(layout).toEqual(same);
  });
});
