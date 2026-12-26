/** Zoom steps. The floor keeps its device-pixel steps between its fit and 4 CSS pixels per internal pixel. Below the fit, `stops`
 *  are the rests out of the office, nearest first (its overview, then Manhattan, issue #135): zooming out goes from one to the next,
 *  zooming in comes back through them to the fit. */
const clamp01 = (v: number): number => Math.max(0, Math.min(1, v));
/** The closest zoom: 4 CSS pixels per floor pixel, or the fit when a small floor in a large window already fits closer. */
export const closestScale = (fit: number): number => Math.max(4, fit);
export function zoomStep(scale: number, factor: number, fit: number, stops: readonly number[], dpr: number): number {
  if (!Number.isFinite(factor) || factor <= 0 || factor === 1) return scale;
  const inward = factor > 1, eps = 1e-6;
  if (scale < fit - eps || (!inward && scale <= fit + eps)) {
    if (inward) return stops.slice().reverse().find((s) => s > scale * (1 + 1e-4)) ?? fit;
    return stops.find((s) => s < scale * (1 - 1e-4)) ?? scale;
  }
  return Math.max(fit, Math.min(closestScale(fit), (Math.round(scale * dpr) + (inward ? 1 : -1)) / dpr));
}
/** The office's two rests out of its fit, in device pixels per floor pixel: one device pixel under the fit (the whole floor at a
 *  glance, a dark band on each side), then about half the fit (an overview: the whole studio small in the middle of the window),
 *  always a whole number of device pixels so the pixel art stays crisp. On a floor already at one or two device pixels they merge. */
export function officeRests(fitDp: number): { glance: number; overview: number } {
  const glance = Math.max(1, Math.round(fitDp) - 1);
  return { glance, overview: Math.max(1, Math.min(glance - 1, Math.round(fitDp / 2))) };
}
/** Progress (0..1) of the short dissolve that settles a reflow: one captured image, no per-room work per frame. */
export function settleProgress(elapsed: number, reduced: boolean): number { return reduced ? 1 : clamp01(elapsed / 180); }

/** Wheel, control-scroll / pinch and WebKit gesture events all feed the same camera. Plain trackpad scroll remains pan. */
export function wheelZoom(e: Pick<WheelEvent, 'ctrlKey' | 'metaKey' | 'deltaMode' | 'deltaX' | 'deltaY'>): boolean {
  return e.ctrlKey || e.metaKey || e.deltaMode !== 0 || (e.deltaX === 0 && Math.abs(e.deltaY) >= 50 && Number.isInteger(e.deltaY));
}
export class ZoomGesture {
  private delta = 0;
  private last = -Infinity;
  feed(delta: number, now: number, coarse = false): number | null {
    if (!Number.isFinite(delta) || delta === 0) return null;
    if (now - this.last < 140) return null;
    this.delta += delta;
    if (Math.abs(this.delta) < (coarse ? 1 : 12)) return null;
    const factor = this.delta < 0 ? 2 : 0.5;
    this.delta = 0; this.last = now;
    return factor;
  }
  reset(): void { this.delta = 0; this.last = -Infinity; }
}
