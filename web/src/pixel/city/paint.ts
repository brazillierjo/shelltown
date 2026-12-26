// Paints Manhattan seen from above, the whole island: the geometry is rasterised into material, variant and night-light buffers,
// then coloured from the ambience of the moment (the same palettes as the office, directions.ts). Pure: no canvas, the same bytes
// on every run.
import * as G from './geo.ts';
import type { Pt } from './geo.ts';
import { SYS, cityStreets, zoneOf } from './model.ts';
import { band, bayer, hash2, scanPolygon } from './raster.ts';

/** Materials. Each has four variants: lit, in shadow, lit edge, dark edge. */
const M = {
  INK: 0, WATER: 1, DEEP: 2, SHALLOW: 3, OTHER: 4, OTHER_ROOF: 5, OTHER_STREET: 6, LAND: 7, QUAY: 8, ROAD: 9, AVENUE: 10,
  SIDEWALK: 11, PARK: 12, TREE: 13, PIER: 14, BRIDGE: 15, TOWER: 16, BLOCK: 17, /* 17..19: three block tones */ LINE: 20, HAIR: 21,
} as const;
const NMAT = 22, NVAR = 4;
const V = { LIT: 0, SHADE: 1, HI: 2, DARK: 3 } as const;
/** Night lights. */
const L = { NONE: 0, WINDOW: 1, BRIDGE: 2, REFLECT: 3, STREET: 4, AVENUE: 5 } as const;
const NLIGHT = 6;

/** The island's raster: its size, the map point at its centre, metres per pixel. */
export interface CityFrame { w: number; h: number; cx: number; cy: number; mpp: number; /** Device pixels per pixel of the picture at rest. */ px: number }
export interface Painted { w: number; h: number; data: Uint8ClampedArray<ArrayBuffer> }
type Sun = { dx: number; dy: number; len: number } | null;

// ------------------------------------------------------------------ palette

type RGB = [number, number, number];
const hex = (h: string): RGB => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];
const mixc = (a: RGB, b: RGB, t: number): RGB => [Math.round(a[0] + (b[0] - a[0]) * t), Math.round(a[1] + (b[1] - a[1]) * t), Math.round(a[2] + (b[2] - a[2]) * t)];

/** The city's palette for one ambience, from the tokens of the office's palettes only (directions.ts). */
function cityPalette(T: any): { mat: Uint8Array; light: Uint8Array; night: boolean } {
  const c = (k: string, i?: number): RGB => {
    const material = T.city[k] ?? T[k];
    return hex(i === undefined ? material : material[i]);
  };
  const night = T.night === true;
  const ink = c('ink'), shadow = c('shadow'), sun = c('sunTint'), cream = c('cream'), street = c('street'), roof = c('roof');
  // At night everything sinks towards the ink, a little bluer (the night sky of the office's bay window).
  const dusk = night ? mixc(ink, c('sky', 2), 0.5) : ink;
  // Deep steel water, so the land reads against it; the facing shores are dark ground that melts into the stage's ink (no halo).
  const water = mixc(c('steel', 0), c('steel', 2), 0.35);
  const base: RGB[] = [];
  base[M.INK] = ink;
  base[M.WATER] = water;
  base[M.DEEP] = mixc(water, c('steel', 1), 0.35);
  base[M.SHALLOW] = mixc(water, c('glass', 0), 0.22);
  base[M.OTHER] = mixc(street, ink, 0.55);
  base[M.OTHER_ROOF] = mixc(base[M.OTHER], roof, 0.3);
  base[M.OTHER_STREET] = mixc(base[M.OTHER], ink, 0.3);
  base[M.LAND] = mixc(roof, c('stone', 1), 0.35);
  base[M.QUAY] = c('stone', 1);
  base[M.ROAD] = street;
  base[M.AVENUE] = mixc(street, c('stone', 1), 0.16);
  base[M.SIDEWALK] = mixc(c('stone', 1), roof, 0.4);
  // Parks: the plants' greens, quietened by the ground so they stay a mass rather than a sticker.
  base[M.PARK] = mixc(c('plant', 1), roof, 0.45);
  base[M.TREE] = mixc(c('plant', 0), ink, 0.15);
  base[M.PIER] = mixc(c('stone', 1), c('wood', 2), 0.35);
  base[M.BRIDGE] = mixc(street, c('stone', 0), 0.6);
  base[M.TOWER] = c('stone', 0);
  // Three block materials with real contrast (stone, brick, slate), dark streets, light avenues.
  base[M.BLOCK] = mixc(roof, c('stone', 1), 0.3); base[M.BLOCK + 1] = mixc(c('brick', 0), roof, 0.2); base[M.BLOCK + 2] = mixc(c('steel', 0), roof, 0.25);
  base[M.LINE] = mixc(c('stone', 0), base[M.BLOCK], 0.35);
  base[M.HAIR] = mixc(base[M.BLOCK], ink, 0.4);
  const mat = new Uint8Array(NMAT * NVAR * 3);
  for (let m = 0; m < NMAT; m++) {
    const b = base[m];
    const v: RGB[] = night
      ? [mixc(b, dusk, 0.72), mixc(b, dusk, 0.72), mixc(b, dusk, 0.6), mixc(b, dusk, 0.82)]
      : [b, mixc(b, shadow, 0.34), mixc(b, sun, 0.26), mixc(b, ink, 0.24)];
    if (m === M.INK) v.fill(ink);
    v.forEach((x, k) => mat.set(x, (m * NVAR + k) * 3));
  }
  const win = c('win'), road = mixc(street, dusk, 0.66), dark = mixc(water, dusk, 0.72);
  const lights: RGB[] = [ink, win, mixc(win, cream, 0.3), mixc(dark, win, 0.32), mixc(road, win, 0.5), mixc(win, road, 0.12)];
  const light = new Uint8Array(NLIGHT * 3);
  lights.forEach((x, k) => light.set(x, k * 3));
  return { mat, light, night };
}

// ------------------------------------------------------------------ rasterisation

interface Buffers { w: number; h: number; mat: Uint8Array; v: Uint8Array; hgt: Float32Array; lit: Uint8Array; zone: Uint8Array }

/** Shadow step (pixels per step, one axis at 1) and metres of shadow per metre of height, by sun; none at night. */
function sunOf(T: any): Sun {
  if (T.night === true) return null;
  if (T.sun === 'R') return { dx: -1, dy: -0.5, len: 0.3 };
  if (T.sun === 'B') return { dx: 1, dy: 0.5, len: 0.5 };
  return { dx: 1, dy: -0.5, len: 0.26 };
}

const wet = (m: number): boolean => m === M.WATER || m === M.SHALLOW || m === M.DEEP;

/** Paints the island. `T` is the ambience (an office palette of directions.ts, or its night). */
export function paintCity(f: CityFrame, T: any): Painted {
  const { w, h } = f, n = w * h;
  const b: Buffers = { w, h, mat: new Uint8Array(n).fill(M.WATER), v: new Uint8Array(n), hgt: new Float32Array(n), lit: new Uint8Array(n), zone: new Uint8Array(n) };
  const px = (p: Pt): Pt => ({ x: (p.x - f.cx) / f.mpp + w / 2, y: (p.y - f.cy) / f.mpp + h / 2 });
  const map = (x: number, y: number): Pt => ({ x: f.cx + (x + 0.5 - w / 2) * f.mpp, y: f.cy + (y + 0.5 - h / 2) * f.mpp });
  const fill = (pts: readonly Pt[], fn: (i: number, x: number, y: number) => void): void => scanPolygon(pts.map(px), w, h, (y, x0, x1) => { for (let x = x0; x < x1; x++) fn(y * w + x, x, y); });
  const sun = sunOf(T), mpp = f.mpp;

  // Land, then Manhattan with the street system of each pixel; the water deepens away from the shores.
  for (const land of [G.NEW_JERSEY, G.BROOKLYN_QUEENS, G.BRONX, ...G.ISLANDS]) fill(land, (i) => { b.mat[i] = M.OTHER; });
  fill(G.MANHATTAN, (i, x, y) => { b.mat[i] = M.LAND; b.zone[i] = 1 + zoneOf(map(x, y)); });
  const dist = chamfer(b, (m) => !wet(m));
  for (let i = 0; i < n; i++) if (b.mat[i] === M.WATER) {
    const d = (dist[i] * mpp) / 3, x = i % w, y = (i / w) | 0;
    if (d < Math.max(mpp * 1.2, 6)) b.mat[i] = M.SHALLOW;
    else if (Math.min(1, (d - 140) / 300) > bayer(x, y)) b.mat[i] = M.DEEP;
  }
  otherFabric(b, mpp);

  // Streets: a sidewalk band, then the roadway over it; one-pixel lines when a street is thinner than a pixel (the grid's streets
  // only where their pitch leaves room for the blocks between them).
  const onStreet = (i: number, sys: number): boolean => b.zone[i] !== 0 && (sys === SYS.ANY || b.zone[i] === sys + 1);
  const sideW = 2.6, rise = (G.STREET_PITCH * Math.sqrt(5)) / 2 / mpp;
  for (const pass of [0, 1]) for (const s of cityStreets()) {
    if (s.w / mpp < 1.6) {
      if (pass === 0 || (s.kind === 'street' && s.sys === SYS.GRID && rise < 3 && s.w < 25)) continue;
      const lineMat = s.kind === 'street' ? M.HAIR : M.LINE;
      line(px(s.a), px(s.b), w, h, (i) => { if (onStreet(i, s.sys)) b.mat[i] = lineMat; });
      continue;
    }
    const ww = pass === 0 ? s.w : s.w - 2 * sideW;
    if (ww / mpp < 1) continue;
    fill(band(s.a, s.b, ww), (i) => { if (onStreet(i, s.sys)) b.mat[i] = pass === 0 ? M.SIDEWALK : s.kind === 'street' ? M.ROAD : M.AVENUE; });
  }
  // Parks, their lakes and trees; piers; quays.
  for (const p of G.PARKS) fill(p, (i) => { if (b.zone[i] !== 0) b.mat[i] = M.PARK; });
  for (const p of G.PARK_WATER) fill(p, (i) => { b.mat[i] = M.WATER; });
  parkTexture(b, map);
  for (const p of G.PIERS) {
    const d = G.bearing(p.bearing), end = { x: p.at.x + d.x * p.len, y: p.at.y + d.y * p.len };
    fill(band({ x: p.at.x - d.x * 10, y: p.at.y - d.y * 10 }, end, Math.max(p.w, mpp * 1.2)), (i) => { if (wet(b.mat[i])) { b.mat[i] = M.PIER; b.hgt[i] = 2; } });
  }
  quays(b, mpp);
  // Bridges over everything; their decks cast a shadow on the water.
  const deck: number[] = [];
  for (const br of G.BRIDGES) {
    const dx = br.b.x - br.a.x, dy = br.b.y - br.a.y;
    fill(band(br.a, br.b, Math.max(br.w, mpp * 2)), (i) => { b.mat[i] = M.BRIDGE; b.v[i] = V.LIT; b.hgt[i] = 40; deck.push(i); });
    for (let k = 1; k <= br.towers; k++) {
      const t = k / (br.towers + 1), c = { x: br.a.x + dx * t, y: br.a.y + dy * t }, half = Math.max(0.012, (mpp * 1.2) / Math.hypot(dx, dy));
      fill(band({ x: c.x - dx * half, y: c.y - dy * half }, { x: c.x + dx * half, y: c.y + dy * half }, Math.max(br.w + 8, mpp * 3)), (i) => { b.mat[i] = M.TOWER; b.hgt[i] = 80; deck.push(i); });
    }
  }
  edgeOf(b, deck, M.BRIDGE);
  if (sun !== null) castShadow(b, deck, sun, mpp);
  islandBlocks(b, map, sun, mpp);
  if (T.night === true) nightLights(b, dist, map, mpp);
  farFade(b, mpp);
  return colourize(b, cityPalette(T));
}

/** A one-pixel line, as a clean staircase. */
function line(a: Pt, c: Pt, w: number, h: number, put: (i: number) => void): void {
  const dx = c.x - a.x, dy = c.y - a.y, n = Math.ceil(Math.max(Math.abs(dx), Math.abs(dy)));
  for (let k = 0; k <= n; k++) {
    const x = Math.floor(a.x + (dx * k) / Math.max(1, n)), y = Math.floor(a.y + (dy * k) / Math.max(1, n));
    if (x >= 0 && y >= 0 && x < w && y < h) put(y * w + x);
  }
}

/** Chamfer distance (3-4: a third of a pixel per unit) from every pixel to the nearest pixel whose material passes `source`. */
function chamfer(b: Buffers, source: (m: number) => boolean): Uint16Array {
  const { w, h } = b, d = new Uint16Array(w * h);
  for (let i = 0; i < w * h; i++) d[i] = source(b.mat[i]) ? 0 : 60000;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x; let v = d[i]; if (v === 0) continue;
    if (x > 0) v = Math.min(v, d[i - 1] + 3);
    if (y > 0) { v = Math.min(v, d[i - w] + 3); if (x > 0) v = Math.min(v, d[i - w - 1] + 4); if (x < w - 1) v = Math.min(v, d[i - w + 1] + 4); }
    d[i] = v;
  }
  for (let y = h - 1; y >= 0; y--) for (let x = w - 1; x >= 0; x--) {
    const i = y * w + x; let v = d[i]; if (v === 0) continue;
    if (x < w - 1) v = Math.min(v, d[i + 1] + 3);
    if (y < h - 1) { v = Math.min(v, d[i + w] + 3); if (x < w - 1) v = Math.min(v, d[i + w + 1] + 4); if (x > 0) v = Math.min(v, d[i + w - 1] + 4); }
    d[i] = v;
  }
  return d;
}

/** The facing shores: small blocks near the water, fading to plain ground inland. */
function otherFabric(b: Buffers, mpp: number): void {
  const { w, h } = b, d = chamfer(b, (m) => m !== M.OTHER);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x;
    if (b.mat[i] !== M.OTHER) continue;
    const keep = 1 - Math.min(1, ((d[i] / 3) * mpp) / 1400);
    if (keep <= bayer(x, y)) continue;
    if (x % 6 === 0 || y % 5 === 0) b.mat[i] = M.OTHER_STREET;
    else if (hash2((x / 6) | 0, (y / 5) | 0, 3) < 0.45) b.mat[i] = M.OTHER_ROOF;
  }
}

/** Grass and tree crowns: dithered clumps. */
function parkTexture(b: Buffers, map: (x: number, y: number) => Pt): void {
  const { w, h } = b;
  for (let i = 0; i < w * h; i++) if (b.mat[i] === M.PARK) { const x = i % w, y = (i / w) | 0, p = map(x, y); if (hash2(Math.floor(p.x / 90), Math.floor(p.y / 90), 9) < 0.6 && bayer(x, y) < 0.55) b.mat[i] = M.TREE; }
}

/** Land pixels touching the water become a quay (one pixel, or about four metres closer in). */
function quays(b: Buffers, mpp: number): void {
  const { w, h } = b, rad = Math.max(1, Math.round(4 / mpp)), out: number[] = [];
  for (let y = rad; y < h - rad; y++) for (let x = rad; x < w - rad; x++) {
    const i = y * w + x;
    if (b.zone[i] === 0 || wet(b.mat[i]) || b.mat[i] === M.PIER) continue;
    let touch = false;
    for (let k = 1; k <= rad && !touch; k++) touch = wet(b.mat[i - k]) || wet(b.mat[i + k]) || wet(b.mat[i - k * w]) || wet(b.mat[i + k * w]);
    if (touch) out.push(i);
  }
  for (const i of out) b.mat[i] = M.QUAY;
}

/** Edge pixels of a set (a deck) take the dark variant. */
function edgeOf(b: Buffers, pixels: readonly number[], mat: number): void {
  const { w } = b;
  for (const i of pixels) if (b.mat[i] === mat && (b.mat[i - w] !== mat && b.mat[i - w] !== M.TOWER || b.mat[i + w] !== mat && b.mat[i + w] !== M.TOWER)) b.v[i] = V.DARK;
}

/** Shadow of a set of pixels at their height: each pixel is swept down the sun until the shadow meets the ground or a higher surface. */
function castShadow(b: Buffers, pixels: readonly number[], sun: { dx: number; dy: number; len: number }, mpp: number): void {
  const { w, h } = b, stepM = Math.hypot(sun.dx, sun.dy) * mpp;
  for (const i of pixels) {
    const x0 = i % w, y0 = (i / w) | 0, hz = b.hgt[i];
    const steps = Math.ceil((hz * sun.len) / stepM);
    for (let k = 1; k <= steps; k++) {
      const x = x0 + Math.round(k * sun.dx), y = y0 + Math.round(k * sun.dy);
      if (x < 0 || y < 0 || x >= w || y >= h) break;
      const j = y * w + x, sh = hz - (k * stepM) / sun.len;
      if (b.hgt[j] < sh - 0.01) b.v[j] = V.SHADE;
    }
  }
}

/** Each block of the grid gets a tone and, by its district, towers that catch the light. */
function islandBlocks(b: Buffers, map: (x: number, y: number) => Pt, sun: Sun, mpp: number): void {
  const { w, h } = b, tops: number[] = [];
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x;
    if (b.mat[i] !== M.LAND) continue;
    const p = map(x, y), g = G.gridOf(p);
    const mid = Math.exp(-(((g.n - 47) / 13) ** 2) - ((g.u + 250) / 900) ** 2), fidi = Math.exp(-(((p.x + 60) / 650) ** 2) - ((p.y + 150) / 650) ** 2);
    const t = Math.max(mid, fidi * 1.1, 0.1 + 0.08 * Math.exp(-(((g.n - 85) / 30) ** 2)));
    const r = hash2(Math.floor(g.u / 270), Math.floor(g.n / 3), 41);
    b.mat[i] = M.BLOCK + (r < 0.5 ? 0 : r < 0.82 ? 1 : 2);
    b.hgt[i] = 14;
    if (hash2(x, y, 42) < t * 0.42) { b.v[i] = V.HI; b.hgt[i] = 40 + t * 170; if (hash2(x, y, 43) < 0.8) b.lit[i] = L.WINDOW; tops.push(i); }
    else if (hash2(x, y, 44) < 0.04 + t * 0.14) b.lit[i] = L.WINDOW;
  }
  if (sun !== null) castShadow(b, tops, sun, mpp);
}

/** Night: lit streets, necklaces on the bridges, reflections along the lit shores. */
function nightLights(b: Buffers, dist: Uint16Array, map: (x: number, y: number) => Pt, mpp: number): void {
  const { w, h } = b, reach = 240;
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const i = y * w + x, m = b.mat[i];
    if (m === M.ROAD || m === M.AVENUE || m === M.HAIR || m === M.LINE) b.lit[i] = m === M.AVENUE || m === M.LINE ? L.AVENUE : L.STREET;
    else if (m === M.OTHER_STREET && hash2(x, y, 72) < 0.14) b.lit[i] = L.STREET;
    else if (m === M.BRIDGE && b.v[i] === V.DARK && (x + y) % 3 === 0) b.lit[i] = L.BRIDGE;
    else if (wet(m) && dist[i] > 0) {
      // Broken streaks of reflected light near the shores, thinning out with the distance.
      const d = (dist[i] / 3) * mpp, p = map(x, y);
      if (d < reach && hash2(x >> 1, y, 71) < 0.2 * (1 - d / reach) && hash2(Math.floor(p.x / 60), y, 73) < 0.6) b.lit[i] = L.REFLECT;
    }
  }
}

/** The picture fades into the stage away from Manhattan: the island is the subject, the far shores dissolve. */
function farFade(b: Buffers, mpp: number): void {
  const { w, h } = b, d = chamfer(b, (m) => m !== M.WATER && m !== M.DEEP && m !== M.SHALLOW && m !== M.OTHER && m !== M.OTHER_ROOF && m !== M.OTHER_STREET && m !== M.PIER && m !== M.BRIDGE && m !== M.TOWER);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x, metres = (d[i] / 3) * mpp, t = Math.min(1, Math.max(0, (metres - 2600) / 2600));
    if (t > bayer(x, y)) { b.mat[i] = M.INK; b.lit[i] = 0; }
  }
}

/** Colours the buffers; the outer border dissolves into the ink of the stage, so the picture has no hard edge. */
function colourize(b: Buffers, pal: { mat: Uint8Array; light: Uint8Array; night: boolean }): Painted {
  const { w, h } = b, data = new Uint8ClampedArray(w * h * 4), border = 14;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x, o = i * 4, e = Math.min(x, y, w - 1 - x, h - 1 - y);
    let k: number, src: Uint8Array;
    if (e < border && e / border < bayer(x, y)) { src = pal.mat; k = M.INK * NVAR * 3; }
    else if (pal.night && b.lit[i] !== 0) { src = pal.light; k = b.lit[i] * 3; }
    else { src = pal.mat; k = (b.mat[i] * NVAR + b.v[i]) * 3; }
    data[o] = src[k]; data[o + 1] = src[k + 1]; data[o + 2] = src[k + 2]; data[o + 3] = 255;
  }
  return { w, h, data };
}
