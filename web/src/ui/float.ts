// A window that floats over the office, which the person places where they want: dragged by its head, resized by its edges and
// corners (float-model.ts keeps it inside the window, under the top bar). Used by the tools' terminal and by a conversation popped
// out of its panel. The pointer is captured and the rectangle laid out once per frame however fast it reports; it is kept on release.
// While it moves, what lies under the pointer (a terminal, a frame) takes none of its events (`.moving`).
import { h } from '../core/dom.ts';
import { TOP_BAR } from '../core/stage.ts';
import { EDGES, fitRect, moveRect, resizeRect, type Bounds, type Edge, type Rect, type Size } from './float-model.ts';

/** The room a floating window may take: the whole window under the top bar. */
const floatRoom = (): Bounds => ({ left: 0, top: TOP_BAR, right: window.innerWidth, bottom: window.innerHeight });

export interface FloatDeps {
  /** The element laid out (`position: fixed`; its left, top, width and height are set here). */
  el: HTMLElement;
  /** What drags it: a press on it that is not on a control of its own moves the window. */
  handle: HTMLElement;
  min: Size;
  /** The rectangle kept, or where it starts the first time. */
  rect(): Rect;
  /** A rectangle chosen: `done` once the drag ends (keep it then). */
  changed(r: Rect, done: boolean): void;
  /** The drag started or ended (a terminal keeps its size meanwhile). */
  moving?(on: boolean): void;
}

export interface Floating {
  /** Lays it out where it is kept, within the window as it is now (after a resize of the window, or when it starts floating). */
  place(): void;
  /** Stops floating: the handles go and its inline place is dropped. */
  stop(): void;
}

/** Controls inside the head keep their own clicks. */
const OWN = 'button, a, input, select, textarea, [role="tab"], [role="menu"], [contenteditable]';

export function makeFloating(d: FloatDeps): Floating {
  const { el } = d;
  // Created at rest: `place` makes it float (the `fw` class shows the handles, frame.css).
  const handles = EDGES.map((edge) => h('div', { class: `fw-h fw-${edge}`, attrs: { 'data-edge': edge, 'data-no-tip': '' }, aria: { hidden: 'true' } }));
  el.append(...handles);

  let now: Rect = d.rect();
  const lay = (r: Rect): void => {
    now = r;
    el.style.left = `${r.x}px`;
    el.style.top = `${r.y}px`;
    el.style.width = `${r.w}px`;
    el.style.height = `${r.h}px`;
  };

  type Drag = { edge: Edge | null; x0: number; y0: number; start: Rect; x: number; y: number; frame: number; moved: boolean };
  let drag: Drag | null = null;
  /** Where the drag puts the window now: moved by its head, or resized from an edge. */
  const rectOf = (g: Drag): Rect => (g.edge === null ? moveRect(g.start, g.x - g.x0, g.y - g.y0, floatRoom(), d.min) : resizeRect(g.start, g.edge, g.x - g.x0, g.y - g.y0, floatRoom(), d.min));
  function begin(e: PointerEvent, edge: Edge | null, on: HTMLElement): void {
    if (e.button !== 0) return;
    e.preventDefault();
    on.setPointerCapture(e.pointerId);
    drag = { edge, x0: e.clientX, y0: e.clientY, start: now, x: e.clientX, y: e.clientY, frame: 0, moved: false };
    el.classList.add('moving');
    d.moving?.(true);
  }
  function step(e: PointerEvent): void {
    const g = drag;
    if (g === null) return;
    g.x = e.clientX; g.y = e.clientY; g.moved = true;
    if (g.frame !== 0) return;
    g.frame = requestAnimationFrame(() => {
      g.frame = 0;
      if (drag !== g) return;
      const r = rectOf(g);
      lay(r);
      d.changed(r, false);
    });
  }
  function end(): void {
    const g = drag;
    if (g === null) return;
    drag = null;
    cancelAnimationFrame(g.frame);
    el.classList.remove('moving');
    d.moving?.(false);
    if (g.moved) {
      const r = rectOf(g);
      lay(r);
      d.changed(r, true);
    }
  }
  const onHead = (e: PointerEvent): void => {
    if (!el.classList.contains('fw') || (e.target instanceof Element && e.target.closest(OWN) !== null)) return;
    begin(e, null, d.handle);
  };
  d.handle.addEventListener('pointerdown', onHead);
  d.handle.addEventListener('pointermove', step);
  d.handle.addEventListener('pointerup', end);
  d.handle.addEventListener('pointercancel', end);
  for (const hd of handles) {
    hd.addEventListener('pointerdown', (e) => begin(e, hd.dataset.edge as Edge, hd));
    hd.addEventListener('pointermove', step);
    hd.addEventListener('pointerup', end);
    hd.addEventListener('pointercancel', end);
  }

  return {
    place() {
      // A layout asked for while the person drags (the window resized, a panel closing): the drag keeps the window.
      if (drag !== null) return;
      el.classList.add('fw');
      d.handle.classList.add('fw-head');
      lay(fitRect(d.rect(), floatRoom(), d.min));
    },
    stop() {
      end();
      el.classList.remove('fw');
      d.handle.classList.remove('fw-head');
      for (const k of ['left', 'top', 'width', 'height'] as const) el.style.removeProperty(k);
    },
  };
}
