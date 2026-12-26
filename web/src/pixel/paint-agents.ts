// The agents, their assistants and the avatar as painted on the floor: the character, its markers (brass when pointed at, the
// keyboard's frame, the orange corners of the open conversation), its branch's pennant, its AI's badge, and the dotted threads between
// agents of one branch. Apart from world.ts
// because painting only reads: the character, and what the world says of it this frame (`CastLook`).
import type { Session } from '../core/client.ts';
import { aiOf, asksNothing } from '../core/ai.ts';
import type { BranchMap } from '../sim/branches.ts';
import { leadOf, type CatPet, type PxAgent } from './agent.ts';
import * as N from './nyc.ts';
import { drawCat } from './paint-cat.ts';
import { RAMPS } from './palette.ts';
import type { SpriteCache } from './sprites.ts';
import { ASSISTANT_PLATES_S, type Tags } from './tags.ts';

/** What painting the characters reads of the world this frame, besides the characters themselves. */
export interface CastLook {
  T: any;
  /** The animation's clock (seconds). */
  t: number;
  /** On-screen scale (CSS px per world pixel): up close, every assistant wears its label. */
  s: number;
  /** Reduced motion: the cat's heart and puff stay still. */
  reduce: boolean;
  /** Agents put forward (hovering a toolbar tool): the others fade. Null: everyone. */
  spotlight: ReadonlySet<string> | null;
  /** Pointed at and chosen with the keyboard: they wear their marker; whose conversation is open wears the orange corners. */
  hoveredId: string | null;
  selectedId: string | null;
  focusedId: string | null;
  /** Option held: every agent that can be clicked wears its brass marker, as if pointed at. */
  reveal: boolean;
  /** The floor's branches (colour, group, two-writer alert), worked out when first asked for. */
  branches(): BranchMap;
  /** How many of its assistants each agent has at work: its "+N". */
  helpers: ReadonlyMap<string, number>;
  /** The engine's sessions: an agent's badge says its AI. */
  sessions: ReadonlyMap<string, Session>;
  /** A pat on the cat, under way. */
  catPet: CatPet | null;
}

/** Alert vermilion for a branch conflict, the same everywhere (pennant, thread, card); no pennant wears it as its own colour. */
const ALERT = RAMPS.brick[4];
const branchColorOf = (bm: BranchMap, id: string): string => bm.byId.get(id)?.style.color ?? RAMPS.stone[2];

/** An agent and its assistants go together: pointing at one puts the marker on the others. */
function linked(a: PxAgent, v: CastLook): boolean {
  const at = v.hoveredId;
  return at !== null && at !== a.id && leadOf(a.id) === leadOf(at);
}

/** A character, with what it wears over its head; it asks `tags` for its "+N", its label and its head's room. The cat has its own
 *  picture (paint-cat.ts). */
export function drawAgent(c: CanvasRenderingContext2D, a: PxAgent, v: CastLook, sprites: SpriteCache, tags: Tags): void {
  const { T, t } = v;
  if (a.kind === 'cat') { drawCat(c, T, a, t, v.catPet, v.reduce); return; }
  a.fade = v.spotlight !== null && a.kind !== 'player' && !v.spotlight.has(a.id) ? 0.28 : 1;
  if (a.alpha < 1) c.globalAlpha = Math.max(0, a.alpha) * a.fade; else c.globalAlpha = a.fade;
  const small = a.kind === 'sub';
  // Translucent (fading, or in the shadow of a spotlight): drawn directly, without its outline; the cached picture is drawn opaque,
  // outlined in ink so that the character stands out from the furniture and the floor.
  // An assistant is drawn scaled from its own picture (outlined there): drawn directly.
  if (small) N.assistantDraw(c, T, a, t);
  else if (c.globalAlpha === 1) sprites.draw(c, a, (k) => N.agentDraw(k, T, a, t), T.ink); else N.agentDraw(c, T, a, t);
  c.globalAlpha = 1;
  const X = N.sx(a.ux), Y = N.sy(a.uy), top = Y - (a.pose === 'sit' || a.pose === 'sofa' ? 22 : 25) + (small ? 4 : 0);
  // Screen glow on the face of an agent seated facing us (the screen is in front of them, camera side): its eyes, cheeks and chin.
  if (a.pose === 'sit' && a.face === 'S' && (a.cur === 'type' || a.cur === 'lean' || a.cur === 'wait' || a.cur === 'scratch')) {
    const glow = a.cur === 'scratch' ? RAMPS.brick[3] : T.code[0];
    c.globalAlpha = 0.28; if (small) N.R(c, X - 2, Y - 13, 4, 3, glow); else N.R(c, X - 3, Y - 15, 6, 3, glow); c.globalAlpha = 1;
  }
  const pointed = a.id === v.hoveredId || a.id === v.focusedId;
  const marked = pointed || v.reveal || linked(a, v);
  // A one-pixel ink keyline keeps the brass marker readable on pale oak, chalk desks and every rug.
  if (a.kind === 'player' || marked) {
    const y = top - (a.kind === 'player' ? 6 : 7) - Math.floor(t * 4) % 2;
    N.R(c, X - 2, y - 1, 5, 1, T.ink); N.R(c, X - 3, y, 7, 2, T.ink);
    N.R(c, X - 2, y + 2, 5, 1, T.ink); N.R(c, X - 1, y + 3, 3, 1, T.ink);
  }
  if (a.kind === 'player') {
    const b = Math.floor(t * 4) % 2;
    N.R(c, X - 2, top - 6 - b, 5, 1, T.brass[2]); N.R(c, X - 1, top - 5 - b, 3, 1, T.brass[0]); N.P(c, X, top - 4 - b, T.brass[1]);
  } else if (marked) {
    const b = Math.floor(t * 4) % 2;
    N.R(c, X - 1, top - 7 - b, 3, 1, T.brass[2]); N.R(c, X - 2, top - 6 - b, 5, 1, T.brass[0]); N.R(c, X - 1, top - 5 - b, 3, 1, T.brass[0]); N.P(c, X, top - 4 - b, T.brass[1]);
  }
  if (a.id === v.focusedId) {
    // The keyboard focus frame: brass, solid, it does not blink.
    const x0 = X - 9, x1 = X + 9, y0 = top - 3, y1 = Y + 3;
    N.R(c, x0, y0, x1 - x0 + 1, 1, T.brass[0]); N.R(c, x0, y1, x1 - x0 + 1, 1, T.brass[0]); N.R(c, x0, y0, 1, y1 - y0 + 1, T.brass[0]); N.R(c, x1, y0, 1, y1 - y0 + 1, T.brass[0]);
  }
  if (small && !a.gone && a.fade === 1 && (marked || v.s > ASSISTANT_PLATES_S - 0.01)) {
    tags.label(X, top, marked, a.id);
  }
  if (a.kind === 'session' && !a.gone) tags.head(X, top);
  if (a.kind === 'session') drawPennant(c, T, a, X, top, t, v.branches());
  // The agent that has assistants at work wears their count, unless its marker is up (pointed at, Option held).
  const helpers = v.helpers.get(a.id) ?? 0;
  if (helpers > 0 && !marked) tags.plate(`+${helpers}`, X, top);
  if (a.kind === 'session') {
    const sess = v.sessions.get(a.id);
    // Codex: turquoise square. Claude Code: small vermilion cross, in the same place. Generic, never logos. While it acts without
    // asking (bypass, Full access: issue 143) the badge sits on an ink-framed peach plate and turns vermilion.
    const codex = sess !== undefined && aiOf(sess) === 'codex', risky = sess !== undefined && asksNothing(sess);
    if (risky) { N.R(c, X + 3, top, 5, 5, T.ink); N.R(c, X + 4, top + 1, 3, 3, RAMPS.brick[5]); }
    const col = risky ? ALERT : T.code[codex ? 0 : 2];
    if (codex) { N.R(c, X + 4, top + 1, 3, 3, col); N.P(c, X + 5, top + 2, T.ink); }
    else { N.R(c, X + 5, top + 1, 1, 3, col); N.R(c, X + 4, top + 2, 3, 1, col); }
  }
}

/** Branch pennant to the left of the head: stable colour and shape per branch. Alert: it blinks and an exclamation mark rises. */
function drawPennant(c: CanvasRenderingContext2D, T: any, a: PxAgent, X: number, top: number, t: number, bm: BranchMap): void {
  const info = bm.byId.get(a.id);
  if (info === undefined) return;
  const px = X - 8, py = top + 1, blink = info.conflict && Math.floor(t * 4) % 2 === 0;
  c.globalAlpha = (a.alpha < 1 ? Math.max(0, a.alpha) : 1) * (a.fade ?? 1);
  N.R(c, px, py, 1, 9, T.ink); N.R(c, px + 1, py, 5, 4, T.ink);
  const col = blink ? ALERT : info.style.color;
  N.R(c, px + 1, py + 1, 4, 2, col); N.R(c, px + 1, py + 1, 4, 1, N.mix(col, RAMPS.stone[5], 0.25));
  if (info.style.swallow) { N.P(c, px + 4, py + 2, T.ink); N.P(c, px + 5, py + 1, T.ink); } else N.P(c, px + 5, py + 1, col);
  if (info.conflict) { N.R(c, px - 1, py - 6, 2, 3, ALERT); N.P(c, px - 1, py - 2, ALERT); }
  c.globalAlpha = 1;
}

/** The open conversation's corners: accent orange, outside the keyboard's frame, so both show at once (#136). The minimap marks the
 *  same agent in the same orange. */
export const SELECTED = RAMPS.brick[3];
/** The corners' picture is cached (#87) under one key: they are the same rectangles wherever the agent stands. */
const SELECTION = {};

/** Over the furniture, after the characters: four corner brackets, accent orange on an ink keyline, around the agent whose
 *  conversation is open (#136). Still, they never blink; read by their shape (four L's), unlike hover's arrow and the keyboard's full
 *  frame, which they sit outside of; thicker when the view is far, so they stay seen at every zoom. They go with the agent wherever
 *  it walks, the break room and back. */
export function drawSelection(c: CanvasRenderingContext2D, agents: ReadonlyMap<string, PxAgent>, v: CastLook, sprites: SpriteCache): void {
  const a = v.selectedId === null ? undefined : agents.get(v.selectedId);
  if (a === undefined || a.gone || a.kind === 'cat') return;
  const X = N.sx(a.ux), Y = N.sy(a.uy), top = Y - (a.pose === 'sit' || a.pose === 'sofa' ? 22 : 25) + (a.kind === 'sub' ? 4 : 0);
  // One to three floor pixels thick: about two screen pixels near the fit, still a clear mark at the farthest overview.
  const th = Math.max(1, Math.min(3, Math.round(2 / Math.max(v.s, 0.1)))), arm = 4 + 2 * th;
  // The orange's inner edge leaves its keyline and one pixel of air outside the keyboard's frame (X ± 9, top - 3 to Y + 3).
  const x0 = X - 11 - th, y0 = top - 5 - th, fx = 2 * X + 1, fy = top + Y + 1;
  // Each bar, mirrored into the four corners.
  const bar = (k: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, col: string): void => {
    N.R(k, x, y, w, h, col); N.R(k, fx - x - w, y, w, h, col); N.R(k, x, fy - y - h, w, h, col); N.R(k, fx - x - w, fy - y - h, w, h, col);
  };
  sprites.draw(c, SELECTION, (k) => {
    for (const [col, g] of [[v.T.ink as string, 1], [SELECTED, 0]] as const) {
      bar(k, x0 - g, y0 - g, arm + 2 * g, th + 2 * g, col); bar(k, x0 - g, y0 - g, th + 2 * g, arm + 2 * g, col);
    }
  });
}

/** Dotted thread between the agents of the same branch (red and moving in case of two writers). A few pixels per link, nothing more. */
export function drawBranchLinks(c: CanvasRenderingContext2D, agents: ReadonlyMap<string, PxAgent>, v: CastLook, now: number, vx0: number, vy0: number, vx1: number, vy1: number): void {
  if (v.spotlight !== null) return;
  const bm = v.branches(), t = v.t;
  const march = Math.floor(t * 6) % 3;
  for (const g of bm.groups) {
    const pts: { x: number; y: number }[] = [];
    for (const id of g.ids) {
      const a = agents.get(id);
      if (a === undefined || a.gone || a.holdUntil > now || a.pose !== 'sit') continue;
      pts.push({ x: N.sx(a.ux) - 7, y: N.sy(a.uy) - (a.pose === 'sit' ? 20 : 23) });
    }
    if (pts.length < 2) continue;
    pts.sort((p, q) => p.x - q.x || p.y - q.y);
    const col = g.conflict ? ALERT : branchColorOf(bm, g.ids[0]);
    c.globalAlpha = g.conflict ? 0.9 : 0.55;
    for (let k = 1; k < pts.length; k++) {
      const p = pts[k - 1], q = pts[k], dx = q.x - p.x, dy = q.y - p.y, len = Math.hypot(dx, dy);
      if (len > 90 || Math.max(p.x, q.x) < vx0 || Math.min(p.x, q.x) > vx1 || Math.max(p.y, q.y) < vy0 || Math.min(p.y, q.y) > vy1) continue;
      const step = g.conflict ? 2 : 3, n = Math.floor(len / step);
      for (let i = 0; i <= n; i++) {
        if (g.conflict && (i + march) % 3 === 0) continue;
        N.P(c, Math.round(p.x + (dx * i * step) / len), Math.round(p.y + (dy * i * step) / len), col);
      }
    }
    c.globalAlpha = 1;
  }
}
