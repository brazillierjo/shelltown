// The plates and labels over the characters: an agent's "+N" (its assistants at work) and each assistant's "Assistant" label. Apart
// from world.ts because they are laid after every character is drawn, each where it touches no other, no agent's head and no plate.
import { t } from '../core/i18n.ts';
import * as N from './nyc.ts';
import { RAMPS } from './palette.ts';
import type { Box } from './rig.ts';

/** From this on-screen scale (CSS px per pixel of the world) every assistant wears its "Assistant" label; farther out only the team
 *  pointed at or whose conversation is open does (Option held: all of them), so a big office is not a wall of text. */
export const ASSISTANT_PLATES_S = 2;
/** The label's letters are drawn on a grid of their own, finer than the world's: half a world pixel up close, never under 1.5 CSS px
 *  (legible), always a whole number of device pixels (crisp). */
const LABEL_MIN_CSS = 1.5;
/** An agent's head with its pennant (left) and its badge (right), in pixels from its X: no "Assistant" label covers it. */
const HEAD_L = 8, HEAD_R = 7;
/** Two boxes closer than `gap`. */
export const touches = (a: Box, b: Box, gap = 0): boolean => a.x0 < b.x1 + gap && b.x0 < a.x1 + gap && a.y0 < b.y1 + gap && b.y0 < a.y1 + gap;

/** An "Assistant" label on screen (world pixels): a click on it is a click on its assistant. */
export interface LabelHit { id: string; box: Box }

/** One frame's plates and labels: the characters ask for them while they are drawn, then they are laid. */
export class Tags {
  /** This frame's "+N" plates, painted over the scene once every character is drawn, and the boxes they cover. */
  private readonly platesDue: { text: string; x: number; top: number }[] = [];
  private readonly plateBoxes: Box[] = [];
  /** This frame's agents' heads, with their pennant and badge (world pixels): an "Assistant" label never covers one. */
  private readonly heads: Box[] = [];
  /** The label drawn once, copied for every assistant. */
  private labelArt: { key: string; canvas: HTMLCanvasElement } | null = null;
  /** This frame's "Assistant" labels (world pixels), painted over the picture on their own finer grid (`drawLabels`). */
  private readonly labelsDue: { x: number; top: number; first: boolean; id: string }[] = [];
  /** Fitted plate text per label: fitting measures glyph by glyph and a plate is drawn every frame. */
  private readonly nameFit = new Map<string, { label: string; w: number }>();

  /** A new frame of the scene: nothing asked for yet. */
  begin(): void { this.platesDue.length = 0; this.labelsDue.length = 0; this.heads.length = 0; }
  /** An agent's head (its X, the top of its head): no label covers it. */
  head(X: number, top: number): void { this.heads.push({ x0: X - HEAD_L, y0: top, x1: X + HEAD_R, y1: top + 10 }); }
  /** A "+N" over an agent. */
  plate(text: string, x: number, top: number): void { this.platesDue.push({ text, x, top }); }
  /** An assistant's label; `first`: its team is pointed at, it is laid before the others. */
  label(x: number, top: number, first: boolean, id: string): void { this.labelsDue.push({ x, top, first, id }); }

  /** Text fitted for the pixel letters, and its width: fitting measures glyph by glyph and the plates are drawn every frame. */
  private fitOf(text: string): { label: string; w: number } {
    let fit = this.nameFit.get(text);
    if (fit === undefined) {
      if (this.nameFit.size > 400) this.nameFit.clear();
      const fitted = N.fitText(text, 84);
      fit = { label: fitted, w: N.textW(fitted) };
      this.nameFit.set(text, fit);
    }
    return fit;
  }
  /** The "+N" plates over the agents with assistants at work, an ink plate edged in brass, from left to right; one that would touch
   *  another is left out, never stacked. */
  drawPlates(c: CanvasRenderingContext2D, T: any): void {
    const due = this.platesDue, drawn = this.plateBoxes;
    drawn.length = 0;
    due.sort((p, q) => p.x - q.x || p.top - q.top);
    for (const d of due) {
      const fit = this.fitOf(d.text), h = N.textH(fit.label) + 3, x0 = d.x - Math.floor(fit.w / 2) - 3, y0 = d.top - 5 - h;
      const p = { x0, y0, x1: x0 + fit.w + 6, y1: y0 + h + 2 };
      if (drawn.some((o) => touches(p, o, 1))) continue;
      N.R(c, p.x0, p.y0, p.x1 - p.x0, p.y1 - p.y0, T.brass[2]); N.R(c, p.x0 + 1, p.y0 + 1, p.x1 - p.x0 - 2, p.y1 - p.y0 - 2, T.ink);
      N.pxText(c, p.x0 + 3, p.y0 + 2, fit.label, T.brass[0]);
      drawn.push(p);
    }
  }
  /** The labels in the order they are laid: the team pointed at first, then from left to right. */
  orderLabels(): void {
    this.labelsDue.sort((p, q) => Number(q.first) - Number(p.first) || p.x - q.x || p.top - q.top || (p.id < q.id ? -1 : 1));
  }
  /** The assistants' "Assistant" labels, over the picture (K device px per world pixel, the world's origin at ox, oy): the world's
   *  letters on a finer grid, light on a slim ink plate with no brass, so they stay under the agents' "+N". Each sits on its
   *  assistant's head, clear of the screens; the team pointed at comes first, then from left to right, and a label that would touch
   *  another, a "+N" or an agent's head is left out. `placed`: the labels laid, filled again. */
  drawLabels(ctx: CanvasRenderingContext2D, K: number, ox: number, oy: number, alpha: number, T: any, dpr: number, placed: LabelHit[]): void {
    const due = this.labelsDue;
    placed.length = 0;
    if (due.length === 0) return;
    const lp = Math.max(Math.ceil(LABEL_MIN_CSS * dpr), Math.floor(K / 2)), gap = lp / K;
    const fit = this.fitOf(t('team.assistant')), w = (fit.w + 4) * lp, h = (N.textH(fit.label) + 2) * lp;
    // Drawn once (slim ink plate, light letters) for this size, theme and language, then copied for every assistant.
    const key = `${lp}|${T.ink}|${fit.label}`;
    if (this.labelArt?.key !== key) {
      const cv = this.labelArt?.canvas ?? document.createElement('canvas'), c = cv.getContext('2d') as CanvasRenderingContext2D;
      cv.width = w; cv.height = h;
      c.globalAlpha = 0.86; c.fillStyle = T.ink; c.fillRect(0, 0, w, h); c.globalAlpha = 1;
      c.setTransform(lp, 0, 0, lp, 0, 0); N.pxText(c, 2, 1, fit.label, RAMPS.stone[4]);
      this.labelArt = { key, canvas: cv };
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.globalAlpha = alpha;
    for (const d of due) {
      const x0 = Math.round(ox + d.x * K - w / 2);
      // Marked (pointed at, its team selected), it sits above the brass marker instead of over it.
      const y1 = Math.round(oy + (d.top - (d.first ? 8 : 0)) * K);
      // Tested in world pixels, against the "+N"s, the agents' heads and the labels already placed.
      const p = { x0: (x0 - ox) / K, y0: (y1 - h - oy) / K, x1: (x0 + w - ox) / K, y1: (y1 - oy) / K };
      if (this.plateBoxes.some((o) => touches(p, o, gap)) || this.heads.some((o) => touches(p, o, gap)) || placed.some((o) => touches(p, o.box, gap))) continue;
      ctx.drawImage(this.labelArt.canvas, x0, y1 - h);
      placed.push({ id: d.id, box: p });
    }
    ctx.globalAlpha = 1;
  }
}
