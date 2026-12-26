import { describe, expect, it } from 'vitest';
import { sheetLeftBeside } from './popup-model.ts';

describe('a sheet opened from the sidebar', () => {
  it('starts after the sidebar, not under it, when a small button of its foot opens it', () => {
    // The quota gauge: its right edge at 38 px, in a sidebar 264 px wide.
    expect(sheetLeftBeside(38, 264)).toBe(272);
  });
  it('starts after its opener when the opener reaches the stage', () => {
    expect(sheetLeftBeside(304, 264)).toBe(312);
  });
});
