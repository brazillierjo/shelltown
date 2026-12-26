// The interface's text size, in the top bar: "Aa" between a smaller and a larger button. The host zooms the whole page (every word
// and every panel grow together, the office stays crisp: it picks its scale in whole device pixels); the choice is kept like the
// other preferences. In a browser tab nothing changes: the browser's own zoom does the same.
import { h } from '../core/dom.ts';
import { signalZoom } from '../core/host.ts';
import { t } from '../core/i18n.ts';
import { TEXT_SIZES, prefs } from '../core/prefs.ts';

/** The size one step smaller (`-1`) or larger (`1`) than `now`, kept within the sizes offered. */
export const stepSize = (now: number, dir: -1 | 1): number => {
  const i = TEXT_SIZES.indexOf(now);
  const at = i < 0 ? TEXT_SIZES.indexOf(100) : i;
  return TEXT_SIZES[Math.min(TEXT_SIZES.length - 1, Math.max(0, at + dir))];
};

export interface TextSize {
  el: HTMLElement;
  /** Applies the size kept (after the preferences are read back from the engine). */
  apply(): void;
}

export function mountTextSize(): TextSize {
  const smaller = h('button', { class: 'tb-btn tb-ts', type: 'button', title: `${t('topbar.text_smaller')} (⌘−)`, aria: { label: t('topbar.text_smaller'), keyshortcuts: 'Meta+Minus' }, on: { click: () => change(-1) } }, h('span', { class: 'tb-ts-sign', aria: { hidden: 'true' }, text: '−' }));
  const larger = h('button', { class: 'tb-btn tb-ts', type: 'button', title: `${t('topbar.text_larger')} (⌘+)`, aria: { label: t('topbar.text_larger'), keyshortcuts: 'Meta+Plus' }, on: { click: () => change(1) } }, h('span', { class: 'tb-ts-sign', aria: { hidden: 'true' }, text: '+' }));
  const mark = h('span', { class: 'tb-ts-aa', aria: { hidden: 'true' }, text: 'Aa' });
  const el = h('div', { class: 'tb-text', role: 'group' }, smaller, mark, larger);

  function paint(size: number): void {
    const label = t('topbar.text_size', { pct: size });
    el.setAttribute('aria-label', label);
    el.title = label;
    smaller.disabled = size === TEXT_SIZES[0];
    larger.disabled = size === TEXT_SIZES[TEXT_SIZES.length - 1];
  }
  function change(dir: -1 | 1): void {
    const next = stepSize(prefs.textSize(), dir);
    prefs.setTextSize(next);
    signalZoom(next);
    paint(next);
  }
  // ⌘+ (or ⌘=) and ⌘−, as in every Mac app that zooms (⌘0 is the menu's Show window).
  window.addEventListener('keydown', (e) => {
    if (!e.metaKey || e.ctrlKey || e.altKey) return;
    const dir = e.key === '+' || e.key === '=' ? 1 : e.key === '-' ? -1 : null;
    if (dir === null) return;
    e.preventDefault();
    change(dir);
  });
  const apply = (): void => { signalZoom(prefs.textSize()); paint(prefs.textSize()); };
  paint(prefs.textSize());
  return { el, apply };
}
