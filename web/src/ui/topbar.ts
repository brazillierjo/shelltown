// The top bar, across the window: the title bar's band, where the window buttons sit. On the left the sidebar's button and the
// views; the demo's banner in the middle; on the right the screen kept awake and the text size,
// the conversation panel's button, then the tools' dock's (the browser…). Its controls are holes in the window's drag strip (titlebar-holes.ts): the rest of it drags the
// window, as a title bar does.
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import { h } from '../core/dom.ts';
import { t, tn } from '../core/i18n.ts';
import { glyph } from './glyphs.ts';
import type { Sidebar } from './sidebar.ts';
import { mountKeepAwake } from './keep-awake.ts';
import { mountTextSize } from './text-size.ts';

export interface TopbarDeps {
  root: HTMLElement;
  events: Bus<AppEvents>;
  sidebar: Pick<Sidebar, 'toggle' | 'isOpen' | 'onToggle' | 'peek'>;
  /** The demo's banner. */
  banner: HTMLElement;
  /** The tools' dock's buttons, after the conversation panel's. */
  tools: HTMLButtonElement[];
  /** How many conversations run in a terminal: the terminals' view says it. */
  liveTerminals(): number;
}

export function mountTopbar(d: TopbarDeps): { el: HTMLElement; update(): void; views: HTMLElement; tools: HTMLElement; awake: HTMLElement; textSize: HTMLElement; restore(): void } {
  // The two views of the window: the office, or every terminal at once (⌘T). One click from either to the other.
  const office = h('button', { class: 'tb-view', type: 'button', on: { click: () => { if (wall) d.events.emit('toggle-terminals', {}); } } }, glyph('office'), h('span', { text: t('topbar.office') }));
  const termCount = h('span', { class: 'tb-count', aria: { hidden: 'true' } });
  const terminals = h('button', { class: 'tb-view', type: 'button', title: `${t('wall.open')} (⌘T)`, aria: { keyshortcuts: 'Meta+T' }, on: { click: () => { if (!wall) d.events.emit('toggle-terminals', {}); } } }, glyph('terminal'), h('span', { text: t('topbar.terminals') }), termCount);
  const views = h('div', { class: 'tb-views', role: 'group', aria: { label: t('topbar.views') } }, office, terminals);
  let wall = false, painted = '';
  const paintViews = (): void => {
    const n = d.liveTerminals(), key = `${wall}|${n}`;
    if (key === painted) return;
    painted = key;
    office.setAttribute('aria-pressed', String(!wall));
    terminals.setAttribute('aria-pressed', String(wall));
    terminals.setAttribute('aria-label', n > 0 ? tn('topbar.terminals_running', n) : t('topbar.terminals'));
    termCount.textContent = n > 0 ? String(n) : '';
    termCount.hidden = n === 0;
  };
  d.events.on('terminals-shown', ({ open }) => { wall = open; paintViews(); });
  paintViews();

  const side = h('button', { class: 'tb-btn', type: 'button', title: t('sidebar.toggle'), aria: { label: t('sidebar.toggle'), keyshortcuts: 'Meta+B' }, on: { click: () => d.sidebar.toggle() } }, glyph('sidebar'));
  // Folded away, the sidebar comes over the office while the pointer rests on its button (sidebar.ts, `peek`).
  side.addEventListener('pointerenter', (e) => { if (e.pointerType !== 'touch' && !d.sidebar.isOpen()) d.sidebar.peek(true); });
  side.addEventListener('pointerleave', () => d.sidebar.peek(false));
  const paintSide = (open: boolean): void => side.setAttribute('aria-pressed', String(open));
  paintSide(d.sidebar.isOpen());
  d.sidebar.onToggle(paintSide);

  // The conversation panel: folded away or back; nothing to show while no conversation is open.
  const conv = h('button', { class: 'tb-btn', type: 'button', on: { click: () => d.events.emit('fold-conversation', {}) } }, glyph('panel-right'));
  const paintConv = (has: boolean, shown: boolean): void => {
    const label = !has ? t('topbar.no_conversation') : shown ? t('topbar.hide_conversation') : t('topbar.show_conversation');
    conv.disabled = !has;
    conv.title = label;
    conv.setAttribute('aria-label', label);
    conv.setAttribute('aria-pressed', String(has && shown));
  };
  paintConv(false, false);
  d.events.on('conversation-shown', ({ sessionId, shown }) => paintConv(sessionId !== null, shown));

  const tools = h('div', { class: 'tb-tools' }, ...d.tools);
  const textSize = mountTextSize();
  // The screen kept awake (keep-awake.ts), beside the text size: both are about the window itself.
  const awake = mountKeepAwake();
  const el = h('header', { class: 'tb' },
    h('div', { class: 'tb-l' }, side, views),
    h('div', { class: 'tb-c' }, d.banner),
    h('div', { class: 'tb-r', role: 'toolbar', aria: { label: t('topbar.panels') } }, awake.el, textSize.el, h('span', { class: 'tb-sep', aria: { hidden: 'true' } }), conv, h('span', { class: 'tb-sep', aria: { hidden: 'true' } }), tools));
  d.root.append(el);
  return { el, update: paintViews, views, tools, awake: awake.el, textSize: textSize.el, restore: () => { textSize.apply(); awake.apply(); } };
}
