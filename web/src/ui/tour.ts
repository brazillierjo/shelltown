// The guided tour of the demo (issue #69): a brass frame around one zone of the window at a time, the rest dimmed, and a
// caption plate with the zone's name and one line; Back, Next, Skip (Escape), the arrow keys too. The steps, the frame and the
// placement: tour-model.ts. It runs over the demo only (the caller starts the demo first), never over real sessions; leaving it
// keeps the demo running, and the last step offers to leave it for the person's own sessions. Seen or left, it is remembered (prefs).
// The caller frames the office and closes what covers it before `start`; the layer then keeps the pointer and the keys, so
// nothing moves the view under the frame. The frame follows its zone (an agent walks); the caption stays where the step placed it,
// so that its buttons stay under the pointer.
import '../styles/tour.css';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { frameAround, locateDue, placeBeside, placeCaption, stepAfter, tourSteps, type Rect, type TourStep, type TourZone } from './tour-model.ts';

export interface TourDeps {
  root: HTMLElement;
  /** Where a zone is on screen now, in the HUD's coordinates; null when it is not there. `fresh`: the first look of a step, when
   *  the caller chooses which room or agent the zone is (kept for the rest of the step). */
  locate(zone: TourZone, fresh: boolean): Rect | null;
  /** A wider area the caption stands clear of, when its zone moves inside it: the room of a walking agent. Null: the zone's frame. */
  around(zone: TourZone): Rect | null;
  /** Opens what a step shows (the conversation whose terminal font it frames) and closes what the step before opened; null when the
   *  tour ends. */
  stage(zone: TourZone | null): void;
  /** The camera glides or pans: the frame follows its zone at every frame (`locateDue`). */
  cameraMoving(): boolean;
  leaveDemo(): void;
}
export interface Tour { start(): void; stop(): void; isOpen(): boolean; frame(): void }

/** Around the zone, between the frame and the caption, and from the window's edges (CSS px). */
const PAD = 6, INSET = 4, GAP = 12, MARGIN = 16;
/** How long the caption follows its zone at the start of a step (ms): what the step opened or closed (a conversation) slides away,
 *  then the camera reframes the office. */
const SETTLE_MS = 600;

export function mountTour(d: TourDeps): Tour {
  const ring = h('div', { class: 'tour-frame', aria: { hidden: 'true' } });
  const count = h('span', { class: 'tour-n' });
  const name = h('b', { class: 'tour-name' });
  const text = h('p', { class: 'tour-t', role: 'status', attrs: { id: 'tour-line' } });
  const actions = h('div', { class: 'tour-actions' });
  const cap = h('div', { class: 'tour-cap', role: 'dialog', aria: { label: t('tour.label'), describedby: 'tour-line' } }, h('div', { class: 'tour-head' }, name, count), text, actions);
  // The layer takes the pointer: during the tour, the office and the HUD under it are looked at, not clicked.
  const layer = h('div', { class: 'tour' }, ring, cap);
  layer.hidden = true;
  d.root.append(layer);

  let steps: TourStep[] = [];
  let at = 0;
  let open = false;
  /** The zone's last place: a zone that leaves the screen for a moment (an agent walking out) keeps its frame where it was. */
  let last: Rect | null = null;
  let box = { w: 0, h: 0 };
  let drawn = '';
  /** When the frame last looked for its zone (performance.now()). */
  let lookedAt = -Infinity;
  let glide = 0;
  /** Where the caption stands in this step: it follows its zone until the step has settled (`SETTLE_MS`, the camera at rest), then
   *  stays still while the zone moves (an agent walks, the camera eases a little); placed again only when the window changes size, or
   *  when its zone shows after the step's first look (a panel that slid in). */
  let capAt: { x: number; y: number } | null = null;
  let capFor = '';
  let settled = false;
  let shownAt = 0;
  let main: HTMLButtonElement | null = null;

  const btn = (label: string, kind: string, run: () => void): HTMLButtonElement => h('button', { class: `btn small${kind}`, type: 'button', text: label, on: { click: run } });
  const go = (gesture: 'next' | 'back'): void => { const n = stepAfter(at, steps.length, gesture); if (n === null) stop(); else show(n); };
  /** The frame and the caption glide to their new place (200 ms; reduced motion: they jump). */
  const glideNow = (): void => {
    layer.classList.add('glide');
    window.clearTimeout(glide);
    glide = window.setTimeout(() => layer.classList.remove('glide'), 220);
  };

  function show(i: number): void {
    at = i;
    const step = steps[i];
    const end = step.zone === 'demo';
    last = null;
    count.textContent = t('tour.count', { n: i + 1, total: steps.length });
    name.textContent = t(step.name);
    text.textContent = t(step.text);
    clear(actions);
    const back = btn(t('tour.back'), '', () => go('back'));
    back.disabled = i === 0;
    if (!end) {
      main = btn(t('panel.next'), ' primary', () => go('next'));
      actions.append(btn(t('panel.skip'), ' ghost', () => stop()), h('span', { class: 'tour-gap' }), back, main);
    } else {
      main = btn(t('demo.leave'), ' primary', () => { stop(); d.leaveDemo(); });
      actions.append(back, h('span', { class: 'tour-gap' }), btn(t('tour.done'), ' ghost', () => stop()), main);
    }
    cap.classList.toggle('end', end);
    box = { w: cap.offsetWidth, h: cap.offsetHeight };
    d.stage(step.zone);
    // From one zone to the next, the frame glides; then it follows its zone frame by frame.
    glideNow();
    drawn = '';
    capAt = null;
    settled = false;
    shownAt = performance.now();
    frame();
    main.focus();
  }

  function frame(): void {
    if (!open) return;
    const now = performance.now(), fresh = drawn === '';
    const moving = d.cameraMoving();
    if (!locateDue(now, lookedAt, !fresh, moving)) return;
    lookedAt = now;
    const zone = d.locate(steps[at].zone, fresh) ?? last;
    last = zone;
    // The layer covers the whole window, the panels docked on the right included (a conversation's status bar is framed there).
    const view = { w: layer.clientWidth, h: layer.clientHeight };
    const f = zone === null ? null : frameAround(zone, view, PAD, INSET);
    const placeFor = `${view.w}x${view.h}|${f !== null}`;
    if (capAt === null || !settled || placeFor !== capFor) {
      if (capAt !== null && placeFor !== capFor) glideNow();
      const room = f === null ? null : d.around(steps[at].zone);
      capAt = f === null ? { x: Math.round((view.w - box.w) / 2), y: Math.round((view.h - box.h) / 2) }
        : (room === null ? null : placeBeside(frameAround(room, view, PAD, INSET), box, view, GAP, MARGIN)) ?? placeCaption(f, box, view, GAP, MARGIN);
      capFor = placeFor;
      settled = f !== null && !moving && now - shownAt >= SETTLE_MS;
    }
    const p = capAt;
    const key = f === null ? `-|${p.x},${p.y}` : `${f.x},${f.y},${f.w},${f.h}|${p.x},${p.y}`;
    if (key === drawn) return;
    drawn = key;
    ring.hidden = f === null;
    if (f !== null) { ring.style.transform = `translate(${f.x}px, ${f.y}px)`; ring.style.width = `${f.w}px`; ring.style.height = `${f.h}px`; }
    cap.style.transform = `translate(${p.x}px, ${p.y}px)`;
  }

  function start(): void {
    steps = tourSteps((z) => d.locate(z, true) !== null);
    open = true;
    layer.hidden = false;
    show(0);
  }
  /** Ends the tour, at its end or before: the demo goes on, and "Try the demo" will not start it again. */
  function stop(): void {
    if (!open) return;
    open = false;
    layer.hidden = true;
    d.stage(null);
    prefs.setToured();
    if (layer.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }

  // What a step opened (a conversation's terminal) takes the focus: it comes back to the tour's buttons while the tour shows.
  document.addEventListener('focusin', (e) => { if (open && !cap.contains(e.target as Node)) main?.focus({ preventScroll: true }); });
  // The keys go to the tour while it shows: Escape leaves it, the arrows move through it, Tab stays on its buttons (Return and
  // Space press the focused one); nothing reaches the office (the avatar, the shortcuts) under it.
  window.addEventListener('keydown', (e) => {
    if (!open) return;
    e.stopImmediatePropagation();
    const plain = !e.metaKey && !e.ctrlKey && !e.altKey;
    if (e.key === 'Escape') { e.preventDefault(); stop(); }
    else if (plain && e.key === 'ArrowRight') { e.preventDefault(); if (steps[at].zone !== 'demo') go('next'); }
    else if (plain && e.key === 'ArrowLeft') { e.preventDefault(); go('back'); }
    else if (e.key === 'Tab') {
      e.preventDefault();
      const list = [...actions.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
      const i = list.indexOf(document.activeElement as HTMLButtonElement);
      list[(i + (e.shiftKey ? -1 : 1) + list.length) % list.length]?.focus();
    }
  }, true);

  return { start, stop, isOpen: () => open, frame };
}
