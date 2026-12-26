import { describe, expect, it } from 'vitest';
import { PIXEL_GRIDS, gridPath } from './pixel-glyphs.ts';

describe('pixel pictograms', () => {
  it('are 9 × 9 grids of lit and empty cells, none of them empty', () => {
    for (const [name, rows] of Object.entries(PIXEL_GRIDS)) {
      expect(rows.length, name).toBe(9);
      for (const row of rows) expect(row, name).toMatch(/^[.#]{9}$/);
      expect(rows.join('').includes('#'), name).toBe(true);
    }
  });
  it('draw one rectangle per run of lit cells', () => {
    expect(gridPath(['##.#'])).toBe('M0 0h2v1h-2zM3 0h1v1h-1z');
    expect(gridPath(['....', '.##.'])).toBe('M1 1h2v1h-2z');
  });
});
