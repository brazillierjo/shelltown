import { describe, expect, it } from 'vitest';
import { officeRests, zoomStep, settleProgress, wheelZoom, ZoomGesture } from './zoom.ts';

describe('zoom steps', () => {
  for (const dpr of [1, 2, 3]) for (const [width, height, fw, fh] of [[640, 420, 480, 272], [1670, 1084, 1100, 700], [835, 1000, 600, 800]]) {
    it(`steps by device pixels above the fit and through the rests below it (${width}, dpr ${dpr})`, () => {
      const fit = Math.max(1, Math.floor(Math.min(width / fw, height / fh) * dpr)) / dpr;
      // Without rests below (a floor too small, a conversation open), zoom-out stops at the fit.
      expect(zoomStep(fit, 0.5, fit, [], dpr)).toBe(fit);
      expect(zoomStep(fit, 2, fit, [], dpr) * dpr).toBeCloseTo(Math.min(Math.max(4, fit) * dpr, fit * dpr + 1));
      // The overview, then Manhattan one step farther: one rest per step out, the same ones back, and the fit at the end.
      const stops = [fit * 0.5, fit * 0.125];
      let scale = fit;
      for (const s of stops) { scale = zoomStep(scale, 0.5, fit, stops, dpr); expect(scale).toBe(s); }
      expect(zoomStep(scale, 0.5, fit, stops, dpr)).toBe(stops[1]);
      for (const s of [stops[0], fit]) { scale = zoomStep(scale, 2, fit, stops, dpr); expect(scale).toBe(s); }
      // A command from between two rests (on the way to Manhattan) goes to the next rest in its direction.
      expect(zoomStep(fit * 0.25, 0.74, fit, stops, dpr)).toBe(stops[1]);
      expect(zoomStep(fit * 0.25, 1.35, fit, stops, dpr)).toBe(stops[0]);
    });
  }
  it('rests the office one device pixel under its fit, then at about half of it, never twice at the same scale', () => {
    expect(officeRests(5)).toEqual({ glance: 4, overview: 3 });
    expect(officeRests(4)).toEqual({ glance: 3, overview: 2 });
    expect(officeRests(3)).toEqual({ glance: 2, overview: 1 });
    expect(officeRests(8)).toEqual({ glance: 7, overview: 4 });
    // Too small a floor to go farther crisply: one rest only.
    expect(officeRests(2)).toEqual({ glance: 1, overview: 1 });
    expect(officeRests(1)).toEqual({ glance: 1, overview: 1 });
  });
  it('settles a reflow briefly and bypasses it with reduced motion', () => {
    expect(settleProgress(0, false)).toBe(0); expect(settleProgress(90, false)).toBe(0.5);
    expect(settleProgress(180, false)).toBe(1); expect(settleProgress(0, true)).toBe(1);
  });
  it('ignores invalid zoom commands', () => {
    for (const factor of [NaN, Infinity, -1, 0, 1]) expect(zoomStep(2, factor, 1, [0.1], 2)).toBe(2);
  });
});

describe('zoom input mapping', () => {
  const pan = { ctrlKey: false, metaKey: false, deltaMode: 0, deltaX: 2, deltaY: 4 };
  it('maps modifier scroll, control-wheel pinch and coarse wheel to zoom; trackpad scroll to pan', () => {
    expect(wheelZoom(pan)).toBe(false);
    for (const patch of [{ ctrlKey: true }, { metaKey: true }, { deltaMode: 1 }, { deltaX: 0, deltaY: 100 }]) expect(wheelZoom({ ...pan, ...patch })).toBe(true);
  });
  it('accumulates a pinch, paces it, and supports reversing in the same gesture', () => {
    const input = new ZoomGesture();
    expect(input.feed(-6, 0)).toBeNull(); expect(input.feed(-7, 10)).toBe(2);
    expect(input.feed(-20, 20)).toBeNull(); expect(input.feed(13, 160)).toBe(0.5);
    input.reset(); expect(input.feed(1, 0, true)).toBe(0.5);
  });
});
