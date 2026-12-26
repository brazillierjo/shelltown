// Indexed canvas and masks: the pixel-art toolbox of the generator.
// Coordinates are those of the 24 x 32 cell (column 12 = body axis), but the canvas overflows:
// a raised hand or a jump can leave the cell without being clipped, the cropped rectangle will tell.
import { family, type Mat } from './slots.ts';

const PAD_L = 10, PAD_R = 10, PAD_T = 14, PAD_B = 2;
const CANVAS_W = 24 + PAD_L + PAD_R;
const CANVAS_H = 32 + PAD_T + PAD_B;

/** Mirror axis: column 12 stays in place when a cell is flipped. */
const MIRROR_SUM = 24;

export class Ix {
  readonly px: Uint8Array;

  constructor() {
    this.px = new Uint8Array(CANVAS_W * CANVAS_H);
  }

  at(x: number, y: number): number {
    const i = x + PAD_L, j = y + PAD_T;
    if (i < 0 || j < 0 || i >= CANVAS_W || j >= CANVAS_H) return 0;
    return this.px[j * CANVAS_W + i];
  }

  put(x: number, y: number, v: number): void {
    const i = x + PAD_L, j = y + PAD_T;
    if (i < 0 || j < 0 || i >= CANVAS_W || j >= CANVAS_H) return;
    this.px[j * CANVAS_W + i] = v;
  }

  /** Places rows of characters; characters absent from the dictionary leave the background. */
  rows(x: number, y: number, rows: readonly string[], map: Readonly<Record<string, number>>): this {
    rows.forEach((row, j) => {
      for (let i = 0; i < row.length; i++) {
        const v = map[row[i]];
        if (v !== undefined) this.put(x + i, y + j, v);
      }
    });
    return this;
  }

  /** Replaces one value with another within an area. */
  swap(x0: number, y0: number, x1: number, y1: number, from: number, to: number): this {
    for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) if (this.at(x, y) === from) this.put(x, y, to);
    return this;
  }

  over(other: Ix, dx = 0, dy = 0): this {
    forEachLogical((x, y) => {
      const v = other.at(x, y);
      if (v) this.put(x + dx, y + dy, v);
    });
    return this;
  }

  clone(): Ix {
    const o = new Ix();
    o.px.set(this.px);
    return o;
  }

  /** Mirror around column 12: the body axis does not move when the character turns around. */
  flipped(): Ix {
    const o = new Ix();
    forEachLogical((x, y) => {
      const v = this.at(x, y);
      if (v) o.put(MIRROR_SUM - x, y, v);
    });
    return o;
  }

  isEmpty(): boolean {
    for (let i = 0; i < this.px.length; i++) if (this.px[i]) return false;
    return true;
  }

  /** Bounding box of the placed pixels, or null. */
  bbox(): { x: number; y: number; w: number; h: number } | null {
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    forEachLogical((x, y) => {
      if (this.at(x, y)) {
        if (x < x0) x0 = x;
        if (y < y0) y0 = y;
        if (x > x1) x1 = x;
        if (y > y1) y1 = y;
      }
    });
    return x1 === -Infinity ? null : { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 };
  }
}

const forEachLogical = (fn: (x: number, y: number) => void): void => {
  for (let y = -PAD_T; y < 32 + PAD_B; y++) for (let x = -PAD_L; x < 24 + PAD_R; x++) fn(x, y);
};

/** What changed from `base` to `withLayer`. The resulting layer is drawn on top of `base`. */
export const diffLayer = (base: Ix, withLayer: Ix): Ix => {
  const out = new Ix();
  for (let i = 0; i < base.px.length; i++) if (base.px[i] !== withLayer.px[i]) out.px[i] = withLayer.px[i];
  return out;
};

/** Body axis in continuous coordinates: column 12 is centred on 12.5. */
const BODY_AXIS = 12.5;

/** Start of a span of width `w` centred on `c`, rounded symmetrically on both sides of the axis. */
const snapStart = (c: number, w: number): number => {
  const v = c - w / 2;
  return c < BODY_AXIS ? Math.ceil(v - 0.5 - 1e-9) : Math.floor(v + 0.5 + 1e-9);
};

export class Mask {
  readonly m: Uint8Array;
  // Bounding box kept up to date: painting only walks the useful area.
  private bx0 = Infinity;
  private bx1 = -Infinity;
  private by0 = Infinity;
  private by1 = -Infinity;

  constructor() {
    this.m = new Uint8Array(CANVAS_W * CANVAS_H);
  }

  has(x: number, y: number): boolean {
    const i = x + PAD_L, j = y + PAD_T;
    if (i < 0 || j < 0 || i >= CANVAS_W || j >= CANVAS_H) return false;
    return this.m[j * CANVAS_W + i] === 1;
  }

  add(x: number, y: number): this {
    const i = x + PAD_L, j = y + PAD_T;
    if (i >= 0 && j >= 0 && i < CANVAS_W && j < CANVAS_H) {
      this.m[j * CANVAS_W + i] = 1;
      if (x < this.bx0) this.bx0 = x;
      if (x > this.bx1) this.bx1 = x;
      if (y < this.by0) this.by0 = y;
      if (y > this.by1) this.by1 = y;
    }
    return this;
  }

  remove(x: number, y: number): this {
    const i = x + PAD_L, j = y + PAD_T;
    if (i >= 0 && j >= 0 && i < CANVAS_W && j < CANVAS_H) this.m[j * CANVAS_W + i] = 0;
    return this;
  }

  span(y: number, x0: number, x1: number): this {
    for (let x = x0; x <= x1; x++) this.add(x, y);
    return this;
  }

  rect(x: number, y: number, w: number, h: number): this {
    for (let j = 0; j < h; j++) this.span(y + j, x, x + w - 1);
    return this;
  }

  /**
   * Thick segment: one span per row (or per column if the segment is lying down),
   * to keep clean slopes, without irregular stairs. `w0` and `w1`: thickness at the two ends.
   */
  limb(x0: number, y0: number, x1: number, y1: number, w0: number, w1 = w0): this {
    const dx = x1 - x0, dy = y1 - y0;
    if (Math.abs(dy) >= Math.abs(dx)) {
      const n = Math.round(Math.abs(dy));
      if (n === 0) {
        const a = snapStart(x0, Math.round(w0));
        this.span(Math.round(y0), a, a + Math.round(w0) - 1);
        return this;
      }
      for (let i = 0; i <= n; i++) {
        const t = i / n;
        const y = Math.round(y0) + Math.sign(dy) * i;
        const c = x0 + dx * t;
        const w = Math.round(w0 + (w1 - w0) * t);
        const a = snapStart(c, w);
        this.span(y, a, a + w - 1);
      }
    } else {
      const n = Math.round(Math.abs(dx));
      for (let i = 0; i <= n; i++) {
        const t = i / n;
        const x = Math.floor(x0) + Math.sign(dx) * i;
        const c = y0 + 0.5 + dy * t;
        const w = Math.round(w0 + (w1 - w0) * t);
        const a = Math.floor(c - w / 2 + 0.5);
        for (let j = 0; j < w; j++) this.add(x, a + j);
      }
    }
    return this;
  }

  isEmpty(): boolean {
    return this.bx0 === Infinity;
  }

  forEach(fn: (x: number, y: number) => void): void {
    for (let y = this.by0; y <= this.by1; y++) for (let x = this.bx0; x <= this.bx1; x++) if (this.has(x, y)) fn(x, y);
  }

  /** Walks the bounding box widened by one pixel: all possible outlines are inside it. */
  forEachAround(fn: (x: number, y: number) => void): void {
    for (let y = this.by0 - 1; y <= this.by1 + 1; y++) for (let x = this.bx0 - 1; x <= this.bx1 + 1; x++) fn(x, y);
  }
}

export type Tone = (x: number, y: number, mask: Mask) => number;

export interface PaintOpts {
  /** Tone of each pixel. Default: base, lit at the top, dark at the bottom. */
  tone?: Tone;
  /** false: no outline. A function: outline only where it returns true. */
  outline?: boolean | ((x: number, y: number) => boolean);
  /** Canvas already painted underneath, consulted to choose the outline (soft on the same material). */
  under?: Ix;
  /** Outline slot for this pixel: used for the trim of an arm passed in front of the head. */
  line?: (x: number, y: number) => number;
}

const topLit = (mat: Mat): Tone => (x, y, mask) => {
  if (!mask.has(x, y - 1)) return mat.hi;
  if (!mask.has(x, y + 1)) return mat.lo;
  return mat.base;
};

/** Draws a part: selective outline first (soft on its own material), fill afterwards. */
export const paint = (ix: Ix, mask: Mask, mat: Mat, opts: PaintOpts = {}): void => {
  const tone = opts.tone ?? topLit(mat);
  const fam = family(mat.base);
  if (opts.outline !== false) {
    const allowed = typeof opts.outline === 'function' ? opts.outline : null;
    mask.forEachAround((x, y) => {
      if (mask.has(x, y)) return;
      if (!(mask.has(x - 1, y) || mask.has(x + 1, y) || mask.has(x, y - 1) || mask.has(x, y + 1))) return;
      if (allowed && !allowed(x, y)) return;
      const e = ix.at(x, y) || (opts.under ? opts.under.at(x, y) : 0);
      const ln = opts.line ? opts.line(x, y) : mat.line;
      if (e === 0) ix.put(x, y, ln);
      else if (family(e) === fam) { if (e !== mat.line) ix.put(x, y, mat.lo); }
      else ix.put(x, y, ln);
    });
  }
  mask.forEach((x, y) => ix.put(x, y, tone(x, y, mask)));
};
