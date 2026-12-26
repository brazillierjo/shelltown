// The stage: the part of the window the office is seen in and the HUD's controls use. The frame keeps the rest: the top bar across
// the window (the title bar's band, where the window buttons sit), the sidebar on the left (it folds away), and the panels: the
// tools' panel beside the sidebar, the conversation panel on the right. The office under them does not move, and the HUD's corners,
// bars and popups keep to the stage, where they stay within reach. The widths are read by the HUD's stylesheet (`--side`, `--dock-left`:
// where the stage starts; `--dock`: the HUD box ends where the conversation begins) and by whatever clamps a popup; and the HUD's own
// bands, top and bottom, which the studio in full screen keeps clear of.
import { Bus } from './bus.ts';

/** Height of the top bar, in CSS px: the title bar's band (the window buttons are centred in it) and the frame's own controls. The
 *  stylesheet's `--top`. */
export const TOP_BAR = 38;

let conv = 0;
let tool = 0;
let dockLeft = 0;
let side = 0;
/** What the right docks cover together: the conversation panel and the tools' dock at the window's right edge. */
let dock = 0;
const changes = new Bus<{ change: undefined }>();
let bands = (): { top: number; bottom: number } => ({ top: 0, bottom: 0 });

/** Where the stage ends, in CSS px from the window's left edge: the window less the conversation panel and the tools' dock. */
export const stageWidth = (): number => Math.max(0, window.innerWidth - dock);

/** The tools' dock's width now, in CSS px (0: closed). */
export const toolDockWidth = (): number => tool;

/** Where the stage begins, in CSS px from the window's left edge: past the sidebar and the tools' panel. */
export const stageLeft = (): number => side + dockLeft;

/** The sidebar's width now, in CSS px (0: folded away). */
export const sideWidth = (): number => side;

/** The left edge of something `w` wide laid on the stage, kept between the two panels with `margin` on each side. */
export const clampX = (x: number, w: number, margin: number): number => Math.max(stageLeft() + margin, Math.min(stageWidth() - w - margin, x));

function setVar(name: string, width: number): number {
  const w = Math.max(0, Math.round(width));
  document.documentElement.style.setProperty(name, `${w}px`);
  return w;
}

/** Calls `fn` each time a panel opens, closes or changes width, once the new widths are read; returns how to stop. */
export const onStageChange = (fn: () => void): (() => void) => changes.on('change', fn);
const changed = (): void => changes.emit('change', undefined);

/** How far the HUD reaches into the window, in CSS px from its top edge (the top bar) and from its bottom edge (the toolbar, the
 *  zoom). Measured by the interface when asked, never each frame. */
export const hudBands = (): { top: number; bottom: number } => bands();
export function setHudBands(read: () => { top: number; bottom: number }): void { bands = read; }

/** The right docks together (`--dock`, where the HUD box ends), from the conversation panel's width and the tools' dock's. */
function setRight(): void {
  dock = setVar('--dock', conv + tool);
  changed();
}

/** The conversation panel covers this width, beside the tools' dock (0: none, or folded away). */
export function setDock(width: number): void {
  if (Math.max(0, Math.round(width)) !== conv) { conv = setVar('--dock-conv', width); setRight(); }
}

/** The tools' dock covers this width at the window's right edge (0: closed). */
export function setToolDock(width: number): void {
  if (Math.max(0, Math.round(width)) !== tool) { tool = setVar('--dock-tool', width); setRight(); }
}

/** The stage's left edge (`--stage-left`: the sidebar and the tools' panel beside it), where the HUD's left-side parts start and
 *  around which its centred parts centre. */
function setLeft(): void {
  setVar('--stage-left', side + dockLeft);
  changed();
}

/** The tools' panel covers this width beside the sidebar (0: none). */
export function setDockLeft(width: number): void {
  if (Math.max(0, Math.round(width)) !== dockLeft) { dockLeft = setVar('--dock-left', width); setLeft(); }
}

/** The sidebar covers this width on the left (0: folded away). */
export function setSide(width: number): void {
  if (Math.max(0, Math.round(width)) !== side) { side = setVar('--side', width); setLeft(); }
}
