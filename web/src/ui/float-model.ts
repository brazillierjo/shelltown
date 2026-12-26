// A window that floats over the office (the tools' terminal, a conversation popped out): where it is and how big, moved by its head
// and resized by its edges and corners (float.ts draws the handles). Pure, tested: the rectangle stays within the room it is given,
// never smaller than its minimum, and a rectangle kept across launches is read back safely.

export interface Rect { x: number; y: number; w: number; h: number }
/** The room a window may take: the window under the top bar, in CSS px. */
export interface Bounds { left: number; top: number; right: number; bottom: number }
export interface Size { w: number; h: number }
/** A side or a corner to resize from. */
export type Edge = 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';
export const EDGES: readonly Edge[] = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'];

const clamp = (v: number, a: number, b: number): number => Math.min(Math.max(v, a), Math.max(a, b));

/** The rectangle within `b`: no smaller than `min` (nor larger than the room), moved back inside whole. */
export function fitRect(r: Rect, b: Bounds, min: Size): Rect {
  const roomW = Math.max(0, b.right - b.left), roomH = Math.max(0, b.bottom - b.top);
  const w = Math.round(clamp(r.w, Math.min(min.w, roomW), roomW));
  const h = Math.round(clamp(r.h, Math.min(min.h, roomH), roomH));
  return { x: Math.round(clamp(r.x, b.left, b.right - w)), y: Math.round(clamp(r.y, b.top, b.bottom - h)), w, h };
}

/** Moved by (dx, dy) from where the drag started, within the room. */
export const moveRect = (start: Rect, dx: number, dy: number, b: Bounds, min: Size): Rect => fitRect({ ...start, x: start.x + dx, y: start.y + dy }, b, min);

/** Resized from an edge or a corner by (dx, dy) from where the drag started: the opposite side stays where it is; the minimum and the
 *  room stop it. */
export function resizeRect(start: Rect, edge: Edge, dx: number, dy: number, b: Bounds, min: Size): Rect {
  let { x, y } = start;
  let right = start.x + start.w, bottom = start.y + start.h;
  if (edge.includes('e')) right = clamp(right + dx, x + min.w, b.right);
  if (edge.includes('s')) bottom = clamp(bottom + dy, y + min.h, b.bottom);
  if (edge.includes('w')) x = clamp(x + dx, b.left, right - min.w);
  if (edge.includes('n')) y = clamp(y + dy, b.top, bottom - min.h);
  return fitRect({ x, y, w: right - x, h: bottom - y }, b, min);
}

/** A rectangle as it is kept ("x,y,w,h"), and read back: null for anything else. */
export const rectText = (r: Rect): string => [r.x, r.y, r.w, r.h].map((n) => Math.round(n)).join(',');
export function parseRect(s: string | null): Rect | null {
  if (s === null || !/^\d{1,5}(,\d{1,5}){3}$/.test(s)) return null;
  const [x, y, w, h] = s.split(',').map(Number);
  return w > 0 && h > 0 ? { x, y, w, h } : null;
}
