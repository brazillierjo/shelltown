import { describe, expect, it } from 'vitest';
import { PressGate } from './press-gate-model.ts';

describe('press gate', () => {
  it('lets a redraw through when nothing is pressed', () => {
    const g = new PressGate();
    expect(g.allow()).toBe(true);
    expect(g.release()).toBe(false);
  });
  it('holds the redraws of a press and owes one at its release', () => {
    const g = new PressGate();
    g.press();
    expect(g.allow()).toBe(false);
    expect(g.allow()).toBe(false);
    expect(g.release()).toBe(true);
    expect(g.release()).toBe(false);
    expect(g.allow()).toBe(true);
  });
  it('owes nothing for a press that asked for no redraw', () => {
    const g = new PressGate();
    g.press();
    expect(g.release()).toBe(false);
  });
});
