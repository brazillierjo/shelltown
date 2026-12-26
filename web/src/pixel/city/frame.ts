// Manhattan beyond the office (issues #50 and #135): what the island's picture frames for a window, at what resolution, and how far
// out of the office it rests. Pure: no canvas, no DOM.
import type { CityFrame } from './paint.ts';

/** What the picture must show in full at rest (map metres): the whole island, from Inwood to the Battery. */
const ROI = { x0: -1200, y0: -19720, x1: 7800, y1: 850 } as const;
/** Pixels added on every side, outside the window at rest: the dissolving border stays hidden. */
const MARGIN = 16;
/** No raster is wider or taller than this (T4 of performances.md). */
const MAX_SIDE = 2048;
/** Room left for the interface at rest (CSS pixels): the counters and the banner above, the toolbar below. The island sits between
 *  them, so its southern tip never hides under the toolbar. */
const insets = (height: number): { top: number; bottom: number } => ({ top: Math.min(56, height * 0.08), bottom: Math.min(124, height * 0.15) });

/** Manhattan is one zoom step out of the office's overview: the camera rests there at the overview's scale divided by this. The
 *  office shrinks a little as it dissolves into the island; it does not travel to a roof. */
export const CITY_STEP = 4;

export interface Viewport { width: number; height: number; dpr: number }

/** Device pixels per pixel of the picture at rest: one CSS pixel, a whole number of device pixels so it is crisp, and coarser only
 *  when a huge window would make the raster too large. */
function devicePixels(vp: Viewport): number {
  let p = Math.max(1, Math.round(vp.dpr));
  while (Math.ceil((Math.max(vp.width, vp.height) * vp.dpr) / p) + 2 * MARGIN > MAX_SIDE) p++;
  return p;
}

/** The island's raster for a window: sized to the window at rest (plus the margin), the island fitted between the interface's top
 *  and bottom bars. */
export function cityFrame(vp: Viewport): CityFrame {
  const p = devicePixels(vp), k = vp.dpr / p, vw = vp.width * k, vh = vp.height * k, ins = insets(vp.height);
  const mpp = Math.max((ROI.x1 - ROI.x0) / vw, (ROI.y1 - ROI.y0) / ((vp.height - ins.top - ins.bottom) * k));
  // The frame's centre sits below the island's, so the island's centre lands between the bars.
  const cy = (ROI.y0 + ROI.y1) / 2 + ((ins.bottom - ins.top) / 2) * k * mpp;
  return { w: Math.ceil(vw) + 2 * MARGIN, h: Math.ceil(vh) + 2 * MARGIN, cx: (ROI.x0 + ROI.x1) / 2, cy, mpp, px: p };
}
