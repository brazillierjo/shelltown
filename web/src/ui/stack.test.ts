import { describe, expect, it } from 'vitest';
import { stacked } from './stack.ts';

/** A layer as stack.ts sees it: its level, its classes, and what it listens to (`fire` stands for a press or a focus inside it). */
function layer() {
  const classes = new Set<string>();
  const on = new Map<string, () => void>();
  const el = {
    style: { zIndex: '' },
    classList: { toggle: (c: string, v: boolean) => { if (v) classes.add(c); else classes.delete(c); } },
    addEventListener: (type: string, fn: () => void) => { on.set(type, fn); },
  } as unknown as HTMLElement;
  return { el, level: () => Number(el.style.zIndex), front: () => classes.has('front'), fire: (type: string) => on.get(type)?.() };
}

describe('the windows over the office', () => {
  it('stack as they were mounted, then the one pressed, focused or opened comes over the others, which keep their order', () => {
    const side = layer(), dock = layer(), conv = layer();
    stacked(side.el);
    const raiseDock = stacked(dock.el);
    stacked(conv.el);
    expect([side.level(), dock.level(), conv.level()]).toEqual([11, 12, 13]);
    expect(conv.front()).toBe(true);

    // The terminal opens: over the conversation.
    expect(raiseDock()).toBe(true);
    expect(dock.level()).toBeGreaterThan(conv.level());
    expect([dock.front(), conv.front()]).toEqual([true, false]);

    // A press in the tools' panel: it comes up, the terminal stays over the conversation.
    side.fire('pointerdown');
    expect(side.level()).toBe(13);
    expect(dock.level()).toBeGreaterThan(conv.level());

    // A focus inside the conversation; then the terminal, already on top, does not move and says so.
    conv.fire('focusin');
    expect(conv.level()).toBe(13);
    dock.fire('pointerdown');
    expect(raiseDock()).toBe(false);
    expect([dock.level(), conv.level(), side.level()]).toEqual([13, 12, 11]);
  });
});
