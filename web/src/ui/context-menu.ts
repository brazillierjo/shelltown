// A menu at the pointer (right-click, or the keyboard's context-menu key / ⇧F10 on a row), drawn like the corner's "More": one row per
// action, a pictogram and a word. The arrows move between its rows, Escape closes it and gives the focus back, Tab, a click elsewhere,
// the window losing the focus or the page scrolling close it. One menu at a time, shared by whoever asks.
import { consumePress } from '../core/press.ts';
import { h } from '../core/dom.ts';
import { glyph, type GlyphName } from './glyphs.ts';

export interface ContextItem { icon: GlyphName; label: string; run(): void }

export interface ContextMenu {
  /** Opens it at (x, y), clamped to the window; `back` takes the focus again when it closes by Escape or after a choice. */
  show(items: ContextItem[], x: number, y: number, back: HTMLElement | null): void;
  close(refocus?: boolean): void;
  isOpen(): boolean;
}

export function mountContextMenu(root: HTMLElement, label: string): ContextMenu {
  const menu = h('div', { class: 'popup cornermenu ctxmenu', role: 'menu', aria: { label } });
  menu.hidden = true;
  root.append(menu);
  let back: HTMLElement | null = null;

  function close(refocus = true): void {
    if (menu.hidden) return;
    menu.hidden = true;
    menu.replaceChildren();
    const to = back;
    back = null;
    if (refocus && to !== null && to.isConnected) to.focus();
  }
  const rows = (): HTMLElement[] => [...menu.querySelectorAll<HTMLElement>('[role="menuitem"]')];

  menu.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); return; }
    if (e.key === 'Tab') { close(false); return; }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const all = rows();
    const i = all.indexOf(document.activeElement as HTMLElement);
    all[(i + (e.key === 'ArrowDown' ? 1 : -1) + all.length) % all.length]?.focus();
  });
  // A press inside the menu leaves the focus where it is (as in menu.ts).
  menu.addEventListener('mousedown', (e) => e.preventDefault());
  window.addEventListener('pointerdown', (e) => { if (!menu.hidden && !menu.contains(e.target as Node)) { consumePress(e); close(false); } }, true);
  window.addEventListener('blur', () => close(false));
  window.addEventListener('resize', () => close(false));
  window.addEventListener('wheel', (e) => { if (!menu.hidden && !menu.contains(e.target as Node)) close(false); }, { passive: true, capture: true });

  return {
    show(items, x, y, from) {
      close(false);
      back = from;
      menu.append(...items.map((it) => {
        const row = h('button', { class: 'row link', type: 'button', role: 'menuitem', title: it.label }, glyph(it.icon), h('span', { class: 'rt', text: it.label }));
        row.addEventListener('click', () => { close(); it.run(); });
        return row;
      }));
      menu.hidden = false;
      const w = menu.offsetWidth;
      const hh = menu.offsetHeight;
      Object.assign(menu.style, { left: `${Math.max(8, Math.min(x, window.innerWidth - w - 8))}px`, top: `${Math.max(8, Math.min(y, window.innerHeight - hh - 8))}px`, right: 'auto', bottom: 'auto' });
      rows()[0]?.focus();
    },
    close,
    isOpen: () => !menu.hidden,
  };
}
