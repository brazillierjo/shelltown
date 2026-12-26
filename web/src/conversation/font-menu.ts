// The status bar's "Aa": the terminals' font and its size, in a small menu over the bar. Each font is named in its own face; the
// choice applies at once to every terminal and is kept (term-font.ts). Settings › Conversations offers the same.
import { h } from '../core/dom.ts';
import { prefs } from '../core/prefs.ts';
import { glyph } from '../ui/glyphs.ts';
import { bindMenu } from '../ui/menu.ts';
import { P } from './page-strings.ts';
import { defaultFontName, setTermFont, termFonts } from './term-font.ts';
import { fontSize, stepSize } from './term-font-model.ts';

export interface FontMenu {
  button: HTMLButtonElement;
  menu: HTMLElement;
  close(refocus?: boolean): void;
  isOpen(): boolean;
}

export function createFontMenu(): FontMenu {
  const button = h('button', { class: 'sb-tool sb-font', type: 'button', title: P('termFont'), aria: { label: P('termFont'), haspopup: 'menu', expanded: 'false' } }, glyph('font'));
  const list = h('div', { class: 'fm-list', role: 'group', aria: { label: P('termFont') } });
  const sizeText = h('span', { class: 'fm-size-t' });
  const smaller = h('button', { class: 'cw-mi fm-step', type: 'button', role: 'menuitem', title: P('termFontSmaller'), aria: { label: P('termFontSmaller') }, on: { click: () => step(-1) } }, h('span', { text: '−', aria: { hidden: 'true' } }));
  const larger = h('button', { class: 'cw-mi fm-step', type: 'button', role: 'menuitem', title: P('termFontLarger'), aria: { label: P('termFontLarger') }, on: { click: () => step(1) } }, h('span', { text: '+', aria: { hidden: 'true' } }));
  const menu = h('div', { class: 'cw-openin cw-fontmenu', role: 'menu', aria: { label: P('termFont') } },
    list, h('div', { class: 'fm-size' }, sizeText, smaller, larger), h('p', { class: 'fm-hint', text: P('termFontHint') }));

  function paint(): void {
    const chosen = prefs.termFont();
    list.replaceChildren(...[{ id: '', name: P('termFontDefault', { font: defaultFontName() }), family: null as string | null }, ...termFonts().map((f) => ({ id: f.id, name: f.name, family: f.family }))].map((f) => {
      const row = h('button', { class: `cw-mi fm-font${f.id === chosen ? ' on' : ''}`, type: 'button', role: 'menuitemradio', aria: { checked: String(f.id === chosen) }, on: { click: () => { setTermFont(f.id); paint(); } } },
        h('span', { class: 'fm-name', text: f.name }));
      if (f.family !== null) (row.firstElementChild as HTMLElement).style.fontFamily = f.family;
      return row;
    }));
    const size = fontSize(prefs.termFontSize());
    sizeText.textContent = P('termFontSize', { px: size });
  }
  function step(dir: -1 | 1): void {
    setTermFont(prefs.termFont(), stepSize(prefs.termFontSize(), dir));
    paint();
  }

  const m = bindMenu({ button, menu, rows: () => [...menu.querySelectorAll<HTMLElement>('.cw-mi')], place: paint });
  return { button, menu, close: m.close, isOpen: m.isOpen };
}
