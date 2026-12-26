// The camera's way to Manhattan on its own, with a window set by hand: its rest, its stops, how far along it is. The camera with a
// floor laid out is driven in world.test.ts.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CITY_STEP } from './city/frame.ts';
import { PixelRig } from './rig.ts';

beforeEach(() => { vi.stubGlobal('window', { innerWidth: 1280, innerHeight: 800, devicePixelRatio: 2, matchMedia: () => ({ matches: false }) }); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('the way to Manhattan', () => {
  const rig = (): PixelRig => { const r = new PixelRig(); r.homeS = 2; r.glanceS = 1.5; r.minS = 1; return r; };
  it('rests one zoom step out of the overview, and not while a conversation is open', () => {
    const r = rig();
    expect(r.cityS).toBe(1 / CITY_STEP);
    expect(r.stops).toEqual([1, 1 / CITY_STEP]);
    r.locked = () => true;
    expect(r.stops).toEqual([1]);
    // A floor too small for an overview of its own: Manhattan comes right after the glance.
    r.locked = () => false; r.minS = 1.5;
    expect(r.stops).toEqual([1.5 / CITY_STEP]);
  });
  it('measures the way by the logarithm of the scale: nothing at the overview and closer, all of it at Manhattan', () => {
    const r = rig(), at = (s: number): number => { r.zoom.x = Math.log(s); return r.cityProgress; };
    expect(at(2)).toBe(0); expect(at(1)).toBe(0);
    expect(at(1 / Math.sqrt(CITY_STEP))).toBeCloseTo(0.5, 9);
    expect(at(1 / CITY_STEP)).toBeCloseTo(1, 9); expect(at(1 / CITY_STEP / 10)).toBe(1);
    // In the city while the camera shows less than the overview, its target there or not.
    expect(at(0.99) > 0 && r.inCity).toBe(true); expect(at(1) === 0 && !r.inCity).toBe(true);
    // One reading for the city's picture (`inCity`) and the lock screen (`cityProgress > 0`): they agree all the way, a rounding
    // error away from the overview included.
    expect(at(1 - 1e-7)).toBe(0);
    for (const s of [1 - 1e-7, 1 - 1e-5, 0.9, 0.5, 0.3, 1 / CITY_STEP, 0.2]) { at(s); expect(r.inCity, String(s)).toBe(r.cityProgress > 0); }
  });
});
