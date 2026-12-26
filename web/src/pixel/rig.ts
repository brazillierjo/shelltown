// The camera of the pixel world: where it looks (a centre on the floor) and how close (a whole number of device pixels per pixel of the
// world), its rests from the fitted office out to Manhattan, and the glide between them. Apart from world.ts because it is geometry
// alone: it reads the window and the HUD's bands, never the model, and the white-box tests drive it on its own.
import { fitScale } from '../sim/layout.ts';
import { closestScale, zoomStep } from './zoom.ts';
import { CITY_STEP } from './city/frame.ts';
import * as N from './nyc.ts';
import { TOP_BAR, hudBands, sideWidth, stageLeft, stageWidth } from '../core/stage.ts';
import { Spring } from './spring.ts';

/** A box of the floor, in floor pixels. */
export type Box = { x0: number; y0: number; x1: number; y1: number };

const clamp = (v: number, a: number, b: number): number => Math.max(a, Math.min(b, v));
const finite = (v: number): boolean => Number.isFinite(v);
/** How long a zoom step glides to its scale (ms), and how it slows: a strong ease-out, quick to answer and soft to land. A longer trip
 *  (out to Manhattan, back to the fit) takes up to twice as long. */
const GLIDE_MS = 300;
const easeOut = (p: number): number => 1 - (1 - p) ** 4;
/** The office keeps at least this much room to the edges of the space it is seen in, and this gap to the HUD (CSS px). */
const FILL_ROOM = 24, HUD_GAP = 12;
/** The whole studio in full screen keeps only this thin black margin around its walls, under the top bar too (CSS px): it is seen
 *  whole, its outline clear. A larger one would often cost a whole crisp step of scale. */
const STUDIO_ROOM = 8;
/** A camera centre `p` on one axis of a floor `size` long, with `half` of the view on each side: the view inside the floor when the
 *  floor is longer, the whole floor in the view when it is shorter (nothing of it cut on one side while a dark band shows on the other). */
const within = (p: number, size: number, half: number): number => clamp(p, Math.min(half, size - half), Math.max(half, size - half));

/** Camera: centre in floor units, zoom as the logarithm of the scale (CSS pixels per internal pixel). The view is the whole window:
 *  the conversation panel lies over it and moves nothing. Target scales are whole device pixels (`zoomStep`), but for one rest below
 *  the office: Manhattan (`cityS`), where the office has dissolved. Until a zoom or pan, the view follows the fit: the whole floor at
 *  the largest such scale, the office centred in the space it is seen in (`restCentre`). */
export class PixelRig {
  readonly cx = new Spring(0);
  readonly cz = new Spring(0);
  readonly zoom = new Spring(Math.log(2));
  width = window.innerWidth;
  height = window.innerHeight;
  dpr = window.devicePixelRatio || 1;
  reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  geom = { fw: 480, fh: 272, ox: 8 };
  get s(): number { return Math.exp(this.zoom.x); }
  /** Office fit: the landing scale, the whole floor at the largest whole-device-pixel scale. */
  homeS = 1;
  /** One device pixel under the fit: the whole floor at a glance, with a dark band on each side (`officeRests`). */
  glanceS = 1;
  /** The office's farthest rest, about half the fit: an overview of the whole studio, small in the middle of the window. It is the
   *  last rest before Manhattan (and the first one on the way back). Equal to the glance on a floor too small to go farther crisply. */
  minS = 1;
  /** Manhattan, the whole island (issue #135): one zoom step out of the overview. The office shrinks on the way and dissolves into
   *  the island's picture, which keeps its own framing (city-link.ts). */
  get cityS(): number { return this.minS / CITY_STEP; }
  /** What the view keeps to until the person zooms or pans: the fit (the whole floor, where the app lands), the studio in full screen
   *  (`fill`), the room that has the focus (`room`, `focusBox`), or nothing. */
  framing: 'fit' | 'fill' | 'room' | 'free' = 'fit';
  /** The room kept framed while `framing` is `room`, in floor pixels (its back wall and plate included). */
  focusBox: Box | null = null;
  /** True while the view follows the fit; false once the person has zoomed or panned, or asked for the studio in full screen. */
  get auto(): boolean { return this.framing === 'fit'; }
  /** The office, in floor pixels: the floor where the agents walk and work (the elevator's lobby and its doors, the rooms, the
   *  corridors), without the sky and the building's margins. */
  office = { x0: 0, y0: 0, x1: 480, y1: 272 };
  /** Called when either zoom direction brings the view back to the office fit. */
  onFit: (() => void) | null = null;
  /** A zoom on its way to its scale `z1` (`GLIDE_MS`), from `z0`, `t` ms in; null at rest (pans alone glide on the springs). */
  private glide: { t: number; ms: number; z0: number; z1: number } | null = null;
  /** No zoom gliding and no pan settling on the springs: the camera does not move. */
  get resting(): boolean { return this.glide === null && Math.abs(this.zoom.x - this.zoom.to) < 1e-3 && Math.abs(this.cx.x - this.cx.to) < 1e-3 && Math.abs(this.cz.x - this.cz.to) < 1e-3; }
  /** The part of the window the floor is laid out and fitted for: the window less the frame that stays (the sidebar, the top bar).
   *  The panels lie over it and move nothing at the fit. */
  view(): { width: number; height: number } {
    return { width: Math.max(1, this.width - sideWidth()), height: Math.max(1, this.height - TOP_BAR) };
  }
  /** Scale (a whole number of device pixels) at which a floor of `fw` × `fh` internal pixels fits the view. */
  fitScale(fw: number, fh: number): number {
    const v = this.view();
    return fitScale(fw, fh, v.width, v.height, this.dpr);
  }
  /** True while the camera must stay in the office (a conversation is open). */
  locked: () => boolean = () => false;
  /** The rests below the glance, nearest first: the office's overview, then Manhattan (not while a conversation is open). */
  get stops(): number[] {
    const office = this.minS < this.glanceS - 1e-6 ? [this.minS] : [];
    return this.locked() ? office : [...office, this.cityS];
  }
  /** True while the camera's target is Manhattan. */
  get cityTarget(): boolean { return this.zoom.to < Math.log(this.minS) - 1e-6; }
  /** True while the camera shows something of the city (on its way out or back included): from the same reading as the lock
   *  screen's (`cityProgress`), so the city and the lock screen never disagree. */
  get inCity(): boolean { return this.cityProgress > 0; }
  /** How far the camera is on its way to Manhattan, by the logarithm of the scale: 0 at the overview and closer, 1 at Manhattan
   *  (exactly, at both rests: the picture there is the one at rest). */
  get cityProgress(): number {
    const out = Math.log(this.minS) - this.zoom.x, p = out / Math.log(CITY_STEP);
    return out <= 1e-6 ? 0 : p > 1 - 1e-9 ? 1 : p;
  }
  /** One zoom step in or out. `anchor` (CSS px in the window: the pointer of a wheel or a pinch, the stage's centre for the buttons) stays
   *  where it is on the screen, all along the glide, in a view the person frames closer than the fit; null: the window's centre. The
   *  fit and the rests below it centre the office (`frame`). Steps follow the targets, so a pan on its way goes on and quick steps add up. */
  zoomBy(factor: number, anchor: { x: number; y: number } | null): void {
    const s0 = Math.exp(this.zoom.to), x0 = this.cx.to, z0 = this.cz.to, next = zoomStep(s0, factor, this.glanceS, this.stops, this.dpr);
    this.zoomTo(next);
    if (anchor === null || this.auto || this.inCity || next < this.homeS - 1e-6 || !finite(anchor.x) || !finite(anchor.y)) return;
    const k = 1 / s0 - 1 / next;
    this.cx.to = x0 + (anchor.x - this.width / 2) * k / N.U; this.cz.to = z0 + (anchor.y - this.height / 2) * k / N.D;
    this.clampTarget();
  }
  /** Zooms to a scale; the fit and the rests below it centre the office (`frame`), and on the way to Manhattan the office keeps its
   *  overview's framing while it shrinks. Closer in, the view stays where the person put it. */
  zoomTo(next: number): void {
    this.framing = Math.abs(next - this.homeS) < 1e-6 || next < this.minS - 1e-6 ? 'fit' : 'free';
    if (this.auto) this.onFit?.();
    this.zoom.to = Math.log(next);
    if (next < this.homeS + 1e-6) this.frame(); else this.clampTarget();
  }
  /** The space the office is seen in (CSS px in the window): the stage between the open panels (without `panels`, the view: the
   *  window less the sidebar), less `FILL_ROOM` to its edges and `HUD_GAP` to the HUD's top band (the top bar). The tools bar and the
   *  zoom box below float over the office: they take no room, so the office is centred as if they were not there. */
  private stageBox(panels = true, clearBottom = false, room = FILL_ROOM, gap = HUD_GAP): { left: number; right: number; top: number; bottom: number } {
    const b = hudBands(), x0 = clamp(panels ? stageLeft() : sideWidth(), 0, this.width), x1 = panels ? clamp(stageWidth(), x0, this.width) : this.width;
    const left = x0 + room, right = Math.max(left, x1 - room);
    const top = Math.max(room, b.top + gap), bottom = Math.max(top, this.height - (clearBottom ? Math.max(room, b.bottom + gap) : room));
    return { left, right, top, bottom };
  }
  /** The camera's centre (floor px) that puts the middle of a box of the floor (the office by default) in the middle of `v`, at
   *  scale `s`. */
  private boxCentre(s: number, v: { left: number; right: number; top: number; bottom: number }, o: Box = this.office): { px: number; py: number } {
    return { px: (o.x0 + o.x1) / 2 + (this.width - v.left - v.right) / 2 / s, py: (o.y0 + o.y1) / 2 + (this.height - v.top - v.bottom) / 2 / s };
  }
  /** Where the office's rests put the camera (floor px) at scale `s`, the fit and below: the office centred in the space it is seen in,
   *  the whole floor kept in the window (`within`). At the fit that space spans the window's width, which a panel lies over without
   *  moving the office (the fit holds across panels and reflows); below it, the stage between the open panels, where the person zoomed. */
  private restCentre(s: number): { px: number; py: number } {
    const g = this.geom, c = this.boxCentre(s, this.stageBox(s < this.homeS - 1e-6));
    return { px: within(c.px, g.fw, this.width / 2 / s), py: within(c.py, g.fh, this.height / 2 / s) };
  }
  /** The studio in full screen (the square, the Office item, a conversation that closes): the whole floor, its window wall and its walls
   *  included, in the space it is seen in (the stage between the open panels, under the top bar), at the largest whole-device-pixel
   *  scale that leaves it `STUDIO_ROOM` of black on every side, centred in what remains. Between the overview and the closest zoom:
   *  only a space too small for the overview cuts it. A panel that opens, closes or is resized frames it again (`PixelWorld`). */
  fill(): void { this.frameBox({ x0: 0, y0: 0, x1: this.geom.fw, y1: this.geom.fh }, 'fill'); }
  /** A box of the floor (floor px) whole in the space it is seen in, centred, at the largest whole-device-pixel scale between the
   *  overview and the closest zoom: the studio in full screen (`fill`), or the room that has the focus (`room`), which also keeps clear
   *  of the toolbar and the zoom below (they would hide its front). Kept framed through panels and reflows until the person zooms or
   *  pans. */
  frameBox(o: Box, framing: 'fill' | 'room' = 'room'): void {
    const v = framing === 'fill' ? this.stageBox(true, false, STUDIO_ROOM, STUDIO_ROOM) : this.stageBox(true, true);
    const s = clamp(fitScale(o.x1 - o.x0, o.y1 - o.y0, v.right - v.left, v.bottom - v.top, this.dpr), this.minS, closestScale(this.homeS));
    const c = this.boxCentre(s, v, o);
    this.framing = framing;
    this.focusBox = framing === 'room' ? o : null;
    this.zoom.to = Math.log(s);
    this.cx.to = (c.px - this.geom.ox) / N.U; this.cz.to = (c.py - N.FY) / N.D;
    this.glideFromHere();
  }
  /** Frames again what the view keeps to (a panel moved, the window changed size): the studio in full screen or the focused room.
   *  False for the fit and a view the person framed, which keep their own rules. */
  reframe(): boolean {
    if (this.framing === 'fill') { this.fill(); return true; }
    if (this.framing === 'room' && this.focusBox !== null) { this.frameBox(this.focusBox); return true; }
    return false;
  }
  /** Starts a glide to the targets just set, from the picture as it is now (a glide under way included); nothing to do when the
   *  camera already shows them. A new scale starts one by itself (`update`); the studio in full screen starts one for its centre too. */
  private glideFromHere(): void {
    if (this.glide === null && this.zoom.x === this.zoom.to && this.cx.x === this.cx.to && this.cz.x === this.cz.to) return;
    const ms = GLIDE_MS * clamp(Math.sqrt(Math.abs(this.zoom.to - this.zoom.x) / Math.LN2), 1, 2);
    this.glide = { t: 0, ms, z0: this.zoom.x, z1: this.zoom.to };
  }
  /** Ends any glide at once: the camera shows its targets. */
  settle(): void { this.glide = null; this.cx.snap(); this.cz.snap(); this.zoom.snap(); }
  /** Looks at a point of the office; out in Manhattan, the camera first comes back to the office. */
  panTo(x: number, z: number): void {
    if (!finite(x) || !finite(z)) return;
    if (this.cityTarget) this.zoomTo(this.homeS);
    this.framing = 'free'; this.cx.to = x; this.cz.to = z; this.frame();
    this.easePan();
  }
  /** Brings a point of the floor into the view that panels leave free (`left` to `right`, CSS px) and the HUD's bands too (the top bar
   *  above, the toolbar and the zoom below), with `margin` around it: no move while it is there already, else the smallest pan that
   *  brings it in. Only a view the person framed (`free`) moves: the fit and the studio in full screen show it whole. */
  reveal(x: number, z: number, left: number, right: number, margin: number): void {
    if (!finite(x) || !finite(z) || this.framing !== 'free') return;
    const s = Math.exp(this.zoom.to), b = hudBands();
    const sx = this.width / 2 + (x - this.cx.to) * N.U * s, sy = this.height / 2 + (z - this.cz.to) * N.D * s;
    const lo = left + margin, hi = Math.max(lo, right - margin), top = b.top + margin, bottom = Math.max(top, this.height - b.bottom - margin);
    const dx = sx < lo ? sx - lo : sx > hi ? sx - hi : 0, dy = sy < top ? sy - top : sy > bottom ? sy - bottom : 0;
    if (dx === 0 && dy === 0) return;
    this.cx.to += dx / s / N.U; this.cz.to += dy / s / N.D; this.frame();
    this.easePan();
  }
  /** A pan asked during a glide eases over a fresh one rather than taking what is left of it (the springs wait for the glide's end). */
  private easePan(): void { if (this.glide !== null) { this.glide = null; this.glideFromHere(); } }
  /** Where the person may take the view (a drag, a scroll, a zoom under the pointer): anywhere over the floor, like a game map, the view
   *  showing at most a quarter of itself beyond the floor's edges. */
  clampTarget(): void {
    const s = Math.max(this.minS, Math.exp(this.zoom.to)), g = this.geom, hw = this.width / 2 / s, hh = this.height / 2 / s;
    const px = clamp(g.ox + this.cx.to * N.U, Math.min(hw, g.fw / 2) - hw / 2, Math.max(g.fw - hw, g.fw / 2) + hw / 2);
    const py = clamp(N.FY + this.cz.to * N.D, Math.min(hh, g.fh / 2) - hh / 2, Math.max(g.fh - hh, g.fh / 2) + hh / 2);
    this.cx.to = (px - g.ox) / N.U; this.cz.to = (py - N.FY) / N.D;
  }
  /** The framing the app gives a look. At the fit and the rests below it (the whole office, its overview, the way to Manhattan), the office
   *  centred (`restCentre`); closer in, the point asked (an agent, a room). Either way the view stays inside the floor where the floor is
   *  bigger, and the whole floor stays in the view where it is smaller (`within`): nothing pins the floor's top to the window's. */
  frame(): void {
    const s = Math.max(this.minS, Math.exp(this.zoom.to)), g = this.geom;
    const c = s < this.homeS - 1e-6 || this.framing === 'fit' ? this.restCentre(s)
      : { px: within(g.ox + this.cx.to * N.U, g.fw, this.width / 2 / s), py: within(N.FY + this.cz.to * N.D, g.fh, this.height / 2 / s) };
    this.cx.to = (c.px - g.ox) / N.U; this.cz.to = (c.py - N.FY) / N.D;
  }
  /** One frame of the camera. A new scale glides there (`GLIDE_MS`, a strong ease-out), whoever set it; along the way the picture moves
   *  as one, around the point of the screen that both ends share (the pointer, for a zoom under it), and it lands on the target exactly,
   *  a whole number of device pixels. Pans alone follow the springs. True when, with reduced motion, the camera cut to a new picture
   *  instead (the world dissolves from the last one). */
  update(dt: number): boolean {
    if (this.reduce) { const cut = this.glide !== null || this.zoom.x !== this.zoom.to; this.settle(); return cut; }
    if (this.zoom.to !== (this.glide?.z1 ?? this.zoom.x)) this.glideFromHere();
    const g = this.glide;
    if (g === null) { this.cx.step(dt, 140); this.cz.step(dt, 140); return false; }
    // The first step counts one frame at most: the time before the input (an idle frame rate's long interval) is no part of the glide.
    const p0 = Math.min(1, g.t / g.ms), z = this.zoom.x;
    g.t += Math.max(0, g.t === 0 ? Math.min(dt, 1 / 60) : dt) * 1000;
    const p = Math.min(1, g.t / g.ms);
    this.zoom.x = g.z0 + (g.z1 - g.z0) * easeOut(p);
    // The centre covers this frame's share of what is left, from wherever it is (a pan, a drag): the inverse scale's share,
    // which keeps one point of the screen still; the eased time's when the scale does not change.
    const rest = Math.exp(-z) - Math.exp(-g.z1), f = p >= 1 ? 1 : Math.abs(rest) > 1e-12 ? (Math.exp(-z) - Math.exp(-this.zoom.x)) / rest : (easeOut(p) - easeOut(p0)) / (1 - easeOut(p0));
    this.cx.x += (this.cx.to - this.cx.x) * f; this.cz.x += (this.cz.to - this.cz.x) * f;
    if (p >= 1) this.settle();
    return false;
  }
}
