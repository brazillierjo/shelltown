// Pure raster helpers for the city's picture: they write material indexes into byte buffers, never colours, and never anti-alias,
// so every edge is a clean pixel staircase. No canvas: the same code runs under Node for the tests and the control sheets.
import type { Pt } from './geo.ts';

/** Stable hash of two integers and a salt, in [0, 1). */
export function hash2(x: number, y: number, salt = 0): number {
  let h = Math.imul(x | 0, 374761393) ^ Math.imul(y | 0, 668265263) ^ Math.imul((salt | 0) + 1, 1442695041);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
/** Ordered-dither threshold of a pixel, in (0, 1): `t > bayer(x, y)` keeps a smooth ramp free of noise. */
export const bayer = (x: number, y: number): number => (BAYER[(y & 3) * 4 + (x & 3)] + 0.5) / 16;

/** Calls `span(y, x0, x1)` (x1 exclusive) for every row of a polygon, sampled at pixel centres (even-odd rule). */
export function scanPolygon(pts: readonly Pt[], w: number, h: number, span: (y: number, x0: number, x1: number) => void): void {
  if (pts.length < 3) return;
  let y0 = Infinity, y1 = -Infinity;
  for (const p of pts) { if (p.y < y0) y0 = p.y; if (p.y > y1) y1 = p.y; }
  const ya = Math.max(0, Math.ceil(y0 - 0.5)), yb = Math.min(h - 1, Math.floor(y1 - 0.5));
  const xs: number[] = [];
  for (let y = ya; y <= yb; y++) {
    const cy = y + 0.5;
    xs.length = 0;
    for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
      const a = pts[i], b = pts[j];
      if ((a.y > cy) !== (b.y > cy)) xs.push(a.x + ((cy - a.y) / (b.y - a.y)) * (b.x - a.x));
    }
    xs.sort((p, q) => p - q);
    for (let k = 0; k + 1 < xs.length; k += 2) {
      const xa = Math.max(0, Math.ceil(xs[k] - 0.5)), xb = Math.min(w, Math.ceil(xs[k + 1] - 0.5));
      if (xb > xa) span(y, xa, xb);
    }
  }
}

/** The four corners of a band of width `w` around the segment a–b (a street, a bridge deck, a pier). */
export function band(a: Pt, b: Pt, w: number): Pt[] {
  const dx = b.x - a.x, dy = b.y - a.y, l = Math.hypot(dx, dy) || 1, nx = (-dy / l) * (w / 2), ny = (dx / l) * (w / 2);
  return [{ x: a.x + nx, y: a.y + ny }, { x: b.x + nx, y: b.y + ny }, { x: b.x - nx, y: b.y - ny }, { x: a.x - nx, y: a.y - ny }];
}

/** Even-odd point-in-polygon test (map or pixel units). */
export function inside(pts: readonly Pt[], x: number, y: number): boolean {
  let c = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const a = pts[i], b = pts[j];
    if ((a.y > y) !== (b.y > y) && x < a.x + ((y - a.y) / (b.y - a.y)) * (b.x - a.x)) c = !c;
  }
  return c;
}

/** Bounding box of a polygon. */
export function bounds(pts: readonly Pt[]): { x0: number; y0: number; x1: number; y1: number } {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const p of pts) { x0 = Math.min(x0, p.x); y0 = Math.min(y0, p.y); x1 = Math.max(x1, p.x); y1 = Math.max(y1, p.y); }
  return { x0, y0, x1, y1 };
}
