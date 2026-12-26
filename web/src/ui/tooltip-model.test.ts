import { describe, expect, it } from 'vitest';
import { placeTip, TIP_DELAY_MS, tipDelay, tipText, WARM_MS } from './tooltip-model.ts';

describe('tooltips', () => {
  it('say the tip, else the name of a control that shows no text', () => {
    expect(tipText({ tip: 'Fold the sidebar', label: 'Sidebar', visibleText: '', keys: null })).toBe('Fold the sidebar');
    expect(tipText({ tip: null, label: 'Close', visibleText: '', keys: null })).toBe('Close');
    // A labelled button says its words itself.
    expect(tipText({ tip: null, label: 'New session', visibleText: 'New session', keys: null })).toBeNull();
    expect(tipText({ tip: 'Search', label: 'Search', visibleText: 'Search', keys: null })).toBeNull();
    expect(tipText({ tip: '  ', label: null, visibleText: '', keys: null })).toBeNull();
  });

  it('add the shortcut once', () => {
    expect(tipText({ tip: 'Every terminal', label: null, visibleText: '', keys: '⌘T' })).toBe('Every terminal (⌘T)');
    expect(tipText({ tip: 'Every terminal (⌘T)', label: null, visibleText: '', keys: '⌘T' })).toBe('Every terminal (⌘T)');
  });

  it('wait under a still pointer, then follow it from control to control', () => {
    expect(tipDelay(1000, null)).toBe(TIP_DELAY_MS);
    expect(tipDelay(1000, 1000 - WARM_MS)).toBe(0);
    expect(tipDelay(1000, 1000 - WARM_MS - 1)).toBe(TIP_DELAY_MS);
  });

  it('go under the control, above it near the bottom, and stay in the window', () => {
    expect(placeTip({ left: 100, top: 10, width: 32, height: 28 }, 80, 24, 1200, 800)).toEqual({ x: 76, y: 44, below: true });
    expect(placeTip({ left: 100, top: 770, width: 32, height: 24 }, 80, 24, 1200, 800)).toEqual({ x: 76, y: 740, below: false });
    expect(placeTip({ left: 0, top: 10, width: 20, height: 20 }, 200, 24, 1200, 800).x).toBe(6);
    expect(placeTip({ left: 1190, top: 10, width: 10, height: 20 }, 200, 24, 1200, 800).x).toBe(994);
  });
});
