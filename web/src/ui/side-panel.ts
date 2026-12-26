// The tools' panel: the memories, capabilities, project knowledge and the projects dashboard open in it, docked on the left
// of the window and laid over the office, the mirror of the conversation's panel on the right and drawn the same way in pixel art.
// One tool at a time: another one takes its place. It slides in from the edge and back; Escape, its close button or a click on an
// empty spot of the office close it. It is not a modal: the office and the conversation stay usable beside it and the keyboard is
// never held in it. What it lists scrolls without a scroll bar: a fade at an edge says there is more.
import '../styles/side-panel.css';
import type { SoundCue } from '../../../shared/protocol/protocol.d.ts';
import { clear, h } from '../core/dom.ts';
import { setDockLeft } from '../core/stage.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import { pixelGlyph } from './pixel-glyphs.ts';
import { focusBack } from './popup.ts';
import { slide } from './slide.ts';
import { stacked } from './stack.ts';

export interface SideTool {
  /** Its class on the panel, for the tool's own styles (the memories' `mempop`, the capabilities' `cappop`…). */
  cls?: string;
  /** Its controls that stay in view under the title (a project, a search, a filter). */
  top?: HTMLElement[];
  /** What scrolls. */
  body: HTMLElement;
  /** Buttons beside the close button (read again…). */
  actions?: HTMLElement[];
  /** Its close button's name ("Close the memories"). */
  closeLabel: string;
  /** It left the panel. */
  onClose(): void;
}

export interface SidePanel {
  /** Shows a tool, in place of the one shown. `from`: what gets the focus back when the panel closes. */
  show(tool: SideTool, title: string, icon: GlyphName, from: HTMLElement | null): void;
  /** The title of the tool shown changed (its project, for instance). */
  retitle(tool: SideTool, title: string): void;
  /** Closes the panel; `refocus` false leaves the focus where the person put it. */
  close(refocus?: boolean): void;
  showing(tool: SideTool): boolean;
  isOpen(): boolean;
}

/** Its width: a third of the window, between 340 and 460 px. */
const widthFor = (w: number): number => Math.round(Math.min(460, Math.max(340, w * 0.3)));

export function mountSidePanel(d: { root: HTMLElement; reduce: () => boolean; cue(name: SoundCue): void }): SidePanel {
  const layer = h('div', { class: 'sp-layer' });
  layer.hidden = true;
  const iconBox = h('span', { class: 'sp-icon', aria: { hidden: 'true' } });
  const titleEl = h('h2', { class: 'sp-title' });
  const actions = h('span', { class: 'sp-actions' });
  const closeBtn = h('button', { class: 'cw-ibtn sp-close', type: 'button', on: { click: () => api.close() } }, pixelGlyph('close'));
  const top = h('div', { class: 'sp-top' });
  const scroll = h('div', { class: 'sp-scroll' });
  const panel = h('aside', { class: 'sp', role: 'region', tabindex: -1 }, h('div', { class: 'sp-head' }, iconBox, titleEl, actions, closeBtn), top, scroll);
  layer.append(panel);
  d.root.append(layer);
  stacked(layer);
  const motion = slide(layer, 'left', d.reduce);
  let current: SideTool | null = null;
  let opener: HTMLElement | null = null;

  /** The fades at the list's edges: the top one once it scrolled, the bottom one while there is more under it. */
  function paintEdges(): void {
    scroll.classList.toggle('less', scroll.scrollTop > 2);
    scroll.classList.toggle('more', scroll.scrollTop + scroll.clientHeight < scroll.scrollHeight - 2);
  }
  scroll.addEventListener('scroll', paintEdges, { passive: true });
  const watch = new ResizeObserver(paintEdges);
  watch.observe(scroll);

  const api: SidePanel = {
    show(tool, title, icon, from): void {
      const was = current;
      if (was !== tool) {
        current = tool;
        was?.onClose();
        if (was !== null) watch.unobserve(was.body);
        panel.className = tool.cls === undefined ? 'sp' : `sp ${tool.cls}`;
        clear(top); top.append(...(tool.top ?? [])); top.hidden = top.childElementCount === 0;
        clear(actions); actions.append(...(tool.actions ?? []));
        clear(iconBox); iconBox.append(glyph(icon));
        closeBtn.title = tool.closeLabel; closeBtn.setAttribute('aria-label', tool.closeLabel);
        scroll.replaceChildren(tool.body);
        scroll.scrollTop = 0;
        watch.observe(tool.body);
      }
      if (from !== null) opener = from;
      api.retitle(tool, title);
      if (was === null) {
        layer.hidden = false;
        setDockLeft(widthFor(window.innerWidth));
        d.cue('open');
        motion.in();
      }
      // The keyboard goes to the panel itself (Tab then reaches its controls), without lighting a ring on its close button.
      panel.focus({ preventScroll: true });
    },
    retitle(tool, title): void {
      if (current !== tool) return;
      titleEl.textContent = title;
      titleEl.title = title;
      panel.setAttribute('aria-label', title);
    },
    close(refocus = true): void {
      const was = current;
      if (was === null) return;
      current = null;
      was.onClose();
      watch.unobserve(was.body);
      d.cue('close');
      motion.out(() => { if (current === null) { layer.hidden = true; setDockLeft(0); clear(scroll); clear(top); clear(actions); } });
      if (refocus) focusBack(opener);
      opener = null;
    },
    showing: (tool) => current === tool,
    isOpen: () => current !== null,
  };

  // Escape from inside the panel (its search field included): the panel closes, unless a control in it used the key first.
  panel.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.defaultPrevented) { e.preventDefault(); e.stopPropagation(); api.close(); } });
  window.addEventListener('resize', () => { if (current !== null) setDockLeft(widthFor(window.innerWidth)); });
  return api;
}
