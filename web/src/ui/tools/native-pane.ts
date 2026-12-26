// Where a native view of the tools' dock lies (the browser's web view, the simulator's screen: native/Host): the box of the room the page
// keeps for it while its tool wants it shown, nothing slides, and nothing of the page lies over that room (the page's own topmost element
// at its centre and corners is the room itself: a dialog, the search or the tour over it hide the view, whatever they are); nothing
// otherwise. Measured at most once a frame, and only while the tool wants the view; the host is told only when that changes. No effect
// in a browser tab.
import { inNativeHost, signalPane } from '../../core/host.ts';
import { onStageChange } from '../../core/stage.ts';
import type { ToolDock } from '../tooldock.ts';

/** How far in from the room's corners the page is asked what lies on top. */
const INSET = 6;

export function trackNativePane(d: { kind: 'browser' | 'simulator'; surface: HTMLElement; root: HTMLElement; dock: () => ToolDock; wanted: () => boolean }): { report: () => void } {
  let last = '';
  let frame = 0;
  let later = 0;

  /** Nothing of the page lies over the room: at its centre and its corners, the topmost element is the room or inside it. */
  function uncovered(r: DOMRect): boolean {
    const points: [number, number][] = [[r.left + r.width / 2, r.top + r.height / 2], [r.left + INSET, r.top + INSET], [r.right - INSET, r.top + INSET],
      [r.left + INSET, r.bottom - INSET], [r.right - INSET, r.bottom - INSET]];
    return points.every(([x, y]) => { const top = document.elementFromPoint(x, y); return top !== null && d.surface.contains(top); });
  }

  function measure(): void {
    frame = 0;
    let rect: number[] | null = null;
    if (d.wanted()) {
      if (d.dock().moving()) { window.clearTimeout(later); later = window.setTimeout(report, 120); }
      else {
        const r = d.surface.getBoundingClientRect();
        if (r.width >= 40 && r.height >= 40 && uncovered(r)) rect = [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)];
      }
    }
    const key = JSON.stringify(rect);
    if (key === last) return;
    last = key;
    signalPane(d.kind, rect);
  }

  function report(): void {
    // Nothing to place and nothing placed: nothing to measure.
    if (!d.wanted() && last === 'null') return;
    if (frame === 0) frame = requestAnimationFrame(measure);
  }

  if (inNativeHost()) {
    new ResizeObserver(() => report()).observe(d.surface);
    onStageChange(() => report());
    window.addEventListener('resize', () => report());
    new MutationObserver(() => report()).observe(d.root, { subtree: true, childList: true, attributes: true, attributeFilter: ['hidden', 'class'] });
  }
  return { report: () => { if (inNativeHost()) report(); } };
}
