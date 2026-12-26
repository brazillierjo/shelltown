// Help text behind "?" (DESIGN.md, Do's): a small ghost button next to a heading shows or hides the paragraph that explains it. Hidden
// by default; the panels redraw often, so the open state is kept per key for this launch.
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { glyph } from './glyphs.ts';

const opened = new Set<string>();
let ids = 0;

/** The "?" button to put in a heading, and the help it toggles, to put under it. `label` names the help (default "Help"). */
export function helpBehind(key: string, texts: string[], label = t('ui.help')): { button: HTMLButtonElement; body: HTMLElement } {
  const body = h('div', { class: 'help-body' }, ...texts.map((x) => h('p', { class: 'memnote', text: x })));
  body.id = `help-${++ids}`;
  body.hidden = !opened.has(key);
  const button = h('button', { class: 'btn icon ghost help-q', type: 'button', title: label, aria: { label, expanded: String(!body.hidden), controls: body.id } }, glyph('question'));
  button.addEventListener('click', () => {
    const open = body.hidden;
    body.hidden = !open;
    if (open) opened.add(key); else opened.delete(key);
    button.setAttribute('aria-expanded', String(open));
  });
  return { button, body };
}
