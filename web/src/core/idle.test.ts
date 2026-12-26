import { describe, expect, it } from 'vitest';
import { intervalFor } from './idle.ts';

describe('cadence de repos', () => {
  it('full pace as long as something has just happened', () => {
    for (const focused of [true, false]) expect(intervalFor(3_999, focused, false)).toBe(0);
  });
  it('the office stays lively in an active window and drops sharply in an inactive one', () => {
    expect(intervalFor(5_000, true, false)).toBe(33);
    expect(intervalFor(90_000, true, false)).toBe(50);
    expect(intervalFor(400_000, true, false)).toBe(83);
    expect(intervalFor(5_000, true, true)).toBe(66);
    expect(intervalFor(5_000, false, false)).toBe(125);
    expect(intervalFor(200_000, false, false)).toBe(250);
    // The city at rest is a still picture: a quarter of a second between frames once the grace has passed.
    expect(intervalFor(3_000, true, false, true)).toBe(0);
    expect(intervalFor(5_000, true, false, true)).toBe(250);
    // Nobody walks: the office's animation tick, focused or not; the grace period and an inactive window are unchanged.
    expect(intervalFor(5_000, true, false, false, true)).toBe(125);
    expect(intervalFor(5_000, true, true, false, true)).toBe(125);
    expect(intervalFor(3_000, true, false, false, true)).toBe(0);
    expect(intervalFor(200_000, false, false, false, true)).toBe(250);
  });
  it('an interval never drops below the previous step as idleness lasts', () => {
    for (const focused of [true, false]) {
      let prev = 0;
      for (const idle of [0, 4_000, 16_000, 31_000, 61_000, 121_000, 301_000, 600_000]) { const v = intervalFor(idle, focused, false); expect(v).toBeGreaterThanOrEqual(prev); prev = v; }
    }
  });
});
