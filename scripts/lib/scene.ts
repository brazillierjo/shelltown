// Drawing engine of scripts/gen-icon.ts (the app icon):
// a scene of shapes (rectangles, polygons, circles, strokes, "squircle"), rasterized by sampling and exportable
// as SVG, plus a pixel font and a few composition tools. No dependency, no imported image or font.
import { Pixels, alpha, blue, green, red } from '../../web/src/art/pixel.ts';

// ───────────────────────────── Scene and rasterizer ─────────────────────────────

export type Fill = string | { x0: number; y0: number; x1: number; y1: number; stops: [number, string][] };
export type Pt = [number, number];
/** Clipping of a rectangle by a superellipse (the macOS plate). */
export type Clip = { cx: number; cy: number; a: number; n: number };
const inClip = (c: Clip | undefined, x: number, y: number): boolean => !c || Math.abs((x - c.cx) / c.a) ** c.n + Math.abs((y - c.cy) / c.a) ** c.n <= 1;
export type Shape =
  | { t: 'rect'; x: number; y: number; w: number; h: number; r: number; f: Fill; clip?: Clip }
  | { t: 'poly'; p: Pt[]; f: Fill }
  | { t: 'circle'; cx: number; cy: number; r: number; f: Fill }
  | { t: 'line'; p: Pt[]; w: number; f: Fill; cap: 'butt' | 'round' }
  | { t: 'sq'; cx: number; cy: number; a: number; n: number; f: Fill };

type Rgba = [number, number, number, number];
const parse = (s: string): Rgba => {
  const v = s.slice(1);
  return [parseInt(v.slice(0, 2), 16), parseInt(v.slice(2, 4), 16), parseInt(v.slice(4, 6), 16), v.length > 6 ? parseInt(v.slice(6, 8), 16) / 255 : 1];
};

const compileFill = (f: Fill): ((x: number, y: number) => Rgba) => {
  if (typeof f === 'string') { const c = parse(f); return () => c; }
  const st = f.stops.map(([o, c]) => [o, parse(c)] as [number, Rgba]);
  const dx = f.x1 - f.x0, dy = f.y1 - f.y0, L = dx * dx + dy * dy;
  return (x, y) => {
    const t = Math.max(0, Math.min(1, ((x - f.x0) * dx + (y - f.y0) * dy) / L));
    for (let i = 1; i < st.length; i++) {
      if (t <= st[i][0]) {
        const [o0, c0] = st[i - 1], [o1, c1] = st[i];
        const u = (t - o0) / (o1 - o0 || 1);
        return [c0[0] + (c1[0] - c0[0]) * u, c0[1] + (c1[1] - c0[1]) * u, c0[2] + (c1[2] - c0[2]) * u, c0[3] + (c1[3] - c0[3]) * u];
      }
    }
    return st[st.length - 1][1];
  };
};

type Compiled = { bb: [number, number, number, number]; test: (x: number, y: number) => boolean; fill: (x: number, y: number) => Rgba };

const compile = (s: Shape): Compiled => {
  const fill = compileFill(s.f);
  switch (s.t) {
    case 'rect': {
      const { x, y, w, h, r, clip } = s;
      return {
        bb: [x, y, x + w, y + h], fill,
        test: (px, py) => {
          if (px < x || py < y || px > x + w || py > y + h || !inClip(clip, px, py)) return false;
          if (r <= 0) return true;
          const cx = Math.min(Math.max(px, x + r), x + w - r), cy = Math.min(Math.max(py, y + r), y + h - r);
          return (px - cx) ** 2 + (py - cy) ** 2 <= r * r;
        },
      };
    }
    case 'poly': {
      const p = s.p;
      const xs = p.map((q) => q[0]), ys = p.map((q) => q[1]);
      return {
        bb: [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)], fill,
        test: (px, py) => {
          let inside = false;
          for (let i = 0, j = p.length - 1; i < p.length; j = i++) {
            const [xi, yi] = p[i], [xj, yj] = p[j];
            if ((yi > py) !== (yj > py) && px < ((xj - xi) * (py - yi)) / (yj - yi) + xi) inside = !inside;
          }
          return inside;
        },
      };
    }
    case 'circle': {
      const { cx, cy, r } = s;
      return { bb: [cx - r, cy - r, cx + r, cy + r], fill, test: (px, py) => (px - cx) ** 2 + (py - cy) ** 2 <= r * r };
    }
    case 'line': {
      const { p, w, cap } = s;
      const hw = w / 2;
      const xs = p.map((q) => q[0]), ys = p.map((q) => q[1]);
      return {
        bb: [Math.min(...xs) - hw, Math.min(...ys) - hw, Math.max(...xs) + hw, Math.max(...ys) + hw], fill,
        test: (px, py) => {
          for (let i = 0; i < p.length - 1; i++) {
            const [ax, ay] = p[i], [bx, by] = p[i + 1];
            const ex = bx - ax, ey = by - ay;
            const t = ((px - ax) * ex + (py - ay) * ey) / (ex * ex + ey * ey || 1);
            if (cap === 'butt' && ((t < 0 && i === 0) || (t > 1 && i === p.length - 2))) continue;
            const tc = Math.max(0, Math.min(1, t));
            if ((px - ax - ex * tc) ** 2 + (py - ay - ey * tc) ** 2 <= hw * hw) return true;
          }
          return false;
        },
      };
    }
    case 'sq': {
      const { cx, cy, a, n } = s;
      return {
        bb: [cx - a, cy - a, cx + a, cy + a], fill,
        test: (px, py) => Math.abs((px - cx) / a) ** n + Math.abs((py - cy) / a) ** n <= 1,
      };
    }
  }
};

/** Rasterizes a scene (frame vbW x vbH) to W x H pixels, by ss x ss sampling. Result is not premultiplied. */
export function rasterize(shapes: Shape[], vbW: number, vbH: number, W: number, H: number, ss = W <= 64 ? 6 : W <= 256 ? 4 : 3): Pixels {
  const cs = shapes.map(compile);
  const out = new Pixels(W, H);
  const kx = vbW / W, ky = vbH / H;
  const rows: Compiled[][] = Array.from({ length: H }, () => []); // shapes per pixel row, in drawing order
  for (const c of cs) for (let y = Math.max(0, Math.floor(c.bb[1] / ky)); y <= Math.min(H - 1, Math.floor(c.bb[3] / ky)); y++) rows[y].push(c);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const x0 = x * kx, x1 = (x + 1) * kx, y0 = y * ky, y1 = (y + 1) * ky;
      const here = rows[y].filter((c) => c.bb[0] <= x1 && c.bb[2] >= x0);
      if (!here.length) continue;
      let ar = 0, ag = 0, ab = 0, aa = 0;
      for (let sy = 0; sy < ss; sy++) {
        for (let sx = 0; sx < ss; sx++) {
          const px = x0 + ((sx + 0.5) / ss) * kx, py = y0 + ((sy + 0.5) / ss) * ky;
          let r = 0, g = 0, b = 0, a = 0;
          for (const c of here) {
            if (!c.test(px, py)) continue;
            const [cr, cg, cb, ca] = c.fill(px, py);
            r = cr * ca + r * (1 - ca); g = cg * ca + g * (1 - ca); b = cb * ca + b * (1 - ca); a = ca + a * (1 - ca);
          }
          ar += r; ag += g; ab += b; aa += a;
        }
      }
      const n = ss * ss;
      if (aa <= 0) continue;
      out.put(x, y, ((Math.round(ar / aa) & 255) * 16777216 + (Math.round(ag / aa) & 255) * 65536 + (Math.round(ab / aa) & 255) * 256 + Math.round((aa / n) * 255)) >>> 0);
    }
  }
  return out;
}

export const xf = (shapes: Shape[], s: number, tx: number, ty: number): Shape[] =>
  shapes.map((sh): Shape => {
    const X = (x: number) => x * s + tx, Y = (y: number) => y * s + ty;
    const F = (f: Fill): Fill => (typeof f === 'string' ? f : { x0: X(f.x0), y0: Y(f.y0), x1: X(f.x1), y1: Y(f.y1), stops: f.stops });
    switch (sh.t) {
      case 'rect': return { ...sh, x: X(sh.x), y: Y(sh.y), w: sh.w * s, h: sh.h * s, r: sh.r * s, f: F(sh.f), clip: sh.clip && { ...sh.clip, cx: X(sh.clip.cx), cy: Y(sh.clip.cy), a: sh.clip.a * s } };
      case 'poly': return { ...sh, p: sh.p.map(([x, y]): Pt => [X(x), Y(y)]), f: F(sh.f) };
      case 'circle': return { ...sh, cx: X(sh.cx), cy: Y(sh.cy), r: sh.r * s, f: F(sh.f) };
      case 'line': return { ...sh, p: sh.p.map(([x, y]): Pt => [X(x), Y(y)]), w: sh.w * s, f: F(sh.f) };
      case 'sq': return { ...sh, cx: X(sh.cx), cy: Y(sh.cy), a: sh.a * s, f: F(sh.f) };
    }
  });

// SVG ----------------------------------------------------------------------------------------------------------------
const r2 = (n: number) => String(Math.round(n * 100) / 100);
const superellipse = (cx: number, cy: number, a: number, n: number): string => {
  const pts: string[] = [];
  for (let i = 0; i < 240; i++) {
    const th = (i / 240) * Math.PI * 2, c = Math.cos(th), sn = Math.sin(th);
    pts.push(`${r2(cx + a * Math.sign(c) * Math.abs(c) ** (2 / n))},${r2(cy + a * Math.sign(sn) * Math.abs(sn) ** (2 / n))}`);
  }
  return pts.join(' ');
};

export function toSvg(shapes: Shape[], vbW: number, vbH: number, crisp = false): string {
  const defs: string[] = [];
  const fillAttr = (f: Fill): string => {
    if (typeof f === 'string') return f.length > 7 ? `fill="${f.slice(0, 7)}" fill-opacity="${r2(parseInt(f.slice(7, 9), 16) / 255)}"` : `fill="${f}"`;
    const id = `g${defs.length}`;
    defs.push(`<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="${r2(f.x0)}" y1="${r2(f.y0)}" x2="${r2(f.x1)}" y2="${r2(f.y1)}">${f.stops.map(([o, c]) => `<stop offset="${o}" stop-color="${c.slice(0, 7)}"${c.length > 7 ? ` stop-opacity="${r2(parseInt(c.slice(7, 9), 16) / 255)}"` : ''}/>`).join('')}</linearGradient>`);
    return `fill="url(#${id})"`;
  };
  const clips = new Map<string, string>();
  const clipId = (c: Clip): string => {
    const key = `${c.cx},${c.cy},${c.a},${c.n}`;
    if (!clips.has(key)) {
      const id = `c${clips.size}`;
      clips.set(key, id);
      defs.push(`<clipPath id="${id}"><polygon points="${superellipse(c.cx, c.cy, c.a, c.n)}"/></clipPath>`);
    }
    return clips.get(key)!;
  };
  const strokeAttr = (f: Fill): string => fillAttr(f).replace('fill', 'stroke');
  const body = shapes.map((s) => {
    switch (s.t) {
      case 'rect': return `<rect${s.clip ? ` clip-path="url(#${clipId(s.clip)})"` : ''}${crisp ? ' shape-rendering="crispEdges"' : ''} x="${r2(s.x)}" y="${r2(s.y)}" width="${r2(s.w)}" height="${r2(s.h)}"${s.r ? ` rx="${r2(s.r)}"` : ''} ${fillAttr(s.f)}/>`;
      case 'poly': return `<polygon points="${s.p.map(([x, y]) => `${r2(x)},${r2(y)}`).join(' ')}" ${fillAttr(s.f)}/>`;
      case 'circle': return `<circle cx="${r2(s.cx)}" cy="${r2(s.cy)}" r="${r2(s.r)}" ${fillAttr(s.f)}/>`;
      case 'line': return `<polyline points="${s.p.map(([x, y]) => `${r2(x)},${r2(y)}`).join(' ')}" fill="none" ${strokeAttr(s.f)} stroke-width="${r2(s.w)}" stroke-linecap="${s.cap}" stroke-linejoin="round"/>`;
      case 'sq': {
        return `<polygon points="${superellipse(s.cx, s.cy, s.a, s.n)}" ${fillAttr(s.f)}/>`;
      }
    }
  });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${r2(vbW)} ${r2(vbH)}" width="${r2(vbW)}" height="${r2(vbH)}">\n${defs.length ? `<defs>${defs.join('')}</defs>\n` : ''}${body.join('\n')}\n</svg>\n`;
}


export const hx = (s: string): number => { const v = s.slice(1); return ((parseInt(v.slice(0, 2), 16) << 24) | (parseInt(v.slice(2, 4), 16) << 16) | (parseInt(v.slice(4, 6), 16) << 8) | 255) >>> 0; };
export const toHex = (c: number): string => '#' + [red(c), green(c), blue(c)].map((v) => v.toString(16).padStart(2, '0')).join('');

export const FONT_WORD: Record<string, string[]> = {
  S: ['.###.', '#...#', '#....', '.###.', '....#', '#...#', '.###.'],
  h: ['#....', '#....', '#.##.', '##..#', '#...#', '#...#', '#...#'],
  e: ['.....', '.....', '.###.', '#...#', '#####', '#....', '.###.'],
  l: ['#.', '#.', '#.', '#.', '#.', '#.', '.#'],
  t: ['.#..', '.#..', '####', '.#..', '.#..', '.#..', '..##'],
  o: ['.....', '.....', '.###.', '#...#', '#...#', '#...#', '.###.'],
  w: ['.....', '.....', '#...#', '#...#', '#.#.#', '#.#.#', '.#.#.'],
  n: ['.....', '.....', '#.##.', '##..#', '#...#', '#...#', '#...#'],
};
const rowsOf = (ch: string): string[] => FONT_WORD[ch];

/** "Shelltown" in a hand-made pixel font (7 rows). Returns the shapes and the width, in cells * cell. */
export function wordPixel(cell: number, color: string): { shapes: Shape[]; w: number; h: number } {
  const shapes: Shape[] = [];
  let x = 0;
  for (const ch of 'Shelltown') {
    const rows = rowsOf(ch), width = Math.max(...rows.map((r) => r.length));
    rows.forEach((row, y) => {
      for (let i = 0; i < row.length;) {
        if (row[i] !== '#') { i++; continue; }
        let e = i; while (e < row.length && row[e] === '#') e++;
        shapes.push({ t: 'rect', x: (x + i) * cell, y: y * cell, w: (e - i) * cell, h: cell, r: 0, f: color });
        i = e;
      }
    });
    x += width + 1;
  }
  return { shapes, w: (x - 1) * cell, h: 7 * cell };
}


export const GL: Record<string, string[]> = {
  A: ['.###.', '#...#', '#...#', '#####', '#...#', '#...#', '#...#'], B: ['####.', '#...#', '#...#', '####.', '#...#', '#...#', '####.'],
  C: ['.####', '#....', '#....', '#....', '#....', '#....', '.####'], D: ['####.', '#...#', '#...#', '#...#', '#...#', '#...#', '####.'],
  E: ['#####', '#....', '#....', '####.', '#....', '#....', '#####'], F: ['#####', '#....', '#....', '####.', '#....', '#....', '#....'],
  G: ['.####', '#....', '#....', '#..##', '#...#', '#...#', '.####'], H: ['#...#', '#...#', '#...#', '#####', '#...#', '#...#', '#...#'],
  I: ['.###.', '..#..', '..#..', '..#..', '..#..', '..#..', '.###.'], J: ['..###', '...#.', '...#.', '...#.', '...#.', '#..#.', '.##..'],
  K: ['#...#', '#..#.', '#.#..', '##...', '#.#..', '#..#.', '#...#'], L: ['#....', '#....', '#....', '#....', '#....', '#....', '#####'],
  M: ['#...#', '##.##', '#.#.#', '#.#.#', '#...#', '#...#', '#...#'], N: ['#...#', '##..#', '##..#', '#.#.#', '#..##', '#..##', '#...#'],
  O: ['.###.', '#...#', '#...#', '#...#', '#...#', '#...#', '.###.'], P: ['####.', '#...#', '#...#', '####.', '#....', '#....', '#....'],
  Q: ['.###.', '#...#', '#...#', '#...#', '#.#.#', '#..#.', '.##.#'], R: ['####.', '#...#', '#...#', '####.', '#.#..', '#..#.', '#...#'],
  S: ['.####', '#....', '#....', '.###.', '....#', '....#', '####.'], T: ['#####', '..#..', '..#..', '..#..', '..#..', '..#..', '..#..'],
  U: ['#...#', '#...#', '#...#', '#...#', '#...#', '#...#', '.###.'], V: ['#...#', '#...#', '#...#', '#...#', '#...#', '.#.#.', '..#..'],
  W: ['#...#', '#...#', '#...#', '#.#.#', '#.#.#', '##.##', '#...#'], X: ['#...#', '#...#', '.#.#.', '..#..', '.#.#.', '#...#', '#...#'],
  Y: ['#...#', '#...#', '.#.#.', '..#..', '..#..', '..#..', '..#..'], Z: ['#####', '....#', '...#.', '..#..', '.#...', '#....', '#####'],
  '0': ['.###.', '#...#', '#..##', '#.#.#', '##..#', '#...#', '.###.'], '1': ['..#..', '.##..', '..#..', '..#..', '..#..', '..#..', '.###.'],
  '2': ['.###.', '#...#', '....#', '...#.', '..#..', '.#...', '#####'], '3': ['####.', '....#', '....#', '.###.', '....#', '....#', '####.'],
  '4': ['...#.', '..##.', '.#.#.', '#..#.', '#####', '...#.', '...#.'], '5': ['#####', '#....', '####.', '....#', '....#', '#...#', '.###.'],
  '6': ['.###.', '#....', '#....', '####.', '#...#', '#...#', '.###.'], '7': ['#####', '....#', '...#.', '..#..', '.#...', '.#...', '.#...'],
  '8': ['.###.', '#...#', '#...#', '.###.', '#...#', '#...#', '.###.'], '9': ['.###.', '#...#', '#...#', '.####', '....#', '....#', '.###.'],
  ' ': ['..', '..', '..', '..', '..', '..', '..'], '-': ['.....', '.....', '.....', '#####', '.....', '.....', '.....'],
  ',': ['..', '..', '..', '..', '..', '.#', '#.'], ':': ['.', '#', '.', '.', '.', '#', '.'], '.': ['.', '.', '.', '.', '.', '.', '#'],
  '/': ['....#', '....#', '...#.', '..#..', '.#...', '#....', '#....'], '+': ['.....', '..#..', '..#..', '#####', '..#..', '..#..', '.....'],
  "'": ['#', '#', '.', '.', '.', '.', '.'],
  X4: ['.....', '.....', '#...#', '.#.#.', '..#..', '.#.#.', '#...#'],
};

const ACCENT: Record<string, [string, [number, number][]]> = {
  'É': ['E', [[3, -2], [2, -1]]], 'È': ['E', [[1, -2], [2, -1]]], 'Ê': ['E', [[2, -2], [1, -1], [3, -1]]], 'À': ['A', [[1, -2], [2, -1]]], 'Ô': ['O', [[2, -2], [1, -1], [3, -1]]],
};
export function drawText(dst: Pixels, text: string, x: number, y: number, scale: number, hexColor: string): void {
  const c = hx(hexColor);
  let cx = x;
  for (const ch0 of text) {
    const acc = ACCENT[ch0];
    const ch = acc ? acc[0] : ch0;
    if (acc) for (const [ax, ay] of acc[1]) for (let a = 0; a < scale; a++) for (let b = 0; b < scale; b++) dst.put(cx + ax * scale + a, y + ay * scale + b, c);
    const rows = GL[ch === 'x' ? 'X4' : ch] ?? GL[' '];
    rows.forEach((row, ry) => { for (let i = 0; i < row.length; i++) if (row[i] === '#') for (let a = 0; a < scale; a++) for (let b = 0; b < scale; b++) dst.put(cx + i * scale + a, y + ry * scale + b, c); });
    cx += (rows[0].length + 1) * scale;
  }
}
const textWidth = (t: string, scale: number): number => [...t].reduce((w, ch) => w + ((GL[ch === 'x' ? 'X4' : ch] ?? GL[' '])[0].length + 1) * scale, 0) - scale;

export function blit(dst: Pixels, src: Pixels, x0: number, y0: number): void {
  for (let y = 0; y < src.height; y++) {
    for (let x = 0; x < src.width; x++) {
      const c = src.get(x, y), a = alpha(c) / 255;
      if (a === 0) continue;
      const d = dst.get(x0 + x, y0 + y);
      const da = alpha(d) / 255, oa = a + da * (1 - a);
      const mixc = (s: number, t: number) => Math.round((s * a + t * da * (1 - a)) / oa);
      dst.put(x0 + x, y0 + y, ((mixc(red(c), red(d)) & 255) * 16777216 + (mixc(green(c), green(d)) & 255) * 65536 + (mixc(blue(c), blue(d)) & 255) * 256 + Math.round(oa * 255)) >>> 0);
    }
  }
}
export const panel = (dst: Pixels, x: number, y: number, w: number, h: number, r: number, f: Fill): void =>
  blit(dst, rasterize([{ t: 'rect', x: 0, y: 0, w, h, r, f }], w, h, w, h, 4), x, y);


/** Neutral icon for the fake Dock (no brand: plain geometric shapes). */
export function neutralIcon(kind: number): Shape[] {
  const cols = [['#9aa6bb', '#566177'], ['#63afff', '#2459d8'], ['#78dd93', '#1f9d57'], ['', ''], ['#ffb86d', '#e65f10'], ['#69d6d6', '#1d8190'], ['#cfcfd7', '#6e6e7b']][kind];
  const s: Shape[] = [{ t: 'sq', cx: 512, cy: 512, a: 412, n: 5, f: { x0: 0, y0: 100, x1: 0, y1: 924, stops: [[0, cols[0]], [1, cols[1]]] } }];
  const w = '#ffffffe6';
  if (kind === 0) s.push({ t: 'circle', cx: 512, cy: 512, r: 170, f: w });
  if (kind === 1) s.push({ t: 'rect', x: 340, y: 340, w: 344, h: 344, r: 60, f: w });
  if (kind === 2) s.push({ t: 'poly', p: [[512, 330], [700, 680], [324, 680]], f: w });
  if (kind === 4) { s.push({ t: 'line', p: [[360, 400], [664, 400]], w: 70, f: w, cap: 'round' }); s.push({ t: 'line', p: [[360, 620], [560, 620]], w: 70, f: w, cap: 'round' }); }
  if (kind === 5) { s.push({ t: 'circle', cx: 512, cy: 512, r: 190, f: w }); s.push({ t: 'circle', cx: 512, cy: 512, r: 100, f: cols[1] }); }
  if (kind === 6) for (const y of [380, 512, 644]) s.push({ t: 'line', p: [[350, y], [674, y]], w: 56, f: w, cap: 'round' });
  return s;
}

