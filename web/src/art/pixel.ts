// Pixel buffer and drawing primitives. No dependencies: runs in the browser and under Node.

export type Color = number; // 0xRRGGBBAA, unsigned

export const rgba = (r: number, g: number, b: number, a = 255): Color =>
  (((r & 255) << 24) | ((g & 255) << 16) | ((b & 255) << 8) | (a & 255)) >>> 0;

export const hex = (s: string, a = 255): Color => {
  const v = s.replace('#', '');
  return rgba(parseInt(v.slice(0, 2), 16), parseInt(v.slice(2, 4), 16), parseInt(v.slice(4, 6), 16), a);
};

export const red = (c: Color) => (c >>> 24) & 255;
export const green = (c: Color) => (c >>> 16) & 255;
export const blue = (c: Color) => (c >>> 8) & 255;
export const alpha = (c: Color) => c & 255;

export const mix = (a: Color, b: Color, t: number): Color =>
  rgba(
    Math.round(red(a) + (red(b) - red(a)) * t),
    Math.round(green(a) + (green(b) - green(a)) * t),
    Math.round(blue(a) + (blue(b) - blue(a)) * t),
    Math.round(alpha(a) + (alpha(b) - alpha(a)) * t),
  );

export const withAlpha = (c: Color, a: number): Color => ((c & 0xffffff00) | (a & 255)) >>> 0;

/** Coloured shadow: pulls toward a dark blue-violet instead of black. */
export const shade = (c: Color, t: number): Color => mix(c, withAlpha(hex('#1c1630'), alpha(c)), t);

/** Coloured light: pulls toward a warm white. */
export const light = (c: Color, t: number): Color => mix(c, withAlpha(hex('#fff4d6'), alpha(c)), t);

/** Deterministic generator. */
export const rng = (seed: number) => {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
};

export const hashString = (s: string): number => {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
};

export class Pixels {
  readonly width: number;
  readonly height: number;
  readonly data: Uint8ClampedArray;

  constructor(width: number, height: number) {
    this.width = width;
    this.height = height;
    this.data = new Uint8ClampedArray(width * height * 4);
  }

  get(x: number, y: number): Color {
    if (x < 0 || y < 0 || x >= this.width || y >= this.height) return 0;
    const i = (y * this.width + x) * 4;
    return rgba(this.data[i], this.data[i + 1], this.data[i + 2], this.data[i + 3]);
  }

  /** Replaces the pixel without blending. */
  put(x: number, y: number, c: Color): void {
    if (x < 0 || y < 0 || x >= this.width || y >= this.height) return;
    const i = (y * this.width + x) * 4;
    this.data[i] = red(c);
    this.data[i + 1] = green(c);
    this.data[i + 2] = blue(c);
    this.data[i + 3] = alpha(c);
  }

  /** Composites the pixel on top, respecting alpha. */
  set(x: number, y: number, c: Color): void {
    const a = alpha(c);
    if (a === 0) return;
    if (a === 255) return this.put(x, y, c);
    const under = this.get(x, y);
    const ua = alpha(under);
    if (ua === 0) return this.put(x, y, c);
    const t = a / 255;
    this.put(x, y, rgba(
      Math.round(red(under) + (red(c) - red(under)) * t),
      Math.round(green(under) + (green(c) - green(under)) * t),
      Math.round(blue(under) + (blue(c) - blue(under)) * t),
      Math.max(ua, a),
    ));
  }

  rect(x: number, y: number, w: number, h: number, c: Color): this {
    for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) this.set(i, j, c);
    return this;
  }

  fill(c: Color): this {
    return this.rect(0, 0, this.width, this.height, c);
  }

  /** Outline of a rectangle. */
  frame(x: number, y: number, w: number, h: number, c: Color): this {
    this.rect(x, y, w, 1, c);
    this.rect(x, y + h - 1, w, 1, c);
    this.rect(x, y, 1, h, c);
    this.rect(x + w - 1, y, 1, h, c);
    return this;
  }

  line(x0: number, y0: number, x1: number, y1: number, c: Color): this {
    let x = x0, y = y0;
    const dx = Math.abs(x1 - x0), dy = -Math.abs(y1 - y0);
    const sx = x0 < x1 ? 1 : -1, sy = y0 < y1 ? 1 : -1;
    let err = dx + dy;
    for (;;) {
      this.set(x, y, c);
      if (x === x1 && y === y1) break;
      const e2 = 2 * err;
      if (e2 >= dy) { err += dy; x += sx; }
      if (e2 <= dx) { err += dx; y += sy; }
    }
    return this;
  }

  disc(cx: number, cy: number, r: number, c: Color): this {
    const r2 = r * r;
    for (let j = Math.floor(cy - r); j <= Math.ceil(cy + r); j++)
      for (let i = Math.floor(cx - r); i <= Math.ceil(cx + r); i++)
        if ((i - cx) * (i - cx) + (j - cy) * (j - cy) <= r2) this.set(i, j, c);
    return this;
  }

  /** Copies another buffer. */
  blit(src: Pixels, dx: number, dy: number, opts: { flipX?: boolean; flipY?: boolean; tint?: (c: Color) => Color } = {}): this {
    for (let j = 0; j < src.height; j++) {
      for (let i = 0; i < src.width; i++) {
        let c = src.get(opts.flipX ? src.width - 1 - i : i, opts.flipY ? src.height - 1 - j : j);
        if (alpha(c) === 0) continue;
        if (opts.tint) c = opts.tint(c);
        this.set(dx + i, dy + j, c);
      }
    }
    return this;
  }

  sub(x: number, y: number, w: number, h: number): Pixels {
    const out = new Pixels(w, h);
    for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) out.put(i, j, this.get(x + i, y + j));
    return out;
  }

  clone(): Pixels {
    const out = new Pixels(this.width, this.height);
    out.data.set(this.data);
    return out;
  }

  /** Draws a pixel string: one line per row, each character is a palette key. */
  sprite(x: number, y: number, rows: readonly string[], palette: Readonly<Record<string, Color>>): this {
    rows.forEach((row, j) => {
      for (let i = 0; i < row.length; i++) {
        const c = palette[row[i]];
        if (c !== undefined) this.set(x + i, y + j, c);
      }
    });
    return this;
  }
}

export interface AtlasRect { x: number; y: number; w: number; h: number }

/** Shelf packing, from tallest to shortest, with a margin to avoid bleeding. */
export class AtlasBuilder {
  private items = new Map<string, Pixels>();
  add(key: string, p: Pixels): void {
    this.items.set(key, p);
  }
  build(size: number, margin = 1): { pixels: Pixels; rects: Map<string, AtlasRect> } {
    const sorted = [...this.items.entries()].sort((a, b) => b[1].height - a[1].height);
    const pixels = new Pixels(size, size);
    const rects = new Map<string, AtlasRect>();
    let x = margin, y = margin, shelf = 0;
    for (const [key, p] of sorted) {
      if (x + p.width + margin > size) { x = margin; y += shelf + margin; shelf = 0; }
      if (y + p.height + margin > size) throw new Error(`Atlas of ${size} too small for ${key}`);
      pixels.blit(p, x, y);
      rects.set(key, { x, y, w: p.width, h: p.height });
      x += p.width + margin;
      shelf = Math.max(shelf, p.height);
    }
    return { pixels, rects };
  }
}
