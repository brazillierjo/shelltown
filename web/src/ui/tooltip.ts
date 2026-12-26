// The interface's tooltips: a control pointed at says briefly what it does, in a tip drawn like the rest of the interface, soon
// enough to be read (a desktop app's delay, then at once from control to control), rather than WebKit's slow system tooltip. One
// tip for the whole page, read from each control's own words (tooltip-model.ts): its `title`, moved aside while the pointer is on it
// so that the system's tip never doubles it, else the name of an icon button; and its shortcut. A press, a key, the wheel or the
// window going to the back hides it. Mounted once; nothing to wire per control.
import { h } from '../core/dom.ts';
import { keyLabel } from './corner-menu.ts';
import { placeTip, tipDelay, tipText } from './tooltip-model.ts';

/** What can carry a tip: a control, or anything that has one of its own. */
const CANDIDATE = '[title], [data-tip], button, a[href], [role="button"], [role="tab"], [role="separator"]';
/** What never gets one: the office's spots (they show their own label), text fields, and inside a terminal. */
const NEVER = '.hotspot, input, textarea, select, .xterm, [data-no-tip]';

/** The text a control shows itself, without its shortcut's key cap. */
function visibleText(el: Element): string {
  let text = '';
  for (const n of el.childNodes) {
    if (n instanceof HTMLElement && (n.tagName === 'KBD' || n.classList.contains('sr-only') || n.hidden)) continue;
    text += n.textContent ?? '';
  }
  return text;
}

export function mountTooltips(): void {
  const tip = h('div', { class: 'tip', role: 'tooltip', aria: { hidden: 'true' } });
  tip.hidden = true;
  document.body.append(tip);

  /** The control under the pointer, the one whose tip shows (or waits to). */
  let at: HTMLElement | null = null;
  let timer = 0;
  let shown = false;
  let lastHidden: number | null = null;
  let watch = 0;

  /** Its `title` moved aside (`data-tip`), so that the system's tooltip never shows over ours; put back when the pointer leaves. */
  const stash = (el: HTMLElement): void => {
    const title = el.getAttribute('title');
    if (title !== null) { el.dataset.tip = title; el.removeAttribute('title'); }
  };
  const restore = (el: HTMLElement): void => {
    const kept = el.dataset.tip;
    if (kept !== undefined && !el.hasAttribute('title')) el.setAttribute('title', kept);
    delete el.dataset.tip;
  };
  // A control whose title changes while it is pointed at (the conversation panel's button, say): the new words, moved aside again.
  const titles = new MutationObserver(() => {
    if (at === null || !at.hasAttribute('title')) return;
    stash(at);
    if (shown) show();
  });

  function textOf(el: HTMLElement): string | null {
    const keys = el.getAttribute('aria-keyshortcuts');
    return tipText({ tip: el.dataset.tip ?? el.getAttribute('title'), label: el.getAttribute('aria-label'), visibleText: visibleText(el), keys: keys === null ? null : keyLabel(keys) });
  }

  function show(): void {
    const el = at;
    if (el === null || !el.isConnected) { hide(); return; }
    const text = textOf(el);
    if (text === null) { hide(); return; }
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) { hide(); return; }
    tip.textContent = text;
    tip.hidden = false;
    const size = tip.getBoundingClientRect();
    const p = placeTip({ left: r.left, top: r.top, width: r.width, height: r.height }, size.width, size.height, window.innerWidth, window.innerHeight);
    tip.style.transform = `translate(${p.x}px, ${p.y}px)`;
    tip.classList.toggle('above', !p.below);
    shown = true;
    // A control that leaves while pointed at (a panel closed, a list drawn again) sends no pointer event: the tip checks, four
    // times a second while it shows, that its control is still there.
    window.clearInterval(watch);
    watch = window.setInterval(() => { if (at === null || !at.isConnected || at.getClientRects().length === 0) hide(); }, 250);
  }

  /** The tip goes (or no longer comes); the control stays the one pointed at, its title still aside. */
  function dismiss(): void {
    window.clearTimeout(timer);
    window.clearInterval(watch);
    if (shown) lastHidden = performance.now();
    shown = false;
    tip.hidden = true;
  }
  /** The pointer left the control: the tip goes and its title comes back. */
  function hide(): void {
    dismiss();
    titles.disconnect();
    if (at !== null) restore(at);
    at = null;
  }

  function point(el: HTMLElement | null): void {
    if (el === at) return;
    hide();
    if (el === null) return;
    at = el;
    stash(el);
    titles.observe(el, { attributes: true, attributeFilter: ['title'] });
    if (textOf(el) === null) return;
    timer = window.setTimeout(show, tipDelay(performance.now(), lastHidden));
  }

  document.addEventListener('pointerover', (e) => {
    if (e.pointerType === 'touch') return;
    const target = e.target instanceof Element ? e.target : null;
    const el = target?.closest<HTMLElement>(CANDIDATE) ?? null;
    point(el !== null && el.closest(NEVER) === null ? el : null);
  }, true);
  document.addEventListener('pointerout', (e) => { if (e.relatedTarget === null) point(null); }, true);
  // What the person does next matters more than the tip: it goes, and comes back only on the next control pointed at.
  for (const type of ['pointerdown', 'keydown', 'wheel']) window.addEventListener(type, dismiss, { capture: true, passive: true });
  window.addEventListener('scroll', dismiss, { capture: true, passive: true });
  window.addEventListener('blur', () => hide());
}
