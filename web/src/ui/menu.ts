// A dropdown menu under a button (the HUD corner's "More", the conversation window's "More"): the button opens and closes it, the
// arrows move between its rows, Escape closes it and gives the focus back to the button; Tab, a click elsewhere, the focus leaving
// it or the window losing the focus close it.
import { consumePress } from '../core/press.ts';

export interface MenuDeps {
  button: HTMLButtonElement;
  menu: HTMLElement;
  /** The rows the arrows go through (the visible ones). */
  rows(): HTMLElement[];
  /** Places the menu (and closes what must not stay open beside it) before it shows. */
  place?(): void;
  /** The row that takes the focus when it opens (the chosen one); the first row otherwise. */
  initial?(): HTMLElement | null;
}

export interface Menu { open: () => void; close: (refocus?: boolean) => void; isOpen: () => boolean }

export function bindMenu(d: MenuDeps): Menu {
  const { button, menu } = d;
  menu.hidden = true;

  function open(): void {
    d.place?.();
    menu.hidden = false;
    button.setAttribute('aria-expanded', 'true');
    button.classList.add('on');
    void menu.offsetWidth;
    menu.classList.add('in');
    (d.initial?.() ?? d.rows()[0])?.focus();
  }
  function close(refocus = true): void {
    if (menu.hidden) return;
    menu.hidden = true;
    menu.classList.remove('in');
    button.setAttribute('aria-expanded', 'false');
    button.classList.remove('on');
    if (refocus) button.focus();
  }

  button.addEventListener('click', () => (menu.hidden ? open() : close()));
  menu.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); return; }
    if (e.key === 'Tab') { close(false); return; }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const rows = d.rows();
    const i = rows.indexOf(document.activeElement as HTMLElement);
    rows[(i + (e.key === 'ArrowDown' ? 1 : -1) + rows.length) % rows.length]?.focus();
  });
  // A press inside the menu leaves the focus where it is. WebKit gives no focus to a pressed button: it moves it to the nearest
  // focusable ancestor (the conversation panel), and the menu, seeing the focus leave, closed before the click reached its row.
  menu.addEventListener('mousedown', (e) => e.preventDefault());
  window.addEventListener('pointerdown', (e) => { if (!menu.hidden && !menu.contains(e.target as Node) && !button.contains(e.target as Node)) { consumePress(e); close(false); } }, true);
  window.addEventListener('blur', () => close(false));
  menu.addEventListener('focusout', (e) => { const to = e.relatedTarget as Node | null; if (to !== null && !menu.contains(to) && to !== button) close(false); });

  return { open, close, isOpen: () => !menu.hidden };
}
