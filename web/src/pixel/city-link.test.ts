// The city picture as the world draws it (issue #135): what it is made of on the way to Manhattan, and when it is drawn again.
// The island's raster and the office are stand-ins: only the calls are counted.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CityView } from './city/city.ts';
import { CityWeather, DEMO_READING } from './city/weather.ts';
import { CityLink, cityMix } from './city-link.ts';
import { DIRECTIONS } from './directions.ts';
import { PixelRig } from './rig.ts';

beforeEach(() => { vi.stubGlobal('window', { innerWidth: 1280, innerHeight: 800, devicePixelRatio: 2, matchMedia: () => ({ matches: false }) }); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('the way to Manhattan', () => {
  it('dissolves the office early, brings the island in larger and settles it on whole device pixels', () => {
    expect(cityMix(0)).toEqual({ city: 0, grow: 1.12, office: 1, lock: 0 });
    expect(cityMix(1)).toEqual({ city: 1, grow: 1, office: 0, lock: 1 });
    expect(cityMix(0.6).office).toBe(0); expect(cityMix(0.25).city).toBe(0); expect(cityMix(0.5).lock).toBe(0);
    let prev = cityMix(0);
    for (let i = 1; i <= 100; i++) {
      const m = cityMix(i / 100);
      expect(m.city).toBeGreaterThanOrEqual(prev.city); expect(m.office).toBeLessThanOrEqual(prev.office); expect(m.grow).toBeLessThanOrEqual(prev.grow);
      expect(m.lock).toBeGreaterThanOrEqual(prev.lock);
      prev = m;
    }
  });
});

describe('the city picture', () => {
  it('is drawn again only when the camera moves, at the tick of falling snow, or when asked', () => {
    const rig = new PixelRig(); rig.homeS = 2; rig.glanceS = 1.5; rig.minS = 1;
    rig.zoom.x = rig.zoom.to = Math.log(rig.cityS);
    const draw = vi.fn(), city = { setup: vi.fn(), prebake: vi.fn(), draw } as unknown as CityView, weather = new CityWeather();
    const link = new CityLink(city, weather), office = vi.fn(), dir = { key: '1a', T: DIRECTIONS['1a'] };
    const ctx = { canvas: { width: 200, height: 160 }, setTransform: vi.fn(), fillRect: vi.fn(), beginPath: vi.fn(), rect: vi.fn(), fill: vi.fn(), globalAlpha: 1, fillStyle: '' } as unknown as CanvasRenderingContext2D;
    const frame = (t: number): void => link.draw(ctx, rig, 2, dir, t, office);
    // At rest in Manhattan: the island at rest, the office gone; nothing changes, nothing is drawn.
    frame(0); frame(0.5);
    expect(draw).toHaveBeenCalledTimes(1); expect(draw).toHaveBeenLastCalledWith(ctx, 1, 1); expect(office).not.toHaveBeenCalled();
    link.redraw(); frame(0.6); expect(draw).toHaveBeenCalledTimes(2);
    // Snow falls: once per weather tick (8 a second), still with reduced motion.
    weather.set(DEMO_READING);
    frame(0.6); frame(0.61); expect(draw).toHaveBeenCalledTimes(3);
    frame(0.8); expect(draw).toHaveBeenCalledTimes(4);
    rig.reduce = true; frame(0.9); frame(5); expect(draw).toHaveBeenCalledTimes(5);
    // On the way: the office dissolving over the island, drawn every frame while it shows.
    rig.reduce = false; rig.zoom.x = Math.log(0.6);
    frame(6); frame(6);
    expect(office).toHaveBeenCalledTimes(2); expect(office.mock.calls[0][0]).toBeGreaterThan(0); expect(office.mock.calls[0][0]).toBeLessThan(1);
    const [, alpha, grow] = draw.mock.calls.at(-1) as [unknown, number, number];
    expect(alpha).toBeGreaterThan(0); expect(alpha).toBeLessThan(1); expect(grow).toBeGreaterThan(1);
  });
});

describe('the weather over the city', () => {
  /** A context that records what the weather sets: its colours and alphas, in order; the drops and the fills are counted. */
  function recorder(width: number, height: number) {
    const alphas: number[] = [], styles: string[] = [];
    let alpha = 1, style = '';
    const ctx = {
      canvas: { width, height }, setTransform: vi.fn(), fillRect: vi.fn(), beginPath: vi.fn(), rect: vi.fn(), fill: vi.fn(),
      get globalAlpha() { return alpha; }, set globalAlpha(v: number) { alpha = v; alphas.push(v); },
      get fillStyle() { return style; }, set fillStyle(v: string) { style = v; styles.push(v); },
    };
    return { ctx, alphas, styles };
  }
  it('lays every drop with one colour and one fill per kind (snow, rain, both for sleet), not a change of state per drop', () => {
    const T = { cream: 'cream', ink: 'ink', haze: 'haze' }, weather = new CityWeather(), drops = Math.round((1600 * 1000) / 900);
    for (const [condition, alphas] of [['snow', [0.85, 1]], ['rain', [0.45, 1]], ['sleet', [0.85, 0.45, 1]], ['thunder', [0.2, 0.45, 1]]] as const) {
      const r = recorder(1600, 1000);
      weather.set({ ...DEMO_READING, condition });
      weather.draw(r.ctx as unknown as CanvasRenderingContext2D, 1, 1, false, 1, T);
      expect(r.ctx.rect, condition).toHaveBeenCalledTimes(drops);
      expect(r.ctx.fill, condition).toHaveBeenCalledTimes(alphas.length - 1 - (condition === 'thunder' ? 1 : 0));
      expect(r.alphas.map((a) => Math.round(a * 100) / 100), condition).toEqual(alphas);
      expect(r.styles, condition).toEqual(condition === 'thunder' ? ['ink', 'cream'] : ['cream']);
    }
  });
});
