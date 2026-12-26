// Where the floor's things are on the window, with a camera set by hand: the mapping both ways, the boxes, what is under a point.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Session } from '../core/client.ts';
import type { FloorLayout } from '../sim/layout.ts';
import { makeAgent, makeCat } from './agent.ts';
import type { MemoryCabinet } from './memory-board.ts';
import * as N from './nyc.ts';
import type { PixelPlan } from './plan.ts';
import { PixelRig } from './rig.ts';
import { agentAt, agentPositions, agentScreens, catAt, floorView, memoryScreens, plaqueRects, roomAtPoint, roomScreen, toFloor, toScreen, viewRect, wholeFloorInView } from './screen.ts';

// The engine places the floor's things from the plan's geometry (its left margin, 20 px here), as the camera does.
beforeEach(() => { vi.stubGlobal('window', { innerWidth: 1000, innerHeight: 800, devicePixelRatio: 1, matchMedia: () => ({ matches: false }) }); N.setGeom(400, 300, 20); });
afterEach(() => { vi.unstubAllGlobals(); N.setGeom(480, 272, 0); });

/** A camera at scale 2, centred on the floor point (100, 92 + 24), in a 1000 × 800 window. */
function camera(): PixelRig {
  const rig = new PixelRig();
  rig.geom = { fw: 400, fh: 300, ox: 20 };
  rig.zoom.x = Math.log(2); rig.minS = 1;
  rig.cx.x = (100 - 20) / N.U; rig.cz.x = 24 / N.D;
  return rig;
}
const plan = {
  rooms: new Map([
    ['a', { id: 'a', x: 0, z: 0, w: 4, d: 3, plaque: { x: 30, y: 60, w: 20, h: 6 } }],
    ['b', { id: 'b', x: 6, z: 0, w: 4, d: 3, plaque: null }],
  ]),
} as unknown as PixelPlan;

describe('the window and the floor', () => {
  it('map one onto the other at the camera\'s centre and scale', () => {
    const rig = camera();
    expect(toScreen(rig, 100, 116)).toEqual({ x: 500, y: 400 });
    expect(toScreen(rig, 110, 106)).toEqual({ x: 520, y: 380 });
    const p = toFloor(rig, 123, 456), back = toScreen(rig, p.px, p.py);
    expect(back.x).toBeCloseTo(123); expect(back.y).toBeCloseTo(456);
  });
  it('say which part of the floor the window shows (units)', () => {
    const v = viewRect(camera());
    expect(v.x0).toBeCloseTo((-150 - 20) / N.U); expect(v.x1).toBeCloseTo((350 - 20) / N.U);
    expect(v.z0).toBeCloseTo((-84 - N.FY) / N.D); expect(v.z1).toBeCloseTo((316 - N.FY) / N.D);
  });
});

describe('the boxes laid over the floor', () => {
  it('a plate, a cabinet and a room with its back wall, on the window', () => {
    const rig = camera();
    expect(plaqueRects(plan, rig)).toEqual([{ roomId: 'a', x: 360, y: 288, w: 40, h: 12 }]);
    expect(plaqueRects(null, rig)).toEqual([]);
    const cabinet: MemoryCabinet = { roomId: 'b', x0: 100, y0: 116, x1: 104, y1: 120 };
    expect(memoryScreens([cabinet], rig)).toEqual([{ roomId: 'b', x: 500, y: 400, w: 8, h: 8 }]);
    const top = toScreen(rig, N.sx(0), N.sy(0) - N.WALL_F), bottom = toScreen(rig, N.sx(4), N.sy(3));
    expect(roomScreen(plan, rig, 'a')).toEqual({ x: top.x, y: top.y, w: bottom.x - top.x, h: bottom.y - top.y });
    expect(roomScreen(plan, rig, 'nowhere')).toBeNull();
    rig.zoom.x = Math.log(0.5);
    expect(roomScreen(plan, rig, 'a')).toBeNull();
  });
});

describe('what is under a point', () => {
  it('the room, in the office only', () => {
    const rig = camera(), at = (x: number, z: number): { x: number; y: number } => toScreen(rig, N.sx(x), N.sy(z));
    expect(roomAtPoint(plan, rig, at(1, 1).x, at(1, 1).y)).toBe('a');
    expect(roomAtPoint(plan, rig, at(7, 2).x, at(7, 2).y)).toBe('b');
    expect(roomAtPoint(plan, rig, at(5, 1).x, at(5, 1).y)).toBeNull();
    rig.zoom.x = Math.log(0.5);
    expect(roomAtPoint(plan, rig, at(1, 1).x, at(1, 1).y)).toBeNull();
  });
  it('the agent in front where two overlap, an assistant\'s label, never one walking out', () => {
    const rig = camera(), feet = (x: number, z: number, dy = 0): [number, number] => { const p = toScreen(rig, N.sx(x), N.sy(z) + dy); return [p.x, p.y]; };
    const back = makeAgent('back', 'session', [], 0, { x: 2, z: 1 }), front = makeAgent('front', 'session', [], 0, { x: 2, z: 1.5 });
    const helper = makeAgent('helper', 'sub', [], 0, { x: 8, z: 1 }), gone = { ...makeAgent('gone', 'session', [], 0, { x: 5, z: 1 }), gone: true };
    const agents = new Map([back, front, helper, gone].map((a) => [a.id, a]));
    expect(agentAt(agents, [], rig, ...feet(2, 1.5, -5))).toBe('front');
    expect(agentAt(agents, [], rig, ...feet(2, 1, -22))).toBe('back');
    expect(agentAt(agents, [], rig, ...feet(5, 1, -5))).toBeNull();
    // The label floats above the assistant's head: pointed at, it is that assistant.
    const label = { id: 'helper', box: { x0: N.sx(8) - 8, y0: N.sy(1) - 34, x1: N.sx(8) + 8, y1: N.sy(1) - 28 } };
    expect(agentAt(agents, [label], rig, ...feet(8, 1, -31))).toBe('helper');
    expect(agentAt(agents, [], rig, ...feet(8, 1, -31))).toBeNull();
    rig.zoom.x = Math.log(0.5);
    expect(agentAt(agents, [label], rig, ...feet(2, 1.5, -5))).toBeNull();
  });
  it('the cat, for a pat, in the office only', () => {
    const rig = camera(), cat = makeCat({ x: 1, z: 1 }), at = (dx: number, dy: number): [number, number] => { const p = toScreen(rig, N.sx(cat.ux) + dx, N.sy(cat.uy) + dy); return [p.x, p.y]; };
    expect(catAt(cat, rig, ...at(0, -5))).toBe(true);
    expect(catAt(cat, rig, ...at(7, -5))).toBe(false);
    expect(catAt(cat, rig, ...at(0, -13))).toBe(false);
    expect(catAt(null, rig, ...at(0, -5))).toBe(false);
    rig.zoom.x = Math.log(0.5);
    expect(catAt(cat, rig, ...at(0, -5))).toBe(false);
  });
});

describe('what the interface reads of the floor', () => {
  const agents = new Map([
    ['s1', { ...makeAgent('s1', 'session', [], 0, { x: 1, z: 2 }), intent: { kind: 'wait', since: 0 } }],
    ['helper', makeAgent('helper', 'sub', [], 0, { x: 3, z: 2 })],
  ]);
  it('the agents and their assistants on screen, from this frame\'s feet', () => {
    const screenOf = new Map([['s1', { x: 10, y: 20, scale: 2 }], ['helper', { x: 30, y: 20, scale: 2 }], ['gone', { x: 0, y: 0, scale: 2 }]]);
    expect(agentScreens(screenOf, agents)).toEqual([{ id: 's1', sub: false, x: 10, y: 20, scale: 2 }, { id: 'helper', sub: true, x: 30, y: 20, scale: 2 }]);
  });
  it('the minimap\'s dots: the agents (not their assistants) and what they do, then the avatar', () => {
    const me = makeAgent('__player', 'player', [], 0, { x: 5, z: 6 });
    expect(agentPositions(agents.values(), me)).toEqual([{ id: 's1', x: 1, z: 2, state: 'wait' }, { id: '__player', x: 5, z: 6, state: 'player' }]);
    expect(agentPositions(agents.values(), null)).toHaveLength(1);
  });
  it('the minimap\'s plan: the floor\'s bounds, and each room with its agents and those who wait, archived ones left out', () => {
    const full = { ...plan, x0: -2, width: 12, depth: 9, rooms: new Map([...plan.rooms].map(([id, r]) => [id, { ...r, name: `room ${id}`, kind: 'project' }])) };
    const sessions = [
      { roomId: 'a', archived: false, waiting: null }, { roomId: 'a', archived: false, waiting: { kind: 'question' } },
      { roomId: 'a', archived: true, waiting: null }, { roomId: 'b', archived: false, waiting: null },
    ] as unknown as Session[];
    const view = floorView(full, null, sessions);
    expect([view.x0, view.width, view.depth]).toEqual([-2, 14, 9]);
    expect(view.rooms.map((r) => [r.id, r.name, r.sessions, r.wait, r.x2])).toEqual([['a', 'room a', 2, 1, 4], ['b', 'room b', 1, 0, 10]]);
    // Before the plan, the layout's size; before both, nothing.
    expect(floorView(null, { width: 20, depth: 7 } as FloorLayout, [])).toMatchObject({ x0: 0, width: 20, depth: 7, rooms: [] });
    expect(floorView(null, null, [])).toMatchObject({ width: 0, depth: 0 });
  });
  it('the whole floor in view: the map would only repeat the scene', () => {
    const p = { x0: -2, width: 12, depth: 9 } as PixelPlan;
    expect(wholeFloorInView(p, { x0: -2.4, z0: 0.4, x1: 11.6, z1: 8.6 })).toBe(true);
    expect(wholeFloorInView(p, { x0: -1, z0: 0, x1: 12, z1: 9 })).toBe(false);
    expect(wholeFloorInView(p, { x0: -2, z0: 0, x1: 12, z1: 8 })).toBe(false);
    expect(wholeFloorInView(null, { x0: 0, z0: 0, x1: 0, z1: 0 })).toBe(true);
  });
});
