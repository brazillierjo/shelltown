// eslint-disable-next-line @typescript-eslint/ban-ts-comment -- the engine imported from the design mockup is untyped on purpose
// @ts-nocheck
// "NYC Tower" pixel art engine, imported from the Claude Design mockup (nyc-pixel.js, removed from the repository) and generalised:
// variable floor geometry (setGeom), exported primitives, added gestures (error, celebration, uncertainty).
// Everything is drawn by code.
// Projection: 1 u = 16 px in width, 12 px in depth (16·sin47°), 11 px in height (16·cos47°).
import { RAMPS, mixHex } from './palette.ts';
export const U = 16, D = 12, H = 11, FY = 92;
/** The bay window's glass, top to bottom (its head above, its sill below). */
export const GLASS_Y0 = 6, GLASS_Y1 = 80;
let FW = 480, FH = 272;
export let WX0 = 8, WX1 = 472, OX = 0;
/** Size of the plan in internal pixels, and the abscissa of the world's x = 0. */
export function setGeom(fw, fh, ox) { FW = fw; FH = fh; WX0 = 8; WX1 = fw - 8; OX = ox; }
/** Runs `fn` with another plan's geometry, then restores the current one (a preview drawn while the world is shown). */
export function withGeom(fw, fh, ox, fn) { const saved = [FW, FH, WX0, WX1, OX]; setGeom(fw, fh, ox); try { return fn(); } finally { [FW, FH, WX0, WX1, OX] = saved; } }
const nbays = () => Math.max(1, Math.round((WX1 - WX0) / 58));
/** The bay window's mullions, left to right (x of each one's centre). */
const mullions = () => { const NB = nbays(), BW = (WX1 - WX0) / NB; return Array.from({ length: NB + 1 }, (_, k) => Math.round(WX0 + k * BW)); };
/** Snow on the city (Seasonal events, `T.snow`): a white line on each roof and ledge, drifts at the foot of the panes. */
function snowLine(c, T, x, y, w, layer) {
  if (!T.snow || w <= 0) return;
  const col = T.night ? mix(RAMPS.stone[4], T.near[1], layer === 'far' ? .55 : .35) : layer === 'far' ? mix(RAMPS.stone[4], T.haze, .4) : RAMPS.stone[5];
  R(c, x, y, w, 1, col);
  if (layer === 'near') for (let i = 0; i < w; i++) if (hash(x + i, y, 57) < .45) P(c, x + i, y + 1, col);
}
const BAY = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
const bay = (x, y) => (BAY[y & 3][x & 3] + 0.5) / 16;
const RGB = {}, MIX = {};
const rgb = h => RGB[h] || (RGB[h] = [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)]);
function mix(a: string, b: string, t: number): string { const k = a + b + t; return MIX[k] || (MIX[k] = mixHex(a, b, t)); }
function rng(seed) { let s = (seed * 2654435761 + 1) >>> 0; return () => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s / 4294967296; }; }
function hash(x, y, s) { let h = Math.imul(x | 0, 374761393) ^ Math.imul(y | 0, 668265263) ^ Math.imul((s | 0) + 1, 1442695041); h = Math.imul(h ^ (h >>> 13), 1274126177); return ((h ^ (h >>> 16)) >>> 0) / 4294967296; }
function R(c, x, y, w, h, col) { const x0 = Math.round(x), y0 = Math.round(y), x1 = Math.round(x + w), y1 = Math.round(y + h); if (x1 <= x0 || y1 <= y0) return; c.fillStyle = col; c.fillRect(x0, y0, x1 - x0, y1 - y0); }
function P(c, x, y, col) { c.fillStyle = col; c.fillRect(Math.round(x), Math.round(y), 1, 1); }
function pix(c, x0, y0, w, h, fn) {
  const xa = Math.max(0, Math.floor(x0)), ya = Math.max(0, Math.floor(y0));
  const xb = Math.min(c.canvas.width, Math.ceil(x0 + w)), yb = Math.min(c.canvas.height, Math.ceil(y0 + h));
  const ww = xb - xa, hh = yb - ya; if (ww <= 0 || hh <= 0) return;
  const im = c.getImageData(xa, ya, ww, hh), d = im.data;
  for (let y = 0; y < hh; y++) for (let x = 0; x < ww; x++) {
    const col = fn(xa + x, ya + y); if (!col) continue;
    const v = rgb(col), i = (y * ww + x) * 4; d[i] = v[0]; d[i + 1] = v[1]; d[i + 2] = v[2]; d[i + 3] = 255;
  }
  c.putImageData(im, xa, ya);
}
const sx = u => Math.round(OX + u * U), sy = u => Math.round(FY + u * D);

/* ---------- Sky & city ---------- */
function sky(c, x0, y0, w, h, st) {
  const n = st.length - 1;
  pix(c, x0, y0, w, h, (x, y) => { const t = (y - y0) / Math.max(1, h - 1) * n, i = Math.min(n - 1, Math.floor(t)), f = t - i, g = f < .35 ? 0 : f > .65 ? 1 : (f - .35) / .3; return g > bay(x, y) ? st[i + 1] : st[i]; });
}
function sunDisk(c, cx, cy, T, clip) {
  pix(c, cx - 24, cy - 24, 49, 49, (x, y) => {
    if (x < clip[0] || x >= clip[2] || y < clip[1] || y >= clip[3]) return null;
    const d = Math.hypot(x - cx, y - cy);
    if (d < 6) return T.sunDisk; if (d < 7.5) return bay(x, y) < .5 ? T.sunDisk : T.sunGlow;
    if (d < 12) return T.sunGlow; if (d < 20) return bay(x, y) < (20 - d) / 8 * .55 ? T.sunGlow : null; return null;
  });
}
function clouds(c, clip, T, seed, n, band) {
  const r = rng(seed), [x0, y0, x1, y1] = clip;
  for (let k = 0; k < n; k++) {
    const cx = x0 + r() * (x1 - x0), cy = y0 + 5 + r() * band, cw = 16 + r() * 44, ch = 2 + r() * 4;
    const pf = []; let px = -cw / 2;
    while (px < cw / 2) { const rr = 2 + r() * ch + (Math.abs(px) < cw / 4 ? ch * .7 : 0); pf.push([cx + px, cy - rr * .4, rr]); px += rr * .9 + 1; }
    const ins = (x, y) => { if (y > cy + 1) return false; for (const p of pf) { const dx = x - p[0], dy = (y - p[1]) * 1.6; if (dx * dx + dy * dy <= p[2] * p[2]) return true; } return false; };
    const bx0 = Math.max(cx - cw / 2 - ch * 2 - 3, x0), bx1 = Math.min(cx + cw / 2 + ch * 2 + 3, x1), by0 = Math.max(cy - ch * 3 - 6, y0), by1 = Math.min(cy + 3, y1);
    const sd = T.sun === 'R' ? -1 : 1;
    pix(c, bx0, by0, bx1 - bx0, by1 - by0, (x, y) => {
      if (!ins(x, y)) return null;
      if (T.sun === 'B') { if (!ins(x, y + 1) || !ins(x - 2, y)) return T.cloud[2]; return T.cloud[1]; }
      if (!ins(x, y - 1)) return T.cloud[2];
      if (!ins(x, y + 2) || !ins(x + sd * 3, y)) return T.cloud[1];
      return T.cloud[0];
    });
  }
}
function litSide(c, T, x, y, w, h, cols) {
  if (T.sun === 'L') R(c, x, y, Math.max(1, Math.round(w * .3)), h, cols[2]);
  else if (T.sun === 'R') { const s = Math.max(1, Math.round(w * .3)); R(c, x + w - s, y, s, h, cols[2]); }
  else { R(c, x, y, 1, h, cols[2]); R(c, x, y, w, 1, cols[2]); }
}
const cityShade = (T, col) => T.night ? mix(col, T.near[1], .78) : col;
/** Each facade keeps its material through the four lights; distance adds haze, night adds cool shade. */
function facade(T, layer, material) {
  const cols = T.city.facades[material];
  const haze = layer === 'far' ? .6 : layer === 'mid' ? .18 : 0;
  return cols.map((col, i) => {
    if (T.night) return mix(col, T.near[1], i === 2 ? .7 : .82);
    const lit = T.sun === 'B' ? mix(col, T.shadow, i === 2 ? .15 : .4) : col;
    return mix(i === 2 ? mix(lit, T.sunTint, .16) : lit, T.haze, haze);
  });
}
function wins(c, T, layer, x, y, w, h, r, cols, glazed = false) {
  const near = layer === 'near', st = near ? 4 : 3, ww = near ? 2 : 1;
  const dark = glazed ? mix(cols[1], cols[2], .35) : cols[1], lp = T.night ? .55 : T.sun === 'B' ? .3 : .05;
  for (let yy = y + 2; yy < y + h - 1; yy += st) for (let xx = x + 1 + (near ? 1 : 0); xx + ww <= x + w - 1; xx += st) R(c, xx, yy, ww, ww, r() < lp ? T.win : dark);
}
function bldg(c, T, layer, x, top, bot, w, kind, r) {
  const material = kind === 3 ? 2 : kind === 4 ? 3 : Math.floor(hash(x, top, 71) * T.city.facades.length);
  const cols = facade(T, layer, material), body = cols[0];
  const blocks = [[x, top, w]]; let tx = x, tw = w, ty = top;
  if (kind >= 1 && w > 8) { const nw = Math.max(4, Math.round(tw * .62)); tx += Math.round((tw - nw) / 2); tw = nw; ty -= 3 + Math.round(r() * 6); blocks.push([tx, ty, tw]); }
  if (kind >= 2 && tw > 5) { const nw = Math.max(3, Math.round(tw * .6)); tx += Math.round((tw - nw) / 2); tw = nw; ty -= 3 + Math.round(r() * 4); blocks.push([tx, ty, tw]); }
  blocks.forEach(([bx, by, bw], i) => {
    const bb = i === 0 ? bot : blocks[i - 1][1];
    R(c, bx, by, bw, bb - by, body); litSide(c, T, bx, by, bw, bb - by, cols);
    if (layer !== 'far') wins(c, T, layer, bx, by, bw, bb - by, r, cols, material >= 4);
    else if (bw > 6) for (let wx = bx + 2; wx < bx + bw - 1; wx += 3) R(c, wx, by + 2, 1, bb - by - 2, mix(body, T.haze, .45));
    snowLine(c, T, bx, by, bw, layer);
  });
  if (kind === 2) R(c, tx + Math.floor(tw / 2), ty - 7 - Math.round(r() * 6), 1, 13, layer === 'far' ? T.far[1] : T.steel[2]);
  if (kind === 3) { let cw = tw, cx = tx, cy = ty; const cc = cityShade(T, mix(T.brass[0], T.haze, layer === 'far' ? .6 : .3)); while (cw > 2) { cw -= 2; cx += 1; cy -= 2; R(c, cx, cy, cw, 2, cw % 4 ? cc : body); } }
  if (kind === 4) { let cw = tw, cx = tx, cy = ty; const cc = cityShade(T, mix(T.city.copper, T.haze, layer === 'far' ? .55 : .25)); while (cw > 1) { cw -= 2; cx += 1; cy -= 1; R(c, cx, cy, cw, 1, cc); } }
}
function waterTower(c, T, x, y) {
  [0, 2, 5].forEach(i => R(c, x + i, y - 3, 1, 3, T.steel[1]));
  R(c, x, y - 9, 6, 6, cityShade(T, T.city.wood[2])); R(c, x, y - 9, 1, 6, cityShade(T, T.city.wood[1])); R(c, x, y - 7, 6, 1, cityShade(T, T.city.wood[3])); R(c, x, y - 5, 6, 1, cityShade(T, T.city.wood[3]));
  R(c, x + 1, y - 10, 4, 1, cityShade(T, T.city.roof)); R(c, x + 2, y - 11, 2, 1, cityShade(T, T.city.roof));
  snowLine(c, T, x + 2, y - 11, 2, 'mid'); snowLine(c, T, x + 1, y - 10, 1, 'mid'); snowLine(c, T, x + 4, y - 10, 1, 'mid');
}
function nearBlock(c, T, x, top, bot, w, r) {
  const cols = facade(T, 'near', Math.floor(hash(x, top, 83) * 4)), body = cols[0];
  R(c, x, top, w, bot - top, body); litSide(c, T, x, top, w, bot - top, cols);
  R(c, x, top, w, 2, cityShade(T, T.city.roof)); R(c, x, top + 2, w, 1, cols[1]); snowLine(c, T, x, top, w, 'near');
  wins(c, T, 'near', x, top + 3, w, bot - top - 3, r, cols);
  if (r() < .55 && w > 12) waterTower(c, T, x + 3 + Math.floor(r() * (w - 10)), top + 1);
  if (r() < .3) R(c, x + w - 6, top - 3, 3, 3, T.near[1]);
}
function heroNear(c, T, x, top) {
  const w = 46, bot = 80, cols = facade(T, 'near', 2), body = cols[0];
  [[x, top + 14, w, bot - top - 14], [x + 6, top + 6, w - 12, 8], [x + 12, top, w - 24, 6]].forEach(b => { R(c, ...b, body); litSide(c, T, ...b, cols); snowLine(c, T, b[0], b[1], b[2], 'near'); });
  for (let i = 0; i < 6; i++) R(c, x + 12 + i * 2, top - 1 - i, w - 24 - i * 4, 1, cityShade(T, T.city.copper));
  for (let yy = top + 17; yy < bot; yy += 4) for (let xx = x + 2; xx < x + w - 2; xx += 4) R(c, xx, yy, 2, 2, hash(xx, yy, 3) < (T.night ? .6 : T.sun === 'B' ? .35 : .07) ? T.win : cols[1]);
  for (let yy = top + 8; yy < top + 14; yy += 3) for (let xx = x + 8; xx < x + w - 8; xx += 4) R(c, xx, yy, 2, 2, T.near[1]);
  R(c, x, top + 14, w, 1, T.brass[0]); R(c, x + 6, top + 6, w - 12, 1, T.brass[0]); R(c, x + 22, top - 14, 1, 8, T.steel[2]);
}
function avenue(c, T, vx, vy, bx0, bx1, by, r) {
  for (let y = vy; y < by; y++) {
    const t = (y - vy) / (by - vy), xl = vx + (bx0 - vx) * t, xr = vx + (bx1 - vx) * t, fw = Math.max(1, t * 9);
    R(c, xl - fw, y, fw, 1, T.sun === 'L' ? T.near[1] : T.near[2]); R(c, xr, y, fw, 1, T.sun === 'L' ? T.near[2] : T.near[1]);
    R(c, xl, y, xr - xl, 1, cityShade(T, T.city.street));
    if (y % 3 === 0) for (let k = 2; k < fw - 1; k += 3) { P(c, xl - fw + k, y, hash(k, y, 1) < .25 ? T.win : T.near[1]); P(c, xr + k, y, hash(k, y, 2) < .25 ? T.win : T.mid[1]); }
  }
  for (let i = 0; i < 12; i++) { const t = .2 + r() * .8, y = Math.round(vy + (by - vy) * t), xl = vx + (bx0 - vx) * t, xr = vx + (bx1 - vx) * t; R(c, xl + (xr - xl) * (.15 + r() * .7), y, Math.max(1, t * 3), 1, r() < .55 ? T.taxi : T.mid[2]); }
}
/** The bay window: `part` 'view' (sky and city) or 'frame' (head, transom, mullions, sill, radiators), both by default. `snow`:
 *  the city under snow (Seasonal events). */
function drawBaie(c, T, o = {}) {
  if (o.part !== 'frame') baieView(c, T, o.snow === true);
  if (o.part !== 'view') baieFrame(c, T);
}
function baieView(c, T0, snow) {
  const y0 = GLASS_Y0, y1 = GLASS_Y1, clip = [WX0, y0, WX1, y1], T = snow ? { ...T0, snow: true } : T0;
  sky(c, WX0, y0, WX1 - WX0, 58, T.sky); R(c, WX0, 64, WX1 - WX0, 16, T.sky[3]);
  if (T.sunDisk) sunDisk(c, 70, 50, T, clip);
  clouds(c, clip, T, T.seed || 7, 7, 22);
  c.save(); c.beginPath(); c.rect(WX0, y0, WX1 - WX0, y1 - y0); c.clip();
  let r = rng(11);
  for (let x = WX0 - 6; x < WX1;) { const w = 5 + Math.floor(r() * 12), top = 30 + Math.floor(r() * 22), q = r(), k = q < .15 ? 2 : q < .25 ? 3 : q < .4 ? 1 : 0; bldg(c, T, 'far', x, top, 62, w, k, r); x += w - 1 + (r() < .2 ? 3 : 0); }
  r = rng(23);
  for (let x = WX0 - 8; x < WX1;) { const w = 8 + Math.floor(r() * 16), top = 42 + Math.floor(r() * 18), q = r(), k = q < .12 ? 3 : q < .22 ? 4 : q < .45 ? 1 : 0; bldg(c, T, 'mid', x, top, 72, w, k, r); x += w + (r() < .3 ? 2 : 0); }
  const NB = nbays(), BW = (WX1 - WX0) / NB, MID = Math.round((WX0 + WX1) / 2);
  heroNear(c, T, T.sun === 'R' ? WX0 + 56 : WX1 - 116, 16);
  r = rng(41);
  for (let x = WX0 - 10; x < WX1;) { const w = 14 + Math.floor(r() * 22), top = 61 + Math.floor(r() * 11); nearBlock(c, T, x, top, 80, w, r); x += w + (r() < .25 ? 3 : 0); }
  avenue(c, T, MID - 2, 57, MID - 44, MID + 44, 80, rng(5));
  if (snow) drifts(c, T);
  c.globalAlpha = .14;
  for (let k = 0; k < NB; k++) { const px = Math.round(WX0 + k * BW + 12); for (let y = y0; y < y1; y++) { const o = (y1 - y) * .45; R(c, px + o, y, 3, 1, T.glass[1]); R(c, px + 9 + o, y, 1, 1, T.glass[1]); } }
  c.globalAlpha = 1; c.restore();
}
/** Snow piled against the foot of each pane, deeper in its corners. */
function drifts(c, T) {
  const top = T.night ? mix(RAMPS.stone[5], T.near[1], .3) : RAMPS.stone[5], body = T.night ? mix(RAMPS.stone[4], T.near[1], .45) : mix(RAMPS.stone[4], RAMPS.steel[5], .25);
  const m = mullions();
  for (let k = 0; k + 1 < m.length; k++) for (let x = m[k] + 2; x < m[k + 1] - 2; x++) {
    const d = Math.min(x - m[k] - 2, m[k + 1] - 3 - x), h = Math.min(5, Math.round(1.5 + Math.max(0, 5 - d) * .6 + hash(x, 0, 58) * 1.2));
    R(c, x, GLASS_Y1 - h, 1, h, body); P(c, x, GLASS_Y1 - h, top);
  }
}
function baieFrame(c, T) {
  const NB = nbays(), BW = (WX1 - WX0) / NB;
  pix(c, 0, 0, FW, 6, (x, y) => y === 5 ? T.brass[1] : y === 0 ? T.steel[1] : (((x + y) % 6 === 0) || ((x - y + 60) % 6 === 0)) ? T.brass[0] : T.steel[0]);
  R(c, WX0, 24, WX1 - WX0, 2, T.steel[0]); R(c, WX0, 24, WX1 - WX0, 1, T.steel[2]); R(c, WX0, 26, WX1 - WX0, 1, T.steel[1]);
  for (let k = 0; k <= NB; k++) {
    const mx = Math.round(WX0 + k * BW);
    R(c, mx - 2, 6, 4, 74, T.steel[0]); R(c, T.sun === 'R' ? mx + 1 : mx - 2, 6, 1, 74, T.steel[2]); R(c, T.sun === 'R' ? mx - 2 : mx + 1, 6, 1, 74, T.steel[1]);
    R(c, mx - 3, 6, 6, 2, T.brass[0]); P(c, mx - 3, 6, T.brass[2]); R(c, mx - 1, 8, 2, 1, T.brass[1]); R(c, mx - 3, 23, 6, 1, T.brass[0]);
    if (k < NB) { const hx = Math.round(WX0 + k * BW + BW / 2); R(c, hx, 26, 1, 54, T.steel[1]); P(c, hx, 26, T.brass[0]); }
  }
  R(c, WX0, 80, WX1 - WX0, 3, T.stone[0]); R(c, WX0, 80, WX1 - WX0, 1, T.stone[2]); R(c, WX0, 82, WX1 - WX0, 1, T.stone[1]);
  R(c, WX0, 83, WX1 - WX0, 9, T.wains[0]); R(c, WX0, 83, WX1 - WX0, 1, T.wains[1]);
  for (let k = 0; k < NB; k++) { const gx = Math.round(WX0 + k * BW + 9), gw = Math.round(BW - 18); R(c, gx, 85, gw, 5, T.wains[1]); for (let i = 1; i < gw; i += 2) R(c, gx + i, 86, 1, 3, T.steel[2]); R(c, gx, 85, gw, 1, T.steel[0]); }
  R(c, WX0, 91, WX1 - WX0, 1, T.steel[1]);
}

/* ---------- Floors ---------- */
function mat(T, key, x, y, lit, zone): string {
  const m = T.floor[key], C = lit ? m.l : m.c, fy = y - FY;
  switch (m.type) {
    // Circulation and floor of the whole plan (#48): wide oak boards (9 px), a seam only every 9 px and barely darker, an end joint every 96 px
    // at most, two tones drawn per board. No grid.
    case 'boards': { const row = Math.floor(fy / 9), off = (row * 37) % 96; if (fy % 9 === 8 && hash(Math.floor((x + off) / 96), row, 3) < .85) return C[2]; if ((x + off) % 96 === 0 && fy % 9 !== 8) return C[2]; return hash(Math.floor((x + off) / 96), row, 4) < .5 ? C[0] : C[1]; }
    // Room rug: flat colour, a darker 1 px edge, a few threads of weave. Marks a zone without drawing tiles.
    case 'felt': { const [rx, ry, rw, rh] = zone; if (Math.min(x - rx, y - ry, rx + rw - 1 - x, ry + rh - 1 - y) < 1) return C[2]; return hash(x, y, 31) < .05 ? C[1] : C[0]; }
    case 'rug': {
      const [rx, ry, rw, rh] = zone, lx = x - rx, ly = y - ry, e = Math.min(lx, ly, rw - 1 - lx, rh - 1 - ly);
      if (e < 2) return C[1]; if (e === 3) return C[2];
      const cx = rw / 2, dx = (lx - cx) * .75, dy = ly - rh + 4, rr = Math.hypot(dx, dy), a = Math.atan2(-dy, dx);
      if (Math.abs(rr % 10 - 5) < .6 && rr < rh) return C[2];
      if (rr < rh - 4 && ((a * 16 / Math.PI) % 2 + 2) % 2 < .22) return C[2];
      return C[0];
    }
  }
}

/* ---------- Object primitives ---------- */
function box(c, T, ux, uy, w, d, h, top, front, o = {}) {
  const x = sx(ux), y0 = Math.round(FY + uy * D - h * H), td = Math.round(d * D), fh = Math.round(h * H), ww = Math.round(w * U);
  R(c, x, y0, ww, td, top); R(c, x, y0 + td, ww, fh, front);
  if (!o.flat) {
    R(c, x, y0 + td - 1, ww, 1, o.edge || mix(top, T.sunTint, .35));
    R(c, x, y0 + td + fh - 1, ww, 1, mix(front, T.shadow, .35));
    if (T.sun === 'L') { R(c, x, y0, 1, td + fh, mix(top, T.sunTint, .3)); R(c, x + ww - 1, y0 + td, 1, fh, mix(front, T.shadow, .3)); }
    else if (T.sun === 'R') { R(c, x + ww - 1, y0, 1, td + fh, mix(top, T.sunTint, .3)); R(c, x, y0 + td, 1, fh, mix(front, T.shadow, .3)); }
    else R(c, x, y0, ww, 1, mix(top, T.sunTint, .4));
  }
  return { x, y: y0, w: ww, td, fh };
}
function leafy(T, cx, by, kind, seed) {
  const r = rng(seed), px = [], put = (x, y, col) => px.push([Math.round(x), Math.round(y), col]);
  const sdir = T.sun === 'R' ? 1 : -1;
  if (kind === 'snake') {
    for (let i = 0; i < 6; i++) { const x = cx - 5 + i * 2, h = 10 + r() * 9; for (let y = 0; y < h; y++) { put(x, by - y, i % 2 ? T.plant[1] : T.plant[0]); if (y % 4 === 1) put(x, by - y, T.plant[2]); } put(x, by - h, T.plant[2]); }
    return px;
  }
  const n = kind === 'tall' ? 11 : 8, L0 = kind === 'tall' ? 9 : 6, base = kind === 'tall' ? by - 12 : by - 3;
  if (kind === 'tall') for (let y = 0; y < 12; y++) put(cx, by - y, T.plant[0]);
  for (let pass = 0; pass < 2; pass++) for (let i = 0; i < n; i++) {
    const a = -Math.PI / 2 + (r() - .5) * (kind === 'tall' ? 2.6 : 3.0), L = L0 + r() * 4, ox = cx + (r() - .5) * 4, oy = base - (kind === 'tall' ? r() * 10 : r() * 2);
    const dx = Math.cos(a), dy = Math.sin(a) * .85;
    for (let s = 0; s < L; s++) {
      const wdt = 2.2 * Math.sin(Math.PI * (s + .5) / L);
      for (let q = -wdt; q <= wdt; q += .7) {
        const x = ox + dx * s - dy * q, y = oy + dy * s + dx * q;
        const col = pass === 0 ? T.plant[0] : (q * sdir * dx > .4 ? T.plant[2] : T.plant[1]);
        put(x, y, col);
      }
    }
  }
  return px;
}
function plant(T, ux, uy, kind, seed) {
  const pts = leafy(T, sx(ux + .4), sy(uy + .3) - 7, kind, seed);
  return { key: uy + .6, fp: [ux, uy, .8, .6, kind === 'tall' ? 2.2 : 1.2], draw(c) {
    box(c, T, ux, uy, .8, .6, .55, T.pot[1], T.pot[0]); R(c, sx(ux) + 1, sy(uy) - 6, 11, 2, T.wood[3]);
    for (const p of pts) P(c, p[0], p[1], p[2]);
  } };
}
function mugPx(c, T, x, y) { R(c, x, y, 2, 2, T.cream); P(c, x + 2, y, T.stone[1]); P(c, x, y + 1, T.stone[1]); }
/** An empty mug left on a desk (#82, P5): cream, its dark inside seen from above, a handle, a contact shadow; no steam. */
function emptyMug(c, T, x, y) { R(c, x, y + 3, 4, 1, mix(T.wood[0], T.shadow, .45)); R(c, x, y, 3, 3, T.cream); R(c, x + 2, y + 1, 1, 2, T.stone[2]); R(c, x, y, 3, 1, mix(T.wood[3], T.ink, .35)); P(c, x + 3, y + 1, T.stone[2]); }

/* ---------- Characters ---------- */
/** A run's steps go at this many frames a second (#153); the walk's, and every gesture's, at 8. */
const RUN_FPS = 12;
const running = (a) => a.moving && a.run !== undefined && a.pose === 'stand';
const gaitFps = (a) => (running(a) ? RUN_FPS : 8);
/** The legs of a run (#153), `s` its phase of four. On even phases a stride: the leading leg reaches the floor, the other is kicked
 *  up behind; on odd ones both feet are off the floor, a knee coming forward. The far leg, a shade darker, leads every other stride.
 *  Facing the camera or away, the knees rise in turn. */
function runLegs(c, T, X, Y, by, s, face, pants) {
  if (face === 'E' || face === 'W') {
    const L = mirrored(c, X, face), far = mix(pants, T.shadow, .25);
    const lead = (col) => {
      if (s % 2 === 0) { L(0, by, 3, 2, col); L(2, by + 2, 3, 3, col); L(2, Y - 1, 3, 1, T.ink); }
      else { L(0, by, 4, 2, col); L(2, by + 2, 2, 2, col); L(2, by + 4, 3, 1, T.ink); }
    };
    const trail = (col) => {
      L(-3, by, 3, 2, col);
      if (s % 2 === 0) { L(-5, by + 2, 3, 2, col); L(-6, by + 2, 1, 2, T.ink); }
      else { L(-4, by + 2, 3, 2, col); L(-5, by + 4, 3, 1, T.ink); }
    };
    // The far leg first, behind the near one.
    if (s === 1 || s === 2) { lead(far); trail(pants); } else { trail(far); lead(pants); }
    return;
  }
  const up = s === 0 ? X - 3 : s === 2 ? X : null;
  for (const x of [X - 3, X]) { const h = x === up ? 3 : 5; R(c, x, by, 3, h, pants); R(c, x, by + h, 3, 1, T.ink); }
}
/** The near arm pumping in a run, seen from the side (#153): bent at the elbow, the fist raised ahead of the chest or the forearm
 *  swung down behind the back. */
function runArm(c, X, by, face, ahead, col, hand) {
  const L = mirrored(c, X, face);
  if (ahead) { L(0, by - 6, 2, 3, col); L(2, by - 5, 2, 2, col); L(4, by - 6, 1, 2, hand); }
  else { L(-2, by - 6, 2, 3, col); L(-4, by - 4, 2, 2, col); L(-5, by - 4, 1, 2, hand); }
}
/** Rectangles drawn for a character facing east, mirrored about its middle (X - 0.5) when it faces west; `x` is from X. */
const mirrored = (c, X, face) => (x, y, w, h, col) => R(c, face === 'W' ? X - x - w : X + x, y, w, h, col);
function agentDraw(c, T, a, t) {
  const GA = a.fade === undefined ? 1 : a.fade;  // faded when the toolbar puts other agents forward
  const run = running(a), f = Math.floor(t * gaitFps(a) + (a.ph || 0)), act = a.cur, Y = Math.round(FY + a.uy * D);
  let X = Math.round(OX + a.ux * U);
  const skin = T.skins[a.look[0]], hair = T.hairs[a.look[1]], style = a.look[2], shirt = T.shirts[a.look[3]], pants = T.pants[a.look[4]], acc = a.look[5];
  const skD = mix(skin, T.shadow, .3), shD = mix(shirt, T.shadow, .32), shL = mix(shirt, T.sunTint, .3), hL = mix(hair, T.sunTint, .3), hD = mix(hair, T.shadow, .3);
  const lit = T.sun === 'R' ? 1 : -1, face = a.face, side = face === 'E' || face === 'W';
  const seated = a.pose === 'sit' || a.pose === 'sofa', walking = a.moving;
  if (!a.noShadow) { c.globalAlpha = .32 * GA; R(c, X - 5, Y - 1, 10, 2, T.shadow); R(c, X - 4, Y + 1, 8, 1, T.shadow); c.globalAlpha = GA; }
  const bob = walking && f % 2 ? 1 : 0;
  const by = Y - (seated ? 5 : 6) - bob;
  if (!seated) {
    if (run) runLegs(c, T, X, Y, by, f % 4, face, pants);
    else if (walking) { const s = f % 4; const o = s === 1 ? 2 : s === 3 ? -2 : 0; R(c, X - 3 + (side ? o : 0), by, 3, 5 - (s === 1 ? 1 : 0), pants); R(c, X + (side ? -o : 0), by, 3, 5 - (s === 3 ? 1 : 0), pants); R(c, X - 3 + (side ? o : 0), Y - 1, 3, 1, T.ink); R(c, X + (side ? -o : 0), Y - 1, 3, 1, T.ink); }
    else { R(c, X - 3, by, 3, 5, pants); R(c, X, by, 3, 5, mix(pants, T.shadow, .2)); R(c, X - 3, Y - 1, 3, 1, T.ink); R(c, X, Y - 1, 3, 1, T.ink); }
  } else if (a.pose === 'sofa') { R(c, X - 4, by, 8, 3, pants); R(c, X - 4, by + 3, 3, 1, T.ink); R(c, X + 1, by + 3, 3, 1, T.ink); }
  // A run seen from the side leans into the way: the body a pixel ahead of its legs.
  if (run && side) X += face === 'E' ? 1 : -1;
  // torso
  const tw = side ? 6 : 8, tx = X - tw / 2;
  R(c, tx, by - 7, tw, 7, shirt); R(c, lit < 0 ? tx : tx + tw - 1, by - 7, 1, 7, shL); R(c, lit < 0 ? tx + tw - 1 : tx, by - 7, 1, 7, shD); R(c, tx, by - 1, tw, 1, shD);
  if (!side && face === 'S') { R(c, X - 1, by - 7, 2, 1, skin); if (a.look[6]) { R(c, X - 1, by - 6, 2, 5, T.shirts[a.look[6]]); } }
  // arms
  const arm = (x, y, h) => { R(c, x, y, 2, h, shD); R(c, x, y + h, 2, 1, skin); };
  const hy = by - 15;
  // The near arm swings ahead while the far leg leads, and back while the near one does.
  if (run && side) runArm(c, X, by, face, f % 4 === 1 || f % 4 === 2, shD, skin);
  // Facing the camera or away, the fist opposite the knee that rises comes up before the chest; both arms are bent in between.
  else if (run) {
    const s = f % 4, fist = (x, hx) => { R(c, x, by - 7, 2, 2, shD); R(c, hx, by - 5, 2, 1, skin); };
    if (s === 0) fist(X + 4, X + 3); else arm(X + 4, by - 6, s === 2 ? 4 : 3);
    if (s === 2) fist(X - 6, X - 5); else arm(X - 6, by - 6, s === 0 ? 4 : 3);
  }
  else if (side) { const sw = walking ? (f % 4 < 2 ? 1 : -1) : 0; arm(X - 1 + sw, by - 6, 4); if (act === 'mug') mugPx(c, T, X + (face === 'E' ? 3 : -5), by - 4); }
  else if (act === 'wait') {
    const wv = f % 8 < 4 ? 0 : 1, ax = X + 4 + wv;
    arm(X - 6, by - 6, 5); R(c, ax, hy - 4, 2, by - 6 - (hy - 4), shD); R(c, ax, hy - 6, 2, 2, skin);
    if (f % 24 < 18) { const bx = ax + 3, bY = hy - 14; R(c, bx, bY, 9, 7, T.cream); R(c, bx + 1, bY - 1, 7, 1, T.cream); R(c, bx + 1, bY + 7, 7, 1, T.cream); R(c, bx - 1, bY + 1, 1, 5, T.cream); R(c, bx + 9, bY + 1, 1, 5, T.cream); P(c, bx, bY + 7, T.cream); P(c, bx - 1, bY + 8, T.cream);
      R(c, bx + 3, bY + 1, 3, 1, T.brass[1]); P(c, bx + 5, bY + 2, T.brass[1]); P(c, bx + 4, bY + 3, T.brass[1]); P(c, bx + 4, bY + 5, T.brass[1]); }
  } else if (act === 'type' && face === 'N') { const o = f % 2; R(c, X - 6, by - 9 - o, 2, 5, shD); R(c, X + 4, by - 10 + o, 2, 5, shD); R(c, X - 6, by - 10 - o, 2, 1, skin); R(c, X + 4, by - 11 + o, 2, 1, skin); }
  else if (act === 'write') { const o = f % 4 < 2 ? 0 : 1; arm(X - 6, by - 6, 5); R(c, X + 4 + o, hy - 6, 2, by - 6 - hy + 6, shD); R(c, X + 4 + o, hy - 7, 2, 1, skin); }
  else if (act === 'mug' || act === 'read' || act === 'talk') {
    arm(X - 6, by - 6, act === 'talk' ? 5 : 3); arm(X + 4, by - 6, act === 'talk' ? (f % 8 < 4 ? 3 : 4) : 3);
    if (act === 'mug' && face === 'S') { mugPx(c, T, X + 2, by - 4); if (f % 6 < 4) { c.globalAlpha = .7 * GA; P(c, X + 3, by - 6 - (f % 3), T.cream); P(c, X + 2, by - 8 - (f % 2), T.cream); c.globalAlpha = GA; } }
    if (act === 'read' && face === 'S') { R(c, X - 4, by - 4, 8, 4, T.fabric2[0]); R(c, X - 3, by - 4, 6, 3, T.paper); R(c, X, by - 4, 1, 3, T.stone[1]); }
    // Seen from behind (on the couch, at a café table, #137): the mug in the right hand, the open newspaper on both sides of the head.
    if (act === 'mug' && face === 'N') mugPx(c, T, X + 5, by - 4);
    if (act === 'read' && face === 'N') { for (const px of [X - 7, X + 4]) { R(c, px, by - 14, 3, 8, T.paper); R(c, px + 1, by - 12, 1, 1, T.stone[1]); R(c, px + 1, by - 10, 1, 1, T.stone[1]); } }
  } else if (act === 'lean') {
    // A long tool (#82, P2): leaning back, still at the desk. Seen from behind, elbows out and hands behind the head; facing us, arms crossed. Still.
    // The elbows stay level with the ears: above, the branch pennant and the CLI's mark would hide them.
    if (face === 'N') { R(c, X - 8, by - 12, 3, 2, shirt); R(c, X - 7, by - 10, 2, 1, shD); R(c, X - 6, by - 9, 2, 3, shD); R(c, X + 5, by - 12, 3, 2, shirt); R(c, X + 5, by - 10, 2, 1, shD); R(c, X + 4, by - 9, 2, 3, shD); }
    else { R(c, X - 6, by - 7, 2, 3, shD); R(c, X + 4, by - 7, 2, 3, shD); R(c, X - 5, by - 5, 10, 2, shD); R(c, X - 5, by - 4, 10, 1, mix(shD, T.shadow, .3)); P(c, X - 5, by - 5, skin); P(c, X + 4, by - 4, skin); }
  } else if (act === 'scratch') { const o = f % 4 < 2 ? 0 : 1; arm(X - 6, by - 6, 5); R(c, X + 3, hy + 1 + o, 2, by - 6 - hy - 1 - o, shD); R(c, X + 3, hy + o, 2, 1, skin); }
  else if (act === 'cheer') { const o = f % 4 < 2 ? 0 : 1; R(c, X - 7, hy - 3 - o, 2, by - 6 - hy + 3 + o, shD); R(c, X - 7, hy - 4 - o, 2, 1, skin); R(c, X + 5, hy - 3 - o, 2, by - 6 - hy + 3 + o, shD); R(c, X + 5, hy - 4 - o, 2, 1, skin); }
  else { arm(X - 6, by - 6, 5); arm(X + 4, by - 6, 5); }
  if (act === 'unknown') { const bx = X - 6, bY = hy - 11; c.globalAlpha = .85 * GA; R(c, bx, bY, 13, 6, T.stone[0]); R(c, bx + 1, bY - 1, 11, 1, T.stone[0]); R(c, bx + 1, bY + 6, 11, 1, T.stone[0]); c.globalAlpha = GA; for (let i = 0; i < 3; i++) R(c, bx + 3 + i * 3, bY + 2, 1, 1, (f >> 2) % 3 === i ? T.ink : T.steel[2]); }
  // head
  const hx = X - 4;
  if (face === 'S') {
    R(c, hx, hy, 8, 8, skin); R(c, lit < 0 ? hx + 7 : hx, hy + 1, 1, 7, skD); R(c, hx + 1, hy + 7, 6, 1, skD);
    const blink = (f + (a.ph | 0) * 7) % 40 === 0;
    if (blink) { R(c, hx + 2, hy + 5, 1, 1, skD); R(c, hx + 5, hy + 5, 1, 1, skD); } else { R(c, hx + 2, hy + 4, 1, 2, T.ink); R(c, hx + 5, hy + 4, 1, 2, T.ink); }
    P(c, hx + 1, hy + 6, mix(skin, T.fabric[0], .35)); P(c, hx + 6, hy + 6, mix(skin, T.fabric[0], .35));
    if (act === 'talk' && f % 4 < 2) P(c, hx + 3, hy + 7, mix(skin, T.ink, .5));
  } else if (side) {
    R(c, hx, hy, 8, 8, skin); R(c, hx + 1, hy + 7, 6, 1, skD);
    const e = face === 'E' ? 1 : -1; R(c, X + e * 2 - (e < 0 ? 1 : 0), hy + 4, 1, 2, T.ink);
  } else R(c, hx + 2, hy + 7, 4, 1, skD);
  // hair
  const back = face === 'N';
  if (style === 'bald') {
    if (back) { R(c, hx, hy, 8, 8, skin); R(c, hx, hy + 3, 8, 3, hair); } else { R(c, hx, hy + 2, 1, 3, hair); R(c, hx + 7, hy + 2, 1, 3, hair); if (!side) R(c, hx + 1, hy + 6, 6, 2, hair); P(c, hx + (lit < 0 ? 2 : 5), hy + 1, mix(skin, T.sunTint, .4)); }
  } else {
    if (style === 'curly') { R(c, hx - 1, hy - 2, 10, 4, hair); for (let i = 0; i < 10; i += 2) P(c, hx - 1 + i, hy - 2, T.sky[0] === hair ? hair : hD); R(c, hx - 1, hy + 2, 1, 4, hair); R(c, hx + 8, hy + 2, 1, 4, hair); }
    else { R(c, hx + 1, hy - 1, 6, 1, hair); R(c, hx, hy, 8, 3, hair); R(c, hx, hy + 3, 1, 2, hair); R(c, hx + 7, hy + 3, 1, 2, hair); if (!back && !side) P(c, hx + 3, hy + 3, hair); }
    if (style === 'cap') { const cc = T.shirts[a.look[6] || 1]; R(c, hx, hy - 1, 8, 3, cc); R(c, hx + 1, hy - 2, 6, 1, cc); if (!back) R(c, hx - 1, hy + 2, 10, 1, mix(cc, T.shadow, .35)); }
    if (style === 'long') { R(c, hx - 1, hy + 1, 1, 9, hair); R(c, hx + 8, hy + 1, 1, 9, hair); if (back) R(c, hx, hy + 8, 8, 4, hair); }
    if (style === 'bob') { R(c, hx - 1, hy + 1, 1, 6, hair); R(c, hx + 8, hy + 1, 1, 6, hair); if (back) R(c, hx, hy + 7, 8, 1, hair); }
    if (style === 'bun') { R(c, hx + 2, hy - 4, 4, 3, hair); P(c, hx + 3, hy - 4, hL); }
    if (back) { R(c, hx, hy, 8, 7, hair); R(c, hx + 1, hy - 1, 6, 1, hair); }
    if (side) { const e = face === 'E' ? 0 : 4; R(c, hx + e, hy, 4, 6, hair); }
    R(c, hx + (lit < 0 ? 1 : 4), hy, 3, 1, hL);
  }
  if (acc === 'glasses' && face === 'S') { R(c, hx + 1, hy + 3, 6, 1, T.steel[1]); }
  if (act === 'lean' && face === 'N') { R(c, hx - 1, hy + 3, 2, 1, shirt); R(c, hx + 7, hy + 3, 2, 1, shirt); R(c, hx + 1, hy + 4, 6, 1, skin); P(c, hx + 1, hy + 4, skD); P(c, hx + 6, hy + 4, skD); }
  if (acc === 'phones') { R(c, hx, hy - 2, 8, 1, T.steel[1]); R(c, hx - 1, hy + 3, 1, 3, T.steel[0]); R(c, hx + 8, hy + 3, 1, 3, T.steel[0]); }
}
/* An assistant (a subagent at work) is the same character three quarters of its size, so that its agent stands out at a glance.
 * Each pixel of the full drawing stays or goes whole: fixed columns and rows of the character's grid are left out, chosen so that the
 * eyes, the hair line, the arms and the feet stay (the head goes from 8 pixels to 6 with the eyes still two apart), and the small one
 * is as crisp as the full one. Columns are counted from the agent's X, symmetric about the middle of the head (X - 0.5); rows from
 * `by`, the top of the legs (the seat when seated), and the bottom row stays where it was: the feet on the floor, the body on the seat. */
const SMALL_DROP_X = new Set([-11, -7, -3, 2, 6, 10]);
/** A pixel as one 32-bit value of an ImageData buffer: its bytes R, G, B, A in memory order, whatever the machine's byte order. */
const px32 = (r, g, b, a) => new Uint32Array(new Uint8Array([r, g, b, a]).buffer)[0];
/** The alpha of such a value; a value no pixel read from a canvas has (no alpha, yet not empty); the opaque pixel of a colour. */
const ALPHA = px32(0, 0, 0, 255), MARK = px32(1, 0, 0, 0), INK32 = {};
const ink32 = col => INK32[col] ?? (INK32[col] = px32(...rgb(col), 255));
/** A character keeps a one-pixel ink outline on its outer edge (each empty pixel touching the drawing on a side), so that it stays
 *  findable on any floor, rug or desk; the drawing itself is untouched. In place on `px`, the pixels of a `w` × `h` picture (one
 *  32-bit value each, an ImageData buffer), which must leave a pixel free on every side; `ink`: the outline, as such a value. */
function outlinePixels(px, w, h, ink) {
  // An outline pixel must not count as the drawing for the next ones: each is marked first (an empty pixel becomes 0 or the mark),
  // and inked once all are found.
  for (let y = 0, i = 0; y < h; y++) for (let x = 0; x < w; x++, i++) {
    if (px[i] & ALPHA) continue;
    px[i] = (x > 0 && (px[i - 1] & ALPHA)) || (x < w - 1 && (px[i + 1] & ALPHA)) || (y > 0 && (px[i - w] & ALPHA)) || (y < h - 1 && (px[i + w] & ALPHA)) ? MARK : 0;
  }
  for (let i = w * h - 1; i >= 0; i--) if (px[i] === MARK) px[i] = ink;
}
/** The same outline in place on `ctx`, over `w` × `h` from (0, 0). */
function outlineInk(ctx, w, h, col) {
  const im = ctx.getImageData(0, 0, w, h);
  outlinePixels(new Uint32Array(im.data.buffer), w, h, ink32(col));
  ctx.putImageData(im, 0, 0);
}
const SMALL_DROP_Y = new Set([-22, -18, -14, -12, -6, -3, 2]);
/** The full drawing is made on a scratch canvas: X at column SX, `by` at row SY. */
const SW = 40, SH = 44, SX = 20, SY = 32;
/** The lines of one axis that stay: [source index, offset in the small drawing relative to the origin]. Counted outwards from the
 *  origin's column (x); for rows, upwards from the pinned row `pin`, which keeps its place with every row under it. */
function keptAxis(n, origin, drop, pin) {
  const out = [];
  if (pin === null) {
    for (let o = 0, i = origin; i < n; i++) if (!drop.has(i - origin)) out.push([i, o++]);
    for (let o = -1, i = origin - 1; i >= 0; i--) if (!drop.has(i - origin)) out.push([i, o--]);
  } else {
    for (let i = origin + pin + 1; i < n; i++) out.push([i, i - origin]);
    for (let o = pin, i = origin + pin; i >= 0; i--) if (!drop.has(i - origin)) out.push([i, o--]);
  }
  const offs = out.map((k) => k[1]), min = Math.min(...offs);
  return { kept: out.map(([i, o]) => [i, o - min]), min, size: Math.max(...offs) - min + 1 };
}
const AXES = { x: keptAxis(SW, SX, SMALL_DROP_X, null), sit: keptAxis(SH, SY, SMALL_DROP_Y, -1), stand: keptAxis(SH, SY, SMALL_DROP_Y, 5) };
let scratch = null;
/** The small drawing of an assistant: a pure function of the theme, the look, the pose, the facing, the gesture, walking, running or
 *  neither and the animation frame `f`, so that it can be kept as a sprite. Returns the canvas and where its top-left corner goes,
 *  relative to (X, by). */
function assistantSprite(T, look, pose, face, cur, moving, run, f) {
  if (scratch === null) {
    const big = document.createElement('canvas'); big.width = SW; big.height = SH;
    const small = document.createElement('canvas'); small.width = SW; small.height = SH;
    const sc = small.getContext('2d', { willReadFrequently: true });
    // The small drawing's pixels, a pixel free on each side for its outline.
    scratch = { bc: big.getContext('2d', { willReadFrequently: true }), small, sc, im: { sit: sc.createImageData(AXES.x.size + 2, AXES.sit.size + 2), stand: sc.createImageData(AXES.x.size + 2, AXES.stand.size + 2) } };
  }
  const { bc, sc } = scratch, seated = pose === 'sit' || pose === 'sofa', bob = moving && f % 2 ? 1 : 0;
  // The character drawn at (0, 0) of the floor would have X = sx(0) and by = sy(0) - 5 or 6 - bob: moved to (SX, SY).
  bc.setTransform(1, 0, 0, 1, 0, 0); bc.clearRect(0, 0, SW, SH); bc.globalAlpha = 1;
  bc.setTransform(1, 0, 0, 1, SX - sx(0), SY - (sy(0) - (seated ? 5 : 6) - bob));
  const g = { look, ph: 0, cur, face, pose, moving, run, ux: 0, uy: 0, noShadow: true };
  agentDraw(bc, T, g, (f + .5) / gaitFps(g));
  const src = new Uint32Array(bc.getImageData(0, 0, SW, SH).data.buffer), ax = AXES.x, ay = seated ? AXES.sit : AXES.stand;
  const im = scratch.im[seated ? 'sit' : 'stand'], dst = new Uint32Array(im.data.buffer), w = ax.size + 2, h = ay.size + 2;
  dst.fill(0);
  for (const [y, oy] of ay.kept) for (const [x, ox] of ax.kept) dst[(oy + 1) * w + ox + 1] = src[y * SW + x];
  // Outlined on the same pixels, then put on the canvas once.
  outlinePixels(dst, w, h, ink32(T.ink));
  sc.clearRect(0, 0, SW, SH); sc.putImageData(im, 0, 0);
  return { canvas: scratch.small, w, h, dx: ax.min - 1, dy: ay.min - 1 };
}
/** An assistant on the floor: its own smaller shadow, then its small drawing, seated at a real desk. */
function assistantDraw(c, T, a, t) {
  const X = sx(a.ux), Y = sy(a.uy), f = Math.floor(t * gaitFps(a) + (a.ph || 0)), seated = a.pose === 'sit' || a.pose === 'sofa';
  const by = Y - (seated ? 5 : 6) - (a.moving && f % 2 ? 1 : 0), ga = c.globalAlpha;
  c.globalAlpha = ga * .32; R(c, X - 4, Y - 1, 8, 2, T.shadow); R(c, X - 3, Y + 1, 6, 1, T.shadow); c.globalAlpha = ga;
  const sp = assistantSprite(T, a.look, a.pose, a.face, a.cur, a.moving, a.run, f);
  c.drawImage(sp.canvas, 0, 0, sp.w, sp.h, X + sp.dx, by + sp.dy, sp.w, sp.h);
}
function handsOnDesk(c, T, a, kbY, t) {
  if (!a || a.cur !== 'type') return; const f = Math.floor(t * 8 + (a.ph || 0)), X = Math.round(OX + a.ux * U), skin = T.skins[a.look[0]];
  const o = f % 2; R(c, X - 4, kbY - 3, 2, 3, mix(T.shirts[a.look[3]], T.shadow, .32)); R(c, X + 2, kbY - 3, 2, 3, mix(T.shirts[a.look[3]], T.shadow, .32));
  R(c, X - 4, kbY - o, 2, 1, skin); R(c, X + 2, kbY - 1 + o, 2, 1, skin);
}

/* ---------- Furniture ---------- */
function screenPx(c, T, x, y, w, h, a, t, seed) {
  R(c, x, y, w, h, T.screen[1]);
  const act = a ? a.cur : 'off';
  if (act === 'off' || !a) { P(c, x + w / 2, y + h / 2, T.screen[0]); return; }
  const f = Math.floor(t * 8 + (a.ph || 0)), rows = Math.floor((h - 1) / 2), scroll = act === 'type' ? Math.floor(f / 6) : act === 'lean' ? Math.floor(f / 10) : 0;
  for (let i = 0; i < rows; i++) {
    const k = i + scroll, ln = 2 + Math.floor(hash(k, seed, 1) * (w - 4)), ind = Math.floor(hash(k, seed, 2) * 3);
    let L = ln; if (act === 'type' && i === rows - 1) L = Math.min(ln, f % 6 + 1);
    R(c, x + 1 + ind, y + 1 + i * 2, Math.max(1, L - ind), 1, T.code[Math.floor(hash(k, seed, 3) * 4)]);
  }
  if (act === 'wait') { R(c, x + 1, y + h - 3, w - 2, 2, f % 8 < 5 ? T.brass[2] : T.brass[0]); }
  if (act === 'scratch') { c.globalAlpha = .55; R(c, x, y, w, h, RAMPS.brick[3]); c.globalAlpha = 1; R(c, x + 1, y + 1, Math.max(1, w - 3), 1, RAMPS.brick[5]); }
}
function chair(T, ux, uy, behind, col) {
  const cc = col || T.chair;
  return { key: uy, fp: [ux - .35, uy - .2, .7, .4, .8], draw(c) {
    const X = sx(ux), Y = sy(uy);
    if (behind) { R(c, X - 6, Y - 15, 12, 8, cc[0]); R(c, X - 6, Y - 15, 12, 1, mix(cc[0], T.sunTint, .3)); R(c, X - 6, Y - 8, 12, 1, cc[1]); }
    else { R(c, X - 5, Y - 7, 10, 5, cc[0]); R(c, X - 5, Y - 7, 10, 1, mix(cc[0], T.sunTint, .3)); R(c, X - 5, Y - 3, 10, 1, cc[1]); R(c, X - 1, Y - 2, 2, 2, T.steel[1]); R(c, X - 5, Y, 10, 1, T.steel[1]); }
  } };
}
/** Small desk objects, drawn by code, 5 pixels wide at most: a plant, a frame, a mug, a lamp, books, a cactus. */
function deskItem(c, T, kind, x, y) {
  if (kind === 'plant') { R(c, x + 1, y + 4, 3, 2, T.pot[0]); R(c, x, y + 1, 2, 3, T.plant[1]); R(c, x + 3, y, 2, 4, T.plant[0]); P(c, x + 2, y - 1, T.plant[2]); R(c, x + 2, y + 1, 1, 3, T.plant[2]); }
  else if (kind === 'photo') { R(c, x, y - 2, 5, 6, T.brass[1]); R(c, x + 1, y - 1, 3, 4, T.sky[2]); R(c, x + 1, y + 1, 3, 2, T.plant[1]); P(c, x + 3, y - 1, T.brass[2]); R(c, x + 2, y + 4, 1, 2, T.wood[3]); }
  else if (kind === 'mug') { R(c, x + 1, y + 2, 3, 4, T.cream); R(c, x + 1, y + 2, 3, 1, T.stone[1]); P(c, x + 4, y + 3, T.cream); P(c, x + 4, y + 4, T.cream); P(c, x + 2, y, T.cream); }
  else if (kind === 'lamp') { R(c, x, y + 5, 5, 1, T.brass[0]); R(c, x + 2, y + 1, 1, 4, T.brass[1]); R(c, x, y - 2, 5, 3, T.lamp); R(c, x, y - 2, 5, 1, mix(T.lamp, T.sunTint, .4)); }
  else if (kind === 'books') { R(c, x, y + 4, 5, 2, T.fabric2[0]); R(c, x + 1, y + 2, 4, 2, T.shirts[2]); R(c, x, y + 1, 4, 1, T.shirts[1]); R(c, x, y + 4, 5, 1, T.paper); }
  else if (kind === 'cactus') { R(c, x + 1, y + 4, 3, 2, T.pot[1] || T.pot[0]); R(c, x + 2, y - 1, 1, 5, T.plant[1]); R(c, x + 1, y + 1, 1, 2, T.plant[1]); R(c, x + 3, y, 1, 2, T.plant[1]); P(c, x + 2, y - 2, RAMPS.brick[5]); }
}
/** A light oak slab on two black metal legs. Its top stays at the same height as a solid desk. */
function tableTop(c, T, ux, uy, w, d, h) {
  const lip = .15;
  const b = box(c, T, ux, uy - (h - lip) * H / D, w, d, lip, T.wood[0], T.wood[2]);
  const legY = b.y + b.td + b.fh, legH = Math.round(h * H) - b.fh;
  R(c, b.x + 2, legY, 2, legH, T.frame[1]); R(c, b.x + b.w - 4, legY, 2, legH, T.frame[1]);
  R(c, b.x, legY - 1, b.w, 1, T.frame[0]);
  return b;
}
function desk(T, ux, uy, w, o = {}) {
  return { key: uy + 1, fp: [ux, uy, w, 1, .75], draw(c, t) {
    const b = tableTop(c, T, ux, uy, w, 1, .75);
    R(c, b.x + 1, b.y + 3, b.w - 2, 1, mix(T.wood[0], T.wood[1], .5)); R(c, b.x + 3, b.y + 8, b.w - 8, 1, mix(T.wood[0], T.wood[1], .5));
    const a = o.occ, own = a?.deco !== undefined;
    if (!own) { // the room's decor, on a desk with no occupant objects
    if (o.lamp) { const lx = b.x + (o.lamp === 'R' ? b.w - 8 : 2); R(c, lx + 1, b.y + 5, 4, 1, T.brass[0]); R(c, lx + 3, b.y + 1, 1, 4, T.brass[1]); R(c, lx, b.y - 1, 7, 3, T.lamp); R(c, lx, b.y - 1, 7, 1, mix(T.lamp, T.sunTint, .4)); }
    if (o.mug) mugPx(c, T, b.x + (o.mug === 'L' ? 3 : b.w - 6), b.y + 5);
    if (o.books) { R(c, b.x + b.w - 9, b.y + 2, 7, 2, T.fabric2[0]); R(c, b.x + b.w - 8, b.y, 6, 2, T.shirts[2]); R(c, b.x + b.w - 9, b.y + 4, 7, 1, T.paper); }
    if (o.paper) { R(c, b.x + 3, b.y + 5, 7, 5, T.paper); R(c, b.x + 4, b.y + 6, 5, 1, T.stone[1]); R(c, b.x + 4, b.y + 8, 4, 1, T.stone[1]); }
    }
    if (o.kind === 'laptopBack') { // agent seated to the north, facing the camera
      const lx = b.x + Math.round(b.w / 2) - 5; R(c, lx, b.y + 1, 10, 4, T.steel[2]); handsOnDesk(c, T, a, b.y + 3, t);
      R(c, lx, b.y + 4, 10, 6, T.steel[0]); R(c, lx, b.y + 4, 10, 1, a && a.cur !== 'off' ? mix(T.code[0], T.steel[2], .4) : T.steel[2]); P(c, lx + 5, b.y + 6, T.brass[2]); P(c, lx + 4, b.y + 6, T.brass[0]);
    } else if (o.kind === 'monitorBack') { // opposite side of a double-sided bench: keyboard, then the monitor's back
      const mx = b.x + Math.round(b.w / 2) - 7;
      R(c, mx + 2, b.y + 1, 10, 3, T.steel[2]); handsOnDesk(c, T, a, b.y + 3, t);
      R(c, mx + 6, b.y + 11, 2, 3, T.steel[1]);
      R(c, mx, b.y + 4, 14, 9, T.screen[0]); R(c, mx, b.y + 4, 14, 1, T.steel[2]);
      R(c, mx + 5, b.y + 8, 4, 1, T.steel[1]);
    } else if (o.kind === 'monitor') { // agent seated to the south, back to the camera
      const mx = b.x + Math.round(b.w / 2) - 7; R(c, mx + 6, b.y + 1, 2, 3, T.steel[1]); R(c, mx + 3, b.y + 3, 8, 1, T.steel[1]);
      R(c, mx, b.y - 9, 14, 10, T.screen[0]); screenPx(c, T, mx + 1, b.y - 8, 12, 8, a, t, Math.round(ux * 7 + uy * 13));
      R(c, mx + 2, b.y + 6, 10, 3, T.steel[2]); R(c, mx + 2, b.y + 8, 10, 1, T.steel[0]);
    } else if (o.kind === 'laptop') {
      const lx = b.x + Math.round(b.w / 2) - 5; R(c, lx, b.y - 3, 10, 6, T.screen[0]); screenPx(c, T, lx + 1, b.y - 2, 8, 5, a, t, Math.round(ux * 5 + uy * 11)); R(c, lx - 1, b.y + 3, 12, 3, T.steel[2]); R(c, lx - 1, b.y + 5, 12, 1, T.steel[0]);
    }
    if (own) {
      // The occupant's objects (chosen or drawn, possibly none; the room's decor steps aside), in front of the screen: left, right,
      // then a third beside the screen. Before a monitor, on its right: the branch pennant flies left of the head of an agent seen from behind.
      const third = o.kind === 'monitor' ? b.x + b.w - 11 : b.x + 6;
      for (let k = 0; k < a.deco.length; k++) deskItem(c, T, a.deco[k], k === 0 ? b.x + 1 : k === 1 ? b.x + b.w - 6 : third, b.y + 1);
    }
    // The empty mugs of a long session without a break (#82, P5), along the front edge: left, right, then left again.
    for (let k = 0; k < (a?.mugs || 0); k++) emptyMug(c, T, k === 1 ? b.x + b.w - 6 : b.x + 2 + k * 3, b.y + 8);
  } };
}
/** A couch or an armchair turned to the back wall, its back to the camera (#137). Two drawings: the seat cushions, drawn before the
 *  people on them, then the armrests and the low back in front of them, which hide their legs and leave the head and shoulders seen. */
function couch(T, ux, uy, w, col, armW) {
  const F = col || T.fabric, iw = w - 2 * armW;
  return [
    { key: uy + .3, fp: [ux, uy, w, .65, .45], draw(c) { box(c, T, ux + armW, uy, iw, .65, .45, F[0], F[1], { flat: 1 }); for (let i = 1; i < iw / .8 - .2; i++) R(c, sx(ux + armW + i * .8), sy(uy) - 5, 1, 7, F[1]); } },
    { key: uy + .95, fp: [ux, uy + .65, w, .3, 1.1], draw(c) {
      box(c, T, ux, uy, armW, .95, .7, mix(F[0], T.sunTint, .2), F[1]); box(c, T, ux + w - armW, uy, armW, .95, .7, mix(F[0], T.sunTint, .2), F[1]);
      const b = box(c, T, ux + armW, uy + .65, iw, .3, 1.1, mix(F[0], T.sunTint, .25), F[0]);
      for (let i = 1; i < iw / .8 - .2; i++) R(c, sx(ux + armW + i * .8), b.y + b.td + 1, 1, b.fh - 3, F[1]);
      R(c, sx(ux) + 1, sy(uy + .95), 2, 1, T.wood[3]); R(c, sx(ux + w) - 3, sy(uy + .95), 2, 1, T.wood[3]);
    } },
  ];
}
/** A tall fridge against the back wall: two doors, a handle on each, a magnet note. */
function fridge(T, ux, uy) {
  return { key: uy + .8, fp: [ux, uy, .9, .8, 2], draw(c) {
    const b = box(c, T, ux, uy, .9, .8, 2, T.stone[2], T.stone[0]);
    const split = b.y + b.td + 8;
    R(c, b.x + 1, split, b.w - 2, 1, T.stone[1]); R(c, b.x + b.w - 3, b.y + b.td + 2, 1, 4, T.steel[1]); R(c, b.x + b.w - 3, split + 3, 1, 6, T.steel[1]);
    R(c, b.x + 3, split + 4, 4, 3, T.paper); P(c, b.x + 4, split + 4, RAMPS.brick[3]);
  } };
}
/** A low TV console and its screen on a stand (#137). The console never moves; the screen plays a calm landscape that changes every two
 *  seconds (`t` is 0 with reduced motion, so it stays on its first picture). `low`: a shorter screen, so it never hides the room's plate. */
function tv(T, ux, uy, w, low) {
  return [
    { key: uy + .4, fp: [ux, uy, w, .4, .45], draw(c) { const b = box(c, T, ux, uy, w, .4, .45, T.wood[1], T.wood[3]); R(c, b.x + 3, b.y + b.td + 1, b.w - 6, 1, T.wood[2]); R(c, b.x + 4, b.y + b.td + 2, 5, 2, T.frame[1]); } },
    { key: uy + .41, fp: [ux, uy, w, .4, low ? .9 : 1.4], draw(c, t) {
      const sw = Math.round(w * U) - 8, sh = low ? 8 : 13, x = sx(ux) + 4, base = Math.round(FY + uy * D - .45 * H) + 2, y = base - 2 - sh;
      R(c, x + Math.round(sw / 2) - 3, base - 1, 6, 1, T.frame[1]); R(c, x + Math.round(sw / 2) - 1, base - 2, 2, 1, T.frame[1]);
      R(c, x - 1, y - 1, sw + 2, sh + 2, T.ink); R(c, x, y, sw, sh, T.screen[0]);
      const f = Math.floor(t / 2) % 4, sky = [T.sky[0], T.sky[1], T.sky[2] || T.sky[1], T.steel[1]][f], hz = y + Math.round(sh * .55);
      R(c, x, y, sw, hz - y, sky); R(c, x, hz, sw, y + sh - hz, f === 3 ? mix(T.plant[0], T.shadow, .4) : T.plant[0]);
      const hill = (hx, hw, col) => { R(c, x + hx, hz - 2, hw, 2, col); R(c, x + hx + 2, hz - 3, hw - 4, 1, col); };
      hill(2 + f, 9, T.plant[1]); hill(sw - 12 - f, 10, T.plant[2] || T.plant[1]);
      R(c, x + 4 + f * Math.round((sw - 12) / 3), y + 2, 3, 2, f === 3 ? T.cream : T.lamp);
      R(c, x, y, sw, 1, mix(T.screen[0], T.sunTint, .3));
    } },
  ];
}
function shelf(T, ux, uy, w, h, seed) {
  return { key: uy + .6, fp: [ux, uy, w, .6, h], draw(c) {
    const b = box(c, T, ux, uy, w, .6, h, T.wood[0], T.wood[3]); const r = rng(seed);
    for (let sy0 = b.y + b.td + 1; sy0 + 5 < b.y + b.td + b.fh; sy0 += 6) {
      let x = b.x + 2; while (x < b.x + b.w - 3) { const bw = 1 + Math.floor(r() * 2), bh = 3 + Math.floor(r() * 2), col = r() < .15 ? T.brass[0] : T.books[Math.floor(r() * T.books.length)]; if (r() < .1) { x += 2; continue; } R(c, x, sy0 + 5 - bh, bw, bh, col); x += bw; }
      R(c, b.x + 1, sy0 + 5, b.w - 2, 1, T.wood[2]);
    }
    R(c, b.x + 4, b.y + 1, 3, 3, T.pot[0]); P(c, b.x + 5, b.y - 1, T.plant[1]); P(c, b.x + 4, b.y, T.plant[2]);
  } };
}

/* ---------- Pixel text (room plates) ---------- */
// Original capitals font on 5 rows, variable-width, on the scene's single grid (never scaled separately).
// Accents are removed: at 5 px they would blur the letter. Advance: glyph width + 1 px; space: 2 px + 1.
const GLYPH_SRC = {
  A: '.#./#.#/###/#.#/#.#', B: '##./#.#/##./#.#/##.', C: '.##/#../#../#../.##', D: '##./#.#/#.#/#.#/##.',
  E: '###/#../##./#../###', F: '###/#../##./#../#..', G: '.##/#../#.#/#.#/.##', H: '#.#/#.#/###/#.#/#.#',
  I: '###/.#./.#./.#./###', J: '..#/..#/..#/#.#/.#.', K: '#.#/#.#/##./#.#/#.#', L: '#../#../#../#../###',
  M: '#...#/##.##/#.#.#/#...#/#...#', N: '#..#/##.#/#.##/#..#/#..#', O: '.##./#..#/#..#/#..#/.##.', P: '##./#.#/##./#../#..',
  Q: '.##./#..#/#..#/#.##/.###', R: '##./#.#/##./#.#/#.#', S: '.##/#../.#./..#/##.', T: '###/.#./.#./.#./.#.',
  U: '#.#/#.#/#.#/#.#/###', V: '#.#/#.#/#.#/#.#/.#.', W: '#...#/#...#/#.#.#/##.##/#...#', X: '#.#/#.#/.#./#.#/#.#',
  Y: '#.#/#.#/.#./.#./.#.', Z: '###/..#/.#./#../###',
  0: '###/#.#/#.#/#.#/###', 1: '.#./##./.#./.#./###', 2: '##./..#/.#./#../###', 3: '##./..#/.#./..#/##.',
  4: '#.#/#.#/###/..#/..#', 5: '###/#../##./..#/##.', 6: '.##/#../###/#.#/###', 7: '###/..#/.#./.#./.#.',
  8: '###/#.#/###/#.#/###', 9: '###/#.#/###/..#/##.',
  '-': '.../.../###/.../...', '_': '.../.../.../.../###', '.': '././././#', ':': './#/./#/.', '/': '..#/..#/.#./#../#..',
  "'": '#/#/././.', '&': '.#./#.#/.#./#.#/.##', '+': '.../.#./###/.#./...', '(': '.#/#./#./#./.#', ')': '#./.#/.#/.#/#.',
  '#': '#.#/###/#.#/###/#.#', '?': '##./..#/.#./.../.#.', '!': '#/#/#/./#', '…': '...../...../...../...../#.#.#',
  // The word "Assistant" in Japanese, Chinese and Korean, on 7 rows (5 would not hold a kana, a hanzi or a hangul syllable): the
  // only text the world writes in these scripts. A plate holding one of them is two rows taller (`textH`).
  'ア': '#######/.....#./...##../...#.../...#.../..#..../.#.....', 'シ': '#.....#/.#....#/#....#./.#..#../...#.../..#..../##.....',
  'ス': '######./.....#./....#../...#.../..#.#../.#...#./#.....#', 'タ': '..#..../.######/#....#./.#..#../..##.../..#..../##.....',
  'ン': '#....../.#....#/.....#./....#../...#.../..#..../##.....', 'ト': '#../#../##./#.#/#../#../#..',
  '助': '###..#../#.#.####/###..#.#/#.#..#.#/###.#..#/#.#.#..#/####..##', '手': '..####./...#.../.#####./...#.../#######/...#.../..##...',
  '어': '......#/.##...#/#..#..#/#..#.##/#..#..#/.##...#/......#', '시': '......#/..#...#/..#...#/.#.#..#/#...#.#/......#/......#',
  '스': '...#.../...#.../..#.#../.#...#./#.....#/......./#######', '턴': '####..#/#.....#/####.##/#.....#/####..#/.#...../.######',
  '트': '######./#....../######./#....../######./......./#######',
};
const GLYPHS = {};
for (const k in GLYPH_SRC) GLYPHS[k] = GLYPH_SRC[k].split('/');
/** Capitals without accents, limited to the font's glyphs; commas turned into dots, spaces collapsed. */
function normText(s) {
  // Back to NFC once the accents are gone: decomposed, a hangul syllable would be its letters.
  const up = String(s || '').normalize('NFD').replace(/[̀-ͯ]/g, '').normalize('NFC').replace(/[Œœ]/g, 'OE').replace(/[Ææ]/g, 'AE').replace(/ß/g, 'SS').toUpperCase().replace(/[,;]/g, '.');
  return [...up.replace(/\s+/g, ' ')].filter(ch => ch === ' ' || GLYPHS[ch]).join('').trim();
}
function textW(s) { let w = 0; const a = [...s]; a.forEach((ch, i) => { w += ch === ' ' ? 2 : GLYPHS[ch][0].length; if (i < a.length - 1) w += 1; }); return w; }
/** The name as it fits in `maxW` pixels: cleanly cut, with an ellipsis, never squashed. */
function fitText(raw, maxW) {
  const s = normText(raw); if (textW(s) <= maxW) return s;
  const trim = t => t.replace(/[\s.\-_/:]+$/, '');
  let t = s; while (t.length > 0 && textW(trim(t) + '…') > maxW) t = t.slice(0, -1);
  return trim(t).length > 0 ? trim(t) + '…' : '…';
}
/** Height of a text in rows: 5, or 7 with a kana, a hanzi or a hangul syllable (whose letters then sit on the same bottom line). */
function textH(s) { let h = 5; for (const ch of s) if (GLYPHS[ch] && GLYPHS[ch].length > h) h = GLYPHS[ch].length; return h; }
function pxText(c, x, y, s, col) {
  c.fillStyle = col; let cx = Math.round(x); const y0 = Math.round(y), h = textH(s);
  for (const ch of s) {
    if (ch === ' ') { cx += 3; continue; }
    const g = GLYPHS[ch]; if (!g) continue;
    const dy = h - g.length;
    for (let r = 0; r < g.length; r++) for (let i = 0; i < g[r].length; i++) if (g[r][i] === '#') c.fillRect(cx + i, y0 + dy + r, 1, 1);
    cx += g[0].length + 1;
  }
}
/** Room plate (9 px high): brass and ink letters for a project, cream enamel and ink letters for the break room.
 *  One-pixel frame, highlight on top, two screws, one-pixel cast shadow. x, y: top-left corner. */
const PLAQUE_H = 9;
const plaqueW = label => textW(label) + 8;
function plaqueDraw(c, T, x, y, label, kind) {
  const w = plaqueW(label), brk = kind === 'break';
  c.globalAlpha = .35; R(c, x + 1, y + PLAQUE_H, w, 1, T.shadow); R(c, x + w, y + 1, 1, PLAQUE_H, T.shadow); c.globalAlpha = 1;
  R(c, x, y, w, PLAQUE_H, T.brass[1]);
  R(c, x + 1, y + 1, w - 2, PLAQUE_H - 2, brk ? T.cream : T.brass[0]);
  R(c, x + 1, y + 1, w - 2, 1, brk ? T.paper : T.brass[2]);
  P(c, x + 2, y + 4, T.brass[1]); P(c, x + w - 3, y + 4, T.brass[1]);
  pxText(c, x + 4, y + 2, label, T.ink);
}

/* ---------- Room partitions ---------- */
// A partition: solid apron (5 px), glazing framed by posts every 2 u (8 px), black steel transom and cap (3 px).
// An east-west wall is seen from the front; a north-south wall edge-on: only its edge shows (the camera looks due north).
const WALL_F = 14, WALL_C = 3, WALL_H = (WALL_F + WALL_C) / H;
/** East-west wall from x0 to x1, foot at z. `o.postL` / `o.postR`: corner post (1) or door frame ('door');
 *  `o.plaque`: { label, kind, cx } plate with the room's name, centred on cx (units), set on the glazing. */
function wallEW(T, x0, x1, z, o = {}) {
  return { key: z + .25, fp: [x0, z - .25, x1 - x0, .25, WALL_H], draw(c) {
    const xa = sx(x0), xb = sx(x1), Y = sy(z), w = xb - xa, top = Y - WALL_F;
    if (w <= 0) return;
    R(c, xa, top - WALL_C, w, WALL_C, T.frame[0]); R(c, xa, top - WALL_C, w, 1, T.frame[2]);
    R(c, xa, top, w, 1, T.frame[0]);
    c.globalAlpha = .08; R(c, xa, top + 1, w, 8, T.glass[1]); c.globalAlpha = .28;
    for (let x = xa + 6; x < xb - 8; x += 21) for (let i = 0; i < 6; i++) { P(c, x + i, top + 7 - i, T.glass[1]); if (i < 4) P(c, x + 3 + i, top + 7 - i, T.glass[1]); }
    c.globalAlpha = 1;
    for (let x = OX + Math.ceil((xa - OX) / 32) * 32; x < xb; x += 32) if (x > xa + 2 && x < xb - 3) R(c, x, top + 1, 1, 8, T.frame[0]);
    // Exposed brick on the back apron echoes the outer wall; the front apron stays warm limestone.
    const brick = !!o.plaque;
    R(c, xa, Y - 5, w, 1, T.frame[0]); R(c, xa, Y - 4, w, 3, brick ? T.brick[0] : T.wains[0]);
    for (let x = OX + Math.ceil((xa - OX) / 16) * 16 + 8; x < xb - 1; x += 16) if (x > xa + 1) R(c, x, Y - 4, 1, 3, brick ? T.brick[3] : T.wains[1]);
    R(c, xa, Y - 1, w, 1, T.frame[1]);
    const post = (x, door) => {
      R(c, x, top - WALL_C, 2, WALL_F + WALL_C, door ? T.frame[1] : T.frame[0]);
      R(c, T.sun === 'R' ? x + 1 : x, top - WALL_C, 1, WALL_F + WALL_C, door ? T.frame[2] : mix(T.frame[0], T.frame[2], .5));
      if (door) R(c, x, Y - 2, 2, 2, T.brass[0]);
    };
    if (o.postL) post(xa - 1, o.postL === 'door');
    if (o.postR) post(xb - 1, o.postR === 'door');
    if (o.plaque) plaqueDraw(c, T, Math.round(sx(o.plaque.cx) - plaqueW(o.plaque.label) / 2), top, o.plaque.label, o.plaque.kind);
  } };
}
/** North-south partition seen edge-on: a thin black steel frame, with a graphite edge on the sun side. */
function wallNS(T, x, z0, z1) {
  return { key: z1, fp: [x - .12, z0, .25, z1 - z0, WALL_H], draw(c) {
    const X = sx(x) - 1, ya = sy(z0) - WALL_F - WALL_C, yb = sy(z1) - WALL_F - WALL_C;
    R(c, X, ya, 2, yb - ya, T.frame[1]);
    R(c, T.sun === 'R' ? X + 1 : X, ya, 1, yb - ya, T.frame[0]);
    R(c, X, ya, 2, 1, T.frame[2]);
  } };
}

/* ---------- Light ---------- */
function lightModel(T) {
  // returns {patches:[quads px], along(x,y)->u, len, fade, beams:[{top:[p,p], bot:[p,p]}]}
  const q = [], beams = [];
  if (T.sun === 'L' || T.sun === 'R') {
    const L = 16, s = .18, wx = T.sun === 'L' ? WX0 : WX1, dir = T.sun === 'L' ? 1 : -1;
    T.sideWins.forEach(([a, b]) => {
      const m = (a + b) / 2;
      [[a, m - .08], [m + .08, b]].forEach(([u0, u1]) => {
        const p0 = [wx, sy(u0)], p1 = [wx, sy(u1)], p2 = [wx + dir * L * U, sy(u1 + L * s)], p3 = [wx + dir * L * U, sy(u0 + L * s)];
        q.push([p0, p1, p2, p3]);
      });
      beams.push({ top: [[wx, sy(a) - 46], [wx, sy(b) - 46]], bot: [[wx + dir * 11 * U, sy(b + 11 * s)], [wx + dir * 11 * U, sy(a + 11 * s)]] });
    });
    return { q, beams, along: (x) => Math.abs(x - wx) / U, len: L, fade: 4 };
  }
  const L = 11, k = .5;
  const NB = nbays(), BW = (WX1 - WX0) / NB;
  for (let i = 0; i < NB; i++) {
    const x0 = WX0 + i * BW;
    [[x0 + 2, x0 + Math.floor(BW / 2)], [x0 + Math.floor(BW / 2) + 1, x0 + BW - 2]].forEach(([a, b]) => {
      q.push([[a, FY], [b, FY], [b + L * k * U, sy(L)], [a + L * k * U, sy(L)]]);
      beams.push({ top: [[a, 28], [b, 28]], bot: [[b + 7 * k * U, sy(7)], [a + 7 * k * U, sy(7)]] });
    });
  }
  return { q, beams, along: (_x, y) => (y - FY) / D, len: L, fade: 4 };
}
function inQuad(q, x, y) { let s = 0; for (let i = 0; i < 4; i++) { const [ax, ay] = q[i], [bx, by] = q[(i + 1) % 4], cr = (bx - ax) * (y - ay) - (by - ay) * (x - ax); if (cr !== 0) { if (s === 0) s = Math.sign(cr); else if (Math.sign(cr) !== s) return false; } } return true; }
function sideWall(c, T, x0, winList) {
  pix(c, x0, 0, 8, FH, (x, y) => { const row = Math.floor(y / 4), off = (row % 2) * 4; if (y % 4 === 3 || (x + off) % 8 === 0) return T.brick[3]; return hash(Math.floor((x + off) / 8), row, 9) < .15 ? T.brick[1] : T.brick[0]; });
  R(c, x0 === 0 ? 7 : WX1, 0, 1, FH, T.stone[1]);
  (winList || []).forEach(([a, b]) => { const ya = sy(a), yb = sy(b); R(c, x0 + 1, ya, 6, yb - ya, T.steel[1]); R(c, x0 + 2, ya + 1, 4, yb - ya - 2, T.glass[0]); R(c, x0 + 2, ya + 1, 1, yb - ya - 2, T.glass[1]); R(c, x0 + 2, Math.round((ya + yb) / 2), 4, 1, T.steel[0]); P(c, x0 + 1, ya, T.brass[2]); P(c, x0 + 6, yb - 1, T.brass[0]); });
}


export { R, P, pix, mix, rgb, rng, hash, bay, sx, sy, drawBaie, mullions, mat, box, plant, mugPx, tableTop, agentDraw, assistantDraw, outlineInk, outlinePixels, chair, desk, couch, fridge, tv, shelf, lightModel, inQuad, sideWall, normText, textW, textH, fitText, pxText, plaqueW, PLAQUE_H, WALL_F, WALL_H, wallEW, wallNS };
