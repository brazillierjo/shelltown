// The panel's width beside the stage, and its left edge that sets it: dragged, moved with the arrow keys, double-clicked back to the
// default. Apart from index.ts because the edge has its own gestures and the width its own rules (geometry.ts), kept across launches.
import { h } from '../core/dom.ts';
import { prefs } from '../core/prefs.ts';
import { setDock, sideWidth, toolDockWidth } from '../core/stage.ts';
import { DOCK_MIN, DOCK_STEP, STAGE_MIN, dockFor } from './geometry.ts';
import { P } from './page-strings.ts';

export interface DockDeps {
  /** The layer that holds the panel: `cover` lays it over the whole window, `resizing` while its edge is dragged. */
  layer: HTMLElement;
  /** A conversation is open: there is a panel to lay out. */
  open(): boolean;
  /** Folded away: the stage keeps the whole window. */
  folded(): boolean;
  /** "Enlarge": the panel lies over the whole window, whatever its width. */
  enlarged(): boolean;
  /** Popped out: a window floating over the office (ui/float.ts), the stage keeping the whole window. */
  float: { on(): boolean; place(): void; stop(): void };
  /** The terminal keeps its size while the edge is dragged (terminal-view.ts). */
  hold(on: boolean): void;
}

export interface Dock {
  /** The panel's left edge, beside it in the layer. */
  grip: HTMLElement;
  /** The width the panel has now, beside the stage (0 over the whole window). */
  width(): number;
  /** Lays the panel out for the window as it is; `chosen`: a width to try (null: the default), else the one the person keeps. */
  layout(chosen?: number | null): void;
}

export function createDock(d: DockDeps): Dock {
  const { layer } = d;
  // The panel's left edge: dragged (or moved with the arrow keys) it sets the width; a double-click goes back to the default width.
  const grip = h('div', { class: 'cw-grip', role: 'separator', tabindex: 0, title: P('panelEdge'), aria: { label: P('panelEdge'), orientation: 'vertical', valuemin: String(DOCK_MIN) } });
  /** The width the panel has now, beside the stage. */
  let width = 0;
  /** Where the panel's right edge is (the tools' dock, when open, is past it), and the room it shares with the stage (the sidebar
   *  keeps its own). */
  const W = (): number => window.innerWidth - toolDockWidth();
  const room = (): number => W() - sideWidth();

  /** A width chosen but not saved yet (keys still moving): what a relayout keeps meanwhile. */
  let unsaved: number | null | undefined;
  /** Lays the panel out for the window as it is: docked at the width the person chose (or the default) within what the window allows,
   *  the stage keeping the rest; over the whole window with "Enlarge", or when the window is too narrow to share. */
  function layout(chosen: number | null = unsaved !== undefined ? unsaved : prefs.dockWidth()): void {
    if (!d.open()) return;
    // Popped out: no width beside the stage; the window lies where the person put it.
    const float = d.float.on();
    layer.classList.toggle('float', float);
    if (float) {
      width = 0;
      setDock(0);
      layer.classList.remove('cover');
      grip.hidden = true;
      d.float.place();
      return;
    }
    d.float.stop();
    const at = dockFor(chosen, room());
    width = at.cover ? 0 : at.width;
    setDock(d.folded() ? 0 : width);
    const cover = at.cover || d.enlarged();
    layer.classList.toggle('cover', cover);
    grip.hidden = cover;
    grip.setAttribute('aria-valuenow', String(width));
    grip.setAttribute('aria-valuemax', String(Math.max(DOCK_MIN, room() - STAGE_MIN)));
  }
  /** A width the person chose (null: the default): applied, and kept for the next conversations and launches. `later`: once the keys
   *  rest, rather than at every repeat of an arrow key. */
  let keep = 0;
  function choose(w: number | null, later = false): void {
    window.clearTimeout(keep);
    // Noted before the layout: laying the panel out moves the stage, whose listeners lay it out again with what is unsaved.
    unsaved = w;
    layout(w);
    unsaved = w === null ? null : width;
    const save = (): void => { prefs.setDockWidth(unsaved ?? 0); unsaved = undefined; };
    if (later) keep = window.setTimeout(save, 400); else save();
  }
  // Dragging the edge: the pointer is captured, one layout per frame however fast it reports, and the width is kept on release. A press
  // that does not move changes nothing.
  let drag: { offset: number; x: number; moved: boolean; frame: number } | null = null;
  grip.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    // Where the pointer took the edge: the edge follows it without a jump.
    drag = { offset: W() - width - e.clientX, x: e.clientX, moved: false, frame: 0 };
    layer.classList.add('resizing');
    d.hold(true);
  });
  grip.addEventListener('pointermove', (e) => {
    const g = drag;
    if (g === null) return;
    g.x = e.clientX;
    g.moved = true;
    if (g.frame === 0) {
      g.frame = requestAnimationFrame(() => {
        g.frame = 0;
        if (drag !== g) return;
        unsaved = W() - (g.x + g.offset);
        layout(unsaved);
      });
    }
  });
  const endDrag = (): void => {
    const g = drag;
    if (g === null) return;
    drag = null;
    cancelAnimationFrame(g.frame);
    layer.classList.remove('resizing');
    d.hold(false);
    if (g.moved) choose(W() - (g.x + g.offset));
  };
  grip.addEventListener('pointerup', endDrag);
  grip.addEventListener('pointercancel', endDrag);
  grip.addEventListener('dblclick', () => choose(null));
  grip.addEventListener('keydown', (e) => {
    const step = DOCK_STEP * (e.shiftKey ? 4 : 1);
    const to = e.key === 'ArrowLeft' ? width + step : e.key === 'ArrowRight' ? width - step : e.key === 'Home' ? DOCK_MIN : e.key === 'End' ? W() : null;
    if (to === null) return;
    e.preventDefault();
    e.stopPropagation();
    choose(to, true);
  });

  return { grip, width: () => width, layout };
}
