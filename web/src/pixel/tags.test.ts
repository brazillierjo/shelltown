// When two plates or labels touch: the rule that keeps them apart, a gap included.
import { describe, expect, it } from 'vitest';
import { touches } from './tags.ts';

describe('two boxes touching', () => {
  const a = { x0: 0, y0: 0, x1: 10, y1: 5 };
  it('touch when they overlap, not when they only share an edge', () => {
    expect(touches(a, { x0: 9, y0: 4, x1: 12, y1: 8 })).toBe(true);
    expect(touches(a, { x0: 10, y0: 0, x1: 12, y1: 5 })).toBe(false);
    expect(touches(a, { x0: 0, y0: 5, x1: 10, y1: 8 })).toBe(false);
  });
  it('touch within the gap asked for, on either side and either axis', () => {
    expect(touches(a, { x0: 11, y0: 0, x1: 12, y1: 5 }, 1)).toBe(false);
    expect(touches(a, { x0: 10.5, y0: 0, x1: 12, y1: 5 }, 1)).toBe(true);
    expect(touches({ x0: 11, y0: 0, x1: 12, y1: 5 }, a, 1.5)).toBe(true);
    expect(touches(a, { x0: 0, y0: -2.5, x1: 10, y1: -0.5 }, 1)).toBe(true);
  });
});
