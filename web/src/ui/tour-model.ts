// The guided tour of the demo (issue #69): its steps, their order, the frame and where the caption goes, without DOM, so it
// can be tested. One step per zone of the window that is really there, a frame around it and one line of text; a zone that is
// not on screen when the tour starts (no assistant at work) has no step. The last step offers to leave
// the demo; leaving the tour keeps the demo running.
import type { Client } from '../core/client.ts';
import type { Key } from '../core/i18n.ts';

/** A zone of the window the tour frames: a room, an agent and an assistant of the office, the terminals' font in a conversation,
 *  a plate or a button of the HUD and of the top bar, a memory cabinet, the demo's banner. */
export type TourZone = 'office' | 'agent' | 'termfont' | 'assistant' | 'sidebar' | 'views' | 'awake' | 'textsize' | 'tools' | 'city' | 'dashboard' | 'memory' | 'help' | 'demo';

/** One step: the zone, its name (a short title) and its one line. `after`: the zone shows only once the step opens it (the
 *  terminals' font, in the conversation of the agent framed before), so the step is there when that zone is. */
export interface TourStep { zone: TourZone; name: Key; text: Key; after?: TourZone }

export const TOUR_STEPS: readonly TourStep[] = [
  { zone: 'office', name: 'help.office', text: 'tour.office.t' },
  { zone: 'agent', name: 'help.terminal', text: 'tour.agent.t' },
  { zone: 'termfont', name: 'tour.termfont', text: 'tour.termfont.t', after: 'agent' },
  { zone: 'assistant', name: 'help.assistants', text: 'tour.assistant.t' },
  { zone: 'sidebar', name: 'sidebar.label', text: 'tour.sidebar.t' },
  { zone: 'views', name: 'topbar.views', text: 'tour.views.t' },
  { zone: 'awake', name: 'topbar.awake', text: 'tour.awake.t' },
  { zone: 'textsize', name: 'tour.textsize', text: 'tour.textsize.t' },
  { zone: 'tools', name: 'tour.tools', text: 'tour.tools.t' },
  { zone: 'city', name: 'help.city', text: 'tour.city.t' },
  { zone: 'dashboard', name: 'legend.dashboard', text: 'tour.dashboard.t' },
  { zone: 'memory', name: 'memory.title', text: 'tour.memory.t' },
  { zone: 'help', name: 'help.title', text: 'tour.help.t' },
  { zone: 'demo', name: 'tour.end', text: 'tour.end.t' },
];

/** The steps of this tour, in order: those whose zone is on screen (`present`), or the zone that opens it, and the last one (the
 *  banner) always. */
export function tourSteps(present: (zone: TourZone) => boolean): TourStep[] {
  return TOUR_STEPS.filter((s) => s.zone === 'demo' || present(s.after ?? s.zone));
}

/** The tour runs over the demo only: `end` is called whenever the model says the demo no longer runs, however it ended (the
 *  banner, the switch in Settings, an engine restarted or reconnected without it). */
export function endWithDemo(client: Pick<Client, 'bus' | 'model'>, end: () => void): void {
  const check = (): void => { if (client.model.demo?.active !== true) end(); };
  client.bus.on('demo', check);
  client.bus.on('snapshot', check);
}

/** How long the frame keeps the place it found for its zone while the camera rests (ms): an agent walks, a panel slides, so it
 *  looks again; in between, nothing is read from the office or the page. */
export const LOCATE_MS = 250;
/** The frame looks for its zone again: at a new step (nothing drawn for it yet), at every frame while the camera moves, or
 *  `LOCATE_MS` after its last look. */
export const locateDue = (now: number, lastAt: number, stepDrawn: boolean, cameraMoving: boolean): boolean =>
  !stepDrawn || cameraMoving || now - lastAt >= LOCATE_MS;

/** The step a gesture leads to: Back stops at the first one, Next after the last one ends the tour (`null`). */
export function stepAfter(index: number, count: number, gesture: 'next' | 'back'): number | null {
  if (gesture === 'back') return Math.max(0, index - 1);
  return index + 1 < count ? index + 1 : null;
}

export interface Rect { x: number; y: number; w: number; h: number }
interface Size { w: number; h: number }

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(v, hi));

/** An agent's box on screen from where its feet are (`scale`: CSS px per pixel of the world): an assistant is drawn at three
 *  quarters of an agent's size. */
export function agentBox(at: { x: number; y: number; scale: number }, assistant: boolean): Rect {
  const s = at.scale * (assistant ? 0.75 : 1);
  return { x: at.x - 8 * s, y: at.y - 28 * s, w: 16 * s, h: 30 * s };
}

/** The first point well inside the view (`margin` from its edges), or null: the agent the tour frames is one you can see. */
export function firstInView<T extends { x: number; y: number }>(points: readonly T[], view: Size, margin: number): T | null {
  return points.find((p) => p.x >= margin && p.x <= view.w - margin && p.y >= margin && p.y <= view.h - margin) ?? null;
}

/** The frame around a zone: `pad` around it, in whole pixels, kept `inset` inside the view so that a zone along the window's
 *  edge keeps its four sides. */
export function frameAround(zone: Rect, view: Size, pad: number, inset: number): Rect {
  const x0 = Math.round(clamp(zone.x - pad, inset, view.w - inset)), y0 = Math.round(clamp(zone.y - pad, inset, view.h - inset));
  const x1 = Math.round(clamp(zone.x + zone.w + pad, inset, view.w - inset)), y1 = Math.round(clamp(zone.y + zone.h + pad, inset, view.h - inset));
  return { x: x0, y: y0, w: Math.max(0, x1 - x0), h: Math.max(0, y1 - y0) };
}

/** Where the caption plate goes beside the frame, clear of it: under it when it fits, else above it, else to its left or right (a
 *  tall zone at the window's side); null when none fits (a zone as large as the window). Never outside the view (`margin`). */
export function placeBeside(frame: Rect, box: Size, view: Size, gap: number, margin: number): { x: number; y: number } | null {
  const maxX = Math.max(margin, view.w - margin - box.w), maxY = Math.max(margin, view.h - margin - box.h);
  const centredX = clamp(frame.x + frame.w / 2 - box.w / 2, margin, maxX), centredY = clamp(frame.y + frame.h / 2 - box.h / 2, margin, maxY);
  const below = frame.y + frame.h + gap, above = frame.y - gap - box.h, left = frame.x - gap - box.w, right = frame.x + frame.w + gap;
  const at = (x: number, y: number): { x: number; y: number } => ({ x: Math.round(x), y: Math.round(y) });
  if (below + box.h <= view.h - margin) return at(centredX, below);
  if (above >= margin) return at(centredX, above);
  if (left >= margin) return at(left, centredY);
  if (right + box.w <= view.w - margin) return at(right, centredY);
  return null;
}

/** Where the caption plate goes: beside the frame (`placeBeside`), else over the bottom of the frame (a zone as large as the
 *  window). Never outside the view (`margin`). */
export function placeCaption(frame: Rect, box: Size, view: Size, gap: number, margin: number): { x: number; y: number } {
  return placeBeside(frame, box, view, gap, margin)
    ?? { x: Math.round(clamp(frame.x + frame.w / 2 - box.w / 2, margin, Math.max(margin, view.w - margin - box.w))), y: Math.round(Math.max(margin, view.h - margin - box.h)) };
}
