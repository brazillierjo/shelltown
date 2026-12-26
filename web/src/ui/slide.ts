// The interface's moves (DESIGN.md, "Motion"). A panel slides in from a window edge and back, its own edge with it: in 300 ms, out
// faster. With reduced motion (the app's setting, or macOS's Reduce motion when it follows the system) it fades in place instead, long
// enough to be seen as a fade rather than a jump. A move turned back halfway leaves from where it is (the running one is stopped and its
// place is the start).
/** The stylesheet's `--ease-out`, for the Web Animations API: small things (a sheet, the toolbar, a tab). */
export const EASE = 'cubic-bezier(0.23, 1, 0.32, 1)';
/** What travels far (a panel 340 to 800 px wide) starts on a short ramp. WebKit runs a slide on the compositor from the start of the
 *  frame that first lays the panel out, so the screen first shows it one to four frames in (16 ms warm, up to 65 ms on a first open,
 *  measured frame by frame on the screen). `EASE` covers 23 % of the way in the first frame and 44 % in two: the conversation panel
 *  appeared 37 to 74 % of the way in, then crept, and read as a cut. This curve shows it 4 to 16 % in, then slides and settles. */
export const EASE_PANEL = 'cubic-bezier(0.2, 0, 0, 1)';

export interface Slide { in(): void; out(done: () => void): void }

/** Stops a move under way and returns where it left the element, for the properties of `rest` (else `rest` itself). */
function halt(el: HTMLElement, rest: Keyframe): Keyframe {
  const moving = el.getAnimations();
  if (moving.length === 0) return rest;
  const now = getComputedStyle(el);
  const at: Keyframe = {};
  for (const k of Object.keys(rest)) at[k] = now.getPropertyValue(k);
  moving.forEach((a) => a.cancel());
  return at;
}

/** Plays `from → to` from wherever the element is, then drops the animation (nothing stays animated at rest) and, on the way out,
 *  hands over to `done`. */
function play(el: HTMLElement, from: Keyframe, to: Keyframe, duration: number, easing: string, done?: () => void): void {
  const a = el.animate([halt(el, from), to], { duration, easing, fill: 'forwards' });
  a.onfinish = () => { a.cancel(); done?.(); };
}

export function slide(el: HTMLElement, edge: 'left' | 'right', reduce: () => boolean): Slide {
  const here: Keyframe = { opacity: 1, transform: 'none' };
  const away = (): Keyframe => (reduce() ? { opacity: 0, transform: 'none' } : { opacity: 1, transform: `translateX(${edge === 'left' ? '-100%' : '100%'})` });
  return {
    in(): void { play(el, away(), here, reduce() ? 240 : 300, EASE_PANEL); },
    out(done): void { play(el, here, away(), reduce() ? 180 : 220, EASE_PANEL, done); },
  };
}

/** A HUD part that leaves and comes back in place (the toolbar, which also settles this way when it folds or unfolds): a short fade
 *  with a small rise from below (the plates' `--rise`, ui.css); reduced motion keeps the fade alone, without the move. `out` leaves it
 *  faded and hands over to `done`, which hides it. */
export function rise(el: HTMLElement, reduce: () => boolean): Slide {
  const here: Keyframe = { opacity: 1, translate: '0 0' };
  const away = (): Keyframe => ({ opacity: 0, translate: reduce() ? '0 0' : '0 4px' });
  return {
    in(): void { play(el, away(), here, 200, EASE); },
    out(done): void { play(el, here, away(), 160, EASE, done); },
  };
}

/** A plate that leaves for good (a dialog closed): hidden at once, so nothing in it takes a click, a key or the focus; its exit (the
 *  stylesheet's, ui.css "Motion") plays, then it is removed. */
export function dismiss(el: HTMLElement, back: HTMLElement | null = null): void {
  // The focus was in the plate (or already lost to <body>): it goes back to what opened it, never to <body>.
  const active = typeof document === 'undefined' ? null : document.activeElement;
  const lost = active === null || active === document.body || el.contains(active);
  el.hidden = true;
  if (back !== null && back.isConnected && lost) back.focus({ preventScroll: true });
  el.inert = true;
  // Reading the animations brings the style up to date: the exit the stylesheet starts on `hidden` is among them.
  const going = el.getAnimations({ subtree: true });
  if (going.length === 0) { el.remove(); return; }
  void Promise.allSettled(going.map((a) => a.finished)).then(() => el.remove());
}
