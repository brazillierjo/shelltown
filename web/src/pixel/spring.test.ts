// Camera spring: exact solution, stable even when the loop slows down, and deaf to non-finite values.
// Regression: with "Reduce animations", the old integration diverged as soon as a frame took 50 ms.
import { describe, expect, it } from 'vitest';
import { Spring } from './spring.ts';

describe('camera spring', () => {
  it('converges with a large step and a high stiffness', () => {
    const s = new Spring(0); s.to = 100;
    for (let i = 0; i < 200; i++) s.step(0.05, 900);
    expect(s.x).toBeCloseTo(100, 3);
  });
  it('stays finite and never overshoots the target, even at 4 frames per second', () => {
    const s = new Spring(0); s.to = 1;
    for (let i = 0; i < 100; i++) { s.step(0.25, 900); expect(Number.isFinite(s.x)).toBe(true); expect(s.x).toBeLessThanOrEqual(1 + 1e-9); }
  });
  it('ignores a non-finite target', () => {
    const s = new Spring(3); s.to = Number.NaN;
    s.step(0.016, 140);
    expect(s.x).toBe(3);
    expect(s.to).toBe(3);
  });
});
