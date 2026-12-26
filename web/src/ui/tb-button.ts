// The icon button of the top bar and of the tools' dock (`.tb-btn`, frame.css): a glyph, its name as tooltip and accessible label.
import { h } from '../core/dom.ts';
import { glyph } from './glyphs.ts';

export function tbButton(label: string, g: Parameters<typeof glyph>[0], run: () => void): HTMLButtonElement {
  return h('button', { class: 'tb-btn', type: 'button', title: label, aria: { label }, on: { click: run } }, glyph(g));
}
