import { describe, expect, it } from 'vitest';
import { dockWidthFor } from './tooldock-model.ts';

describe('dockWidthFor', () => {
  it('a quarter of the window by default, between 380 and 560 px', () => {
    expect(dockWidthFor(1600, 260, null)).toBe(448);
    expect(dockWidthFor(3000, 260, null)).toBe(560);
    expect(dockWidthFor(1200, 0, null)).toBe(380);
  });
  it('the width the person dragged it to, within what the window allows', () => {
    expect(dockWidthFor(1600, 260, 700)).toBe(700);
    expect(dockWidthFor(1600, 260, 100)).toBe(320);
    expect(dockWidthFor(1600, 260, 1500)).toBe(980);
  });
  it('the stage keeps 360 px, unless the window is narrower than the narrowest dock and that', () => {
    expect(dockWidthFor(900, 260, null)).toBe(320);
    expect(dockWidthFor(500, 0, 800)).toBe(320);
  });
});
