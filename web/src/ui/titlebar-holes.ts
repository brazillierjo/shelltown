// The host puts a drag strip over the top of the window. The page's own controls that reach into that band are reported to it,
// so that a click on them goes to the page and only the empty parts drag the window. No effect in a browser tab.
import { signalDragHoles } from '../core/host.ts';
import { nativeBridgePort } from '../core/bridge.ts';

/** Height of the band looked at, in CSS px: a bit more than the title bar, so that a button that straddles its edge is covered. */
export const BAND = 48;
/** Same ceiling as the host's: beyond it the list would be refused whole. */
export const MAX_HOLES = 32;

const CONTROLS = 'button, input, select, textarea, summary, a[href], [role="button"], [role="link"], [role="tab"], [role="menuitem"], [tabindex]:not([tabindex="-1"])';

/** Rounded rectangles of the visible controls that intersect the band, without duplicates, at most `MAX_HOLES`. */
export function collectHoles(root: ParentNode, view: { getComputedStyle(e: Element): CSSStyleDeclaration } = window): number[][] {
  const found = new Map<string, number[]>();
  for (const el of root.querySelectorAll(CONTROLS)) {
    // The world's canvas is focusable (keyboard navigation) and fills the window: it is the scene under the bar, not one of its controls.
    // Reported as a hole, it made the whole strip click-through and the window could not be dragged any more.
    if (el.tagName === 'CANVAS') continue;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0 || r.bottom <= 0 || r.top >= BAND) continue;
    const style = view.getComputedStyle(el);
    if (style.visibility === 'hidden' || style.pointerEvents === 'none' || style.display === 'none') continue;
    const rect = [Math.floor(r.left), Math.floor(r.top), Math.ceil(r.width) + 1, Math.ceil(r.height) + 1];
    found.set(rect.join(','), rect);
    if (found.size >= MAX_HOLES) break;
  }
  return [...found.values()];
}

/** Reports the list now and whenever it changes: on load, on resize, and when the HUD's layout or content changes. */
export function installTitlebarHoles(hud: HTMLElement): void {
  if (nativeBridgePort() === null) return;
  let last = '';
  let timer: number | undefined;
  const send = (): void => {
    timer = undefined;
    const rects = collectHoles(document.body);
    const key = JSON.stringify(rects);
    if (key === last) return;
    last = key;
    signalDragHoles(rects);
  };
  const schedule = (): void => { if (timer === undefined) timer = window.setTimeout(send, 80); };
  new ResizeObserver(schedule).observe(hud);
  new MutationObserver(schedule).observe(hud, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'hidden', 'disabled', 'lang'] });
  // Fade-outs that end in `visibility: hidden` change the answer without touching the DOM.
  hud.addEventListener('transitionend', schedule, true);
  window.addEventListener('resize', schedule);
  window.addEventListener('load', schedule);
  window.addEventListener('languagechange', schedule);
  schedule();
}
