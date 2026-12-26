// The office's picture: the floor baked once per plan, then each frame its furniture and characters sorted by depth, the light, the
// night's halos and the dust of new rooms, painted into a scene canvas laid on the window at the camera's scale. Apart from world.ts
// because painting keeps canvases and caches of its own, and reads the world only through what each frame hands it (`SceneFrame`).
import type { PxAgent } from './agent.ts';
import { BayWindow } from './bay-window.ts';
import * as N from './nyc.ts';
import { drawAgent, drawBranchLinks, drawSelection, type CastLook } from './paint-agents.ts';
import { bakePlan, type PixelPlan } from './plan.ts';
import { SpriteCache } from './sprites.ts';
import { Tags, type LabelHit } from './tags.ts';
import { settleProgress } from './zoom.ts';

const clamp = (v: number, a: number, b: number): number => Math.max(a, Math.min(b, v));

/** What a frame of the scene is painted from: the plan, the part in view, and the characters with what the world says of them. */
export interface SceneFrame extends CastLook {
  plan: PixelPlan;
  /** The window's top-left and bottom-right corners on the floor (floor px). */
  a0: { px: number; py: number };
  a1: { px: number; py: number };
  /** Someone walks or fades: the picture changes between two ticks. */
  moving: boolean;
  /** The rooms rising into the plan, and since when (ms); one that has risen leaves the map. */
  roomBorn: Map<string, number>;
  /** The agents and their assistants; the avatar and the cat, when there are. */
  agents: ReadonlyMap<string, PxAgent>;
  player: PxAgent | null;
  cat: PxAgent | null;
}

export class ScenePainter {
  /** The floor as baked for this plan and ambience, and the scene painted over it. */
  private readonly bg = document.createElement('canvas');
  private readonly scene = document.createElement('canvas');
  // The scene is drawn with thousands of small rectangles a frame (about 10,000 with 100 sessions): on a canvas kept in the page's
  // memory they cost a fraction of what the GPU process spends replaying them one by one (#77, 100 sessions at 60 fps: the GPU
  // process from 87 % of a core to 37 %, the whole app from 111 % to 60 %).
  private readonly sceneCtx = this.scene.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D;
  /** The composition a reflow dissolves from, and when the reflow came (-Infinity: none). */
  private readonly previousScene = document.createElement('canvas');
  private settledAt = -Infinity;
  /** The light of this ambience (nyc.ts's light model: its beams), and the dust floating in the beams. */
  private LM: any = null;
  private motes: { bm: any; u: number; v: number; s: number }[] = [];
  /** The animation tick and the visible span last painted: the same picture is never painted twice. */
  private lastTick = -1;
  private lastVis = '';
  private readonly bay = new BayWindow();
  private readonly sprites = new SpriteCache();
  private readonly tags = new Tags();

  /** Before a new plan: the composed floor is captured once. Reflows settle by a 180 ms dissolve, with no per-room rebaking in the loop;
   *  `reflow` false (the first plan of a floor) or reduced motion: no dissolve. */
  keep(reflow: boolean, reduce: boolean): void {
    if (reflow && !reduce) {
      this.previousScene.width = this.scene.width; this.previousScene.height = this.scene.height;
      this.previousScene.getContext('2d')?.drawImage(this.scene, 0, 0);
      this.settledAt = performance.now();
    } else this.settledAt = -Infinity;
  }
  /** A new plan or ambience: the light and its dust, the floor baked, the bay window's moving parts; the scene takes the floor's size. */
  bake(plan: PixelPlan, T: any): void {
    T.sideWins = plan.sideWins;
    this.LM = T.night ? { q: [], beams: [], along: () => 0, len: 1, fade: 1 } : N.lightModel(T);
    const mr = N.rng(99); this.motes = [];
    this.LM.beams.forEach((bm: any, i: number) => { if (i % 2 && T.sun === 'B') return; for (let k = 0; k < 4; k++) this.motes.push({ bm, u: mr(), v: mr(), s: 0.02 + mr() * 0.04 }); });
    this.bg.width = plan.fw; this.bg.height = plan.fh;
    bakePlan(this.bg.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D, T, plan, this.LM);
    this.bay.bake(plan, T, this.bg);
    this.scene.width = plan.fw; this.scene.height = plan.fh;
    this.lastVis = '';
  }
  /** The picture changed outside the scene's own clock (the window resized, a cabinet's look, the camera recovered): painted again. */
  invalidate(): void { this.lastVis = ''; }
  /** No reflow is dissolving any more. */
  settled(reduce: boolean): boolean { return settleProgress(performance.now() - this.settledAt, reduce) >= 1; }

  /** One frame of the scene, over the part in view; nothing is painted while the tick, the span and the characters stay the same. */
  paint(f: SceneFrame): void {
    const { plan, T, t, a0, a1 } = f, c = this.sceneCtx;
    const vx0 = Math.max(0, Math.floor(a0.px) - 24), vy0 = Math.max(0, Math.floor(a0.py) - 40), vx1 = Math.min(plan.fw, Math.ceil(a1.px) + 24), vy1 = Math.min(plan.fh, Math.ceil(a1.py) + 40);
    const tick = Math.floor(t * 8);
    const moving = f.moving;
    const vis = `${vx0},${vy0},${vx1},${vy1}`;
    const born = f.roomBorn.size > 0;
    if (tick === this.lastTick && vis === this.lastVis && !moving && !born) return;
    this.lastTick = tick; this.lastVis = vis;
    this.bay.live(plan.season, T, f.reduce, t, tick, vx0, vy0, vx1);
    c.save();
    c.beginPath(); c.rect(vx0, vy0, vx1 - vx0, vy1 - vy0); c.clip();
    this.bay.backdrop(c, this.bg, vx0, vy0, vx1, vy1);
    const now = performance.now();
    type Item = { k: number; o?: PixelPlan['objects'][number]; a?: PxAgent };
    const list: Item[] = [];
    for (const o of plan.objects) if (o.x1 >= vx0 && o.x0 <= vx1 && o.y1 >= vy0 && o.y0 <= vy1) list.push({ k: o.key, o });
    for (const a of f.agents.values()) {
      if (a.holdUntil > now) continue;
      // An assistant out of view is skipped: unlike the others, its drawing is made off the scene and read back.
      if (a.kind === 'sub') { const X = N.sx(a.ux), Y = N.sy(a.uy); if (X < vx0 - 12 || X > vx1 + 12 || Y < vy0 || Y - 40 > vy1) continue; }
      list.push({ k: a.uy, a });
    }
    if (f.player !== null) list.push({ k: f.player.uy, a: f.player });
    if (f.cat !== null) list.push({ k: f.cat.uy, a: f.cat });
    list.sort((p, q) => p.k - q.k);
    this.tags.begin();
    for (const it of list) {
      if (it.o !== undefined) {
        // The TV and the coffee machine's steam stand still with reduced motion (#137).
        const ot = f.reduce && it.o.moves === true ? 0 : t;
        const b = it.o.room !== undefined ? f.roomBorn.get(it.o.room) : undefined;
        if (b !== undefined) {
          const p = clamp((now - b) / 900, 0, 1);
          if (p >= 1) { f.roomBorn.delete(it.o.room as string); }
          else { const e = 1 - Math.pow(1 - p, 3); c.save(); c.globalAlpha = Math.min(1, p * 3); c.translate(0, Math.round(-(1 - e) * 14)); it.o.draw(c, ot); c.restore(); continue; }
        }
        if (it.o.still === true) c.drawImage(this.sprites.still(it.o, t), it.o.x0, it.o.y0); else { const o = it.o; this.sprites.draw(c, o, (k) => o.draw(k, ot)); }
      } else if (it.a !== undefined) drawAgent(c, it.a, f, this.sprites, this.tags);
    }
    drawBranchLinks(c, f.agents, f, now, vx0, vy0, vx1, vy1);
    drawSelection(c, f.agents, f, this.sprites);
    this.tags.drawPlates(c, T);
    this.tags.orderLabels();
    // Beams and dust in the light (mockup).
    for (const bm of this.LM.beams) {
      const [t1, t2] = bm.top, [b1, b2] = bm.bot, g = c.createLinearGradient((t1[0] + t2[0]) / 2, (t1[1] + t2[1]) / 2, (b1[0] + b2[0]) / 2, (b1[1] + b2[1]) / 2);
      const [r_, g_, bb] = N.rgb(T.sunTint); g.addColorStop(0, `rgba(${r_},${g_},${bb},${T.beamA})`); g.addColorStop(1, `rgba(${r_},${g_},${bb},0)`);
      c.fillStyle = g; c.beginPath(); c.moveTo(t1[0], t1[1]); c.lineTo(t2[0], t2[1]); c.lineTo(b1[0], b1[1]); c.lineTo(b2[0], b2[1]); c.closePath(); c.fill();
    }
    for (const m of this.motes) { const uu = (m.u + t * m.s) % 1, v = (m.v + Math.sin(t * 0.7 + m.u * 9) * 0.05 + 1) % 1, [t1, t2] = m.bm.top, [b1, b2] = m.bm.bot; const ax = t1[0] + (t2[0] - t1[0]) * v, ay = t1[1] + (t2[1] - t1[1]) * v, bx = b2[0] + (b1[0] - b2[0]) * v, by = b2[1] + (b1[1] - b2[1]) * v; if (Math.floor(t * 4 + m.u * 10) % 3) N.P(c, ax + (bx - ax) * uu, ay + (by - ay) * uu, T.sunTint); }
    // At night, the slab drops a tone (the city stays vivid behind the bay window); screens make halos.
    if (T.night === true) { c.globalAlpha = 0.24; c.fillStyle = T.shadow; c.fillRect(vx0, Math.max(vy0, N.FY), vx1 - vx0, vy1 - Math.max(vy0, N.FY)); c.globalAlpha = 1; }
    // Evening and night: warm halo of lit screens around working agents.
    if (T.night === true || T.sun === 'B') {
      c.globalCompositeOperation = 'lighter';
      const [r_, g_, b_] = N.rgb(T.code[0]);
      for (const a of f.agents.values()) {
        if (a.pose !== 'sit' || (a.cur !== 'type' && a.cur !== 'lean' && a.cur !== 'wait' && a.cur !== 'scratch')) continue;
        const X = N.sx(a.ux), Y = N.sy(a.uy) - (a.face === 'S' ? 12 : 16), rr = T.night === true ? 18 : 12;
        if (X < vx0 - rr || X > vx1 + rr || Y < vy0 - rr || Y > vy1 + rr) continue;
        const g = c.createRadialGradient(X, Y, 0, X, Y, rr);
        g.addColorStop(0, `rgba(${r_},${g_},${b_},${T.night === true ? 0.16 : 0.08})`); g.addColorStop(1, `rgba(${r_},${g_},${b_},0)`);
        c.fillStyle = g; c.fillRect(X - rr, Y - rr, rr * 2, rr * 2);
      }
      c.globalCompositeOperation = 'source-over';
    }
    // Dust from rooms under construction.
    for (const [id, b] of f.roomBorn) {
      const r = plan.rooms.get(id), p = (now - b) / 900; if (r === undefined || p > 0.8) continue;
      const rr = N.rng(id.length * 7 + Math.floor(p * 10));
      c.globalAlpha = 0.7 * (1 - p);
      for (let i = 0; i < 24; i++) N.P(c, N.sx(r.x + rr() * r.w), N.sy(r.z + r.d) - rr() * 12 * (1 + p * 2), T.cream);
      c.globalAlpha = 1;
    }
    c.restore();
  }

  /** Lays the scene on the window (K device px per floor pixel, the floor's origin at ox, oy), at `alpha` over the city; a reflow
   *  dissolves from the composition before it; then the assistants' labels, on their own grid. `placed`: the labels laid. */
  lay(ctx: CanvasRenderingContext2D, K: number, ox: number, oy: number, alpha: number, reduce: boolean, T: any, dpr: number, placed: LabelHit[]): void {
    ctx.setTransform(K, 0, 0, K, ox, oy);
    ctx.globalAlpha = alpha;
    ctx.drawImage(this.scene, 0, 0);
    // A reflow dissolves from the captured previous composition (180 ms); the buffer is released afterwards.
    const settle = settleProgress(performance.now() - this.settledAt, reduce);
    if (settle < 1) { ctx.globalAlpha = alpha * (1 - settle); ctx.drawImage(this.previousScene, 0, 0); }
    else if (this.previousScene.width > 1) { this.previousScene.width = 1; this.previousScene.height = 1; }
    ctx.globalAlpha = 1;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    this.tags.drawLabels(ctx, K, ox, oy, alpha, T, dpr, placed);
  }
}
