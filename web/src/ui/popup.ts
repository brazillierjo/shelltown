// Where the focus goes back when a panel closes: to what opened it, or to what stands for it when that is in a menu; where a sheet of
// the top-right corner shows: under what opened it.
import { stageLeft, stageWidth } from '../core/stage.ts';
import { sheetLeftBeside } from './popup-model.ts';

/** A tool whose button lives in a menu (the corner's "More") has no button in the page: what stands for it takes the focus back. */
const standIns = new WeakMap<HTMLElement, HTMLElement>();
export const standIn = (btn: HTMLElement, by: HTMLElement): void => { standIns.set(btn, by); };
/** What shows a button on screen: the button itself, or what stands for it when it is not in the page. */
const shown = (el: HTMLElement): HTMLElement | null => (el.isConnected ? el : standIns.get(el) ?? null);
/** Gives the focus back to what opened a panel, or to what stands for it when it is not in the page. */
export function focusBack(el: HTMLElement | null): void {
  (el === null ? null : shown(el))?.focus();
}
/** Places a sheet 8 px under what opened it (or what stands for it), its right edge on that button's. Opened from left of the stage
 *  (the sidebar, the tools' panel), it shows beside that button instead, level with it: its top on the button's, or its bottom on the
 *  button's in the lower half of the window (the sidebar's foot), so it stays in the window. */
export function placeUnder(el: HTMLElement, opener: HTMLElement): void {
  const at = shown(opener) ?? opener;
  const r = at.getBoundingClientRect();
  if (r.right <= stageLeft() + 1) {
    const low = r.top > window.innerHeight / 2;
    Object.assign(el.style, { left: `${sheetLeftBeside(r.right, stageLeft())}px`, right: 'auto', top: low ? 'auto' : `${Math.round(r.top)}px`, bottom: low ? `${Math.max(8, Math.round(window.innerHeight - r.bottom))}px` : 'auto' });
    return;
  }
  Object.assign(el.style, { left: '', bottom: '', top: `${Math.round(r.bottom + 8)}px`, right: `${Math.max(8, Math.round(stageWidth() - r.right))}px` });
}
