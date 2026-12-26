// Listening is impossible at night: we check the sounds by analysing the samples (same recipes as in the page).
import { describe, expect, it } from 'vitest';
import { RECIPES, SAMPLE_RATE, type SoundName } from './recipes.ts';

const names = Object.keys(RECIPES) as SoundName[];
const toDb = (x: number): number => 20 * Math.log10(Math.max(x, 1e-12));

export interface SoundReport { name: SoundName; seconds: number; peakDb: number; rmsDb: number; dc: number; tailMs: number; maxStep: number; first: number; last: number }

/** Measurements of a sound: duration, peak, RMS level, DC offset, time to fall to -40 dB below the peak, largest jump. */
export function analyse(name: SoundName): SoundReport {
  const x = RECIPES[name]();
  let peak = 0, sum = 0, sq = 0, maxStep = 0;
  for (let i = 0; i < x.length; i++) {
    peak = Math.max(peak, Math.abs(x[i]));
    sum += x[i];
    sq += x[i] * x[i];
    if (i > 0) maxStep = Math.max(maxStep, Math.abs(x[i] - x[i - 1]));
  }
  // Envelope: peak per 5 ms window, last window still within 40 dB below the peak.
  const win = Math.floor(0.005 * SAMPLE_RATE);
  let lastLoud = 0;
  for (let i = 0; i < x.length; i += win) {
    let m = 0;
    for (let j = i; j < Math.min(x.length, i + win); j++) m = Math.max(m, Math.abs(x[j]));
    if (toDb(m / peak) > -40) lastLoud = i + win;
  }
  return { name, seconds: x.length / SAMPLE_RATE, peakDb: toDb(peak), rmsDb: toDb(Math.sqrt(sq / x.length)), dc: sum / x.length / peak, tailMs: (lastLoud / SAMPLE_RATE) * 1000, maxStep: maxStep / peak, first: Math.abs(x[0]) / peak, last: Math.abs(x[x.length - 1]) };
}

describe('sons', () => {
  for (const name of names) {
    it(`${name}: no clipping, short envelope, no click`, () => {
      const r = analyse(name);
      const x = RECIPES[name]();
      expect(x.every(Number.isFinite)).toBe(true);
      // No clipping: the peak stays at least 20 dB below the maximum, so two overlapping sounds too.
      expect(r.peakDb).toBeLessThanOrEqual(-20);
      expect(r.peakDb).toBeGreaterThan(-60);
      // Short envelope: nothing audible left (-40 dB) after 1.2 s, total duration under 1.7 s.
      expect(r.seconds).toBeLessThan(1.7);
      expect(r.tailMs).toBeLessThan(1200);
      // No DC offset, start and end at zero, no abrupt jump from one sample to the next.
      expect(Math.abs(r.dc)).toBeLessThan(0.03);
      expect(r.first).toBeLessThan(0.02);
      expect(r.last).toBeLessThan(1e-4);
      expect(r.maxStep).toBeLessThan(0.5);
    });
  }

  it('all the sounds stacked together stay below full scale', () => {
    const total = names.reduce((acc, n) => acc + Math.pow(10, analyse(n).peakDb / 20), 0);
    expect(total).toBeLessThan(0.5);
  });

  it('the sounds are the same every time (no randomness in the recipes)', () => {
    for (const n of names) expect(RECIPES[n]()).toEqual(RECIPES[n]());
  });
});
