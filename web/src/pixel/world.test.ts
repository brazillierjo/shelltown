// Logic only: no app, canvas pixels or screenshots. Painting the floor is deliberately not exercised.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PixelWorld } from './world.ts';
import { Client, type Session, type Room } from '../core/client.ts';
import { Bus } from '../core/bus.ts';
import type { Transport } from '../core/transport.ts';
import { buildPlan } from './plan.ts';
import { CORRIDOR, layoutFloor } from '../sim/layout.ts';
import { DIRECTIONS } from './directions.ts';
import { D, FY, U } from './nyc.ts';
import * as N from './nyc.ts';
import { setDock, setDockLeft, setHudBands } from '../core/stage.ts';
import { CITY_STEP } from './city/frame.ts';

vi.mock('./plan.ts', async (original) => ({ ...await original<typeof import('./plan.ts')>(), bakePlan: vi.fn() }));
class Canvas extends EventTarget {
  width = 1; height = 1; style = {}; attrs = new Map<string, string>();
  context = { drawImage: vi.fn(), fillRect: vi.fn(), beginPath: vi.fn(), moveTo: vi.fn(), lineTo: vi.fn(), closePath: vi.fn(), fill: vi.fn() };
  getContext() { return this.context; }
  setAttribute(k: string, v: string) { this.attrs.set(k, v); }
  getAttribute(k: string) { return this.attrs.get(k); }
  setPointerCapture() {}
}
let win: EventTarget;
beforeEach(() => {
  // A day without a season (seasonal.ts): snow or fireworks in the bay window would be painted, on canvases that hold no picture.
  vi.useFakeTimers({ now: new Date(2026, 5, 15, 12) });
  win = Object.assign(new EventTarget(), { innerWidth: 1280, innerHeight: 800, devicePixelRatio: 2, matchMedia: () => ({ matches: false }) });
  vi.stubGlobal('window', win);
  vi.stubGlobal('document', { createElement: () => new Canvas(), activeElement: null, body: {}, documentElement: { style: { setProperty: () => {} } } });
  vi.stubGlobal('getComputedStyle', () => ({ getPropertyValue: (name: string) => name }));
});
afterEach(() => { setDock(0); setDockLeft(0); setHudBands(() => ({ top: 0, bottom: 0 })); vi.useRealTimers(); vi.unstubAllGlobals(); });
const session = (over: Partial<Session> = {}): Session => ({ id: 'agent', roomId: 'project', state: 'working', archived: false, waiting: null, stateSince: 0, appearanceSeed: 7, subagents: [], currentTool: null, persona: null, source: 'local', ...over } as Session);
const subagent = (i: number): Session['subagents'][number] => ({ id: `sub${i}`, type: 'Explore', description: null, state: 'running', background: true, startedAt: 0, endedAt: null, currentTool: null, appearanceSeed: i + 3 });
function setup(rooms = [{ id: 'project', kind: 'project', seats: 4, row: 0, order: 0 }, { id: 'pause', kind: 'break', seats: 24, row: 0, order: 1 }]) {
  const client = new Client({ onStatus: () => () => {}, onLines: () => () => {}, onHostEvent: () => () => {} } as unknown as Transport, 'en');
  for (const r of rooms) client.model.rooms.set(r.id, { ...r, name: r.id, projectId: null, theme: 'bois' } as Room);
  const canvas = new Canvas(), world = new PixelWorld(canvas as unknown as HTMLCanvasElement, client, new Bus());
  // Private seams for simulation regression tests; rendering remains untested.
  const sim = world as any, T = JSON.parse(JSON.stringify(DIRECTIONS['1a']));
  sim.dir = { key: '1a', T };
  sim.plan = buildPlan(T, layoutFloor(rooms), new Map(rooms.map((r) => [r.id, { ...r, name: r.id, theme: 'bois' }])));
  return { world, sim, canvas, client };
}

/** A MacBook window at 2×: the floor of a few rooms, and the HUD's bands as the interface measures them. */
function macbook(world: PixelWorld): PixelWorld['rig'] {
  const r = world.rig;
  (win as any).innerWidth = 1512; (win as any).innerHeight = 945;
  r.width = 1512; r.height = 945; r.dpr = 2; r.geom = { fw: 560, fh: 428, ox: 88 }; r.homeS = r.fitScale(560, 428); r.glanceS = 1.5; r.minS = 1;
  r.office = { x0: 40, y0: FY - 20, x1: 520, y1: FY + 27 * D };
  setHudBands(() => ({ top: 90, bottom: 130 }));
  return r;
}
/** A tall window at 2× and a wide, short floor (two rooms side by side): the fit leaves a broad dark band, which used to sit all at the
 *  bottom. The rests: the fit at 1.5, the glance at 1, the overview at 0.5; the HUD's bands as the demo measures them. */
function wideShort(world: PixelWorld): PixelWorld['rig'] {
  const r = world.rig;
  (win as any).innerWidth = 1100; (win as any).innerHeight = 1080;
  r.width = 1100; r.height = 1080; r.dpr = 2; r.geom = { fw: 656, fh: 386, ox: 56 }; r.homeS = r.fitScale(656, 386); r.glanceS = 1; r.minS = 0.5;
  r.office = { x0: 8, y0: FY - 20, x1: 648, y1: FY + 282 };
  setHudBands(() => ({ top: 113, bottom: 126 }));
  return r;
}
/** A second of frames. */
const run = (r: PixelWorld['rig']): void => { for (let i = 0; i < 60; i++) r.update(1 / 60); };
/** The office on the screen (CSS px), as the picture shows it now. */
function onScreen(world: PixelWorld): { left: number; right: number; top: number; bottom: number } {
  const o = world.rig.office, a = (world as any).toScreen(o.x0, o.y0), b = (world as any).toScreen(o.x1, o.y1);
  return { left: a.x, right: b.x, top: a.y, bottom: b.y };
}
/** The whole floor (the sky and the building's margins included) on the screen. */
function floorOnScreen(world: PixelWorld): { left: number; right: number; top: number; bottom: number } {
  const g = world.rig.geom, a = (world as any).toScreen(0, 0), b = (world as any).toScreen(g.fw, g.fh);
  return { left: a.x, right: b.x, top: a.y, bottom: b.y };
}

describe('camera', () => {
  it('fits the computed floor with side corridors and passes all its bounds and room gaps to the mini-map', () => {
    const { world, sim, client } = setup();
    for (let i = 0; i < 4; i++) client.model.rooms.set(`extra${i}`, { ...client.model.rooms.get('project')!, id: `extra${i}`, order: i + 2 });
    for (const roomId of ['project', 'extra0', 'extra1', 'extra2', 'extra3']) {
      const s = session({ id: `manager:${roomId}`, roomId }); client.model.sessions.set(s.id, s);
    }
    sim.rebuild(true);
    const p = sim.plan, r = world.rig, fv = world.floorView();
    expect(r.geom).toEqual({ fw: p.fw, fh: p.fh, ox: p.ox });
    expect(r.office).toEqual({ x0: p.ox + p.x0 * U, y0: FY - 20, x1: p.ox + p.width * U, y1: FY + p.depth * D });
    expect(r.homeS).toBe(r.fitScale(p.fw, p.fh));
    expect(world.wholeFloorInView()).toBe(true);
    expect(fv.x0).toBe(p.x0); expect(fv.width).toBe(p.width - p.x0); expect(fv.depth).toBe(p.depth);
    let gaps = 0;
    for (let i = 0; i < fv.rooms.length; i++) {
      const a = fv.rooms[i];
      expect(a).toMatchObject({ x: p.rooms.get(a.id).x, z: p.rooms.get(a.id).z, w: p.rooms.get(a.id).w, d: p.rooms.get(a.id).d });
      const b = fv.rooms[i + 1];
      if (b !== undefined && a.z === b.z) { expect(b.x - a.x2).toBe(CORRIDOR); gaps++; }
    }
    expect(gaps).toBeGreaterThan(0);
    world.fill(); run(r);
    const f = floorOnScreen(world);
    expect(f.left).toBeGreaterThanOrEqual(8); expect(f.right).toBeLessThanOrEqual(r.width - 8);
    expect(f.top).toBeGreaterThanOrEqual(8); expect(f.bottom).toBeLessThanOrEqual(r.height - 8);
  });
  it('lands at the floor fit; zoom-out goes through the office\'s rests, then to Manhattan in one step, and zooming in comes back', () => {
    const { world, sim } = setup(); sim.rebuild(true);
    const r = world.rig, fit = r.s, settle = (): void => { for (let i = 0; i < 200; i++) r.update(0.016); };
    expect(r.auto).toBe(true); expect(fit).toBe(r.homeS); expect(r.minS).toBeLessThan(r.glanceS); expect(r.glanceS).toBeLessThan(fit);
    // The whole office, then its overview: still the office, nothing of Manhattan yet.
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(r.glanceS); expect(world.inCity()).toBe(false);
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(r.minS); expect(world.inCity()).toBe(false); expect(world.cityProgress()).toBe(0);
    // One step more: the whole island.
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(r.minS / CITY_STEP); expect(world.inCity()).toBe(true); expect(world.cityProgress()).toBeCloseTo(1);
    // At Manhattan, zooming out stays there; zooming in comes back to the overview, then through the office's rests to the fit.
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(r.cityS);
    r.zoomBy(2, null); settle(); expect(r.s).toBeCloseTo(r.minS); expect(world.inCity()).toBe(false); expect(world.cityProgress()).toBe(0);
    r.zoomBy(2, null); settle(); expect(r.s).toBeCloseTo(r.glanceS);
    r.zoomBy(2, null); settle(); expect(r.s).toBeCloseTo(fit); expect(r.auto).toBe(true);
    r.zoomBy(2, null); settle(); expect(r.s).toBeGreaterThan(fit); expect(r.auto).toBe(false);
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(fit); expect(r.auto).toBe(true);
  });
  it('rests on the whole office, then on an overview of the studio, between the fit and the city', () => {
    const { world, sim } = setup();
    const r = world.rig, settle = (): void => { for (let i = 0; i < 200; i++) r.update(0.016); };
    r.dpr = 2; r.homeS = 2; r.glanceS = 1.5; r.minS = 1; sim.fitView(true); sim.syncCity();
    expect(r.s).toBeCloseTo(2); expect(r.auto).toBe(true);
    // One step out: the whole floor, smaller than the window, still the office and no longer the fitted framing.
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(1.5); expect(world.inCity()).toBe(false); expect(r.auto).toBe(false);
    // The next one: the whole studio at half the fit, still the office (its agents stay clickable).
    r.zoomBy(0.5, null); settle(); expect(r.s).toBeCloseTo(1); expect(world.inCity()).toBe(false);
    // Then Manhattan; coming back stops on the overview and on the whole office before the fit.
    r.zoomBy(0.5, null); settle(); expect(world.inCity()).toBe(true); expect(r.s).toBeCloseTo(1 / CITY_STEP);
    r.zoomBy(2, null); settle(); expect(r.s).toBeCloseTo(1); expect(world.inCity()).toBe(false);
    r.zoomBy(2, null); settle(); expect(r.s).toBeCloseTo(1.5);
    r.zoomBy(2, null); settle(); expect(r.s).toBeCloseTo(2); expect(r.auto).toBe(true);
    // A conversation open: the overview stays reachable, Manhattan does not.
    r.locked = () => true; r.zoomTo(1); r.zoomBy(0.5, null); expect(r.cityTarget).toBe(false); r.locked = () => false;
    // From Manhattan, going back to the office lands on the fit, not on the smaller rests.
    r.zoomTo(1); r.zoomBy(0.5, null); settle(); world.enterOffice(); settle(); expect(r.s).toBeCloseTo(2);
  });
  it('shows the whole studio in full screen: its window wall and walls under the HUD top band, a thin margin, at the largest crisp scale', () => {
    const { world } = setup();
    const r = macbook(world);
    world.fill(); run(r);
    expect(r.framing).toBe('fill'); expect(r.auto).toBe(false);
    const f = floorOnScreen(world);
    // The whole floor (the window wall at the top, the walls), 8 px clear of the HUD's top band and of the window's edges, centred in
    // what they leave: the tools bar and the zoom box float over it and take no room (the bottom band, 130 px here, is ignored).
    expect(f.top).toBeGreaterThanOrEqual(90 + 8); expect(f.bottom).toBeLessThanOrEqual(945 - 8);
    expect(f.left).toBeGreaterThanOrEqual(8); expect(f.right).toBeLessThanOrEqual(1512 - 8);
    expect((f.left + f.right) / 2).toBeCloseTo(1512 / 2); expect((f.top + f.bottom) / 2).toBeCloseTo((90 + 8 + 945 - 8) / 2);
    // The largest whole-device-pixel scale that does so: half a CSS pixel more would not fit the studio in that space.
    expect(r.s * r.dpr).toBe(Math.round(r.s * r.dpr));
    const g = r.geom;
    expect(Math.max(g.fh * (r.s + 0.5) - (945 - 8 - 98), g.fw * (r.s + 0.5) - (1512 - 16))).toBeGreaterThan(0);
    // Moving the view leaves the full screen.
    r.zoomBy(2, null); expect(r.framing).not.toBe('fill');
  });
  it('centres the office at the fit, at its rests and on the way back, the studio in full screen: a wide, short floor no longer sits at the top', () => {
    const { world, sim } = setup();
    const r = wideShort(world); sim.fitView(true);
    // The space it is seen in: 24 px to the window's sides and bottom, 12 px under the HUD's top band (the floating bottom is ignored).
    const centred = (x: number): void => {
      const o = onScreen(world), f = floorOnScreen(world);
      expect((o.left + o.right) / 2).toBeCloseTo(x); expect((o.top + o.bottom) / 2).toBeCloseTo((113 + 12 + 1080 - 24) / 2);
      expect(f.top).toBeGreaterThan(0); expect(f.bottom).toBeLessThan(1080);
    };
    expect(r.s).toBe(1.5); centred(550);
    // Out to the glance and the overview, back to the fit; the zoom buttons and the square land on the same picture.
    for (const step of [0.5, 0.5, 2, 2]) { world.zoomBy(step); run(r); centred(550); }
    expect(r.s).toBe(1.5); expect(r.auto).toBe(true);
    // The square: the whole studio, centred in the stage less its thin margin.
    world.fill(); run(r); expect(r.s).toBe(1.5);
    const f = floorOnScreen(world);
    expect((f.left + f.right) / 2).toBeCloseTo(550); expect((f.top + f.bottom) / 2).toBeCloseTo((113 + 8 + 1080 - 8) / 2);
    world.zoomBy(0.5); run(r); expect(r.s).toBe(1); centred(550);
    world.zoomBy(2); run(r); expect(r.auto).toBe(true); centred(550);
    // With reduced motion the camera cuts to the same centred picture.
    r.reduce = true; world.zoomBy(0.5); r.update(1 / 60); expect(r.s).toBe(1); centred(550);
    world.zoomBy(2); r.update(1 / 60); centred(550); r.reduce = false;
    // A panel lies over the fit without moving it (a reflow keeps it too); a rest below the fit, zoomed to, centres in the stage it leaves.
    const fitted = [r.cx.to, r.cz.to];
    setDockLeft(300); sim.followStage(); sim.fitView(false); expect([r.cx.to, r.cz.to]).toEqual(fitted);
    world.zoomBy(0.5); run(r); centred((300 + 24 + 1100 - 24) / 2);
  });
  it('keeps the office centred at a rest below the fit when the plan is laid out again; closer in, the view stays put', () => {
    const { world, sim, client } = setup();
    for (let i = 0; i < 4; i++) client.model.rooms.set(`extra${i}`, { ...client.model.rooms.get('project')!, id: `extra${i}`, order: i + 2 });
    sim.rebuild(true);
    const r = world.rig, centred = (): void => {
      const o = onScreen(world);
      expect((o.left + o.right) / 2).toBeCloseTo(r.width / 2, 0); expect((o.top + o.bottom) / 2).toBeCloseTo(r.height / 2, 0);
    };
    world.zoomBy(0.5); run(r); expect(r.s).toBeLessThan(r.homeS); expect(r.framing).toBe('free'); centred();
    // Rooms go: the floor is smaller, the office would sit off-centre if the camera only kept inside the floor.
    for (let i = 0; i < 4; i++) client.model.rooms.delete(`extra${i}`);
    sim.rebuild(false); run(r);
    expect(r.s).toBeLessThan(r.homeS); centred();
    // Closer than the fit, the person's view is only kept inside the floor.
    world.fit(); run(r); world.zoomBy(2); run(r); expect(r.s).toBeGreaterThan(r.homeS); expect(r.framing).toBe('free');
    r.cx.to += 1; r.clampTarget(); run(r); const mine = [r.cx.to, r.cz.to];
    sim.rebuild(false); run(r); expect([r.cx.to, r.cz.to]).toEqual(mine);
  });
  it('keeps the whole floor in the window at the fit when it fills the height, and pins nothing to the top closer in', () => {
    const { world, sim } = setup();
    macbook(world); sim.fitView(true);
    // The floor stays whole in the window, the office as near the middle of its space as that allows (never above it).
    let f = floorOnScreen(world);
    const o = onScreen(world);
    expect(f.top).toBeGreaterThanOrEqual(-0.01); expect(f.bottom).toBeLessThanOrEqual(945.01);
    expect((o.top + o.bottom) / 2).toBeGreaterThanOrEqual((90 + 12 + 945 - 24) / 2 - 0.01); expect((o.left + o.right) / 2).toBeCloseTo(1512 / 2);
    // Closer than the fit, the view stays where the zoom put it: looking at the same point moves nothing, the floor's top is not pinned.
    const r = wideShort(world); sim.fitView(true); r.zoomBy(2, { x: 550, y: 700 }); run(r);
    const here = [r.cx.to, r.cz.to];
    r.panTo(r.cx.to, r.cz.to); expect([r.cx.to, r.cz.to]).toEqual(here);
    f = floorOnScreen(world); expect(r.s).toBe(2); expect(f.top).toBeGreaterThan(0); expect(f.bottom).toBeLessThanOrEqual(1080);
  });
  it('shrinks the office where its overview centres it on the way to Manhattan and back, in the stage the panels leave', () => {
    const { world, sim } = setup();
    const r = wideShort(world); sim.fitView(true);
    setDockLeft(300);
    world.zoomBy(0.5); world.zoomBy(0.5); run(r); expect(r.s).toBe(0.5);
    const overview = [r.cx.to, r.cz.to];
    // Into Manhattan: the camera's centre does not travel (the office does not go to a roof), the way there only grows.
    world.zoomBy(0.5);
    let last = 0;
    for (let i = 0; i < 60; i++) {
      r.update(1 / 60);
      expect([r.cx.x, r.cz.x]).toEqual(overview);
      expect(world.cityProgress()).toBeGreaterThanOrEqual(last); last = world.cityProgress();
    }
    expect(world.inCity()).toBe(true); expect(last).toBe(1);
    // And back: the overview's picture again, with no jump.
    world.zoomBy(2); run(r);
    expect(r.s).toBe(0.5); expect([r.cx.x, r.cz.x]).toEqual(overview); expect(world.inCity()).toBe(false);
  });
  it('fits the whole studio in full screen between the open panels, and frames it again when they open, close or are resized', async () => {
    const { world, sim } = setup(); await world.init();
    const r = macbook(world), panels = (left: number, right: number): void => { setDockLeft(left); setDock(right); sim.followStage(); run(r); };
    world.fill(); run(r); const whole = r.s;
    panels(320, 560);
    let f = floorOnScreen(world);
    expect(f.left).toBeGreaterThanOrEqual(320 + 8); expect(f.right).toBeLessThanOrEqual(1512 - 560 - 8);
    expect((f.left + f.right) / 2).toBeCloseTo((320 + 1512 - 560) / 2); expect(r.s).toBeLessThan(whole); expect(r.s * r.dpr).toBe(Math.round(r.s * r.dpr));
    // Dragging the conversation's edge narrows it: the studio follows; closing both panels gives it the whole window back.
    panels(320, 400); f = floorOnScreen(world); expect((f.left + f.right) / 2).toBeCloseTo((320 + 1512 - 400) / 2);
    panels(0, 0); f = floorOnScreen(world); expect(r.s).toBe(whole); expect((f.left + f.right) / 2).toBeCloseTo(1512 / 2);
    // A view the person framed (closer than the fit) is never touched.
    r.zoomBy(2, null); r.zoomBy(2, null); run(r); expect(r.framing).toBe('free'); const mine = [r.cx.to, r.cz.to, r.zoom.to];
    panels(320, 560); expect([r.cx.to, r.cz.to, r.zoom.to]).toEqual(mine);
    vi.stubGlobal('cancelAnimationFrame', () => {}); world.dispose();
  });
  it('glides to each zoom step with a strong ease-out, the point under the pointer still, and lands on a crisp scale', () => {
    const { world, sim } = setup();
    const r = macbook(world); r.framing = 'free'; r.zoom.to = Math.log(2); r.cx.to = 20; r.cz.to = 10; r.settle();
    const pointer = { x: 400, y: 300 }, under = (): { px: number; py: number } => sim.toInternal(pointer.x, pointer.y);
    const before = under();
    r.zoomBy(2, pointer);
    const target = Math.exp(r.zoom.to), scales: number[] = [];
    for (let i = 0; i < 30; i++) {
      r.update(1 / 60); scales.push(r.s);
      const p = under(); expect(p.px).toBeCloseTo(before.px, 6); expect(p.py).toBeCloseTo(before.py, 6);
    }
    expect(target).toBe(2.5);
    // Several pictures on the way, always closer, most of the way within the first third; then exactly on the target.
    const between = scales.filter((v) => v > 2 + 1e-3 && v < target - 1e-3);
    expect(between.length).toBeGreaterThanOrEqual(8);
    for (let i = 1; i < scales.length; i++) expect(scales[i]).toBeGreaterThanOrEqual(scales[i - 1]);
    expect((scales[5] - 2) / (target - 2)).toBeGreaterThan(0.7);
    expect(scales.at(-1)).toBe(target); expect(r.zoom.x).toBe(r.zoom.to); expect(r.cx.x).toBe(r.cx.to);
    // A step asked mid-way starts from the picture as it is, without a jump.
    r.zoomBy(0.5, pointer); r.update(1 / 60); const mid = r.s; r.zoomBy(0.5, pointer); r.update(0);
    expect(Math.abs(Math.log(r.s / mid))).toBeLessThan(1e-9);
    // A drag during a glide moves the view with the hand, at once.
    r.update(1 / 60); r.cx.to += 3; r.cx.snap(); r.update(1 / 60); expect(r.cx.x).toBe(r.cx.to);
    // A pan asked near a glide's end eases over a fresh one instead of jumping with what is left.
    run(r); r.zoomBy(2, pointer); for (let i = 0; i < 12; i++) r.update(1 / 60);
    const from = r.cx.x; r.panTo(from + 20, r.cz.to); const far = r.cx.to - from; r.update(1 / 60);
    expect((r.cx.x - from) / far).toBeLessThan(0.3); run(r); expect(r.cx.x).toBe(r.cx.to);
    // Out to the rests below the fit, the whole office stays centred whatever the anchor.
    r.zoomTo(r.homeS); run(r); r.zoomBy(0.5, { x: 1400, y: 100 }); const aimed = [r.cx.to, r.cz.to]; r.frame();
    expect([r.cx.to, r.cz.to]).toEqual(aimed);
  });
  it('glides the square and the buttons too; with reduced motion the camera cuts, and says so for the dissolve', () => {
    const { world } = setup();
    const r = macbook(world); r.framing = 'free'; r.zoom.to = Math.log(3); r.cx.to = 40; r.cz.to = 20; r.settle();
    world.fill(); r.update(1 / 60);
    expect(r.s).toBeLessThan(3); expect(r.s).toBeGreaterThan(1.5); run(r); expect(r.s).toBe(1.5);
    world.zoomBy(2); r.update(1 / 60); expect(r.s).toBeGreaterThan(1.5); expect(r.s).toBeLessThan(2);
    run(r); expect(r.s).toBe(2); world.zoomBy(2);
    r.settle(); r.reduce = true;
    world.zoomBy(0.5); expect(r.update(1 / 60)).toBe(true); expect(r.s).toBe(2);
    expect(r.update(1 / 60)).toBe(false);
    // A pan alone is no cut; the square is (its scale and its centre cut).
    r.panTo(10, 10); expect(r.update(1 / 60)).toBe(false);
    world.fill(); expect(r.update(1 / 60)).toBe(true);
  });
  it('goes straight back to the fitted office from Manhattan, and keeps the office while a conversation is open', () => {
    const { world, sim } = setup(); sim.rebuild(true);
    const r = world.rig, fit = r.s;
    r.zoomBy(0.5, null); r.zoomBy(0.5, null); r.zoomBy(0.5, null); for (let i = 0; i < 200; i++) r.update(0.016);
    expect(r.s).toBeCloseTo(r.cityS);
    world.enterOffice(); for (let i = 0; i < 200; i++) r.update(0.016);
    expect(r.s).toBeCloseTo(fit); expect(world.inCity()).toBe(false); expect(r.auto).toBe(true);
    // A conversation open: three steps out stop on the overview.
    r.locked = () => true; for (let k = 0; k < 3; k++) r.zoomBy(0.5, null);
    expect(r.cityTarget).toBe(false); expect(Math.exp(r.zoom.to)).toBeCloseTo(r.minS);
  });
  it('stays in Manhattan when the office is laid out again; falling rain or snow keeps the picture moving, unless motion is reduced', () => {
    const { world, sim, client } = setup(); sim.rebuild(true);
    const r = world.rig;
    r.zoomTo(r.minS); r.zoomBy(0.5, null); for (let i = 0; i < 200; i++) r.update(0.016);
    expect(world.cityAtRest()).toBe(true); expect(world.weatherMoving()).toBe(false);
    for (let i = 0; i < 4; i++) client.model.rooms.set(`extra${i}`, { ...client.model.rooms.get('project')!, id: `extra${i}`, order: i + 2 });
    sim.rebuild(false);
    expect(r.zoom.to).toBeCloseTo(Math.log(r.cityS)); expect(r.zoom.x).toBe(r.zoom.to); expect(world.cityProgress()).toBeCloseTo(1);
    world.weather.set({ city: 'New York', condition: 'snow', night: false, tempC: -2, at: 0 });
    expect(world.weatherMoving()).toBe(true); expect(world.cityAtRest()).toBe(false);
    r.reduce = true; expect(world.weatherMoving()).toBe(false); expect(world.cityAtRest()).toBe(true);
    // Fog stands still: nothing to pace.
    r.reduce = false; world.weather.set({ city: 'New York', condition: 'fog', night: false, tempC: 4, at: 0 });
    expect(world.weatherMoving()).toBe(false);
    // Back in the office, nothing falls in view.
    world.weather.set({ city: 'New York', condition: 'rain', night: false, tempC: 9, at: 0 });
    world.enterOffice(); for (let i = 0; i < 200; i++) r.update(0.016);
    expect(world.weatherMoving()).toBe(false);
  });
  it('looking at a room from Manhattan returns to the office', () => {
    const { world, sim } = setup(); sim.fitView(true); sim.syncCity();
    const r = world.rig;
    r.zoomBy(2, null); r.panTo(40, 30);
    r.zoomTo(r.minS); r.zoomBy(0.5, null); r.zoomBy(0.5, null); expect(r.cityTarget).toBe(true);
    expect(world.frameRoom('project')).toBe(true); expect(r.cityTarget).toBe(false); expect(r.framing).toBe('room');
    expect(r.zoom.to).toBeGreaterThanOrEqual(Math.log(r.minS));
    expect(world.frameRoom('nowhere')).toBe(false);
  });
  it('frames the room of the conversation the panel shows, beside the panel; the whole studio once the panel has gone', async () => {
    const { world, sim, client } = setup(); await world.init();
    client.model.sessions.set('agent', session());
    const r = macbook(world), events = (world as any).events as Bus<import('../core/appcontext.ts').AppEvents>;
    world.fill(); run(r);
    const room = sim.plan.rooms.get('project');
    const box = (): { left: number; right: number } => {
      const a = sim.toScreen(N.sx(room.x), N.sy(room.z) - N.WALL_F), b = sim.toScreen(N.sx(room.x + room.w), N.sy(room.z + room.d));
      return { left: a.x, right: b.x };
    };
    // The panel takes its width, then says what it shows: the agent's room, whole, centred in the stage beside it, on a crisp scale.
    setDock(560); events.emit('conversation-shown', { sessionId: 'agent', shown: true }); run(r);
    let b = box();
    expect(r.framing).toBe('room'); expect(b.left).toBeGreaterThanOrEqual(24 - 1); expect(b.right).toBeLessThanOrEqual(1512 - 560 - 24 + 1);
    expect((b.left + b.right) / 2).toBeCloseTo((1512 - 560) / 2, 0); expect(r.s * r.dpr).toBe(Math.round(r.s * r.dpr));
    // Its edge dragged: the room follows the stage.
    setDock(400); sim.followStage(); run(r); b = box();
    expect((b.left + b.right) / 2).toBeCloseTo((1512 - 400) / 2, 0);
    // Folded away: once the panel gave the room back, the whole studio, in one glide.
    events.emit('conversation-shown', { sessionId: 'agent', shown: false }); expect(r.framing).toBe('fill');
    setDock(0); sim.followStage(); run(r);
    let f = floorOnScreen(world); expect((f.left + f.right) / 2).toBeCloseTo(1512 / 2, 0);
    // Shown again, then closed while the stage does not change (another panel keeps it): the timer frames the whole studio anyway.
    events.emit('conversation-shown', { sessionId: 'agent', shown: true }); run(r); expect(r.framing).toBe('room');
    events.emit('conversation-shown', { sessionId: null, shown: false }); vi.advanceTimersByTime(300); run(r);
    f = floorOnScreen(world); expect(r.framing).toBe('fill'); expect((f.left + f.right) / 2).toBeCloseTo(1512 / 2, 0);
    // A view the person framed stays where they put it when the panel goes; a new focus frames the room again.
    events.emit('conversation-shown', { sessionId: 'agent', shown: true }); run(r);
    r.zoomBy(2, null); run(r); const mine = [r.cx.to, r.cz.to, r.zoom.to];
    events.emit('conversation-shown', { sessionId: 'agent', shown: false }); vi.advanceTimersByTime(300); run(r);
    expect([r.cx.to, r.cz.to, r.zoom.to]).toEqual(mine);
    events.emit('conversation-shown', { sessionId: 'agent', shown: true }); expect(r.framing).toBe('room');
    vi.stubGlobal('cancelAnimationFrame', () => {}); world.dispose();
  });
});

describe('a click on an agent opens its conversation; the camera waits for the panel', () => {
  const seat = (sim: any): void => {
    sim.agents.set('agent', { id: 'agent', kind: 'session', ux: 30, uy: 12, gone: false, pose: 'sit', seat: null, look: [], ph: 0, path: [], goal: null, final: null, roomId: 'project' });
    sim.openConversation = vi.fn();
  };
  const pose = (r: any): unknown[] => [r.cx.to, r.cz.to, r.zoom.to, r.framing];
  it('opens the conversation without moving the view, whatever the framing, and again for another agent', () => {
    const { world, sim } = setup(); seat(sim); sim.player = null;
    const r = world.rig;
    for (const framing of ['fit', 'fill', 'free'] as const) {
      r.framing = framing; r.cx.to = 200; r.cz.to = 40; r.zoom.to = Math.log(4);
      const before = pose(r);
      world.walkToAgent('agent', true); world.walkToAgent('agent', false); world.walkToAgent('agent', true);
      expect(pose(r)).toEqual(before); expect(sim.openConversation).toHaveBeenCalled();
    }
  });
  it('from outside the scene, a framed view moves only when the agent is out of it, by the smallest pan; fit and fill never move', () => {
    const { world, sim } = setup(); seat(sim);
    const r = world.rig, a = sim.agents.get('agent');
    r.width = 1000; r.height = 800; r.zoom.to = Math.log(4); r.framing = 'free';
    r.cx.to = a.ux; r.cz.to = a.uy - 1;
    world.focusAgent('agent'); expect(r.cx.to).toBe(a.ux); expect(r.cz.to).toBe(a.uy - 1);
    const sx = (): number => r.width / 2 + (a.ux - r.cx.to) * U * 4;
    (win as any).innerWidth = 1000; r.cx.to = a.ux - 600 / 4 / U;
    const was = sx(); world.focusAgent('agent');
    expect(sx()).toBeLessThan(was); expect(r.framing).toBe('free'); // the floor's edge may stop the pan short
    for (const framing of ['fit', 'fill'] as const) { r.framing = framing; r.cx.to = a.ux - 600 / 4 / U; const x = r.cx.to; world.focusAgent('agent'); expect(r.cx.to).toBe(x); }
  });
  it('keeps the agent it brings into view clear of the HUD bands, above and below', () => {
    const { world, sim } = setup(); seat(sim);
    const r = macbook(world), a = sim.agents.get('agent');
    r.zoom.to = Math.log(4); r.framing = 'free'; r.cx.to = a.ux;
    const sy = (): number => r.height / 2 + (a.uy - 1 - r.cz.to) * D * 4;
    const at = (y: number): void => { r.cz.to = a.uy - 1 - (y - r.height / 2) / D / 4; };
    // Under the status plate (band 90 px, 64 px of margin), though well inside the window: it comes down below the band.
    at(120); world.focusAgent('agent'); expect(sy()).toBeCloseTo(90 + 64);
    // Under the toolbar (band 130 px): it comes up above it.
    at(r.height - 100); world.focusAgent('agent'); expect(sy()).toBeCloseTo(r.height - 130 - 64);
    // Already clear of both: nothing moves.
    at(400); const z = r.cz.to; world.focusAgent('agent'); expect(r.cz.to).toBe(z);
  });
});

describe('compact floor regressions', () => {
  it('keeps the same spot across a rebuild even when the spot list has a different order', () => {
    const { sim, client } = setup(), s = session({ state: 'break' }); client.model.sessions.set(s.id, s);
    const a = sim.newAgent(s.id, 'session', [], 7, sim.plan.elevator, 'local');
    sim.takeSpot(a, true); const id = a.spot.id;
    sim.plan.spots.reverse(); sim.rebuild(false);
    expect(a.spot.id).toBe(id); expect(a.spot.taken).toBe(a.id); expect(a.ux).toBe(a.spot.x); expect(a.deskRoom).toBeNull();
  });
  it('a session arriving in wait or unknown walks to its desk first, then freezes there (never in the lobby)', () => {
    for (const state of ['waiting_answer', 'unknown'] as const) {
      const { sim, client } = setup(), s = session(state === 'unknown' ? { state: 'unknown' as Session['state'] } : { state: 'waiting_answer', waiting: { kind: 'question', permissionId: null, questionId: 'q', since: 0, queued: 0 } });
      client.model.sessions.set(s.id, s);
      sim.rebuild(true); sim.agents.clear(); sim.syncAgents(false);
      const a = sim.agents.get(s.id);
      for (let i = 0; i < 1200; i++) sim.tickAgents(0.05, 1000 + i * 50, i * 0.05);
      expect(a.pose, state).toBe('sit'); expect(a.moving).toBe(false);
      expect(a.ux).toBe(a.seat.x); expect(a.uy).toBe(a.seat.z); expect(a.cur).toBe(state === 'unknown' ? 'unknown' : 'wait');
    }
  });
  it('a resting agent with no free spot waits inside the break room, not by the elevator', () => {
    const { sim, client } = setup(), s = session({ state: 'break' }); client.model.sessions.set(s.id, s);
    sim.rebuild(true); sim.agents.clear(); sim.syncAgents(false);
    for (const p of sim.plan.spots) p.taken = 'someone';
    const a = sim.agents.get(s.id), room = sim.plan.rooms.get('pause');
    for (let i = 0; i < 1200; i++) sim.tickAgents(0.05, 1000 + i * 50, i * 0.05);
    expect(a.spot).toBeNull();
    expect(a.ux).toBeGreaterThan(room.x); expect(a.ux).toBeLessThan(room.x + room.w);
    expect(a.uy).toBeGreaterThan(room.z); expect(a.uy).toBeLessThan(room.z + room.d);
  });
  it('a manager keeps its own cabin through a repack and sits facing its monitor', () => {
    const { sim, client } = setup(), s = session(); client.model.sessions.set(s.id, s);
    sim.rebuild(true);
    const a = sim.agents.get(s.id);
    expect(a.seat.owner).toBe(s.id); expect(a.face).toBe('N');
    // Old indexes are not ownership: a rebuild finds the cabin by conversation ID.
    a.deskIdx = 1; sim.rebuild(false);
    expect(a.seat.owner).toBe(s.id); expect(a.pose).toBe('sit'); expect(a.face).toBe('N');
    expect(a.ux).toBe(a.seat.x); expect(a.uy).toBe(a.seat.z);
  });
  it("a subagent's assistant leaves as soon as no row says it works, and comes once (never in and out of the elevator)", () => {
    const { sim, client } = setup();
    const sub = (state: string) => ({ id: 'x1', type: 'Explore', description: null, state, background: true, startedAt: 0, endedAt: null, currentTool: null, appearanceSeed: 3 });
    const s = session({ subagents: [sub('running')] as Session['subagents'] }); client.model.sessions.set(s.id, s);
    sim.syncAgents(true);
    const helper = [...sim.agents.values()].find((x: { kind: string }) => x.kind === 'sub');
    expect(helper).toBeDefined(); helper.holdUntil = 0;
    sim.tickAgents(0.016, 1000, 1); expect(helper.gone).toBe(false);
    // The floor and the assistants' count read the same rule: one row at work is enough.
    s.subagents = [sub('stopped'), sub('running')] as Session['subagents'];
    sim.tickAgents(0.016, 1050, 1.05); expect(helper.gone).toBe(false);
    s.subagents = [sub('stopped'), sub('unknown')] as Session['subagents'];
    sim.tickAgents(0.016, 1100, 1.1); expect(helper.gone).toBe(true);
    sim.syncSubs(); expect([...sim.agents.values()].filter((x: { kind: string }) => x.kind === 'sub')).toHaveLength(1);
  });
  it('a seated agent on break gets up now and then to refill its mug, walks at the tick and keeps the office at rest (#137)', () => {
    const { world, sim, client } = setup(), s = session({ state: 'break' }); client.model.sessions.set(s.id, s);
    let clock = 1000; vi.spyOn(performance, 'now').mockImplementation(() => clock);
    sim.rebuild(true); const a = sim.agents.get(s.id), sp = a.spot;
    expect(sp.pose).not.toBe('stand'); expect(a.ux).toBe(sp.x);
    // With reduced motion, no refill: it stays in its chair.
    sp.act = 'mug'; world.rig.reduce = true; a.nextErrand = 0;
    sim.tickAgents(0.05, 100_000, 1); expect(a.errand).toBeUndefined(); expect(a.moving).toBe(false); expect(a.cur).toBe('mug');
    world.rig.reduce = false; a.nextErrand = 0;
    sim.tickAgents(0.05, 100_000, 1.05);
    expect(a.errand?.calm).toBe(true); expect(a.moving).toBe(true); expect(a.spot).toBe(sp);
    expect(sim.anyoneMoving()).toBe(false);
    const legs = new Set<string>();
    let { ux, uy } = a, t = 1.05;
    for (let i = 0; i < 4000 && a.errand !== undefined; i++) {
      clock += 50; t += 0.05; sim.tickAgents(0.05, 100_000 + i * 50, t);
      if (a.errand !== undefined) legs.add(a.errand.leg);
      if (a.errand?.leg === 'wait') expect(a.cur).toBe('mug');
      // A walk, never a jump: at most two ticks' worth of steps per frame.
      expect(Math.hypot(a.ux - ux, a.uy - uy)).toBeLessThanOrEqual(0.26); ({ ux, uy } = a);
      expect(sim.anyoneMoving()).toBe(false);
    }
    expect([...legs]).toEqual(['go', 'wait', 'back']);
    expect(a.errand).toBeUndefined(); expect(a.spot).toBe(sp); expect(a.pose).toBe(sp.pose); expect(a.face).toBe(sp.face);
    expect(a.ux).toBe(sp.x); expect(a.uy).toBe(sp.z);
    // The next refill waits a while.
    expect(a.nextErrand).toBeGreaterThan(clock);
  });
  it('two refills at once stand at different places of the counter, even with the same phase (#137)', () => {
    const { sim, client } = setup(), ids = ['ses_a', 'ses_b'];
    for (const id of ids) client.model.sessions.set(id, session({ id, state: 'break' }));
    let clock = 1000; vi.spyOn(performance, 'now').mockImplementation(() => clock);
    sim.rebuild(true);
    const [a, b] = ids.map((id) => sim.agents.get(id));
    b.ph = a.ph;
    for (const x of [a, b]) { x.spot.act = 'mug'; x.nextErrand = 0; }
    sim.tickAgents(0.05, 100_000, 1);
    expect(a.errand?.at).toBeDefined(); expect(b.errand?.at).toBeDefined(); expect(a.errand.at).not.toBe(b.errand.at);
    for (let i = 0; i < 4000 && (a.errand?.leg !== 'wait' || b.errand?.leg !== 'wait'); i++) { clock += 50; sim.tickAgents(0.05, 100_000 + i * 50, 1.05 + i * 0.05); }
    expect(a.errand?.leg).toBe('wait'); expect(b.errand?.leg).toBe('wait');
    expect(Math.hypot(a.ux - b.ux, a.uy - b.uy)).toBeGreaterThan(0.5);
  });
  it('an agent arriving on break queues at the counter briefly, then sits (#137)', () => {
    const { sim, client } = setup(), s = session(); client.model.sessions.set(s.id, s);
    let clock = 1000; vi.spyOn(performance, 'now').mockImplementation(() => clock);
    sim.rebuild(true); const a = sim.agents.get(s.id); s.state = 'break';
    sim.tickAgents(0.016, 100_000, 1);
    const sp = a.spot; expect(sp.pose).not.toBe('stand'); expect(a.errand?.calm).toBe(false); expect(a.errand?.leg).toBe('go');
    const legs = new Set<string>();
    for (let i = 0; i < 4000 && (a.errand !== undefined || a.moving); i++) { clock += 50; sim.tickAgents(0.05, 100_000 + i * 50, 1 + i * 0.05); if (a.errand !== undefined) legs.add(a.errand.leg); }
    expect([...legs]).toEqual(['go', 'wait', 'back']);
    expect(a.ux).toBe(sp.x); expect(a.uy).toBe(sp.z); expect(a.pose).toBe(sp.pose);
  });
  it('an idle agent releases its desk and walks in the corridor when no break spot is free', () => {
    const { sim, client } = setup(), s = session(); client.model.sessions.set(s.id, s);
    sim.rebuild(true); const a = sim.agents.get(s.id); s.state = 'break';
    for (const spot of sim.plan.spots) spot.taken = 'other';
    sim.tickAgents(0.016, 100000, 1);
    expect(a.seat).toBeNull(); expect(a.deskRoom).toBeNull(); expect(a.pose).toBe('stand'); expect(a.goal).toBe('free');
    sim.plan.spots[0].taken = null; sim.tickAgents(0.016, 100100, 1.1);
    expect(a.spot).not.toBeNull(); expect(a.goal).toBe('spot'); expect(a.seat).toBeNull();
  });
});

describe('an agent with work runs to its desk (#153)', () => {
  /** A typical floor: four project rooms and the break room. */
  const floor = [0, 1, 2, 3].map((i) => ({ id: `p${i}`, kind: 'project', seats: 4 + (i % 3), row: 0, order: i })).concat({ id: 'pause', kind: 'break', seats: 24, row: 0, order: 4 });
  /** An agent coming up by the elevator to the farthest room, in state `state` (the frames' wall clock starts at 1000). Its
   *  conversation started an hour before: an archive undone, a conversation resumed or taken over comes up as a new one does. */
  function arrival(state: Session['state'], reduce = false) {
    const { world, sim, client } = setup(floor), s = session({ roomId: 'p3', state, startedAt: -3_599_000 });
    client.model.sessions.set(s.id, s); sim.rebuild(true); sim.agents.clear(); sim.syncAgents(false); world.rig.reduce = reduce;
    return { sim, s, a: sim.agents.get(s.id) };
  }
  /** An agent of the office in state `state`, standing by the elevator but not arriving (seated at load, then walked off): the same
   *  way to the farthest room, without an arrival's hurry. */
  function inOffice(state: Session['state'], reduce = false) {
    const { world, sim, client } = setup(floor), s = session({ roomId: 'p3' });
    client.model.sessions.set(s.id, s); sim.rebuild(true); world.rig.reduce = reduce;
    const a = sim.agents.get(s.id), e = sim.plan.elevator;
    Object.assign(a, { ux: e.x, uy: e.z, pose: 'stand' }); Object.assign(s, { state, stateSince: 1000 });
    return { sim, s, a };
  }
  /** Frames at 60 a second until the agent sits, or `max` seconds; the seconds it took. */
  function untilSeated(sim: any, a: any, max: number, from = 0): number {
    let i = 0;
    for (; i < max * 60 && !(a.pose === 'sit' && a.goal === null); i++) sim.tickAgents(1 / 60, 1000 + (from + i / 60) * 1000, from + i / 60);
    return i / 60;
  }
  const question = { state: 'waiting_answer' as const, waiting: { kind: 'question', permissionId: null, questionId: 'q', since: 0, queued: 0 } };
  const tool = { state: 'tool' as const, currentTool: { icon: 'terminal', label: 'npm test', startedAt: 0 } };
  it('an agent coming up by the elevator sits within a couple of seconds, running, with a task or before its first one', () => {
    // Its CLI starting (unknown), the person typing its first task (idle), or a turn under way.
    for (const state of ['working', 'idle', 'unknown'] as const) {
      const { sim, a } = arrival(state);
      sim.tickAgents(1 / 60, 1000, 0);
      expect(a.moving, state).toBe(true); expect(a.run, state).toBeGreaterThan(2);
      expect(untilSeated(sim, a, 10), state).toBeLessThan(2.5);
      expect(a.run, state).toBeUndefined(); expect(a.arriving, state).toBeUndefined();
      if (state === 'working') expect(a.cur).toBe('type');
    }
  });
  it('an idle agent of the office keeps the calm walk to its desk; a question waiting or a tool running hurries it', () => {
    const idle = inOffice('idle');
    idle.sim.tickAgents(1 / 60, 1000, 0);
    expect(idle.a.moving).toBe(true); expect(idle.a.goal).toBe('seat'); expect(idle.a.run).toBeUndefined();
    expect(untilSeated(idle.sim, idle.a, 60)).toBeGreaterThan(5);
    for (const over of [question, tool]) {
      const { sim, s, a } = inOffice('idle');
      Object.assign(s, over);
      sim.tickAgents(1 / 60, 1000, 0); expect(a.run, over.state).toBeGreaterThan(2);
    }
  });
  it('an agent that gets work on its way starts running there', () => {
    const { sim, s, a } = inOffice('idle');
    for (let i = 0; i < 60; i++) sim.tickAgents(1 / 60, 1000 + i * 16, i / 60);
    expect(a.moving).toBe(true); expect(a.run).toBeUndefined();
    s.state = 'working'; sim.tickAgents(1 / 60, 2000, 1);
    expect(a.run).toBeGreaterThan(2); expect(untilSeated(sim, a, 10, 1)).toBeLessThan(2.5);
  });
  it('a turn that ends on its way does not slow it down: it runs on to its chair', () => {
    const { sim, s, a } = inOffice('working');
    sim.tickAgents(1 / 60, 1000, 0);
    const run = a.run; expect(run).toBeGreaterThan(2);
    s.state = 'done'; s.stateSince = 1016;
    sim.tickAgents(1 / 60, 1016, 1 / 60); expect(a.run).toBe(run);
    expect(untilSeated(sim, a, 10, 2 / 60)).toBeLessThan(2.5);
  });
  it('with reduced motion, an agent with work or coming up is at its desk at once, without running; an idle one of the office still walks', () => {
    for (const state of ['working', 'idle'] as const) {
      const { sim, a } = arrival(state, true);
      sim.tickAgents(1 / 60, 1000, 0);
      expect(a.pose, state).toBe('sit'); expect([a.ux, a.uy], state).toEqual([a.seat.x, a.seat.z]);
      expect(a.run, state).toBeUndefined();
      if (state === 'working') expect(a.cur).toBe('type');
    }
    const busy = inOffice('working', true);
    busy.sim.tickAgents(1 / 60, 1000, 0);
    expect(busy.a.pose).toBe('sit'); expect(busy.a.run).toBeUndefined();
    const idle = inOffice('idle', true);
    idle.sim.tickAgents(1 / 60, 1000, 0);
    expect(idle.a.moving).toBe(true); expect(idle.a.pose).toBe('stand');
  });
  it('an agent that comes up for a break walks there calmly, and later to its desk calmly too: its arrival ended there', () => {
    const { sim, s, a } = arrival('break');
    sim.tickAgents(1 / 60, 1000, 0);
    expect(a.spot).not.toBeNull(); expect(a.arriving).toBeUndefined(); expect(a.moving).toBe(true); expect(a.run).toBeUndefined();
    Object.assign(s, { state: 'idle', stateSince: 1016 }); sim.tickAgents(1 / 60, 1016, 1 / 60);
    expect(a.goal).toBe('seat'); expect(a.run).toBeUndefined();
  });
  it('a walk to the break room and a walk out keep the calm pace', () => {
    const { sim, client } = setup(floor), s = session({ roomId: 'p3' }); client.model.sessions.set(s.id, s);
    sim.rebuild(true); const a = sim.agents.get(s.id);
    s.state = 'break'; sim.tickAgents(1 / 60, 100_000, 1);
    expect(a.moving).toBe(true); expect(a.goal).not.toBe('seat'); expect(a.run).toBeUndefined();
    s.state = 'working'; sim.tickAgents(1 / 60, 100_016, 1.016);
    expect(a.goal).toBe('seat'); expect(a.run).toBeGreaterThan(2);
    s.archived = true; sim.tickAgents(1 / 60, 100_032, 1.032);
    expect(a.gone).toBe(true); expect(a.run).toBeUndefined();
  });
  it('an assistant coming up for its task runs to its desk', () => {
    const { sim, client } = setup(floor), s = session({ roomId: 'p3' }); client.model.sessions.set(s.id, s);
    sim.rebuild(true); s.subagents = [subagent(0)]; sim.syncSubs(); sim.rebuild(false);
    const helper = [...sim.agents.values()].find((x: any) => x.kind === 'sub'); helper.holdUntil = 0;
    sim.tickAgents(1 / 60, 1000, 0); expect(helper.run).toBeGreaterThan(2);
    expect(untilSeated(sim, helper, 10)).toBeLessThan(2.5);
  });
});

describe('a room the engine removes', () => {
  it('stays drawn while its archived conversation\'s character walks out of it, then goes; a room nobody is in goes at once', async () => {
    const { world, sim, client } = setup();
    client.model.rooms.set('salon', { ...client.model.rooms.get('project')!, id: 'salon', kind: 'hotdesks', order: 2 });
    await world.init();
    const s = session({ roomId: 'salon' }); client.model.sessions.set(s.id, s);
    sim.rebuild(true);
    const a = sim.agents.get(s.id); a.holdUntil = 0;
    expect(sim.someoneIn('salon')).toBe(true);
    // Archived: the engine says so, then removes its room at once (what the client does with those two events).
    client.model.sessions.set(s.id, { ...s, archived: true });
    const room = client.model.rooms.get('salon')!; client.model.rooms.delete('salon'); client.bus.emit('room:removed', room);
    vi.advanceTimersByTime(100);
    // The character leaves from its desk, inside the room: the room is still in the plan.
    sim.tickAgents(0.016, 1000, 1);
    expect(a.gone).toBe(true); expect(sim.plan.rooms.has('salon')).toBe(true);
    // Another rebuild meanwhile (another room changed) keeps it.
    sim.rebuild(false); expect(sim.plan.rooms.has('salon')).toBe(true);
    // Walked out: the room goes at the next check.
    for (let i = 0; i < 400 && sim.someoneIn('salon'); i++) sim.tickAgents(0.05, 1000 + i * 50, 1 + i * 0.05);
    expect(sim.someoneIn('salon')).toBe(false);
    expect(sim.releaseRooms(performance.now())).toBe(true);
    sim.rebuild(false); expect(sim.plan.rooms.has('salon')).toBe(false);
    // Nobody in it (the character has left the floor, the larger break room is on its way out): removed, it goes with the next rebuild.
    for (let i = 0; i < 400 && sim.agents.has(s.id); i++) sim.tickAgents(0.05, 21000 + i * 50, 21 + i * 0.05);
    const pause = client.model.rooms.get('pause')!; client.model.rooms.delete('pause'); client.bus.emit('room:removed', pause);
    vi.advanceTimersByTime(100);
    expect(sim.plan.rooms.has('pause')).toBe(false);
  });
  it('lets go of a held room after a while even if someone stays in it, and keeps one that comes back', async () => {
    const { world, sim, client } = setup();
    await world.init();
    const s = session(); client.model.sessions.set(s.id, s);
    sim.rebuild(true);
    expect(sim.someoneIn('project')).toBe(true);
    const room = client.model.rooms.get('project')!; client.model.rooms.delete('project'); client.bus.emit('room:removed', room);
    expect(sim.releaseRooms(performance.now())).toBe(false);
    expect(sim.releaseRooms(performance.now() + 9000)).toBe(true);
    // Removed and held, then back (Undo): it is the engine's again.
    client.bus.emit('room:removed', room);
    client.model.rooms.set(room.id, room); client.bus.emit('room:changed', { room, added: true });
    expect(sim.releaseRooms(performance.now() + 9000)).toBe(false);
  });
});

describe('a click on an assistant', () => {
  it('opens its agent\'s conversation and says which assistant, from the assistant or from its "Assistant" label', async () => {
    const { world, sim, client, canvas } = setup();
    vi.stubGlobal('HTMLElement', class {});
    await world.init();
    const s = session({ subagents: [subagent(0)] }); client.model.sessions.set(s.id, s);
    sim.rebuild(true);
    const helper = [...sim.agents.values()].find((x: { kind: string }) => x.kind === 'sub');
    expect(helper).toBeDefined(); helper.holdUntil = 0;
    const opened: unknown[] = [];
    world.events.on('open-conversation', (e) => opened.push(e));
    const click = (p: { x: number; y: number }): void => {
      for (const type of ['pointerdown', 'pointerup']) canvas.dispatchEvent(Object.assign(new Event(type), { button: 0, clientX: p.x, clientY: p.y, pointerId: 1 }));
    };
    const X = N.sx(helper.ux), Y = N.sy(helper.uy);
    // On its body.
    click(sim.toScreen(X, Y - 6));
    expect(opened).toEqual([{ sessionId: s.id, subagentId: 'sub0' }]);
    // On its label, above its head (where the frame drew it).
    sim.labelHits = [{ id: helper.id, box: { x0: X - 8, y0: Y - 34, x1: X + 8, y1: Y - 28 } }];
    expect(world.agentAt(sim.toScreen(X, Y - 31).x, sim.toScreen(X, Y - 31).y)).toBe(helper.id);
    opened.length = 0;
    click(sim.toScreen(X, Y - 31));
    expect(opened).toEqual([{ sessionId: s.id, subagentId: 'sub0' }]);
    vi.stubGlobal('cancelAnimationFrame', () => {}); world.dispose();
  });
});

describe('managers and assistants', () => {
  it('a new conversation takes the next office, below the first one: the earlier ones keep theirs, whatever their ids', () => {
    const { sim, client } = setup();
    client.model.sessions.set('zeta', session({ id: 'zeta', startedAt: 1000 }));
    sim.rebuild(true);
    const wall = (id: string): string => sim.plan.rooms.get('project').cabins.find((c: { owner: string }) => c.owner === id).door.side;
    expect(wall('zeta')).toBe('S');
    client.model.sessions.set('alpha', session({ id: 'alpha', startedAt: 2000 }));
    sim.rebuild(false);
    expect(wall('zeta')).toBe('S'); expect(wall('alpha')).toBe('W');
  });
  it('adding a manager rebuilds cabin ownership even when the open desk capacity stays the same', () => {
    const { sim, client } = setup(), first = session(); client.model.sessions.set(first.id, first); sim.rebuild(true);
    const cap = sim.capBook.get('project').cap, second = session({ id: 'second' });
    client.model.sessions.set(second.id, second); sim.syncAgents(false);
    expect(sim.agents.get(second.id).seat).toBeNull();
    expect(sim.refreshCaps(1000)).toBe(true); expect(sim.capBook.get('project').cap).toBe(cap);
    sim.rebuild(false);
    const cabin = sim.plan.rooms.get('project').cabins.find((c: any) => c.owner === second.id);
    expect(sim.agents.get(second.id).seat).toBe(cabin.seat);
    first.state = 'done'; first.stateSince = 0;
    expect(sim.refreshCaps(1001)).toBe(false); // A completed turn changes neither the reserved offices nor the existing spare desks.
    sim.rebuild(false);
    expect(sim.plan.rooms.get('project').cabins.map((c: any) => c.owner)).toEqual([first.id, second.id]);
  });
  for (const count of [1, 2, 4]) {
    it(`${count} managers get reserved cabins and their assistants take the nearest free desks in the same room`, () => {
      const { sim, client } = setup();
      for (let i = 0; i < count; i++) {
        const s = session({ id: `manager${i}`, subagents: Array.from({ length: i + 3 }, (_, j) => subagent(j)) });
        client.model.sessions.set(s.id, s);
      }
      sim.rebuild(true);
      const room = sim.plan.rooms.get('project'), used = new Set<number>();
      expect(room.cabins).toHaveLength(count);
      for (const a of sim.agents.values()) {
        if (a.kind === 'session') { expect(a.seat.owner).toBe(a.id); expect(a.pose).toBe('sit'); continue; }
        if (a.kind !== 'sub') continue;
        const managerId = a.id.split(':')[1], cabin = room.cabins.find((c: any) => c.owner === managerId);
        const x = (cabin.door.x0 + cabin.door.x1) / 2, z = cabin.door.z;
        const free = room.seats.filter((s: any) => s.owner === undefined && !used.has(s.index));
        free.sort((a: any, b: any) => Math.hypot(a.x - x, a.z - z) - Math.hypot(b.x - x, b.z - z) || a.index - b.index);
        expect(a.seat).toBe(free[0]); expect(a.deskRoom).toBe('project'); expect(a.seat.owner).toBeUndefined();
        used.add(a.seat.index);
      }
      expect(used.size).toBe(Array.from({ length: count }, (_, i) => i + 3).reduce((a, b) => a + b, 0));
    });
  }
  it('a manager on break keeps its cabin and desk objects; assistants keep real desks and the manager returns to its own office', () => {
    const { sim, client } = setup(), s = session({ subagents: [subagent(0), subagent(1)] });
    client.model.sessions.set(s.id, s); sim.rebuild(true); sim.tickAgents(0.016, 1000, 0.5);
    const a = sim.agents.get(s.id), original = sim.plan.rooms.get('project').cabins[0], deco = original.seat.occ.deco;
    expect(deco).toBeDefined();
    s.state = 'break'; sim.tickAgents(0.016, 100000, 1); sim.rebuild(false); sim.tickAgents(0.016, 100050, 1.05);
    const cabin = sim.plan.rooms.get('project').cabins[0];
    expect(cabin.owner).toBe(s.id); expect(cabin.seat.occ.deco).toEqual(deco);
    expect(a.seat).toBeNull(); expect(a.spot).not.toBeNull();
    for (const helper of sim.agents.values()) if (helper.kind === 'sub') {
      expect(helper.seat).not.toBeNull(); expect(helper.seat.owner).toBeUndefined(); expect(helper.deskRoom).toBe('project');
    }
    s.state = 'working'; sim.tickAgents(0.016, 100100, 1.1);
    expect(a.seat).toBe(cabin.seat);
  });
  it('new assistants wait for real capacity, then all get desks, including more than eight for one manager', () => {
    const { sim, client } = setup(), s = session({ subagents: Array.from({ length: 4 }, (_, i) => subagent(i)) });
    client.model.sessions.set(s.id, s); sim.rebuild(true);
    const room = sim.plan.rooms.get('project'), capacity = room.seats.filter((s: any) => s.owner === undefined).length;
    const n = Math.max(12, capacity + 1);
    s.subagents = Array.from({ length: n }, (_, i) => subagent(i)); sim.syncSubs();
    expect([...sim.agents.values()].filter((a: any) => a.kind === 'sub' && a.seat === null).length).toBeGreaterThan(0);
    sim.rebuild(false);
    const helpers = [...sim.agents.values()].filter((a: any) => a.kind === 'sub');
    expect(helpers).toHaveLength(n); expect(new Set(helpers.map((a) => a.deskIdx)).size).toBe(n);
    for (const a of helpers) { expect(a.seat).not.toBeNull(); expect(a.seat.owner).toBeUndefined(); expect(a.deskRoom).toBe('project'); }
  });
  it('project desks follow the actual assistants, including immediately removing empty rows when they finish or are hidden', () => {
    const { sim, client, world } = setup(), s = session({ subagents: Array.from({ length: 6 }, (_, i) => subagent(i)) });
    client.model.sessions.set(s.id, s); sim.rebuild(true);
    const desks = (): any[] => sim.plan.rooms.get('project').seats.filter((seat: any) => seat.owner === undefined);
    expect(desks()).toHaveLength(6);
    s.subagents = s.subagents.slice(0, 3); sim.rebuild(false);
    expect(desks()).toHaveLength(4);
    world.setAssistants(false); sim.rebuild(false);
    expect(desks()).toHaveLength(0);
    world.setAssistants(true); sim.rebuild(false);
    expect(desks()).toHaveLength(4);
    for (const sub of s.subagents) sub.state = 'done';
    sim.rebuild(false);
    expect(desks()).toHaveLength(0);
    expect(sim.plan.rooms.get('project').cabins).toHaveLength(1);
  });
  it('eleven offices stay on the perimeter and a short bench follows the manager whose assistant is working', () => {
    const { sim, client } = setup();
    for (let i = 0; i < 11; i++) {
      const s = session({ id: `manager${i}`, subagents: i === 0 ? [subagent(0)] : [] }); client.model.sessions.set(s.id, s);
    }
    sim.rebuild(true);
    const room = sim.plan.rooms.get('project'), helpers = (): any[] => [...sim.agents.values()].filter((a: any) => a.kind === 'sub' && !a.gone);
    expect(room.d).toBe(25.5); expect(room.cabins.filter((c: any) => c.door.side === 'W')).toHaveLength(5);
    // The bench stands at the end of the open space nearest the manager's door: by its left column for the first back office.
    const near = (a: any): void => {
      const owner = a.id.split(':')[1], r = sim.plan.rooms.get('project'), cabin = r.cabins.find((c: any) => c.owner === owner);
      expect(Math.hypot(a.seat.x - (cabin.door.x0 + cabin.door.x1) / 2, a.seat.z - cabin.door.z)).toBeLessThan(5.5);
      const door = (cabin.door.x0 + cabin.door.x1) / 2, centre = r.x + r.w / 2;
      expect(Math.sign(a.seat.x - centre)).toBe(Math.sign(door - centre));
    };
    near(helpers()[0]);
    const sideOwner = room.cabins.find((c: any) => c.door.side === 'W').owner;
    client.model.sessions.get('manager0')!.subagents = [];
    client.model.sessions.get(sideOwner)!.subagents = [subagent(0)];
    sim.rebuild(false);
    expect(helpers()).toHaveLength(1); near(helpers()[0]);
  });
  it('an assistant already working is at its desk on load, like its manager; a new one walks in through the doors to its desk', () => {
    const { sim, client } = setup();
    for (let i = 0; i < 11; i++) client.model.sessions.set(`manager${i}`, session({ id: `manager${i}`, subagents: i === 0 ? [subagent(0)] : [] }));
    sim.rebuild(true);
    const helper = (n: number): any => [...sim.agents.values()].find((a: any) => a.id.endsWith(`sub${n}`));
    const first = helper(0);
    expect(first.seat).not.toBeNull(); expect(first.pose).toBe('sit');
    expect([first.ux, first.uy]).toEqual([first.seat.x, first.seat.z]); expect(first.holdUntil).toBe(0);
    // Later, a second one comes up by the elevator and walks to its own desk, through the room's door, never through a wall.
    client.model.sessions.get('manager0')!.subagents = [subagent(0), subagent(1)];
    sim.syncSubs(); sim.rebuild(false);
    const room = sim.plan.rooms.get('project'), second = helper(1);
    expect(second.seat).not.toBeNull(); expect(second.pose).not.toBe('sit');
    second.holdUntil = 0;
    let entered = false, frames = 0;
    for (; frames < 60 * 40 && !(second.pose === 'sit' && second.goal === null); frames++) {
      const was = second.uy >= room.z + room.d;
      sim.tickAgents(1 / 60, 1000 + frames, frames / 60);
      // Crossing the room's front wall happens in its doorway only.
      if (was && second.uy < room.z + room.d) { entered = true; expect(second.ux).toBeGreaterThanOrEqual(room.door.x0); expect(second.ux).toBeLessThanOrEqual(room.door.x1); }
    }
    expect(entered).toBe(true);
    expect(second.pose).toBe('sit'); expect([second.ux, second.uy]).toEqual([second.seat.x, second.seat.z]);
    expect(frames / 60).toBeLessThan(30);
  });
  for (const count of [4, 11]) it(`${count} managers walk through office doors in both directions, never through a sealed wall`, () => {
    const { sim, client } = setup();
    for (let i = 0; i < count; i++) { const s = session({ id: `manager${i}`, subagents: i === 0 ? [subagent(0)] : [] }); client.model.sessions.set(s.id, s); }
    sim.rebuild(true);
    const p = sim.plan, cabins = p.rooms.get('project').cabins;
    const checkWalls = (a: any): void => {
      for (const c of cabins) {
        if (a.ux < c.x || a.ux >= c.x + c.w || a.uy < c.z || a.uy >= c.z + c.d) continue;
        if (a.ux < c.x + 0.5 || a.ux >= c.x + c.w - 0.5) {
          expect(c.door.side).toBe(a.ux < c.x + 0.5 ? 'W' : 'E'); expect(a.uy).toBeGreaterThanOrEqual(c.door.z0); expect(a.uy).toBeLessThan(c.door.z1);
        }
        expect(a.uy).toBeGreaterThanOrEqual(c.z + 0.5);
        if (a.uy >= c.z + c.d - 0.5) {
          expect(c.door.side).toBe('S'); expect(a.ux).toBeGreaterThanOrEqual(c.door.x0); expect(a.ux).toBeLessThan(c.door.x1);
        }
      }
    };
    const walk = (a: any): void => {
      let steps = 0;
      while (a.moving && steps++ < 10000) { sim.step(a, 0.05, 2); checkWalls(a); }
      expect(a.moving).toBe(false); expect(steps).toBeLessThan(10000);
    };
    for (const cabin of cabins) {
      const a = sim.agents.get(cabin.owner);
      expect(sim.go(a, p.elevator, 'free', null)).toBe(true); walk(a);
      expect(sim.go(a, cabin.seat.approach, 'seat', { x: cabin.seat.x, z: cabin.seat.z })).toBe(true); walk(a);
    }
    const cabin = cabins[0], a = sim.agents.get(cabin.owner);
    for (let x = cabin.door.x0; x < cabin.door.x1; x += 0.5) {
      const c = sim.cellOf({ x, z: cabin.door.z - 0.25 }); p.grid.data[c.j * p.grid.cols + c.i] = 0;
    }
    expect(sim.go(a, p.elevator, 'free', null)).toBe(false); expect(a.path).toEqual([]); expect(a.moving).toBe(false);
  });
});

describe('office life (#82)', () => {
  const H = 3_600_000;
  const bash = (startedAt: number): Session['currentTool'] => ({ toolId: 't', name: 'Bash', label: 'Terminal', icon: 'terminal', mcpServer: null, startedAt, summary: null, toolUseId: null, subagentId: null });
  it('P2: an agent leans back over a tool running 20 s, at its desk, and types again when it returns', () => {
    const { sim, client } = setup(), s = session({ state: 'tool', currentTool: bash(0) }); client.model.sessions.set(s.id, s);
    sim.rebuild(true); const a = sim.agents.get(s.id);
    sim.tickAgents(0.016, 19_999, 1); expect(a.cur).toBe('type');
    sim.tickAgents(0.016, 20_000, 1.1); expect(a.cur).toBe('lean'); expect(a.pose).toBe('sit'); expect(a.seat.occ.cur).toBe('lean');
    s.state = 'working'; s.currentTool = null; s.stateSince = 30_000;
    sim.tickAgents(0.016, 30_000, 1.2); expect(a.cur).toBe('type');
  });
  it('P5: empty mugs after hours of work without a break, cleared by a break', () => {
    const { sim, client } = setup(), s = session({ state: 'working', stateSince: 0 }); client.model.sessions.set(s.id, s);
    sim.rebuild(true); const a = sim.agents.get(s.id), seat = a.seat;
    sim.tickAgents(0.016, H, 1); expect(seat.occ.mugs).toBe(0);
    sim.tickAgents(0.016, 3 * H, 1.1); expect(seat.occ.mugs).toBe(2);
    s.state = 'break'; s.stateSince = 3 * H; sim.tickAgents(0.016, 3 * H + 1000, 1.2);
    expect(a.wear.ms).toBe(0); expect(seat.occ.mugs).toBe(0);
  });
  const waiting = (): Session => session({ id: 'waits', state: 'waiting_answer', waiting: { kind: 'question', permissionId: null, questionId: 'q', since: 0, queued: 0 } });
  it('P11: the cat sits by the agent that has waited minutes, facing the room, and goes back to its life when the wait ends', () => {
    const { sim, client } = setup(), s = waiting(), other = session({ id: 'works' });
    client.model.sessions.set(s.id, s); client.model.sessions.set(other.id, other);
    sim.rebuild(true); const cat = sim.cat, seat = sim.agents.get(s.id).seat;
    sim.tickAgents(0.016, 60_000, 1); expect(sim.catWith).toBeNull();
    sim.catCheckAt = 0; sim.tickAgents(0.016, 180_000, 1.1); expect(sim.catWith).toBe(s.id);
    for (let i = 0; i < 4000 && cat.cur !== 'visit'; i++) sim.tickAgents(0.05, 180_000 + i * 50, 1.2 + i * 0.05);
    expect(cat.cur).toBe('visit'); expect(cat.face).toBe('S');
    expect(Math.abs(Math.abs(cat.ux - seat.x) - 1)).toBeLessThanOrEqual(0.25); expect(Math.abs(cat.uy - seat.z)).toBeLessThanOrEqual(0.5);
    s.state = 'working'; s.waiting = null; sim.catCheckAt = 0; sim.tickAgents(0.016, 400_000, 300);
    expect(sim.catWith).toBeNull(); expect(cat.cur).toBe('sit');
  });
  it('P11: with reduced motion the cat is simply there', () => {
    const { world, sim, client } = setup(), s = waiting(); client.model.sessions.set(s.id, s);
    sim.rebuild(true); world.rig.reduce = true; sim.catCheckAt = 0;
    sim.tickAgents(0.016, 180_000, 1);
    expect(sim.cat.cur).toBe('visit'); expect(sim.cat.moving).toBe(false);
  });
  it('P12: E and Space pet the cat and talk from the floor only, never from a focused button of the HUD (Space presses it)', async () => {
    const { world, sim, client, canvas } = setup(); client.model.sessions.set('agent', session());
    await world.init(); sim.rebuild(true); const cat = sim.cat;
    sim.player = { ux: cat.ux + 0.5, uy: cat.uy };
    const open = vi.spyOn(world, 'openConversation').mockImplementation(() => {});
    const press = (target: unknown, key: string): Event => {
      const e = Object.assign(new Event('keydown', { cancelable: true }), { key, metaKey: false, ctrlKey: false, altKey: false });
      Object.defineProperty(e, 'target', { value: target });
      win.dispatchEvent(e);
      return e;
    };
    const button = { tagName: 'BUTTON', isContentEditable: false };
    for (const key of [' ', 'e']) { expect(press(button, key).defaultPrevented).toBe(false); expect(sim.catPet).toBeNull(); }
    expect(press(canvas, ' ').defaultPrevented).toBe(true); expect(sim.catPet).not.toBeNull();
    sim.talkPrompt = { id: 'agent', x: 0, y: 0 };
    expect(press(button, ' ').defaultPrevented).toBe(false); expect(open).not.toHaveBeenCalled();
    expect(press(document.body, 'E').defaultPrevented).toBe(true); expect(open).toHaveBeenCalledWith('agent');
    vi.stubGlobal('cancelAnimationFrame', () => {}); world.dispose();
  });
  it('P12: a pat gives a roll (and a heart), a grumpy puff when it wakes the cat from a nap, then its life goes on', () => {
    const { sim, client } = setup(); client.model.sessions.set('agent', session());
    sim.rebuild(true); const cat = sim.cat;
    expect(cat.cur).toBe('sleep');
    sim.petCat(); expect(cat.cur).toBe('huff'); expect(sim.catPet.grumpy).toBe(true);
    sim.petCat(); expect(cat.cur).toBe('huff');
    sim.catPet.until = 0; sim.tickAgents(0.016, 1000, 1); expect(cat.cur).toBe('sit'); expect(sim.catPet).toBeNull();
    sim.petCat(); expect(cat.cur).toBe('roll'); expect(sim.catPet.grumpy).toBe(false);
  });
});
