import { describe, expect, it } from 'vitest';
import { BAND, MAX_HOLES, collectHoles } from './titlebar-holes.ts';

interface Fake { left: number; top: number; width: number; height: number; style?: Partial<CSSStyleDeclaration>; tag?: string }
const fake = (f: Fake): Element => ({
  tagName: f.tag ?? 'BUTTON',
  getBoundingClientRect: () => ({ left: f.left, top: f.top, width: f.width, height: f.height, right: f.left + f.width, bottom: f.top + f.height }),
  style: f.style ?? {},
}) as unknown as Element;
const run = (els: Fake[]): number[][] => {
  const made = els.map(fake);
  const root = { querySelectorAll: () => made } as unknown as ParentNode;
  return collectHoles(root, { getComputedStyle: (e) => ({ visibility: 'visible', pointerEvents: 'auto', display: 'block', ...((e as unknown as { style: object }).style) }) as CSSStyleDeclaration });
};

describe('collectHoles', () => {
  it('keeps the controls that touch the top band, slightly enlarged to whole pixels', () => {
    expect(run([{ left: 10.4, top: 12, width: 100.2, height: 32 }])).toEqual([[10, 12, 102, 33]]);
  });
  it('includes a control that straddles the bottom edge of the band and drops the ones fully below or above', () => {
    expect(run([{ left: 0, top: BAND - 1, width: 10, height: 10 }, { left: 0, top: BAND, width: 10, height: 10 }, { left: 0, top: -20, width: 10, height: 10 }])).toEqual([[0, BAND - 1, 11, 11]]);
  });
  it('drops empty, hidden and click-through controls', () => {
    expect(run([
      { left: 0, top: 0, width: 0, height: 10 },
      { left: 0, top: 0, width: 10, height: 10, style: { visibility: 'hidden' } },
      { left: 0, top: 0, width: 10, height: 10, style: { pointerEvents: 'none' } },
      { left: 0, top: 0, width: 10, height: 10, style: { display: 'none' } },
    ])).toEqual([]);
  });
  it('never reports the focusable canvas of the world, which fills the window: the strip above it must keep dragging the window', () => {
    expect(run([{ left: 0, top: 0, width: 1670, height: 1084, tag: 'CANVAS' }, { left: 10, top: 12, width: 100, height: 32 }])).toEqual([[10, 12, 101, 33]]);
  });
  it('removes duplicates and never exceeds the host ceiling', () => {
    expect(run([{ left: 5, top: 5, width: 5, height: 5 }, { left: 5, top: 5, width: 5, height: 5 }])).toHaveLength(1);
    const many = Array.from({ length: MAX_HOLES + 20 }, (_, i) => ({ left: i * 10, top: 5, width: 5, height: 5 }));
    expect(run(many)).toHaveLength(MAX_HOLES);
  });
});
