// Seasonal decorations (DESIGN.md, "Seasonal events"): original pixel art drawn by code, and what each event of the calendar
// (sim/events.ts) puts where: a centrepiece by the lift and a smaller one in the break room, one small touch per project room, a
// garland under the bay window's head, a few things on its sill, and the sky outside (snow, fireworks, bats). Pure drawing: no timer,
// no DOM, no Settings. Everything is in internal pixels, `t` in seconds; identical inputs give identical pictures.
import type { EventId } from '../sim/events.ts';
import { DIRECTIONS, nightDirection } from './directions.ts';
import { R, P, mix, hash, pix, mat, drawBaie, mullions, sideWall, withGeom, FY, GLASS_Y0, GLASS_Y1 } from './nyc.ts';
import { RAMPS } from './palette.ts';

/** The ambience fields the art reads (directions.ts). */
export interface SeasonalTheme { sun: string; sunTint: string; shadow: string; ink: string; night?: boolean }
type Ctx = CanvasRenderingContext2D;
/** Draws with its top-left corner at (x, y). */
type Draw = (c: Ctx, T: SeasonalTheme, x: number, y: number, t: number) => void;

const { jade: J, brick: K, brass: B, steel: L, stone: S, oak: W, mineral: M } = RAMPS;
const ORANGE = mix(K[3], B[3], 0.48), PURPLE = mix(K[2], L[3], 0.6), PINK = mix(K[4], S[5], 0.4);
/** Night dims what is not lit; the floor's own night wash does the rest. */
const tone = (T: SeasonalTheme, col: string): string => (T.night === true ? mix(col, T.shadow, 0.25) : col);
const shade = (T: SeasonalTheme, col: string): string => mix(tone(T, col), T.shadow, 0.32);
const light = (T: SeasonalTheme, col: string): string => mix(tone(T, col), T.sunTint, 0.3);
const mod = (n: number, d: number): number => ((n % d) + d) % d;
/** Lit from the west, unless the sun is in the east (morning). */
const litLeft = (T: SeasonalTheme): boolean => T.sun !== 'R';
/** A piece of decoration: its pixel size, its picture and, for lights, what changes every frame. */
export interface Piece { readonly w: number; readonly h: number; readonly draw: Draw; readonly frame?: Draw }

/** A rounded body, one centred span per row, lit on the sun side: `half(r)` is row r's half-width (negative: nothing). */
function rounded(c: Ctx, T: SeasonalTheme, x: number, y: number, w: number, h: number, half: (r: number) => number, col: string): void {
  const c0 = (w - 1) / 2, left = litLeft(T);
  for (let r = 0; r < h; r++) {
    const hw = half(r), x0 = Math.ceil(c0 - hw), x1 = Math.floor(c0 + hw), n = x1 - x0 + 1;
    if (hw < 0 || n <= 0) continue;
    if (r === h - 1) { R(c, x + x0, y + r, n, 1, shade(T, col)); continue; }
    const edge = Math.max(1, Math.round(n * 0.22));
    R(c, x + x0, y + r, n, 1, tone(T, col));
    R(c, x + (left ? x0 : x1 - edge + 1), y + r, edge, 1, light(T, col));
    R(c, x + (left ? x1 - edge + 1 : x0), y + r, edge, 1, shade(T, col));
  }
}
/** Half-widths of a superellipse w × h (p = 2: an ellipse; larger: squarer). */
const oval = (w: number, h: number, p = 2) => (r: number): number => {
  const d = Math.abs(r + 0.5 - h / 2) / (h / 2);
  return d >= 1 ? -1 : (w / 2) * (1 - d ** p) ** (1 / p) - 0.25;
};
function line(c: Ctx, x0: number, y0: number, x1: number, y1: number, col: string): void {
  const n = Math.max(1, Math.abs(Math.round(x1) - Math.round(x0)), Math.abs(Math.round(y1) - Math.round(y0)));
  for (let i = 0; i <= n; i++) P(c, x0 + ((x1 - x0) * i) / n, y0 + ((y1 - y0) * i) / n, col);
}
/** A bulb in slow steps (never alpha or a halo): four phases, so a string of them has four pictures only. Lit at night. */
function bulb(c: Ctx, T: SeasonalTheme, x: number, y: number, col: string, t: number, phase: number): void {
  P(c, x, y, mod(Math.floor(t * 1.2) + phase, 4) === 0 ? shade(T, col) : mix(col, B[5], 0.3));
}
const BULBS = [B[5], K[4], L[5], S[5]] as const;

/* ---------- Christmas ---------- */

/** A wrapped present: a lid lit from above, a ribbon across and a bow on top (one row above `y`). */
function parcel(c: Ctx, T: SeasonalTheme, x: number, y: number, w: number, h: number, body: string, ribbon: string): void {
  R(c, x, y, w, h, tone(T, body));
  R(c, x, y, w, 2, light(T, body));
  R(c, litLeft(T) ? x + w - 1 : x, y + 2, 1, h - 2, shade(T, body));
  R(c, x, y + h - 1, w, 1, shade(T, body));
  const m = x + Math.floor(w / 2) - 1, rw = w >= 7 ? 2 : 1;
  R(c, m, y, rw, h, tone(T, ribbon)); R(c, x, y + 1, w, 1, tone(T, ribbon));
  P(c, m - 1, y - 1, light(T, ribbon)); P(c, m + rw, y - 1, light(T, ribbon)); R(c, m, y - 1, rw, 1, tone(T, ribbon));
}
type Parcel = readonly [x: number, y: number, w: number, h: number, body: string, ribbon: string];
const parcels = (c: Ctx, T: SeasonalTheme, x: number, y: number, list: readonly Parcel[]): void => {
  for (const [px, py, w, h, body, ribbon] of list) parcel(c, T, x + px, y + py, w, h, body, ribbon);
};

/** A fir in tiers ([top, bottom, top half-width, bottom half-width]), each draping over the one below; a star, tinsel, baubles,
 *  bulbs, and on a skirt or in a pot. */
interface TreeShape {
  readonly w: number; readonly h: number; readonly cx: number; readonly trunk: number; readonly star: readonly string[];
  readonly tiers: readonly (readonly [number, number, number, number])[]; readonly base: 'skirt' | 'pot'; readonly presents: readonly Parcel[];
}
const TREES = {
  l: { w: 46, h: 54, cx: 23, trunk: 43, base: 'skirt', star: ['...#...', '..###..', '#######', '.#####.', '.##.##.', '...#...'],
    tiers: [[6, 15, 1, 6], [12, 24, 3, 10], [20, 33, 5, 14], [29, 42, 7, 19]],
    presents: [[0, 44, 11, 9, K[3], B[4]], [37, 46, 9, 7, B[3], K[2]], [27, 45, 9, 8, J[2], K[4]], [11, 47, 9, 7, L[3], S[5]], [20, 48, 8, 6, S[4], K[3]]] },
  m: { w: 34, h: 41, cx: 17, trunk: 30, base: 'skirt', star: ['..#..', '.###.', '#####', '.###.', '.#.#.'],
    tiers: [[5, 12, 1, 5], [9, 20, 2, 9], [16, 29, 4, 13]],
    presents: [[0, 33, 9, 7, K[3], B[4]], [24, 34, 9, 7, J[2], K[4]], [9, 35, 8, 6, L[3], S[5]]] },
  s: { w: 16, h: 26, cx: 8, trunk: 19, base: 'pot', star: ['.#.', '###', '.#.'], tiers: [[3, 8, 1, 3], [6, 13, 2, 5], [10, 18, 3, 7]], presents: [] },
} as const satisfies Record<string, TreeShape>;
type Tier = TreeShape['tiers'][number];
const halfAt = ([top, bot, w0, w1]: Tier, r: number): number => Math.round(w0 + ((w1 - w0) * (r - top)) / (bot - top));
/** Where the bulbs hang: a low swag across each tier, on its own needles. */
function treeBulbs(s: TreeShape): [number, number][] {
  const out: [number, number][] = [], step = s.base === 'pot' ? 2 : 3;
  s.tiers.forEach((tier, i) => {
    const rb = tier[0] + Math.round((tier[1] - tier[0]) * 0.72), hw = Math.max(1, halfAt(tier, rb) - 1);
    for (let k = -hw + (i % 2); k <= hw; k += step) out.push([s.cx + k, rb + Math.round(1.5 * (1 - (k / hw) ** 2))]);
  });
  return out;
}
function treeLights(s: TreeShape): Draw {
  const bulbs = treeBulbs(s);
  return (c, T, x, y, t) => bulbs.forEach(([bx, by], i) => bulb(c, T, x + bx, y + by, BULBS[i % 4], t, i));
}
function tree(s: TreeShape): Piece {
  const lights = treeLights(s);
  return { w: s.w, h: s.h, frame: lights, draw: (c, T, x, y, t) => {
    const left = litLeft(T), cx = x + s.cx;
    // Trunk, then the skirt (white trim) or the pot, behind the needles.
    const tw = s.base === 'pot' ? 2 : 4;
    R(c, cx - tw / 2, y + s.trunk, tw, 3, tone(T, W[1])); R(c, cx - tw / 2, y + s.trunk, 1, 3, tone(T, W[0]));
    if (s.base === 'skirt') {
      const sw = s.tiers[s.tiers.length - 1][3] - 4;
      R(c, cx - sw, y + s.trunk + 2, sw * 2 + 1, 2, tone(T, K[2])); R(c, cx - sw, y + s.trunk + 2, sw * 2 + 1, 1, light(T, K[2]));
      R(c, cx - sw - 1, y + s.trunk + 4, sw * 2 + 3, 1, tone(T, S[4]));
    } else {
      const py = y + s.trunk + 1;
      R(c, cx - 5, py, 10, 1, light(T, B[3])); rounded(c, T, cx - 4, py + 1, 8, s.h - s.trunk - 2, (r) => 4 - r * 0.25, K[2]);
      R(c, cx - 4, py + 2, 8, 1, tone(T, B[3]));
    }
    // Tiers from the bottom up: each one drapes over the next, with a band of shade under its edge and drooping tips.
    for (let i = s.tiers.length - 1; i >= 0; i--) {
      const tier = s.tiers[i], [top, bot, , w1] = tier, below = s.tiers[i + 1];
      if (below !== undefined) for (let r = bot + 1; r <= bot + 2; r++) { const hw = Math.min(halfAt(below, r), w1 + 1); R(c, cx - hw, y + r, hw * 2 + 1, 1, shade(T, J[1])); }
      for (let r = top; r <= bot; r++) {
        const hw = halfAt(tier, r), n = hw * 2 + 1, edge = Math.max(1, Math.round(n * 0.28));
        R(c, cx - hw, y + r, n, 1, tone(T, J[2]));
        R(c, left ? cx - hw : cx + hw - edge + 1, y + r, edge, 1, light(T, J[2]));
        R(c, left ? cx + hw - edge + 1 : cx - hw, y + r, edge, 1, tone(T, J[1]));
        for (let k = -hw; k <= hw; k++) { const v = hash(k + 64, r, 17 + i); if (v < 0.07) P(c, cx + k, y + r, light(T, J[3])); else if (v > 0.94) P(c, cx + k, y + r, shade(T, J[1])); }
      }
      for (let k = -w1 + (i % 3); k <= w1; k += 3) P(c, cx + k, y + bot + 1, shade(T, J[1]));
      // Tinsel: a gold swag across the tier, every other pixel brighter.
      if (s.base === 'skirt' && i > 0) {
        const rt = top + Math.round((bot - top) * 0.38), hw = halfAt(tier, rt) - 1;
        for (let k = -hw; k <= hw; k++) P(c, cx + k, y + rt + Math.round(2 * (1 - (k / hw) ** 2)), tone(T, mod(k, 2) === 0 ? B[4] : B[3]));
      }
      // Baubles, each with its shine.
      const spots = s.base === 'pot' ? [[-0.6, 0.6], [0.5, 0.9]] : [[-0.6, 0.55], [0.4, 0.3], [0.05, 0.95], [0.7, 0.85]];
      spots.forEach(([fk, fr], j) => {
        const r = top + Math.round(fr * (bot - top)), hw = Math.max(0, halfAt(tier, r) - 1), k = Math.round(fk * hw), col = [K[3], B[4], L[4], S[5]][(i + j) % 4];
        if (s.base === 'pot') { P(c, cx + k, y + r, tone(T, col)); return; }
        R(c, cx + k, y + r, 2, 2, tone(T, col)); P(c, cx + k, y + r, mix(tone(T, col), S[5], 0.5)); P(c, cx + k + 1, y + r + 1, shade(T, col));
      });
    }
    // The star: brass, its heart brightest, lit at night.
    const n = s.star[0].length, sx0 = cx - (n - 1) / 2, heart = Math.floor((s.star.length - 1) / 2);
    s.star.forEach((row, r) => [...row].forEach((ch, k) => {
      if (ch === '#') P(c, sx0 + k, y + r, r === heart && k === (n - 1) / 2 ? B[5] : r >= s.star.length - 2 && s.star.length > 3 ? B[3] : B[4]);
    }));
    lights(c, T, x, y, t);
    parcels(c, T, x, y, s.presents);
  } };
}

/** A small stack of presents, for a room. */
const drawPresents: Draw = (c, T, x, y) => parcels(c, T, x, y, [[0, 5, 10, 6, K[3], B[4]], [11, 6, 8, 5, L[3], S[5]], [2, 1, 6, 4, J[2], K[4]]]);

/** One swag of greenery for the window's head: a rope of needles, red bows at the mullions, bulbs every 4 px. */
function garland(c: Ctx, T: SeasonalTheme, x0: number, x1: number, y: number, sag: number, t: number): void {
  for (let px = x0; px <= x1; px++) {
    const dy = curve(x0, x1, px, sag);
    R(c, px, y + dy, 1, 3, tone(T, J[1])); P(c, px, y + dy, light(T, J[2]));
    if (hash(px, 1, 5) < 0.3) P(c, px, y + dy + 3, shade(T, J[1]));
  }
  for (const bx of [x0, x1 - 2]) { R(c, bx, y - 1, 3, 2, tone(T, K[3])); P(c, bx + 1, y + 1, shade(T, K[3])); }
  garlandBulbs(c, T, x0, x1, y, sag, t);
}
function garlandBulbs(c: Ctx, T: SeasonalTheme, x0: number, x1: number, y: number, sag: number, t: number): void {
  for (let px = x0 + 4, i = 0; px <= x1 - 4; px += 4, i++) bulb(c, T, px, y + curve(x0, x1, px, sag) + 1, BULBS[i % 4], t, i);
}

/* ---------- Halloween, Thanksgiving ---------- */

/** A ribbed pumpkin, w × h with its stem (2 rows). Carved: a face, dark by day, glowing at night. */
function pumpkin(c: Ctx, T: SeasonalTheme, x: number, y: number, w: number, h: number, carved: boolean, col = ORANGE): void {
  const bh = h - 2, c0 = (w - 1) / 2;
  rounded(c, T, x, y + 2, w, bh, oval(w, bh, 2.4), col);
  const rib = Math.max(1, Math.round(w * 0.2));
  for (let r = 1; r < bh - 1; r++) { P(c, x + Math.round(c0 - rib), y + 2 + r, shade(T, col)); P(c, x + Math.round(c0 + rib), y + 2 + r, shade(T, col)); }
  R(c, x + Math.floor(c0), y, 2, 3, tone(T, J[1])); P(c, x + Math.floor(c0) + 2, y, light(T, J[2]));
  if (!carved || w < 9) return;
  const face = T.night === true ? B[4] : shade(T, W[0]), ey = y + 2 + Math.round(bh * 0.28), ex = Math.max(2, Math.round(w * 0.22));
  const lx = Math.floor(c0 - ex), rx = Math.ceil(c0 + ex) - 1;
  P(c, x + lx + 1, ey, face); R(c, x + lx, ey + 1, 2, 1, face);
  P(c, x + rx, ey, face); R(c, x + rx, ey + 1, 2, 1, face);
  const my = y + 2 + Math.round(bh * 0.62), mw = Math.max(2, Math.floor(w * 0.25)), width = w % 2 === 1 ? mw * 2 + 1 : mw * 2;
  const mx = x + Math.ceil(c0 - width / 2 + 0.5);
  R(c, mx, my, width, 1, face);
  for (let k = 0; k < width; k += 2) P(c, mx + k, my + 1, face);
  if (T.night === true) P(c, x + Math.floor(c0), my, B[5]);
}
/** A bale of straw: a lit top, strands, two twine bands. */
function bale(c: Ctx, T: SeasonalTheme, x: number, y: number, w: number, h: number): void {
  R(c, x, y, w, h, tone(T, B[2])); R(c, x, y, w, 2, light(T, B[3])); R(c, x, y + h - 1, w, 1, shade(T, B[2]));
  for (let r = 3; r < h - 1; r += 2) for (let k = 0; k < w; k++) {
    const v = hash(k, r, 33);
    if (v < 0.35) P(c, x + k, y + r, shade(T, B[2])); else if (v > 0.88) P(c, x + k, y + r, light(T, B[3]));
  }
  for (const f of [0.25, 0.72]) R(c, x + Math.round(w * f), y, 1, h - 1, tone(T, W[1]));
}
/** An ear of corn in its husks, 5 wide. */
function corn(c: Ctx, T: SeasonalTheme, x: number, y: number, h: number): void {
  R(c, x + 1, y + 1, 3, h - 2, tone(T, B[3])); R(c, x + 2, y, 1, h - 1, light(T, B[4]));
  for (let r = 2; r < h - 3; r += 2) P(c, x + 1 + ((r / 2) % 2) * 2, y + r, shade(T, B[2]));
  R(c, x, y + h - 5, 1, 5, tone(T, W[3])); R(c, x + 4, y + h - 6, 1, 6, light(T, W[3])); R(c, x + 1, y + h - 2, 3, 2, shade(T, W[3]));
}
/** Stalks tied in a sheaf, w × h. */
function sheaf(c: Ctx, T: SeasonalTheme, x: number, y: number, w: number, h: number): void {
  const mid = x + w / 2;
  for (let i = 0; i < 7; i++) {
    const top = x + 1 + (i * (w - 2)) / 6, foot = mid - 3 + i;
    line(c, top, y + 2 + (i % 2), foot, y + h - 1, i % 2 ? shade(T, B[2]) : tone(T, W[3]));
    P(c, top, y + 1 + (i % 2), light(T, B[4]));
  }
  R(c, mid - 4, y + Math.round(h * 0.6), 8, 2, tone(T, K[2])); P(c, mid - 4, y + Math.round(h * 0.6), light(T, K[3]));
}
const drawPumpkins: Draw = (c, T, x, y) => {
  bale(c, T, x, y + 12, 24, 9);
  pumpkin(c, T, x + 4, y + 2, 15, 11, true);
  pumpkin(c, T, x + 23, y + 13, 12, 10, true);
  pumpkin(c, T, x, y + 18, 8, 6, false);
};
const drawPumpkinsM: Draw = (c, T, x, y) => { pumpkin(c, T, x, y + 3, 15, 11, true); pumpkin(c, T, x + 16, y + 6, 10, 8, true); };
const drawPumpkin: Draw = (c, T, x, y) => pumpkin(c, T, x, y, 12, 10, true);
const drawPumpkinSill: Draw = (c, T, x, y) => pumpkin(c, T, x, y, 9, 8, true);
const drawHarvest: Draw = (c, T, x, y) => {
  sheaf(c, T, x + 24, y, 13, 27);
  bale(c, T, x, y + 17, 26, 9);
  pumpkin(c, T, x + 4, y + 7, 15, 11, false);
  pumpkin(c, T, x + 22, y + 22, 10, 8, false, S[4]);
  pumpkin(c, T, x + 1, y + 24, 7, 6, false, mix(B[3], J[2], 0.4));
};
const drawHarvestM: Draw = (c, T, x, y) => {
  R(c, x, y + 12, 26, 2, light(T, W[3])); R(c, x + 1, y + 14, 24, 1, shade(T, W[2]));
  pumpkin(c, T, x + 1, y + 2, 14, 11, false);
  corn(c, T, x + 16, y + 1, 12); corn(c, T, x + 21, y + 3, 10);
};
const drawHarvestS: Draw = (c, T, x, y) => { pumpkin(c, T, x, y + 2, 10, 10, false); corn(c, T, x + 10, y, 12); };

/** Muted orange and purple bulbs on an ink cord, every 6 px. */
function lights(c: Ctx, T: SeasonalTheme, x0: number, x1: number, y: number, sag: number, t: number): void {
  for (let px = x0; px <= x1; px++) P(c, px, y + curve(x0, x1, px, sag), T.ink);
  lightsBulbs(c, T, x0, x1, y, sag, t);
}
function lightsBulbs(c: Ctx, T: SeasonalTheme, x0: number, x1: number, y: number, sag: number, t: number): void {
  for (let px = x0 + 3, i = 0; px <= x1 - 4; px += 6, i++) {
    const yy = y + curve(x0, x1, px, sag) + 1, col = [ORANGE, PURPLE, B[4]][i % 3];
    R(c, px, yy, 2, 2, tone(T, col)); bulb(c, T, px, yy, col, t, i);
  }
}

/** Three small silhouettes; only the wing tips change. 30 × 12. */
function drawBats(c: Ctx, T: SeasonalTheme, x: number, y: number, t: number): void {
  const rim = T.night === true ? mix(L[3], S[3], 0.3) : tone(T, L[0]);
  for (let i = 0; i < 3; i++) {
    const bx = x + 4 + i * 10, by = y + 4 + (i % 2) * 4, flap = mod(Math.floor(t * 3) + i, 2) === 0 ? -1 : 1;
    R(c, bx, by - 1, 2, 3, T.ink); P(c, bx, by - 2, rim); P(c, bx + 1, by - 2, rim);
    for (const side of [-1, 1]) {
      R(c, bx + (side < 0 ? -2 : 2), by + flap, 2, 1, rim);
      R(c, bx + (side < 0 ? -4 : 4), by + flap * 2, 2, 1, rim);
      P(c, bx + (side < 0 ? -2 : 3), by + 1, T.ink);
    }
  }
}

/* ---------- New Year, Independence Day, Valentine's Day ---------- */

/** One balloon, 7 wide: an oval (9 rows) or a heart (7 rows) with its shine and its knot. */
function balloon(c: Ctx, T: SeasonalTheme, x: number, y: number, col: string, heart: boolean): void {
  const shine = mix(tone(T, col), S[5], 0.45);
  if (heart) {
    R(c, x + 1, y, 2, 1, tone(T, col)); R(c, x + 4, y, 2, 1, tone(T, col));
    R(c, x, y + 1, 7, 2, tone(T, col)); R(c, x + 1, y + 3, 5, 1, tone(T, col)); R(c, x + 2, y + 4, 3, 1, shade(T, col)); P(c, x + 3, y + 5, shade(T, col));
    P(c, x + 1, y + 1, shine); R(c, x + 6, y + 1, 1, 2, shade(T, col)); P(c, x + 3, y + 6, shade(T, col));
    return;
  }
  R(c, x + 2, y, 3, 1, tone(T, col)); R(c, x + 1, y + 1, 5, 1, tone(T, col)); R(c, x, y + 2, 7, 4, tone(T, col));
  R(c, x + 1, y + 6, 5, 1, tone(T, col)); R(c, x + 2, y + 7, 3, 1, shade(T, col));
  P(c, x + 2, y + 2, shine); P(c, x + 1, y + 3, shine); R(c, x + 5, y + 3, 1, 3, shade(T, col)); P(c, x + 3, y + 8, shade(T, col));
}
interface Bunch { readonly w: number; readonly h: number; readonly anchor: readonly [number, number]; readonly at: readonly (readonly [number, number])[] }
const BUNCHES = {
  l: { w: 30, h: 46, anchor: [15, 43], at: [[1, 10], [8, 3], [16, 0], [23, 7], [12, 12]] },
  m: { w: 22, h: 36, anchor: [10, 33], at: [[0, 6], [7, 0], [14, 5]] },
  s: { w: 14, h: 26, anchor: [7, 23], at: [[0, 4], [7, 0]] },
} as const satisfies Record<string, Bunch>;
/** Balloons on strings, tied to a small brass weight on the floor. */
function balloons(b: Bunch, colours: readonly string[], heart: boolean): Piece {
  return { w: b.w, h: b.h, draw: (c, T, x, y) => {
    const [ax, ay] = b.anchor, knot = heart ? 7 : 9;
    for (const [bx, by] of b.at) line(c, x + bx + 3, y + by + knot, x + ax, y + ay, tone(T, S[3]));
    b.at.forEach(([bx, by], i) => balloon(c, T, x + bx, y + by, colours[i % colours.length], heart));
    R(c, x + ax - 1, y + ay, 3, 3, tone(T, B[2])); P(c, x + ax - 1, y + ay, light(T, B[3]));
  } };
}
const GOLD = [B[4], S[5], M[4], B[3], S[4]], FLAG = [K[3], S[5], L[3], K[3], L[4]], LOVE = [K[3], PINK, K[4], K[2], PINK];

/** A small heart, 5 × 4. */
function smallHeart(c: Ctx, T: SeasonalTheme, x: number, y: number, col: string): void {
  P(c, x + 1, y, tone(T, col)); P(c, x + 3, y, tone(T, col)); R(c, x, y + 1, 5, 1, tone(T, col)); R(c, x + 1, y + 2, 3, 1, shade(T, col)); P(c, x + 2, y + 3, shade(T, col));
}

/* ---------- Lunar New Year ---------- */

/** A potted mandarin tree: a round bush heavy with fruit, red envelopes hanging, a red lacquer pot with a gold band. */
interface Citrus { readonly w: number; readonly h: number; readonly rx: number; readonly ry: number; readonly cy: number; readonly pot: readonly [number, number, number]; readonly fruit: number; readonly env: number }
const CITRUS = {
  l: { w: 30, h: 38, rx: 14, ry: 12.5, cy: 13, pot: [29, 18, 13], fruit: 16, env: 4 },
  m: { w: 22, h: 28, rx: 10, ry: 9, cy: 9.5, pot: [21, 13, 10], fruit: 9, env: 3 },
  s: { w: 14, h: 19, rx: 6.5, ry: 6, cy: 6.5, pot: [14, 9, 7], fruit: 5, env: 1 },
} as const satisfies Record<string, Citrus>;
function mandarin(m: Citrus): Piece {
  return { w: m.w, h: m.h, draw: (c, T, x, y) => {
    const cx = (m.w - 1) / 2, [pr, topW, botW] = m.pot;
    R(c, x + Math.floor(cx), y + m.cy + m.ry - 2, 2, pr - (m.cy + m.ry) + 3, tone(T, W[1]));
    const top = Math.round(m.cy - m.ry), rows = Math.round(m.ry * 2);
    rounded(c, T, x + Math.round(cx - m.rx), y + top, Math.round(m.rx * 2) + 1, rows, oval(Math.round(m.rx * 2) + 1, rows), J[2]);
    for (let r = 0; r < rows; r++) for (let k = 0; k <= m.rx * 2; k++) {
      const v = hash(k, r, 23), px = x + Math.round(cx - m.rx) + k, half = oval(Math.round(m.rx * 2) + 1, rows)(r);
      if (half < 0 || Math.abs(k - m.rx) > half - 1) continue;
      if (v < 0.08) P(c, px, y + top + r, light(T, J[3])); else if (v > 0.92) P(c, px, y + top + r, shade(T, J[1]));
    }
    for (let i = 0; i < m.fruit; i++) {
      const a = hash(i, 1, 91) * Math.PI * 2, d = Math.sqrt(hash(i, 2, 91)) * 0.78;
      const fx = Math.round(x + cx + Math.cos(a) * (m.rx - 2) * d), fy = Math.round(y + m.cy + Math.sin(a) * (m.ry - 2) * d);
      R(c, fx, fy, 2, 2, tone(T, ORANGE)); P(c, fx, fy, light(T, B[4])); P(c, fx + 1, fy + 1, shade(T, ORANGE));
    }
    for (let i = 0; i < m.env; i++) {
      const ex = Math.round(x + cx + (i - (m.env - 1) / 2) * (m.rx * 0.5)), ey = Math.round(y + m.cy + m.ry * 0.35 + hash(i, 3, 91) * 2);
      P(c, ex + 1, ey - 1, tone(T, B[3])); R(c, ex, ey, 3, 4, tone(T, K[3])); P(c, ex + 1, ey + 1, B[4]); R(c, ex, ey + 3, 3, 1, shade(T, K[3]));
    }
    const px0 = x + Math.round(cx - topW / 2);
    R(c, px0, y + pr, topW, 1, light(T, B[3]));
    rounded(c, T, x + Math.round(cx - topW / 2) + 1, y + pr + 1, topW - 2, m.h - pr - 1, (r) => (topW - 2) / 2 - ((topW - botW) / 2) * (r / Math.max(1, m.h - pr - 2)) - 0.25, K[2]);
    R(c, px0 + 1, y + pr + 2, topW - 2, 1, tone(T, B[3]));
  } };
}

/** A red paper lantern, 10 × 14: gold caps and rib, a tassel. Lit from inside at night. */
function lantern(c: Ctx, T: SeasonalTheme, x: number, y: number): void {
  const lit = T.night === true, red = (col: string): string => (lit ? col : tone(T, col));
  R(c, x + 3, y, 4, 1, tone(T, B[3]));
  R(c, x + 1, y + 1, 8, 8, lit ? K[2] : shade(T, K[2])); R(c, x, y + 2, 10, 6, red(K[2]));
  R(c, x + 2, y + 1, 5, 8, red(K[3])); R(c, x + 3, y + 2, 1, 6, lit ? K[5] : light(T, K[4])); R(c, x + 6, y + 2, 1, 6, tone(T, B[2]));
  R(c, x + 3, y + 9, 4, 1, tone(T, B[3])); R(c, x + 4, y + 10, 1, 2, tone(T, B[3])); R(c, x + 3, y + 12, 3, 2, light(T, B[3]));
}

/* ---------- Easter ---------- */

function egg(c: Ctx, T: SeasonalTheme, x: number, y: number, col: string, dots: boolean): void {
  R(c, x + 1, y, 2, 1, light(T, col)); R(c, x, y + 1, 4, 4, tone(T, col)); R(c, x + 1, y + 5, 2, 1, shade(T, col));
  if (dots) { P(c, x + 1, y + 2, S[5]); P(c, x + 2, y + 4, B[4]); } else R(c, x, y + 3, 4, 1, tone(T, S[4]));
}
/** Painted eggs in a woven basket with its handle, 20 × 14. */
const drawEggs: Draw = (c, T, x, y) => {
  R(c, x + 5, y, 10, 1, tone(T, W[2]));
  R(c, x + 3, y + 1, 2, 2, tone(T, W[2])); R(c, x + 15, y + 1, 2, 2, tone(T, W[2]));
  R(c, x + 2, y + 3, 1, 5, tone(T, W[2])); R(c, x + 17, y + 3, 1, 5, tone(T, W[2]));
  egg(c, T, x + 3, y + 4, PINK, true); egg(c, T, x + 8, y + 3, L[4], false); egg(c, T, x + 13, y + 4, mix(J[3], B[5], 0.4), true);
  R(c, x, y + 9, 20, 2, light(T, W[3])); R(c, x + 1, y + 11, 18, 2, tone(T, W[3])); R(c, x + 3, y + 13, 14, 1, shade(T, W[2]));
  for (let i = 3; i < 18; i += 4) P(c, x + i, y + 11, shade(T, W[2]));
};
/** Three spring blooms in a terracotta pot, 16 × 19. */
const drawFlowers: Draw = (c, T, x, y) => {
  for (let i = 0; i < 3; i++) {
    const xx = x + 3 + i * 5, yy = y + (i === 1 ? 0 : 3), col = [K[4], B[4], S[5]][i];
    R(c, xx, yy + 3, 1, 12 - (yy - y), tone(T, J[2])); R(c, xx + (i % 2 ? -2 : 1), yy + 7, 2, 1, light(T, J[3]));
    R(c, xx - 2, yy + 1, 5, 2, tone(T, col)); R(c, xx - 1, yy, 3, 4, light(T, col)); P(c, xx, yy + 1, B[3]);
  }
  R(c, x + 2, y + 12, 12, 2, light(T, W[3]));
  R(c, x + 3, y + 14, 10, 4, tone(T, K[1])); R(c, x + 4, y + 14, 1, 3, light(T, K[2])); R(c, x + 4, y + 18, 8, 1, shade(T, K[1]));
};
const drawEaster: Draw = (c, T, x, y, t) => { drawEggs(c, T, x, y + 5, t); drawFlowers(c, T, x + 21, y, t); };

/* ---------- The window's head ---------- */

/** What hangs under the bay window's head, one swag per pane, mullion to mullion. */
export type Swag = 'garland' | 'lights' | 'hearts' | 'bunting' | 'pastel' | 'streamers' | 'leaves' | 'lanterns';
const curve = (x0: number, x1: number, px: number, sag: number): number => { const u = (px - x0) / Math.max(1, x1 - x0); return Math.round(sag * 4 * u * (1 - u)); };
const sagOf = (x0: number, x1: number): number => Math.min(6, Math.max(2, Math.round((x1 - x0) / 9)));

/** One pane's swag, from x0 to x1 (inclusive), hung at y. */
export function drawSwag(c: Ctx, T: SeasonalTheme, kind: Swag, x0: number, x1: number, y: number, t: number): void {
  const sag = sagOf(x0, x1), cord = (col: string): void => { for (let px = x0; px <= x1; px++) P(c, px, y + curve(x0, x1, px, sag), col); };
  switch (kind) {
    case 'garland': garland(c, T, x0, x1, y, sag, t); return;
    case 'lights': lights(c, T, x0, x1, y, sag, t); return;
    case 'hearts':
      cord(tone(T, W[2]));
      for (let px = x0 + 5, i = 0; px <= x1 - 5; px += 9, i++) smallHeart(c, T, px - 2, y + curve(x0, x1, px, sag) + 1, i % 2 ? PINK : K[3]);
      return;
    case 'bunting': case 'pastel': {
      const cols = kind === 'bunting' ? [K[3], S[5], L[3]] : [PINK, mix(J[4], S[5], 0.45), mix(B[4], S[5], 0.4), mix(L[4], S[5], 0.4)];
      cord(tone(T, S[3]));
      for (let px = x0 + 4, i = 0; px <= x1 - 4; px += 7, i++) {
        const yy = y + curve(x0, x1, px, sag) + 1, col = cols[i % cols.length];
        R(c, px - 2, yy, 5, 1, tone(T, col)); R(c, px - 1, yy + 1, 3, 2, tone(T, col)); P(c, px, yy + 3, shade(T, col)); P(c, px + 2, yy, shade(T, col));
      }
      return;
    }
    case 'streamers': {
      for (let px = x0; px <= x1; px++) {
        P(c, px, y + curve(x0, x1, px, sag), tone(T, mod(px, 3) ? B[4] : B[3]));
        P(c, px, y + 1 + curve(x0, x1, px, sag + 2), tone(T, mod(px + 1, 3) ? M[4] : M[3]));
      }
      for (const [bx, d] of [[x0 + 1, 1], [x1 - 2, -1]] as const) { R(c, bx, y + 1, 1, 6, tone(T, B[4])); R(c, bx + d, y + 1, 1, 4, tone(T, M[4])); }
      return;
    }
    case 'leaves':
      cord(tone(T, W[1]));
      for (let px = x0 + 1; px <= x1 - 1; px += 3) {
        const yy = y + curve(x0, x1, px, sag), col = [K[2], ORANGE, B[3], W[3]][Math.floor(hash(px, 2, 7) * 4)];
        R(c, px - 1, yy + 1, 3, 1, tone(T, col)); P(c, px, yy + 2, shade(T, col)); P(c, px + (mod(px, 2) ? 1 : -1), yy, light(T, col));
      }
      return;
    case 'lanterns': {
      const n = x1 - x0 > 40 ? 2 : 1;
      for (let k = 0; k < n; k++) {
        const lx = Math.round(x0 + ((x1 - x0) * (k + 1)) / (n + 1)) - 5, len = 2 + (k % 2) * 5;
        R(c, lx + 4, y - 1, 1, len + 1, tone(T, B[2])); lantern(c, T, lx, y + len);
      }
    }
  }
}
/** The swags with bulbs, and how to draw only those (they blink: drawn again at the animation tick). */
const SWAG_BULBS: Partial<Record<Swag, typeof garlandBulbs>> = { garland: garlandBulbs, lights: lightsBulbs };
export const swagLit = (kind: Swag | null): kind is Swag => kind !== null && SWAG_BULBS[kind] !== undefined;
/** The lit part of a swag (its bulbs); nothing for a swag without bulbs. */
export function drawSwagBulbs(c: Ctx, T: SeasonalTheme, kind: Swag, x0: number, x1: number, y: number, t: number): void {
  SWAG_BULBS[kind]?.(c, T, x0, x1, y, sagOf(x0, x1), t);
}

/* ---------- The sky ---------- */

/** Three staggered bursts in a w × h rectangle (each spark clipped to it), at most 144 sparks: a flash, then sixteen rays that
 *  open, fall a little and fade. */
const SPARKS = [B[4], L[5], K[4], J[4]], FLASH = [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]] as const, TRAILS = [0.5, 0.75, 1] as const;
export function drawFireworks(c: Ctx, T: SeasonalTheme, x: number, y: number, t: number, w: number, h: number): void {
  if (w <= 0 || h <= 0) return;
  const x0 = Math.round(x), y0 = Math.round(y), x1 = Math.round(x + w), y1 = Math.round(y + h);
  const point = (px: number, py: number, col: string): void => { const xx = Math.round(px), yy = Math.round(py); if (xx >= x0 && xx < x1 && yy >= y0 && yy < y1) P(c, xx, yy, col); };
  for (let i = 0; i < 3; i++) {
    const clock = t + i * 1.8, cycle = Math.floor(clock / 5.6), phase = mod(clock, 5.6);
    if (phase > 2.6) continue;
    const cx = x + w * (0.18 + hash(i, cycle, 61) * 0.64), cy = y + h * (0.25 + hash(i, cycle, 62) * 0.35);
    const col = SPARKS[mod(i + cycle, 4)];
    if (phase < 0.6) {
      const yy = cy + (1 - phase / 0.6) * h * 0.5;
      for (let tail = 0; tail < 4; tail++) point(cx, yy + tail, tail ? tone(T, B[2]) : B[5]);
      continue;
    }
    const age = phase - 0.6, radius = 2 + age * 9, tip = mix(col, B[5], 0.35), body = age < 1.3 ? col : mix(col, T.shadow, 0.5), turn = hash(i, cycle, 63) * 0.4;
    if (age < 0.2) for (const [dx, dy] of FLASH) point(cx + dx, cy + dy, S[5]);
    for (let ray = 0; ray < 16; ray++) {
      const a = (ray * Math.PI) / 8 + turn, dx = Math.cos(a) * radius, dy = Math.sin(a) * radius;
      for (const trail of TRAILS) point(cx + dx * trail, cy + dy * trail + age * age * 1.5, trail === 1 ? tip : body);
    }
  }
}
/** Halloween's full moon, low in the sky behind the bats: still, painted with the window, not every frame. */
export function drawMoon(c: Ctx, T: SeasonalTheme, s: Season, x0: number, x1: number): void {
  if (!s.bats || (T.night !== true && T.sun !== 'B')) return;
  const mx = Math.round(x0 + (x1 - x0) * 0.62), my = 14;
  rounded(c, { ...T, night: false, sun: 'L' }, mx - 8, my - 8, 17, 17, oval(17, 17), S[4]);
  for (const [dx, dy, r] of [[-3, -2, 2], [3, 2, 1], [-1, 4, 1]] as const) R(c, mx + dx, my + dy, r, r, S[3]);
}
/** Three little flights of bats crossing the window, from x0 to x1 (the caller clips). */
function flyingBats(c: Ctx, T: SeasonalTheme, x0: number, x1: number, y: number, t: number): void {
  const span = x1 - x0 + 60;
  for (let g = 0; g < 3; g++) drawBats(c, T, x0 - 30 + mod(t * 7 + (g * span) / 3, span), y + (g % 2) * 12 + Math.round(Math.sin(t * 0.9 + g * 2) * 3), t + g);
}
/** What moves in the sky this frame: fireworks and bats show at dusk and at night only (the caller clips to the glass). */
export function drawSkyLive(c: Ctx, T: SeasonalTheme, s: Season, x0: number, x1: number, t: number): void {
  if (T.night !== true && T.sun !== 'B') return;
  if (s.fireworks) {
    const n = Math.max(1, Math.round((x1 - x0) / 90)), w = (x1 - x0) / n;
    for (let i = 0; i < n; i++) drawFireworks(c, T, x0 + i * w, 8, t + i * 2.3, w, 44);
  }
  if (s.bats) flyingBats(c, T, x0, x1, 8, t);
}
export const skyLive = (T: SeasonalTheme, s: Season): boolean => s.snow || ((s.fireworks || s.bats) && (T.night === true || T.sun === 'B'));

/** Snow falls as three layers, far (small, slow, pale) to near (larger, faster, bright): each painted once, then slid down. */
export const SNOW_LAYERS = [{ every: 220, speed: 4, sway: 1 }, { every: 380, speed: 7, sway: 2 }, { every: 900, speed: 11, sway: 3 }] as const;
export function paintSnow(c: Ctx, T: SeasonalTheme, x: number, y: number, w: number, h: number, layer: number): void {
  const n = Math.round((w * h) / SNOW_LAYERS[layer].every), far = tone(T, mix(S[4], L[4], 0.35)), mid = tone(T, S[4]), near = tone(T, S[5]);
  for (let i = 0; i < n; i++) {
    const fx = x + Math.floor(hash(i, layer, 41) * w), fy = y + Math.floor(hash(i, layer, 42) * h);
    if (layer === 0) P(c, fx, fy, far);
    else if (layer === 1) P(c, fx, fy, mid);
    else if (i % 4 === 0) { P(c, fx, fy, near); P(c, fx - 1, fy, mid); P(c, fx + 1, fy, mid); P(c, fx, fy - 1, mid); P(c, fx, fy + 1, mid); }
    else R(c, fx, fy, 2, 2, near);
  }
}

/* ---------- What each event puts where ---------- */

export const PIECES = {
  tree: tree(TREES.l), 'tree-m': tree(TREES.m), 'tree-s': tree(TREES.s),
  presents: { w: 19, h: 11, draw: drawPresents },
  pumpkins: { w: 35, h: 24, draw: drawPumpkins },
  'pumpkins-m': { w: 26, h: 14, draw: drawPumpkinsM },
  pumpkin: { w: 12, h: 10, draw: drawPumpkin },
  'pumpkin-sill': { w: 9, h: 8, draw: drawPumpkinSill },
  harvest: { w: 37, h: 30, draw: drawHarvest },
  'harvest-m': { w: 26, h: 15, draw: drawHarvestM },
  'harvest-s': { w: 15, h: 12, draw: drawHarvestS },
  mandarin: mandarin(CITRUS.l), 'mandarin-m': mandarin(CITRUS.m), 'mandarin-s': mandarin(CITRUS.s),
  hearts: balloons(BUNCHES.l, LOVE, true), 'hearts-m': balloons(BUNCHES.m, LOVE, true), 'hearts-s': balloons(BUNCHES.s, LOVE, true),
  'balloons-gold': balloons(BUNCHES.l, GOLD, false), 'balloons-gold-m': balloons(BUNCHES.m, GOLD, false), 'balloons-gold-s': balloons(BUNCHES.s, GOLD, false),
  'balloons-flag': balloons(BUNCHES.l, FLAG, false), 'balloons-flag-m': balloons(BUNCHES.m, FLAG, false), 'balloons-flag-s': balloons(BUNCHES.s, FLAG, false),
  easter: { w: 37, h: 19, draw: drawEaster },
  flowers: { w: 16, h: 19, draw: drawFlowers },
  eggs: { w: 20, h: 14, draw: drawEggs },
} as const satisfies Record<string, Piece>;
type PieceId = keyof typeof PIECES;

/** Per event: the lobby's centrepiece, the break room's, the project rooms' touches (one per room, drawn from its id), the swag
 *  under the window's head, what stands on its sill, and the sky. */
interface EventDecor { readonly lobby?: PieceId; readonly lounge?: PieceId; readonly room?: readonly PieceId[]; readonly swag?: Swag; readonly sill?: readonly PieceId[]; readonly sky?: 'snow' | 'fireworks' | 'bats' }
export const DECOR = {
  christmas: { lobby: 'tree', lounge: 'tree-m', room: ['tree-s', 'presents'], swag: 'garland' },
  'new-year': { lobby: 'balloons-gold', lounge: 'balloons-gold-m', room: ['balloons-gold-s'], swag: 'streamers', sky: 'fireworks' },
  'lunar-new-year': { lobby: 'mandarin', lounge: 'mandarin-m', room: ['mandarin-s'], swag: 'lanterns' },
  valentine: { lobby: 'hearts', lounge: 'hearts-m', room: ['hearts-s'], swag: 'hearts' },
  easter: { lobby: 'easter', lounge: 'flowers', room: ['flowers', 'eggs'], swag: 'pastel', sill: ['eggs', 'flowers'] },
  'independence-day': { lobby: 'balloons-flag', lounge: 'balloons-flag-m', room: ['balloons-flag-s'], swag: 'bunting', sky: 'fireworks' },
  halloween: { lobby: 'pumpkins', lounge: 'pumpkins-m', room: ['pumpkin'], swag: 'lights', sill: ['pumpkin-sill'], sky: 'bats' },
  thanksgiving: { lobby: 'harvest', lounge: 'harvest-m', room: ['harvest-s'], swag: 'leaves', sill: ['harvest-s'] },
  snow: { sky: 'snow' },
} as const satisfies Record<EventId, EventDecor>;

/** What the office wears for a list of active events (highest priority first): each place takes the first event that offers it;
 *  the sky takes them all (snow and fireworks on New Year's Eve). */
export interface Season {
  /** The active events: a change of key rebuilds the floor. */
  readonly key: string;
  readonly lobby: Piece | null; readonly lounge: Piece | null; readonly room: readonly Piece[];
  readonly swag: Swag | null; readonly sill: readonly Piece[];
  readonly snow: boolean; readonly fireworks: boolean; readonly bats: boolean;
}
export function seasonOf(active: readonly EventId[]): Season {
  const decors: readonly EventDecor[] = active.map((id) => DECOR[id]);
  const first = <K extends keyof EventDecor>(k: K): EventDecor[K] => decors.find((d) => d[k] !== undefined)?.[k];
  const piece = (id: PieceId | undefined): Piece | null => (id === undefined ? null : PIECES[id]);
  return {
    key: active.join(','),
    lobby: piece(first('lobby')), lounge: piece(first('lounge')),
    room: (first('room') ?? []).map((id) => PIECES[id]), swag: first('swag') ?? null, sill: (first('sill') ?? []).map((id) => PIECES[id]),
    snow: decors.some((d) => d.sky === 'snow'), fireworks: decors.some((d) => d.sky === 'fireworks'), bats: decors.some((d) => d.sky === 'bats'),
  };
}
export const NO_SEASON: Season = seasonOf([]);

/** The swags hang from the window's head, just under the mullions' caps. */
const SWAG_Y = 7;
/** Each pane's glass between two mullions (x0 to x1 inclusive), left to right. Then the window's head (swags) and its sill (a
 *  piece every other pane, none left of `skipX`, where the lobby stands); `bays`: the mullions' x. */
function eachPane(bays: readonly number[], fn: (x0: number, x1: number, k: number) => void): void {
  for (let k = 0; k + 1 < bays.length; k++) fn(bays[k] + 2, bays[k + 1] - 3, k);
}
export function drawWindowDecor(c: Ctx, T: SeasonalTheme, s: Season, bays: readonly number[], skipX: number, t = 0): void {
  eachPane(bays, (x0, x1, k) => {
    if (s.swag !== null) drawSwag(c, T, s.swag, x0, x1, SWAG_Y, t);
    const piece = s.sill[Math.floor(k / 2) % Math.max(1, s.sill.length)], cx = (bays[k] + bays[k + 1]) / 2;
    if (piece !== undefined && k % 2 === 0 && cx - piece.w / 2 >= skipX) piece.draw(c, T, Math.round(cx - piece.w / 2), GLASS_Y1 + 1 - piece.h, t);
  });
}
export function drawWindowBulbs(c: Ctx, T: SeasonalTheme, s: Season, bays: readonly number[], t: number): void {
  const kind = s.swag;
  if (swagLit(kind)) eachPane(bays, (x0, x1) => drawSwagBulbs(c, T, kind, x0, x1, SWAG_Y, t));
}

/* ---------- Preview ---------- */

/** A vignette of the office for one event (Settings): a slice of the bay window and its city as the event shows them, its
 *  centrepiece and its sill, on the oak floor. Fireworks and bats are seen at night. Drawn by the same functions as the world. */
export const VIGNETTE = { w: 160, h: 124 } as const;
export function paintVignette(c: Ctx, id: EventId): void {
  const s = seasonOf([id]), T = s.fireworks || s.bats ? nightDirection() : DIRECTIONS['1a'], t = 1.4;
  const { w, h } = VIGNETTE;
  withGeom(w, h, 56, () => {
    R(c, 0, 0, w, h, T.ink);
    drawBaie(c, T, { snow: s.snow, part: 'view' });
    const bays = mullions(), x0 = bays[0], x1 = bays[bays.length - 1];
    if (s.snow) for (let layer = 0; layer < SNOW_LAYERS.length; layer++) paintSnow(c, T, x0, GLASS_Y0, x1 - x0, GLASS_Y1 - GLASS_Y0, layer);
    drawMoon(c, T, s, x0, x1);
    drawSkyLive(c, T, s, x0, x1, t);
    drawBaie(c, T, { part: 'frame' });
    sideWall(c, T, 0, []); sideWall(c, T, x1, []);
    pix(c, x0, FY, x1 - x0, h - FY, (px: number, py: number) => (py < FY + 3 ? mix(mat(T, 'circ', px, py, false, undefined), T.shadow, 0.3) : mat(T, 'circ', px, py, false, undefined)));
    drawWindowDecor(c, T, s, bays, 0, t);
    const piece = s.lobby;
    if (piece !== null) { const px = Math.round(w * 0.36 - piece.w / 2), py = h - 7 - piece.h; piece.draw(c, T, px, py, t); piece.frame?.(c, T, px, py, t); }
    if (T.night === true) { c.globalAlpha = 0.24; R(c, x0, FY, x1 - x0, h - FY, T.shadow); c.globalAlpha = 1; }
  });
}
