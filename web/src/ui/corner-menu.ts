// "More" in the top-right corner: the system tools used now and then (capabilities, knowledge, all tools, sound, settings) leave the
// row of icons for one menu, so the corner shows only what is looked at often. A row presses the tool's own button, kept out of the
// page: its panel, its state and its shortcut work as before, and the panel gives the focus back to "More" (popup.ts, standIn).
// Under a line, rows of their own that are no tool ("Send feedback…").
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import { bindMenu, type Menu } from './menu.ts';
import { placeUnder, standIn } from './popup.ts';

export interface CornerMenu extends Menu {
  /** The "More" button, to place in the corner. */
  button: HTMLButtonElement;
  /** Adds a tool to the menu (in call order) under a short name; its button's tooltip stays the long one. */
  tuck(btn: HTMLButtonElement, name: string): void;
  /** Adds a row of its own, after the tools, under a line: its name and a short hint. `run` gets the click itself, so that it can
   *  tell a real one from a script's. */
  action(icon: GlyphName, name: string, hint: string, title: string, run: (e: MouseEvent) => void): void;
}

/** "Meta+D" → "⌘D": the shortcut a tool declares, as the menu shows it. */
export const keyLabel = (k: string): string => k.replace('Meta+', '⌘').replace('Shift+', '⇧').replace('Alt+', '⌥');

export function mountCornerMenu(root: HTMLElement): CornerMenu {
  const button = h('button', { class: 'btn icon', type: 'button', title: t('ui.more'), aria: { label: t('ui.more'), haspopup: 'menu', expanded: 'false' } }, glyph('more'));
  const menu = h('div', { class: 'popup cornermenu', role: 'menu', aria: { label: t('ui.more') } });
  root.append(menu);
  const entries: { row: HTMLButtonElement; src?: HTMLButtonElement }[] = [];
  const m = bindMenu({
    button, menu, rows: () => entries.filter((x) => !x.row.hidden).map((x) => x.row),
    place: () => {
      // A row mirrors its tool's state (the sound's on or off), and is there only while its tool is ("All tools", once one was used).
      for (const { row, src } of entries) {
        if (src === undefined) continue;
        row.hidden = src.hidden;
        const pressed = src.getAttribute('aria-pressed');
        if (pressed !== null) row.setAttribute('aria-checked', pressed);
        row.classList.toggle('on', src.classList.contains('on'));
      }
      placeUnder(menu, button);
    },
  });

  return {
    ...m,
    button,
    tuck(src, name) {
      // The pictograms come along (the sound has two, on and off: its `sound` class picks the one to show).
      const glyphs = [...src.querySelectorAll('.gl')].map((g) => g.cloneNode(true));
      const keys = src.getAttribute('aria-keyshortcuts');
      const row = h('button', { class: `row link${src.classList.contains('sound') ? ' sound' : ''}`, type: 'button', title: src.title, role: src.hasAttribute('aria-pressed') ? 'menuitemcheckbox' : 'menuitem' },
        ...glyphs, h('span', { class: 'rt', text: name }), keys !== null ? h('kbd', { text: keyLabel(keys) }) : null);
      row.addEventListener('click', () => { m.close(false); src.click(); });
      entries.push({ row, src });
      menu.append(row);
      standIn(src, button);
    },
    action(icon, name, hint, title, run) {
      const row = h('button', { class: 'row link own', type: 'button', title, role: 'menuitem' },
        glyph(icon), h('span', { class: 'rtt' }, h('span', { class: 'rt', text: name }), h('span', { class: 'rm', text: hint })));
      row.addEventListener('click', (e) => { m.close(); run(e); });
      entries.push({ row });
      menu.append(row);
    },
  };
}
