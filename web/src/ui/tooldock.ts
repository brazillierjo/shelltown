// The tools' dock, at the window's right edge, beside the conversation panel, as a desktop app's side pane: one tool at a time (the
// project's terminal, the browser, the iOS Simulator, the artifacts), picked with the top bar's buttons; the same button again closes
// it. It slides in from the edge like the panels, and the stage gives it its room (core/stage.ts); its left edge, dragged, sets its
// width, kept across launches (issue 106). A tool that `floats` (the terminal, issue 121) opens instead as a window over the office,
// at the top right until the person moves it: dragged by its head, resized by its edges and corners, its place kept across launches
// (float.ts); the stage keeps its room. A button of its head docks it as a panel, and back. It is not a modal: the office and the
// conversation stay usable beside it; Escape from inside it closes it. Pressed, focused or opened, it comes over the conversation (stack.ts).
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { setToolDock, sideWidth, stageLeft, TOP_BAR } from '../core/stage.ts';
import { makeFloating } from './float.ts';
import { parseRect, rectText, type Rect } from './float-model.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import { dockWidthFor } from './tooldock-model.ts';
import { slide } from './slide.ts';
import { stacked } from './stack.ts';

/** A tool of the dock. */
export interface DockTool {
  id: string;
  /** Its name: the dock's title and the top bar's button's accessible name. */
  name: string;
  /** What it is for, in a few words: the top bar's button's tooltip (its name when there is none). */
  tip?: string;
  glyph: GlyphName;
  /** Its controls beside the title (an address field, a device…). */
  head?: HTMLElement[];
  body: HTMLElement;
  /** It was shown in the dock (true), or left it (false). */
  shown?(on: boolean): void;
  /** It may float over the office (`prefs.terminalFloat`, on by default) rather than dock as a panel. */
  floats?: boolean;
  /** Keeps its size while its window is dragged or resized (a terminal resizes once, on release). */
  hold?(on: boolean): void;
}

export interface ToolDock {
  /** Adds a tool; returns its button for the top bar. */
  add(tool: DockTool): HTMLButtonElement;
  open(id: string): void;
  toggle(id: string): void;
  close(): void;
  current(): string | null;
  /** True while the dock slides in or out: a native view over it waits until it rests. */
  moving(): boolean;
}

export function mountToolDock(d: { root: HTMLElement; reduce: () => boolean }): ToolDock {
  const titleEl = h('h2', { class: 'td-title' });
  const head = h('div', { class: 'td-head-tools' });
  const floatBtn = h('button', { class: 'tb-btn td-float', type: 'button', on: { click: () => { prefs.setTerminalFloat(!prefs.terminalFloat()); lay(); } } });
  const closeBtn = h('button', { class: 'tb-btn td-close', type: 'button', title: t('dock.close'), aria: { label: t('dock.close') }, on: { click: () => api.close() } }, glyph('close'));
  const bodyBox = h('div', { class: 'td-body' });
  // The left edge: dragged it sets the width, double-clicked it goes back to the default one.
  const grip = h('div', { class: 'td-grip', role: 'separator', tabindex: -1, title: t('dock.edge'), aria: { label: t('dock.edge'), orientation: 'vertical' } });
  const headEl = h('div', { class: 'td-head' }, titleEl, head, floatBtn, closeBtn);
  const panel = h('aside', { class: 'td', role: 'region', tabindex: -1 }, headEl, bodyBox);
  // The edge straddles the panel's border, outside the panel (which clips): the native view of a tool (the browser, the simulator)
  // lies over the panel, and must find nothing of the page over its corners (native-pane.ts); half the edge stays outside it.
  const layer = h('div', { class: 'td-layer' }, panel, grip);
  layer.hidden = true;
  d.root.append(layer);
  const toFront = stacked(layer);
  const motion = slide(layer, 'right', d.reduce);
  const tools = new Map<string, { tool: DockTool; btn: HTMLButtonElement }>();
  let current: string | null = null;
  /** A width being dragged, not saved yet. */
  let dragged: number | null = null;

  const floating = (): boolean => current !== null && tools.get(current)?.tool.floats === true && prefs.terminalFloat();
  /** Floating, where the person put it; the first time at the top right, 600 × 440 at most, a small margin around it. */
  const startRect = (): Rect => {
    const w = Math.min(600, window.innerWidth - stageLeft() - 24), h = Math.min(440, window.innerHeight - TOP_BAR - 24);
    return { x: window.innerWidth - 12 - w, y: TOP_BAR + 12, w, h };
  };
  const win = makeFloating({
    el: layer, handle: headEl, min: { w: 320, h: 180 },
    rect: () => parseRect(prefs.termRect()) ?? startRect(),
    changed: (r, done) => { if (done) prefs.setTermRect(rectText(r)); },
    moving: (on) => { if (current !== null) tools.get(current)?.tool.hold?.(on); },
  });
  /** Lays the dock out as it is: floating (the stage keeps the window) or a panel of its width. */
  function lay(): void {
    if (current === null) return;
    const float = floating();
    layer.classList.toggle('float', float);
    const label = float ? t('dock.as_panel') : t('dock.float');
    floatBtn.hidden = tools.get(current)?.tool.floats !== true;
    floatBtn.title = label;
    floatBtn.setAttribute('aria-label', label);
    floatBtn.replaceChildren(glyph(float ? 'panel-right' : 'expand'));
    grip.hidden = float;
    if (float) win.place(); else win.stop();
    setToolDock(float ? 0 : dockWidthFor(window.innerWidth, sideWidth(), dragged ?? prefs.toolDockWidth()));
  }

  function paintButtons(): void {
    for (const [id, x] of tools) x.btn.setAttribute('aria-pressed', String(id === current));
  }
  function place(id: string): void {
    const x = tools.get(id);
    if (x === undefined) return;
    const was = current === null ? undefined : tools.get(current);
    was?.tool.shown?.(false);
    current = id;
    titleEl.textContent = x.tool.name;
    panel.setAttribute('aria-label', x.tool.name);
    clear(head); head.append(...(x.tool.head ?? []));
    bodyBox.replaceChildren(x.tool.body);
    paintButtons();
    x.tool.shown?.(true);
  }

  // Dragging the edge: the pointer is captured, one layout per frame, the width kept on release. A press that does not move changes
  // nothing.
  let drag: { x: number; moved: boolean; frame: number } | null = null;
  grip.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    drag = { x: e.clientX, moved: false, frame: 0 };
    layer.classList.add('resizing');
  });
  grip.addEventListener('pointermove', (e) => {
    const g = drag;
    if (g === null) return;
    g.x = e.clientX;
    g.moved = true;
    if (g.frame === 0) g.frame = requestAnimationFrame(() => { g.frame = 0; if (drag === g) { dragged = window.innerWidth - g.x; lay(); } });
  });
  const endDrag = (): void => {
    const g = drag;
    if (g === null) return;
    drag = null;
    cancelAnimationFrame(g.frame);
    layer.classList.remove('resizing');
    if (g.moved) prefs.setToolDockWidth(dockWidthFor(window.innerWidth, sideWidth(), window.innerWidth - g.x));
    dragged = null;
    lay();
  };
  grip.addEventListener('pointerup', endDrag);
  grip.addEventListener('pointercancel', endDrag);
  grip.addEventListener('dblclick', () => { prefs.setToolDockWidth(0); lay(); });

  const api: ToolDock = {
    add(tool) {
      const btn = h('button', { class: 'tb-btn', type: 'button', title: tool.tip ?? tool.name, aria: { label: tool.name, pressed: 'false' }, on: { click: () => api.toggle(tool.id) } }, glyph(tool.glyph));
      tools.set(tool.id, { tool, btn });
      return btn;
    },
    open(id) {
      if (!tools.has(id)) return;
      const opening = current === null;
      place(id);
      toFront();
      if (opening) layer.hidden = false;
      lay();
      if (opening) motion.in();
    },
    // The same button again closes it, unless it lay behind another window: it comes to the front first.
    toggle(id) { if (current !== id) api.open(id); else if (!toFront()) api.close(); },
    close() {
      const was = current === null ? undefined : tools.get(current);
      if (was === undefined) return;
      current = null;
      was.tool.shown?.(false);
      paintButtons();
      if (layer.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
      motion.out(() => { if (current === null) { layer.hidden = true; layer.classList.remove('float'); win.stop(); setToolDock(0); } });
    },
    current: () => current,
    moving: () => layer.getAnimations({ subtree: true }).some((a) => a.playState === 'running'),
  };
  panel.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.defaultPrevented) { e.preventDefault(); e.stopPropagation(); api.close(); } });
  window.addEventListener('resize', lay);
  return api;
}
