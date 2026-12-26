// Cached pictures of the floor's drawings (#87): a still object is drawn once and copied; a drawing made only of plain rectangles is
// recorded, then copied from a picture keyed by those rectangles. Apart from world.ts because it is a cache with rules of its own (what
// may be cached, when it starts again) that knows nothing of the world.
import * as N from './nyc.ts';
import type { PixelPlan } from './plan.ts';

/** At most this many cached drawings (#87); past it the cache starts again (a few MB at most). */
const RECT_SPRITES_MAX = 3000;

/** Stands in for a 2D context to record a drawing made only of plain filled rectangles (#87). Anything else (a path, a gradient, text,
 *  a transform, a property it does not know) throws: that drawing stays drawn directly. Sealed, so an unknown property throws too. */
export class RectRecorder {
  fillStyle: unknown = '';
  globalAlpha = 1;
  readonly ops: (string | number)[] = [];
  constructor() { Object.seal(this); }
  reset(): void { this.ops.length = 0; this.fillStyle = ''; this.globalAlpha = 1; }
  fillRect(x: number, y: number, w: number, h: number): void {
    if (typeof this.fillStyle !== 'string') throw new TypeError('not a plain colour');
    // As a real context: a negative size extends the other way, an empty one draws nothing.
    if (w < 0) { x += w; w = -w; }
    if (h < 0) { y += h; h = -h; }
    if (w === 0 || h === 0) return;
    this.ops.push(this.fillStyle, this.globalAlpha, x, y, w, h);
  }
}

/** An opaque colour at full alpha on whole pixels: drawn the same from a sprite as directly. */
export function opaqueOp(ops: (string | number)[], i: number): boolean {
  const col = ops[i] as string;
  return ops[i + 1] === 1 && /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(col)
    && Number.isInteger(ops[i + 2]) && Number.isInteger(ops[i + 3]) && Number.isInteger(ops[i + 4]) && Number.isInteger(ops[i + 5]);
}
/** Draws the recorded rectangles from op `from` to op `to` (indices in `ops`) on a real context. */
export function replayOps(c: CanvasRenderingContext2D, ops: (string | number)[], from: number, to: number): void {
  for (let i = from; i < to; i += 6) { c.fillStyle = ops[i] as string; c.globalAlpha = ops[i + 1] as number; c.fillRect(ops[i + 2] as number, ops[i + 3] as number, ops[i + 4] as number, ops[i + 5] as number); }
  if (to > from) c.globalAlpha = 1;
}

/** The cached pictures of one world. */
export class SpriteCache {
  private readonly sprites = new WeakMap<object, HTMLCanvasElement>();
  private readonly rec = new RectRecorder();
  private readonly rectSprites = new Map<string, HTMLCanvasElement>();
  /** Drawings that use more than plain rectangles: drawn directly. */
  private readonly uncached = new WeakSet<object>();

  /** A still object (`still`), drawn once into its own picture. */
  still(o: PixelPlan['objects'][number], t: number): HTMLCanvasElement {
    let cv = this.sprites.get(o);
    if (cv === undefined) {
      cv = document.createElement('canvas'); cv.width = Math.max(1, o.x1 - o.x0); cv.height = Math.max(1, o.y1 - o.y0);
      const sc = cv.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D;
      sc.translate(-o.x0, -o.y0); o.draw(sc, t);
      this.sprites.set(o, cv);
    }
    return cv;
  }

  /** A drawing made only of plain rectangles comes from a cached picture keyed by those rectangles (relative to the drawing's
   *  corner): one image instead of tens of rectangles (#87). The drawing still runs, recorded, so the picture is always the current one.
   *  `outline`: the picture gets a one-pixel outline of that colour on its outer edge (a character, `N.outlineInk`). */
  draw(c: CanvasRenderingContext2D, owner: object, draw: (k: CanvasRenderingContext2D) => void, outline: string | null = null): void {
    if (this.uncached.has(owner)) { draw(c); return; }
    const r = this.rec;
    r.reset();
    try { draw(r as unknown as CanvasRenderingContext2D); } catch { this.uncached.add(owner); draw(c); return; }
    const ops = r.ops;
    if (ops.length === 0) return;
    // A sprite holds only opaque whole-pixel rectangles: composited in two steps, a translucent or partial one would round differently
    // from the direct drawing. Those before the first opaque one (a shadow under the feet) are drawn directly first; a drawing with one
    // after it is drawn directly whole.
    let first = 0;
    while (first < ops.length && !opaqueOp(ops, first)) first += 6;
    for (let i = first; i < ops.length; i += 6) if (!opaqueOp(ops, i)) { replayOps(c, ops, 0, ops.length); return; }
    replayOps(c, ops, 0, first);
    if (first === ops.length) return;
    let bx = Infinity, by = Infinity, ex = -Infinity, ey = -Infinity;
    for (let i = first; i < ops.length; i += 6) {
      const x = ops[i + 2] as number, y = ops[i + 3] as number;
      bx = Math.min(bx, x); by = Math.min(by, y); ex = Math.max(ex, x + (ops[i + 4] as number)); ey = Math.max(ey, y + (ops[i + 5] as number));
    }
    const pad = outline === null ? 0 : 1;
    let key = outline ?? '';
    for (let i = first; i < ops.length; i += 6) key += `${ops[i]}|${(ops[i + 2] as number) - bx}|${(ops[i + 3] as number) - by}|${ops[i + 4]}|${ops[i + 5]};`;
    let s = this.rectSprites.get(key);
    if (s === undefined) {
      if (this.rectSprites.size >= RECT_SPRITES_MAX) this.rectSprites.clear();
      s = document.createElement('canvas');
      s.width = ex - bx + 2 * pad; s.height = ey - by + 2 * pad;
      // In the page's memory, as the scene it is drawn into: no trip to the GPU process for each sprite.
      const sc = s.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D;
      sc.translate(pad - bx, pad - by);
      replayOps(sc, ops, first, ops.length);
      if (outline !== null) { sc.setTransform(1, 0, 0, 1, 0, 0); N.outlineInk(sc, s.width, s.height, outline); }
      this.rectSprites.set(key, s);
    }
    // The key is relative to the drawing's corner: the same picture elsewhere is the same sprite, drawn where this drawing is.
    c.drawImage(s, bx - pad, by - pad);
    c.fillStyle = ops[ops.length - 6] as string;  // the state the drawing itself leaves
  }
}
