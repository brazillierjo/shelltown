// The characters' shapes and the small rules of their places: who an id works for, a new character, a desk let go, the avatar's keys.
// The rules that need a whole floor (cabins, benches, break spots) are driven in world.test.ts.
import { describe, expect, it } from 'vitest';
import { assistantId, teamOf } from '../core/team.ts';
import type { Session } from '../core/client.ts';
import { leadOf, makeAgent, makeCat } from './agent.ts';
import { walkAvatar } from './cast.ts';
import { deskSubs, leave, placeAtSeat, releaseDesk } from './desks.ts';
import type { Seat } from './plan.ts';
import type { Walkable } from './walking.ts';

describe('a character', () => {
  it('works for its own agent, or for the agent of the assistant it is', () => {
    expect(leadOf('s1')).toBe('s1');
    expect(leadOf(assistantId('s1', 'sub7'))).toBe('s1');
  });
  it('comes standing, facing the camera, at rest, with its phase drawn from its seed', () => {
    const a = makeAgent('s1', 'session', ['look'], 81, { x: 2, z: 3 });
    expect(a).toMatchObject({ id: 's1', kind: 'session', look: ['look'], ph: 10, ux: 2, uy: 3, face: 'S', pose: 'stand', cur: 'idle', moving: false, seat: null, spot: null, deskRoom: null, deskIdx: -1, alpha: 1, gone: false });
    expect(makeAgent('x', 'sub', [], 0, { x: 0, z: 0 }).path).not.toBe(a.path);
  });
  it('the cat comes asleep beside the elevator', () => {
    expect(makeCat({ x: 1, z: 1 })).toMatchObject({ id: '__cat', kind: 'cat', ux: 3.5, uy: 2.5, cur: 'sleep', face: 'E' });
  });
});

describe('the places', () => {
  const sub = (id: string, state: string) => ({ id, state, startedAt: 0, endedAt: null }) as unknown as Session['subagents'][number];
  it('gives a desk to every running assistant, and none while the assistants are hidden', () => {
    const team = teamOf([sub('a', 'running'), sub('b', 'done'), sub('c', 'running')]);
    expect(deskSubs(team, true).map((s) => s.id)).toEqual(['a', 'c']);
    expect(deskSubs(team, false)).toEqual([]);
  });
  it('seats a character at its seat, facing its screen, and lets the desk go', () => {
    const a = makeAgent('s1', 'session', [], 0, { x: 0, z: 0 });
    a.seat = { x: 4, z: 5, face: 'N' } as Seat; a.path = [{ x: 1, z: 1 }]; a.goal = 'seat'; a.moving = true;
    placeAtSeat(a);
    expect([a.ux, a.uy, a.pose, a.face, a.moving, a.path, a.goal]).toEqual([4, 5, 'sit', 'N', false, [], null]);
    a.deskRoom = 'r'; a.deskIdx = 2;
    releaseDesk(a);
    expect([a.deskRoom, a.deskIdx, a.seat]).toEqual([null, -1, null]);
  });
  it('a character that leaves frees its break spot and goes, once', () => {
    const a = makeAgent('s1', 'session', [], 0, { x: 0, z: 0 }), spot = { taken: 's1' } as NonNullable<typeof a.spot>;
    a.spot = spot;
    leave(null, a);
    expect([a.gone, a.spot, spot.taken]).toEqual([true, null, null]);
    a.spot = spot; spot.taken = 's1';
    leave(null, a);
    expect(spot.taken).toBe('s1');
  });
});

describe('the avatar', () => {
  const floor: Walkable = { x0: 0, grid: { cols: 4, rows: 2, data: new Uint8Array([1, 1, 1, 0, 1, 1, 1, 0]) } };
  it('walks by the keys held, says so, and gives up the walk it had', () => {
    const p = makeAgent('__player', 'player', [], 0, { x: 0.25, z: 0.25 });
    p.path = [{ x: 0.25, z: 0.75 }]; p.goal = 'free';
    expect(walkAvatar(floor, p, 0.1, new Set(['right']))).toBe(true);
    expect(p.ux).toBeCloseTo(0.57); expect([p.uy, p.face, p.moving, p.path, p.goal, p.cur]).toEqual([0.25, 'E', true, [], null, 'idle']);
  });
  it('stops at what blocks it, and slides along it', () => {
    const p = makeAgent('__player', 'player', [], 0, { x: 1.4, z: 0.25 });
    walkAvatar(floor, p, 0.1, new Set(['right', 'down']));
    expect(p.ux).toBe(1.4); expect(p.uy).toBeCloseTo(0.25 + 0.32 / Math.SQRT2);
  });
  it('without a key, follows its path, then rests', () => {
    const p = makeAgent('__player', 'player', [], 0, { x: 0.25, z: 0.25 });
    p.path = [{ x: 0.25, z: 0.75 }];
    expect(walkAvatar(floor, p, 1, new Set())).toBe(false);
    expect([p.uy, p.moving]).toEqual([0.75, false]);
    walkAvatar(floor, p, 1, new Set());
    expect(p.moving).toBe(false);
  });
});
