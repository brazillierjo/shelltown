// Choosing an agent with the keyboard: the reading order (Tab), the nearest one in a direction (the arrows), where they start.
import { describe, expect, it } from 'vitest';
import { makeAgent, type PxAgent } from './agent.ts';
import { closestTo, nextToward, readingOrder } from './focus.ts';

const agent = (id: string, x: number, z: number, roomId: string | null = null, kind: PxAgent['kind'] = 'session'): PxAgent =>
  ({ ...makeAgent(id, kind, [], 0, { x, z }), roomId });

describe('the reading order', () => {
  it('goes room by room, top to bottom then left to right, then by place in the room', () => {
    const rooms = new Map([['top-right', { x: 10, z: 0 }], ['top-left', { x: 0, z: 0 }], ['below', { x: 0, z: 8 }]]);
    const list = [agent('d', 1, 9, 'below'), agent('c', 11, 1, 'top-right'), agent('b', 2, 2, 'top-left'), agent('a', 1, 2, 'top-left'), agent('e', 3, 1, 'top-left')];
    expect(readingOrder(list, rooms)).toEqual(['e', 'a', 'b', 'c', 'd']);
  });
  it('leaves out the assistants, the avatar, the cat and those walking out; an id breaks a tie', () => {
    const gone = { ...agent('gone', 0, 0), gone: true };
    const list = [agent('z', 1, 1), agent('y', 1, 1), agent('sub', 0, 0, null, 'sub'), agent('me', 0, 0, null, 'player'), agent('cat', 0, 0, null, 'cat'), gone];
    expect(readingOrder(list, undefined)).toEqual(['y', 'z']);
  });
});

describe('the arrows', () => {
  const left = agent('left', 0, 5), right = agent('right', 10, 5), up = agent('up', 5, 0), far = agent('far', 20, 5), aside = agent('aside', 8, 9);
  const all = [left, right, up, far, aside];
  const from = agent('from', 5, 5);
  it('start from the agent nearest the view\'s centre', () => {
    expect(closestTo(all, 9, 6)).toBe(right);
    expect(closestTo(all, 0, 0)).toBe(left);
  });
  it('go to the nearest agent ahead, a step aside costing twice a step ahead', () => {
    expect(nextToward([...all, from], from, 'right')).toBe(right);
    expect(nextToward([...all, from], from, 'left')).toBe(left);
    expect(nextToward([...all, from], from, 'up')).toBe(up);
    expect(nextToward([...all, from], from, 'down')).toBe(aside);
    expect(nextToward([...all, from], right, 'right')).toBe(far);
  });
  it('find none past the last one', () => {
    expect(nextToward(all, far, 'right')).toBeNull();
    expect(nextToward(all, up, 'up')).toBeNull();
  });
});
