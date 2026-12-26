// The puppet: body shapes and body painter.
// Everything is in cell coordinates, 24 x 32. The body axis is column 12 (12.5 in continuous coordinates).
// A frame is described by a key (Key): foot positions, arm paths, pelvis bounce, gaze.
// The painter lays down the parts in depth order, each with its selective outline.
//
// Rules held everywhere:
// - Single light, window side: it comes from the left of the image (`lit` = -1). A mirrored pose is painted
//   with `lit` = 1 and then flipped: the light never changes side.
// - No automatic rotation: a limb follows a path in regular steps (2 rows for 1 column,
//   or 2 columns for 1 row), with a constant width.
// - Legs stay parallel from the front and the back: a raised foot shortens the leg, it never crosses the other.
import { ACC, BAG, BOT, SHIRT, SHOE, SKIN, SLOT, TOP, type Mat } from './slots.ts';
import { Ix, Mask, paint, type Tone } from './ix.ts';
import { drawHead, type Face } from './head.ts';

export const CELL_W = 24;
export const CELL_H = 32;
const CX = 12;
/** Row of the sole outline: the character stands on the bottom edge of this row. */
export const GROUND = 30;
/**
 * Seated, the pelvis sits on this row: just above the set's seat, 9 texels from the floor.
 * The desk top is at 13 texels: row 17 still clears it, row 18 is below it.
 */
export const SEAT_HIP = 19;

export type MorphId = 'moyen' | 'elance' | 'rond' | 'menu' | 'carre';

export interface MorphDef {
  id: MorphId;
  label: string;
  headTop: number;
  shoulder: number;
  hip: number;
  /** Torso half-widths, from row `shoulder` to `hip - 1` (width = 2 hw + 1). */
  torso: readonly number[];
  /** Pelvis half-widths, starting at `hip`. */
  hips: readonly number[];
  /** Belly rows that overhang the pelvis. */
  overhang?: number;
  /** Profile: torso columns per row, relative to the axis: [back, belly]. */
  side: ReadonlyArray<readonly [number, number]>;
  sideHips: ReadonlyArray<readonly [number, number]>;
  /** Width of a front-facing leg, and its inner offset from the axis. */
  legW: number;
  legO: number;
  /** Width of a side-facing leg. */
  sideLeg: number;
  /** Inner column of the arm at the shoulder, then at rest. */
  armStart: number;
  armO: number;
  armW: number;
  /** Arm length, from shoulder to wrist. Every pose respects it to within 2 pixels. */
  armLen: number;
}

export const MORPHS: Readonly<Record<MorphId, MorphDef>> = {
  moyen: {
    id: 'moyen', label: 'Medium',
    headTop: 3, shoulder: 15, hip: 20,
    torso: [2, 3, 3, 3, 3],
    hips: [3, 3],
    side: [[-2, 1], [-3, 2], [-3, 2], [-3, 2], [-3, 1]],
    sideHips: [[-3, 2], [-3, 2]],
    legW: 3, legO: 1, sideLeg: 3, armStart: 4, armO: 4, armW: 2, armLen: 8,
  },
  elance: {
    id: 'elance', label: 'Slim',
    headTop: 0, shoulder: 12, hip: 17,
    torso: [1, 2, 2, 2, 2],
    hips: [2, 2],
    side: [[-2, 1], [-2, 1], [-2, 2], [-2, 1], [-2, 1]],
    sideHips: [[-2, 1], [-2, 1]],
    legW: 2, legO: 1, sideLeg: 2, armStart: 3, armO: 3, armW: 2, armLen: 8,
  },
  rond: {
    // Drooping shoulders, belly that overhangs at the waist, short legs.
    id: 'rond', label: 'Round',
    headTop: 4, shoulder: 16, hip: 22,
    torso: [2, 3, 4, 5, 5, 5],
    hips: [4, 4],
    overhang: 1,
    side: [[-3, 2], [-3, 3], [-3, 4], [-3, 5], [-3, 5], [-3, 5]],
    sideHips: [[-3, 3], [-3, 2]],
    legW: 4, legO: 1, sideLeg: 4, armStart: 4, armO: 6, armW: 2, armLen: 7,
  },
  menu: {
    id: 'menu', label: 'Petite',
    headTop: 4, shoulder: 16, hip: 20,
    torso: [1, 2, 2, 2],
    hips: [2, 3],
    side: [[-2, 1], [-2, 1], [-2, 2], [-2, 1]],
    sideHips: [[-2, 1], [-3, 1]],
    legW: 2, legO: 1, sideLeg: 2, armStart: 3, armO: 3, armW: 2, armLen: 7,
  },
  carre: {
    // Square shoulders, marked waist.
    id: 'carre', label: 'Square',
    headTop: 2, shoulder: 14, hip: 20,
    torso: [3, 4, 4, 3, 2, 2],
    hips: [3, 3],
    side: [[-3, 1], [-3, 2], [-3, 3], [-3, 2], [-2, 2], [-2, 2]],
    sideHips: [[-3, 2], [-3, 2]],
    legW: 3, legO: 1, sideLeg: 3, armStart: 5, armO: 5, armW: 2, armLen: 8,
  },
};

export const MORPH_IDS = Object.keys(MORPHS) as MorphId[];

export type BodyView = 's' | 'n' | 'e';

export interface Foot {
  /** In profile: how far the ankle is ahead of the pelvis. */
  x?: number;
  lift?: number;
  /** In profile: flat foot, heel on the ground with the toe raised, or resting on the toe. */
  kind?: 'flat' | 'heel' | 'toe' | 'tip';
}

type HandKind = 'rest' | 'fist' | 'key' | 'open' | 'palm' | 'flat' | 'none';

/** Waypoint of an arm: [column from the axis, row]. The column is that of the inner edge of the arm. */
type ArmPoint = readonly [number, number];

export interface Arm {
  /**
   * Path of the arm after the shoulder. Rows relative to the shoulder, or absolute with `abs`.
   * Without a path: arm at rest, shifted by `dx` and lengthened by `dy`. In profile, columns count towards the front.
   */
  path?: readonly ArmPoint[] | ((m: MorphDef) => readonly ArmPoint[]);
  dx?: number;
  dy?: number;
  abs?: boolean;
  hand?: HandKind;
  /** Arm placed behind the torso and the head. */
  behind?: boolean;
  /** The whole arm passes in front of the hair (`fore` layer). */
  over?: boolean;
  /** The arm passes under the head: seen from behind, the hand that rises to the face disappears behind it. */
  underHead?: boolean;
  /** Only the hand passes in front (it holds a box from underneath). */
  handFore?: boolean;
  /** Pixels left empty under the arm: the daylight between the elbow and the waist. [column, row relative to the shoulder]. */
  holes?: (m: MorphDef) => readonly ArmPoint[];
}

type Prop =
  /** Mug held by hand `hand` (0 or 1), shifted by (dx, dy). `steam`: steam phase, absent otherwise. `flip`: handle on the left. */
  | { kind: 'mug'; hand: number; dx: number; dy: number; steam?: number; flip?: boolean }
  /** Book seen in profile, held by the near hand: the cover and the edge of the pages. */
  | { kind: 'book'; y: number }
  /** Carried box, relative to the axis and the pelvis. */
  | { kind: 'carton'; dx: number; dy: number; behind?: boolean }
  /** Sleep bubble: `r` from 0 to 2. */
  | { kind: 'bubble'; x: number; y: number; r: number };

export interface Key {
  view: BodyView;
  /** Head: aligned with the body by default. `q`: three-quarter towards the right of the image, `p` towards the left. */
  head?: 's' | 'n' | 'e' | 'q' | 'p';
  /** Vertical bounce of the pelvis, torso and head. Positive: downwards. */
  bob?: number;
  /** Horizontal shift of the pelvis, torso and head. The legs stay in place. */
  sway?: number;
  /** Vertical shift of the shoulders and head only: breathing. */
  chest?: number;
  /** Horizontal shift of the shoulders and head only. */
  lean?: number;
  hdx?: number;
  hdy?: number;
  feet: readonly [Foot, Foot];
  arms: readonly [Arm, Arm];
  face?: Face;
  /** Seated: the pelvis drops to the height of the chair, the thigh comes towards the camera. */
  seated?: boolean;
  /** Fraction of the descent towards the chair: 1 seated, 0 standing. Transitions use it. */
  seatFrac?: number;
  /** Pelvis row, when the seat is not a chair's: the sofa. */
  hipRow?: number;
  /** Seated: legs crossed on the sofa. */
  crossed?: boolean;
  /** The torso turns towards the screen: the chest details slide by one pixel. */
  turn?: number;
  props?: readonly Prop[];
  /** Screen glow on the torso and the face: -1 or 1, the side of the screen. */
  glow?: number;
  /** Slumped on the desk, seen from the front or back: the back rounds, the head sinks between the shoulders. */
  slump?: boolean;
  /** Vertical shift of the whole frame: the jump. Copied as is into the pose table. */
  rootDy?: number;
  /** Trailing vector of the hair locks and the scarf, injected by the pose table. */
  trail?: readonly [number, number];
}

export interface Wear {
  /** Long-sleeved sweater. */
  sleeves?: boolean;
  /** Shirt with rolled-up sleeves. */
  shirt?: boolean;
  hoodie?: boolean;
  /** Closed suit jacket, shirt underneath. */
  jacket?: boolean;
  /** Blazer open over a t-shirt. */
  blazer?: boolean;
  /** Belted trench coat, down to the knee. */
  trench?: boolean;
  /** Double-breasted pea coat, mid-thigh. */
  caban?: boolean;
  tie?: boolean;
  badge?: boolean;
  scarf?: boolean;
  skirt?: boolean;
  /** Pencil skirt, straight down to the knee. */
  pencil?: boolean;
  /** Shoulder bag with a strap. */
  bag?: boolean;
  /** Takeaway cup. */
  cup?: boolean;
}

export interface Rendered {
  body: Ix;
  fore: Ix;
  headX: number;
  headY: number;
  headView: 's' | 'n' | 'e' | 'q' | 'p';
}

interface Ctx {
  m: MorphDef;
  k: Key;
  wear: Wear;
  ix: Ix;
  fore: Ix;
  lit: number;
  bob: number;
  sway: number;
  lean: number;
  chest: number;
  hipY: number;
  shoulderY: number;
  headX: number;
  headY: number;
  headView: 's' | 'n' | 'e' | 'q' | 'p';
  trail: readonly [number, number];
  hands: [[number, number], [number, number]];
}

const darker = (mat: Mat): Mat => ({ hi: mat.base, base: mat.lo, lo: mat.lo, line: mat.line });

const newMask = (): Mask => new Mask();

const legMat = (c: Ctx): Mat => (c.wear.skirt || c.wear.pencil ? SKIN : BOT);

const hasCoatSkirt = (w: Wear): boolean => !!(w.trench || w.caban);

/** How far the pelvis drops when seated, for this body shape. The round shape's belly overhangs: it sits one row lower. */
const seatDrop = (m: MorphDef): number => SEAT_HIP + (m.overhang ?? 0) - m.hip;

// ---------------------------------------------------------------------------------------------
// Paths: regular steps, never a Bresenham line.
// ---------------------------------------------------------------------------------------------

interface Step { o: number; y: number; mode: 'v' | 'h' }

/** Follows waypoints in 2:1 steps, then in a straight line for what remains. */
const route = (o0: number, y0: number, pts: readonly ArmPoint[]): Step[] => {
  const out: Step[] = [{ o: o0, y: y0, mode: 'v' }];
  let o = o0, y = y0;
  for (const [o1, y1] of pts) {
    const dx = o1 - o, dy = y1 - y;
    const sx = Math.sign(dx), sy = Math.sign(dy);
    const ax = Math.abs(dx), ay = Math.abs(dy);
    let steep = 0, shallow = 0;
    if (ax * 2 <= ay) steep = ax;
    else if (ay * 2 <= ax) shallow = ay;
    else {
      // Between the two slopes: 2:1 steps first, then 1:2, without ever overshooting the goal.
      steep = Math.min(Math.floor(ay / 2), ax, Math.max(0, Math.round((2 * ay - ax) / 3)));
      shallow = Math.min(ay - 2 * steep, Math.floor((ax - steep) / 2));
    }
    for (let i = 0; i < steep; i++) {
      y += sy;
      out.push({ o, y, mode: 'v' });
      y += sy;
      o += sx;
      out.push({ o, y, mode: 'v' });
    }
    for (let i = 0; i < shallow; i++) {
      o += sx;
      out.push({ o, y, mode: 'h' });
      o += sx;
      y += sy;
      out.push({ o, y, mode: 'h' });
    }
    while (y !== y1) { y += Math.sign(y1 - y); out.push({ o, y, mode: 'v' }); }
    while (o !== o1) { o += Math.sign(o1 - o); out.push({ o, y, mode: 'h' }); }
  }
  return out;
};

// ---------------------------------------------------------------------------------------------
// Shoes
// ---------------------------------------------------------------------------------------------

const shoeFront = (c: Ctx, side: number, a: number, w: number, foot: Foot, back: boolean): void => {
  const lift = foot.lift ?? 0;
  const top = GROUND - 2 - lift;
  const L = c.lit;
  const mask = newMask();
  mask.span(top, a, a + w - 1);
  if (lift > 0) {
    // Raised foot, seen foreshortened: it does not flare out, it stays under the leg.
    mask.span(top + 1, a, a + w - 1);
  } else {
    mask.span(top + 1, side < 0 ? a - 1 : a, side < 0 ? a + w - 1 : a + w);
  }
  paint(c.ix, mask, SHOE, {
    tone: (x, y, ma) => {
      if (back) return !ma.has(x, y + 1) ? SHOE.lo : SHOE.base;
      if (!ma.has(x - L, y)) return SHOE.lo;
      if (!ma.has(x, y - 1) && ma.has(x - L, y)) return SHOE.hi;
      if (!ma.has(x, y + 1) && lift === 0) return SHOE.lo;
      return SHOE.base;
    },
  });
};

/** Side-facing shoe, toe pointing right. `a`: ankle column. Four to five pixels long, heel under the leg. */
const shoeSide = (c: Ctx, a: number, foot: Foot, mat: Mat): void => {
  const lift = foot.lift ?? 0;
  const g = GROUND - 1 - lift;
  const h = a - Math.floor(c.m.sideLeg / 2);
  const mask = newMask();
  switch (foot.kind ?? 'flat') {
    case 'flat':
      mask.span(g - 1, h, a + 1);
      mask.span(g, h, a + 2);
      break;
    case 'heel':
      // Heel strike: the heel touches down, the toe lifts.
      mask.span(g - 2, a + 1, a + 2);
      mask.span(g - 1, h, a + 2);
      mask.span(g, h, a);
      break;
    case 'toe':
      // The back foot pushes off the toe, heel in the air.
      mask.span(g - 2, h, a);
      mask.span(g - 1, h, a + 1);
      mask.span(g, a, a + 2);
      break;
    case 'tip':
      // The passing foot, in the air, toe pointing down.
      mask.span(g - 1, h, a + 1);
      mask.span(g, a, a + 2);
      break;
  }
  const L = c.lit;
  paint(c.ix, mask, mat, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y + 1)) return mat.lo;
      if (!ma.has(x, y - 1) && ma.has(x - L, y)) return mat.hi;
      return mat.base;
    },
  });
};

// ---------------------------------------------------------------------------------------------
// Legs
// ---------------------------------------------------------------------------------------------

/** Left column of a leg, from the front: at hip width, in its place, whatever happens. */
const legCol = (m: MorphDef, side: number): number => (side < 0 ? CX - m.legO - m.legW + 1 : CX + m.legO);

const legFront = (c: Ctx, side: number, foot: Foot, back: boolean): void => {
  const m = c.m;
  const w = m.legW;
  const a = legCol(m, side);
  const lift = foot.lift ?? 0;
  const y0 = c.hipY + m.hips.length - 1;
  const ankY = GROUND - 3 - lift;
  const mask = newMask();
  for (let y = y0; y <= ankY; y++) mask.span(y, a, a + w - 1);
  const mat = legMat(c);
  const kneeY = Math.round((y0 + GROUND - 3) / 2);
  const L = c.lit;
  paint(c.ix, mask, mat, {
    tone: (x, y, ma) => {
      if (!ma.has(x - L, y)) return mat.lo;
      // The knee catches the light, on the window side only.
      if ((y === kneeY || y === kneeY - 1) && !ma.has(x + L, y)) return mat.hi;
      return mat.base;
    },
  });
  shoeFront(c, side, a, w, foot, back);
};

/** Seated from the front: the thigh comes towards the camera (foreshortened, lit from above), the calf stays in shadow. */
const seatedLegFront = (c: Ctx, side: number, foot: Foot, back: boolean): void => {
  const m = c.m;
  const w = m.legW;
  const a = legCol(m, side);
  const y0 = c.hipY + m.hips.length - 1;
  const ankY = GROUND - 3 - (foot.lift ?? 0);
  const kneeY = Math.min(ankY, y0 + 2);
  const mat = legMat(c);
  const L = c.lit;
  if (ankY > kneeY) {
    const shin = newMask();
    for (let y = kneeY; y <= ankY; y++) shin.span(y, a, a + w - 1);
    const dark = darker(mat);
    paint(c.ix, shin, dark, { tone: () => dark.base });
  }
  shoeFront(c, side, a, w, foot, back);
  const thigh = newMask();
  const ta = side < 0 ? a - 1 : a;
  for (let y = y0; y <= kneeY; y++) thigh.span(y, ta, ta + w);
  paint(c.ix, thigh, mat, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y + 1)) return mat.lo;
      if (!ma.has(x - L, y)) return mat.lo;
      if (!ma.has(x, y - 1)) return mat.hi;
      return mat.base;
    },
  });
};

/** Seated from the front or back: the backrest, the seat and the screen hide the legs. The pelvis drops down to the seat. */
const seatPelvis = (c: Ctx): void => {
  const m = c.m;
  if (c.wear.skirt || c.wear.pencil) return;
  const mask = newMask();
  const cx = CX + c.sway;
  const hw = m.hips[m.hips.length - 1];
  for (let y = c.hipY + m.hips.length; y <= c.hipY + 3; y++) mask.span(y, cx - hw, cx + hw);
  const L = c.lit;
  paint(c.ix, mask, BOT, { tone: (x, y, ma) => (!ma.has(x - L, y) || !ma.has(x, y + 1) ? BOT.lo : BOT.base) });
};

/** Seated in profile: thigh horizontal to the knee, calf vertical, foot flat under the desk top. */
const seatedLegSide = (c: Ctx, foot: Foot, far: boolean): void => {
  const m = c.m;
  const base = legMat(c);
  const mat = far ? darker(base) : base;
  const w = m.sideLeg;
  const knee = CX + c.sway + (far ? 7 : 6) + (foot.x ?? 0);
  const L = c.lit;
  const shin = newMask();
  for (let y = c.hipY + 3; y <= GROUND - 3; y++) shin.span(y, knee - w + 1, knee);
  const dark = darker(mat);
  paint(c.ix, shin, dark, { tone: (x, y, ma) => (!ma.has(x - L, y) ? dark.lo : dark.base) });
  shoeSide(c, knee - (w - 1 - Math.floor(w / 2)), foot, far ? darker(SHOE) : SHOE);
  const thigh = newMask();
  for (let y = c.hipY; y < c.hipY + 3; y++) thigh.span(y, CX + c.sway + m.sideHips[0][0], y === c.hipY ? knee - 1 : knee);
  paint(c.ix, thigh, mat, {
    tone: (x, y, ma) => (!ma.has(x, y + 1) ? mat.lo : !ma.has(x, y - 1) ? mat.hi : mat.base),
  });
};

/** Seated in profile, what covers the thighs: skirt, pencil skirt, coat flaps. `hang`: the fabric falls to the knee. */
const seatedLapSide = (c: Ctx, mat: Mat, reach: number, hang: number): void => {
  const m = c.m;
  const knee = CX + c.sway + reach;
  const back = CX + c.sway + m.sideHips[0][0];
  const mask = newMask();
  for (let y = c.hipY; y < c.hipY + 3; y++) mask.span(y, back, y === c.hipY ? knee - 1 : knee);
  for (let y = c.hipY + 3; y < c.hipY + 3 + hang; y++) mask.span(y, knee - 2, knee);
  paint(c.ix, mask, mat, {
    tone: (x, y, ma) => (!ma.has(x, y + 1) ? mat.lo : !ma.has(x, y - 1) ? mat.hi : mat.base),
  });
};

/** On the sofa: one leg crossed over the other, the foot dangles and fidgets. */
const seatedCrossed = (c: Ctx, back: boolean): void => {
  const m = c.m;
  const y0 = c.hipY + m.hips.length - 1;
  const mat = legMat(c);
  const L = c.lit;
  // Support leg, on the right of the image: knee, calf, foot resting.
  seatedLegFront(c, 1, c.k.feet[1], back);
  // Top leg: the thigh crosses the pelvis towards the right, the calf hangs in front of the knee.
  const swing = c.k.feet[0].x ?? 0;
  const kneeX = CX + m.legO + m.legW - 1;
  const shin = newMask();
  const sx = kneeX + 1 + swing;
  for (let y = y0 + 2; y <= y0 + 4; y++) shin.span(y, sx - 1, sx);
  const dark = darker(mat);
  paint(c.ix, shin, dark, { tone: () => dark.base });
  const shoe = newMask();
  shoe.span(y0 + 5, sx - 1, sx);
  shoe.span(y0 + 6, sx - 1, sx + 1);
  paint(c.ix, shoe, SHOE, {
    tone: (x, y, ma) => (!ma.has(x, y - 1) ? SHOE.hi : !ma.has(x, y + 1) ? SHOE.lo : SHOE.base),
  });
  const thigh = newMask();
  thigh.span(y0, CX - m.legO - m.legW, kneeX + 1);
  thigh.span(y0 + 1, CX - m.legO - m.legW + 1, kneeX + 1);
  paint(c.ix, thigh, mat, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y + 1)) return mat.lo;
      if (!ma.has(x - L, y)) return mat.lo;
      if (!ma.has(x, y - 1)) return mat.hi;
      return mat.base;
    },
  });
};

/** Side-facing leg: thigh and calf in regular steps, the knee bends forward. */
const legSide = (c: Ctx, foot: Foot, far: boolean): void => {
  const m = c.m;
  const hipRows = m.sideHips.length;
  const hipX = 12 + c.sway;
  const y0 = c.hipY + hipRows - 1;
  const lift = foot.lift ?? 0;
  // The stride follows the length of the leg: a short leg does not do the splits.
  const legRows = GROUND - 3 - y0;
  const stride = Math.min(1, legRows / 7);
  const ax = 12 + Math.round((foot.x ?? 0) * stride);
  const ay = GROUND - 3 - lift - ((foot.kind === 'heel' || foot.kind === 'toe') ? 1 : 0);
  const kneeY = Math.round((y0 + ay) / 2);
  // The knee falls slightly ahead of the hip-ankle line as soon as the leg bends.
  const bend = lift >= 2 ? 2 : 0;
  const kx = Math.round((hipX + ax) / 2) + bend;
  const w = m.sideLeg;
  const mask = newMask();
  const toLeft = (x: number): number => x - Math.floor(w / 2);
  const steps = route(toLeft(hipX), y0, [[toLeft(kx), kneeY], [toLeft(ax), ay]]);
  for (const s of steps) {
    if (s.mode === 'v') mask.span(s.y, s.o, s.o + w - 1);
    else for (let j = 0; j < w; j++) mask.add(s.o, s.y + j);
  }
  const base = legMat(c);
  const mat = far ? darker(base) : base;
  const L = c.lit;
  paint(c.ix, mask, mat, {
    tone: (x, y, ma) => {
      if (!ma.has(x - L, y)) return mat.lo;
      if (y === kneeY && !ma.has(x + L, y)) return mat.hi;
      return mat.base;
    },
  });
  shoeSide(c, ax, foot, far ? darker(SHOE) : SHOE);
};

// ---------------------------------------------------------------------------------------------
// Pelvis, skirts and coat flaps
// ---------------------------------------------------------------------------------------------

const hipsFront = (c: Ctx): void => {
  const m = c.m;
  if (c.wear.skirt || c.wear.pencil) return;
  const mask = newMask();
  const cx = CX + c.sway;
  m.hips.forEach((hw, i) => {
    mask.span(c.hipY + i, cx - hw, cx + hw);
  });
  const crotchY = c.hipY + m.hips.length - 1;
  const L = c.lit;
  paint(c.ix, mask, BOT, {
    tone: (x, y, ma) => {
      if (y === c.hipY) return BOT.lo;
      if (y === crotchY && x === cx) return BOT.line;
      if (!ma.has(x - L, y)) return BOT.lo;
      return BOT.base;
    },
  });
};

const hipsSide = (c: Ctx): void => {
  const m = c.m;
  if (c.wear.skirt || c.wear.pencil) return;
  const mask = newMask();
  m.sideHips.forEach(([b, f], i) => mask.span(c.hipY + i, CX + c.sway + b, CX + c.sway + f));
  const L = c.lit;
  paint(c.ix, mask, BOT, {
    tone: (x, y, ma) => {
      if (y === c.hipY) return BOT.lo;
      if (!ma.has(x - L, y)) return BOT.lo;
      return BOT.base;
    },
  });
};

/** Flared skirt: the legs mask stays underneath, the skirt follows the pelvis. */
const skirtFront = (c: Ctx): void => {
  const m = c.m;
  const mask = newMask();
  const hw0 = m.hips[0];
  const len = c.k.seated ? 3 : 4;
  const stepL = c.k.feet[0].lift ?? 0, stepR = c.k.feet[1].lift ?? 0;
  const cx = CX + c.sway;
  for (let i = 0; i <= len; i++) {
    const hw = hw0 + Math.ceil(i / 2.5);
    mask.span(c.hipY + i, cx - hw, cx + hw);
  }
  const L = c.lit;
  paint(c.ix, mask, BOT, {
    tone: (x, y, ma) => {
      if (y === c.hipY) return BOT.lo;
      if (!ma.has(x, y + 1)) return BOT.lo;
      if (!ma.has(x - L, y)) return BOT.lo;
      const dx = x - cx;
      // Pleats: two dark columns that open towards the hem, shifted according to the stride.
      if (y > c.hipY + 1 && dx === -2 - (stepL > stepR ? 1 : 0)) return BOT.lo;
      if (y > c.hipY + 1 && dx === 2 + (stepR > stepL ? 1 : 0)) return BOT.lo;
      return BOT.base;
    },
  });
};

const skirtSide = (c: Ctx): void => {
  const m = c.m;
  const mask = newMask();
  const [b0, f0] = m.sideHips[0];
  const len = c.k.seated ? 3 : 4;
  for (let i = 0; i <= len; i++) {
    const grow = Math.ceil(i / 2.5);
    mask.span(c.hipY + i, CX + c.sway + b0 - grow, CX + c.sway + f0 + grow);
  }
  const L = c.lit;
  paint(c.ix, mask, BOT, {
    tone: (x, y, ma) => {
      if (y === c.hipY) return BOT.lo;
      if (!ma.has(x, y + 1)) return BOT.lo;
      if (!ma.has(x - L, y)) return BOT.lo;
      return BOT.base;
    },
  });
};

/** Pencil skirt: straight, tight, down to the knee, a one-pixel slit. */
const pencilFront = (c: Ctx): void => {
  const m = c.m;
  const mask = newMask();
  const cx = CX + c.sway;
  const hw = Math.max(m.hips[0], m.legO + m.legW);
  const hemY = c.k.seated ? c.hipY + 3 : Math.round((c.hipY + GROUND - 3) / 2) + 1;
  for (let y = c.hipY; y <= hemY; y++) mask.span(y, cx - hw, cx + hw);
  const L = c.lit;
  paint(c.ix, mask, BOT, {
    tone: (x, y, ma) => {
      if (y === c.hipY) return BOT.lo;
      if (!ma.has(x, y + 1)) return BOT.lo;
      if (!ma.has(x - L, y)) return BOT.lo;
      if (x === cx - L && y >= hemY - 1) return BOT.lo;
      return BOT.base;
    },
  });
};

const pencilSide = (c: Ctx): void => {
  const m = c.m;
  const mask = newMask();
  const cx = CX + c.sway;
  const [b, f] = m.sideHips[0];
  const hemY = c.k.seated ? c.hipY + 3 : Math.round((c.hipY + GROUND - 3) / 2) + 1;
  for (let y = c.hipY; y <= hemY; y++) mask.span(y, cx + b, cx + f);
  const L = c.lit;
  paint(c.ix, mask, BOT, {
    tone: (x, y, ma) => {
      if (y === c.hipY) return BOT.lo;
      if (!ma.has(x, y + 1)) return BOT.lo;
      if (!ma.has(x - L, y)) return BOT.lo;
      return BOT.base;
    },
  });
};

/** Coat flaps, laid over the legs. The trench goes down to the knee, the pea coat to mid-thigh. */
const coatSkirtFront = (c: Ctx, back: boolean): void => {
  const m = c.m;
  const mask = newMask();
  const cx = CX + c.sway;
  const trench = !!c.wear.trench;
  const kneeY = Math.round((c.hipY + GROUND - 3) / 2);
  const hem = c.k.seated ? c.hipY + 3 : trench ? kneeY + 2 : Math.round((c.hipY + kneeY) / 2) + 1;
  const hw0 = Math.max(m.hips[0], m.legO + m.legW);
  const stepL = c.k.feet[0].lift ?? 0, stepR = c.k.feet[1].lift ?? 0;
  for (let y = c.hipY; y <= hem; y++) {
    const i = y - c.hipY;
    const flare = trench ? Math.floor(i / 4) : 0;
    let a = cx - hw0 - flare, b = cx + hw0 + flare;
    // The flap opens on the side of the leg that steps forward.
    if (y >= hem - 1) { if (stepL > stepR) a -= 0; if (stepR > stepL) b += 0; }
    mask.span(y, a, b);
  }
  const L = c.lit;
  paint(c.ix, mask, TOP, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y + 1)) return TOP.lo;
      if (!ma.has(x - L, y)) return TOP.lo;
      if (x === cx && (back || y > c.hipY)) return TOP.lo;
      return TOP.base;
    },
  });
};

const coatSkirtSide = (c: Ctx): void => {
  const m = c.m;
  const mask = newMask();
  const cx = CX + c.sway;
  const trench = !!c.wear.trench;
  const kneeY = Math.round((c.hipY + GROUND - 3) / 2);
  const hem = c.k.seated ? c.hipY + 3 : trench ? kneeY + 2 : Math.round((c.hipY + kneeY) / 2) + 1;
  const [b, f] = m.sideHips[0];
  for (let y = c.hipY; y <= hem; y++) {
    const flare = trench ? Math.floor((y - c.hipY) / 4) : 0;
    mask.span(y, cx + b - flare, cx + f + flare);
  }
  const L = c.lit;
  paint(c.ix, mask, TOP, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y + 1)) return TOP.lo;
      if (!ma.has(x - L, y)) return TOP.lo;
      return TOP.base;
    },
  });
};

// ---------------------------------------------------------------------------------------------
// Torso
// ---------------------------------------------------------------------------------------------

const torsoBottom = (c: Ctx): number => c.hipY - 1 + (c.m.overhang ?? 0);

const torsoRowsFront = (c: Ctx): Mask => {
  const m = c.m;
  const mask = newMask();
  const n = m.torso.length;
  const end = torsoBottom(c);
  for (let y = c.shoulderY; y <= end; y++) {
    const i = Math.min(n - 1, y - c.shoulderY);
    const t = n > 1 ? 1 - Math.min(1, i / (n - 1)) : 0;
    const cx = CX + c.sway + Math.round(c.lean * t);
    mask.span(y, cx - m.torso[i], cx + m.torso[i]);
  }
  return mask;
};

const torsoFront = (c: Ctx, back: boolean): void => {
  const mask = torsoRowsFront(c);
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  const glow = c.k.glow ?? 0;
  const L = c.lit;
  paint(c.ix, mask, TOP, {
    tone: (x, y, ma) => {
      if (y === bottom) return TOP.lo;
      if (!ma.has(x - L, y)) return TOP.lo;
      if (!ma.has(x, y - 1)) return TOP.hi;
      if (!ma.has(x + L, y) && y < top + 3) return TOP.hi;
      return TOP.base;
    },
  });
  if (c.m.overhang && !back) {
    // The belly casts a shadow on the belt: the row above catches the light.
    const cx = CX + c.sway;
    for (let x = cx - 3; x <= cx + 1; x++) if (mask.has(x, bottom - 2) && c.ix.at(x, bottom - 2) === TOP.base) c.ix.put(x, bottom - 2, TOP.hi);
  }
  const turn = c.k.turn ?? 0;
  const cx = CX + c.sway + Math.round(c.lean) + turn;
  if (glow && !back) {
    // The screen light licks the side of the chest turned towards it.
    for (let y = top + 1; y <= bottom - 1; y++) {
      const hw = c.m.torso[Math.min(c.m.torso.length - 1, y - top)];
      const x = CX + c.sway + glow * hw;
      if (mask.has(x, y)) c.ix.put(x, y, SLOT.TOP_GLOW);
    }
  }
  const w = c.wear;
  if (!back) {
    if (w.trench) trenchFront(c, cx, mask);
    else if (w.caban) cabanFront(c, cx, mask);
    else if (w.jacket) jacketFront(c, cx, mask);
    else if (w.blazer) blazerFront(c, cx, mask);
    else if (w.hoodie) hoodieFront(c, cx, back);
    else if (w.shirt) shirtFront(c, cx);
    else if (w.sleeves) {
      // Round sweater neckline: ribbed edge.
      for (let x = cx - 1; x <= cx + 1; x++) c.ix.put(x, top, TOP.lo);
    } else {
      // Round t-shirt neckline: the skin drops by one pixel.
      c.ix.put(cx, top, SLOT.SKIN_LO);
      c.ix.put(cx - 1, top, TOP.lo);
      c.ix.put(cx + 1, top, TOP.lo);
    }
    if (w.tie) tieFront(c, cx);
    if (w.badge) badgeFront(c, cx, false);
  } else {
    const bx = CX + c.sway + Math.round(c.lean);
    // Back: the shadow of the collar, nothing more.
    for (let x = bx - 1; x <= bx + 1; x++) c.ix.put(x, top, TOP.lo);
    if (w.jacket || w.blazer || w.caban || w.trench) {
      // Back slit and half-belt.
      for (let y = bottom - 1; y <= bottom; y++) c.ix.put(bx, y, TOP.lo);
      if (w.trench) {
        for (let x = bx - 3; x <= bx + 3; x++) if (mask.has(x, bottom - 1)) c.ix.put(x, bottom - 1, TOP.lo);
        c.ix.put(bx, bottom - 1, TOP.line);
      }
    }
    if (w.hoodie) hoodieFront(c, bx, true);
    if (w.badge) badgeFront(c, bx, true);
  }
};

/** Shirt: two-point collar, button placket. */
const shirtFront = (c: Ctx, cx: number): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  c.ix.put(cx, top, SLOT.SKIN_LO);
  c.ix.put(cx, top + 1, SLOT.SKIN_LO);
  c.ix.put(cx - 1, top, TOP.hi);
  c.ix.put(cx + 1, top, TOP.hi);
  c.ix.put(cx - 1, top + 1, TOP.hi);
  c.ix.put(cx + 1, top + 1, TOP.base);
  for (let y = top + 2; y <= bottom; y++) c.ix.put(cx, y, TOP.lo);
};

/** Hoodie: the hood rests on the shoulders, two uneven drawstrings, a belly pocket. */
const hoodieFront = (c: Ctx, cx: number, back: boolean): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  const L = c.lit;
  if (back) {
    const hood = newMask();
    hood.span(top - 1, cx - 2, cx + 2);
    hood.span(top, cx - 3, cx + 3);
    hood.span(top + 1, cx - 3, cx + 3);
    hood.span(top + 2, cx - 2, cx + 2);
    paint(c.ix, hood, TOP, {
      outline: (_x, y) => y >= top,
      tone: (x, y, ma) => {
        if (!ma.has(x, y + 1)) return TOP.lo;
        if (!ma.has(x - L, y)) return TOP.lo;
        if (!ma.has(x, y - 1)) return TOP.hi;
        return TOP.base;
      },
    });
    return;
  }
  // The thick collar around the neck.
  for (let x = cx - 3; x <= cx + 3; x++) if (c.ix.at(x, top) || Math.abs(x - cx) < 3) c.ix.put(x, top, TOP.hi);
  for (let x = cx - 2; x <= cx + 2; x++) c.ix.put(x, top + 1, x * -L > cx * -L ? TOP.base : TOP.hi);
  c.ix.put(cx, top, SLOT.SKIN_LO);
  c.ix.put(cx, top + 1, TOP.lo);
  // Drawstrings: light lilac, uneven lengths. Never two symmetrical fangs.
  c.ix.put(cx - 1, top + 2, TOP.hi);
  c.ix.put(cx - 1, top + 3, TOP.hi);
  c.ix.put(cx + 1, top + 2, TOP.hi);
  // Belly pocket.
  if (bottom - top >= 4) {
    for (let x = cx - 2; x <= cx + 2; x++) c.ix.put(x, bottom - 2, TOP.lo);
    c.ix.put(cx - 2, bottom - 1, TOP.lo);
    c.ix.put(cx + 2, bottom - 1, TOP.lo);
  }
};

/** Company badge at the end of a lanyard: a continuous V of a single shade, the little detail that says "office". */
const badgeFront = (c: Ctx, cx: number, back: boolean): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  if (back) {
    c.ix.put(cx - 1, top + 1, ACC.base);
    c.ix.put(cx, top + 1, ACC.base);
    c.ix.put(cx + 1, top + 1, ACC.base);
    return;
  }
  const by = Math.min(top + 3, bottom - 1);
  // The V: two one-pixel lines that meet at the badge.
  c.ix.put(cx - 2, top, ACC.base);
  c.ix.put(cx + 2, top, ACC.base);
  for (let y = top + 1; y < by; y++) {
    const off = Math.max(0, 2 - (y - top));
    c.ix.put(cx - Math.max(off, 1), y, ACC.base);
    c.ix.put(cx + Math.max(off, 1), y, ACC.base);
  }
  c.ix.put(cx - 1, by, SLOT.PAPER);
  c.ix.put(cx, by, SLOT.PAPER);
  c.ix.put(cx + 1, by, SLOT.PAPER_LO);
  c.ix.put(cx - 1, by + 1, SLOT.PAPER_LO);
  c.ix.put(cx, by + 1, SLOT.PAPER_LO);
  c.ix.put(cx + 1, by + 1, SLOT.PAPER_LO);
};

/** Closed jacket: a light V at the collar, never a T: the shirt edges fade out. Lapels, button, the hem covers the top of the pelvis. */
const jacketFront = (c: Ctx, cx: number, mask: Mask): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  const open = Math.min(3, bottom - top - 1);
  c.ix.put(cx - 1, top, SHIRT.base);
  c.ix.put(cx, top, SHIRT.lo);
  c.ix.put(cx + 1, top, SHIRT.lo);
  c.ix.put(cx - 1, top + 1, SHIRT.lo);
  c.ix.put(cx, top + 1, SHIRT.base);
  c.ix.put(cx + 1, top + 1, TOP.lo);
  c.ix.put(cx, top + 2, SHIRT.lo);
  for (const [x, y] of [[cx - 2, top], [cx + 2, top], [cx - 2, top + 1], [cx - 1, top + 2]] as const) {
    if (mask.has(x, y)) c.ix.put(x, y, TOP.hi);
  }
  if (mask.has(cx + 1, top + 2)) c.ix.put(cx + 1, top + 2, TOP.base);
  for (let y = top + open; y <= bottom; y++) c.ix.put(cx, y, TOP.lo);
  c.ix.put(cx, Math.min(bottom, top + open), SLOT.METAL);
  // Flaps: the jacket covers the top of the pelvis.
  const hemY = c.hipY;
  const hw = c.m.hips[0];
  for (let x = cx - hw; x <= cx + hw; x++) c.ix.put(x, hemY, x === cx ? TOP.line : TOP.lo);
};

/** Blazer open over a t-shirt: the two lapels stay apart all the way down, the t-shirt takes the shadow on the side opposite the window. */
const blazerFront = (c: Ctx, cx: number, mask: Mask): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  const hw = c.m.torso[2] >= 3 ? 1 : 0;
  const L = c.lit;
  for (let y = top; y <= bottom; y++) {
    for (let x = cx - hw; x <= cx + hw; x++) {
      const shadowSide = hw > 0 && x === cx - L * hw;
      c.ix.put(x, y, y === top ? SLOT.SKIN_LO : y === bottom || shadowSide ? SHIRT.lo : SHIRT.base);
    }
    // T-shirt neckline, and a lapel that catches the light only on the window side.
    if (y <= top + 2) {
      if (mask.has(cx - hw - 1, y)) c.ix.put(cx - hw - 1, y, TOP.hi);
      if (mask.has(cx + hw + 1, y)) c.ix.put(cx + hw + 1, y, y === top ? TOP.hi : TOP.base);
    }
  }
  const hemY = c.hipY;
  const hwH = c.m.hips[0];
  for (let x = cx - hwH; x <= cx + hwH; x++) if (Math.abs(x - cx) > hw) c.ix.put(x, hemY, TOP.lo);
};

/** Trench: collar, double-breasted buttoning, tied belt. */
const trenchFront = (c: Ctx, cx: number, mask: Mask): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  // Open collar and shirt scarf.
  c.ix.put(cx, top, SHIRT.lo);
  c.ix.put(cx, top + 1, SHIRT.base);
  if (mask.has(cx - 1, top)) c.ix.put(cx - 1, top, TOP.hi);
  if (mask.has(cx + 1, top)) c.ix.put(cx + 1, top, TOP.hi);
  if (mask.has(cx - 1, top + 1)) c.ix.put(cx - 1, top + 1, TOP.hi);
  if (mask.has(cx + 1, top + 1)) c.ix.put(cx + 1, top + 1, TOP.lo);
  // Crossed buttons, a single row visible at this size.
  c.ix.put(cx - 1, top + 2, TOP.lo);
  if (bottom - top > 3) c.ix.put(cx + 1, top + 2, TOP.lo);
  // Belt at the waist, offset buckle.
  const by = bottom;
  for (let x = cx - 5; x <= cx + 5; x++) if (mask.has(x, by)) c.ix.put(x, by, TOP.line);
  c.ix.put(cx + 1, by, SLOT.METAL);
  // The flap overlaps under the belt.
  for (let y = c.hipY; y <= c.hipY + 2; y++) c.ix.put(cx + 1, y, TOP.lo);
};

/** Pea coat: big collar, two rows of buttons. */
const cabanFront = (c: Ctx, cx: number, mask: Mask): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  c.ix.put(cx, top, SHIRT.lo);
  for (let x = cx - 2; x <= cx + 2; x++) if (x !== cx && mask.has(x, top)) c.ix.put(x, top, TOP.hi);
  c.ix.put(cx - 1, top + 1, TOP.hi);
  c.ix.put(cx, top + 1, TOP.hi);
  c.ix.put(cx + 1, top + 1, TOP.base);
  for (let y = top + 2; y <= bottom; y += 2) {
    c.ix.put(cx - 1, y, SLOT.METAL);
    c.ix.put(cx + 1, y, SLOT.METAL);
  }
};

/** Tie: a trapezoid knot, a two-pixel blade. No bar: never a cross. */
const tieFront = (c: Ctx, cx: number): void => {
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  // Shirt collar.
  c.ix.put(cx - 1, top, SHIRT.base);
  c.ix.put(cx + 1, top, SHIRT.lo);
  // The knot.
  c.ix.put(cx - 1, top + 1, ACC.hi);
  c.ix.put(cx, top + 1, ACC.base);
  c.ix.put(cx + 1, top + 1, ACC.lo);
  c.ix.put(cx, top, ACC.base);
  // The blade, which does not go lower than the jacket.
  for (let y = top + 2; y < bottom; y++) {
    c.ix.put(cx, y, ACC.base);
    c.ix.put(cx + 1, y, ACC.lo);
  }
  c.ix.put(cx, bottom, ACC.lo);
};

const torsoSide = (c: Ctx): void => {
  const m = c.m;
  const mask = newMask();
  const n = m.side.length;
  const end = torsoBottom(c);
  for (let y = c.shoulderY; y <= end; y++) {
    const i = Math.min(n - 1, y - c.shoulderY);
    const t = n > 1 ? 1 - Math.min(1, i / (n - 1)) : 0;
    const cx = CX + c.sway + Math.round(c.lean * t);
    const [b, f] = m.side[i];
    mask.span(y, cx + b, cx + f);
  }
  const glow = c.k.glow ?? 0;
  const L = c.lit;
  paint(c.ix, mask, TOP, {
    tone: (x, y, ma) => {
      if (y === end) return TOP.lo;
      if (!ma.has(x - L, y)) return TOP.lo;
      if (!ma.has(x, y - 1)) return TOP.hi;
      return TOP.base;
    },
  });
  if (glow) {
    for (let y = c.shoulderY + 1; y < end; y++) {
      for (let x = 23; x >= 0; x--) {
        if (mask.has(x, y)) { c.ix.put(x, y, SLOT.TOP_GLOW); break; }
      }
    }
  }
  const cx = CX + c.sway + Math.round(c.lean);
  const w = c.wear;
  const fr = (i: number): number => cx + m.side[Math.min(n - 1, i)][1];
  if (w.jacket || w.blazer || w.trench || w.caban) {
    // Lapel seen in profile and shirt peeking out at the collar.
    c.ix.put(fr(1), c.shoulderY + 1, SHIRT.base);
    c.ix.put(fr(1), c.shoulderY + 2, SHIRT.lo);
    c.ix.put(fr(1) - 1, c.shoulderY + 1, TOP.hi);
    c.ix.put(fr(1) - 1, c.shoulderY + 2, TOP.hi);
    c.ix.put(fr(1) - 1, c.shoulderY + 3, TOP.hi);
    if (w.trench) {
      for (let x = cx - 5; x <= cx + 5; x++) if (mask.has(x, end)) c.ix.put(x, end, TOP.line);
    }
    if (w.jacket || w.blazer) {
      const hw = m.sideHips[0];
      for (let x = cx + hw[0]; x <= cx + hw[1]; x++) c.ix.put(x, c.hipY, TOP.lo);
    }
  }
  if (w.shirt) {
    c.ix.put(fr(0), c.shoulderY, TOP.hi);
    c.ix.put(fr(1), c.shoulderY + 1, SLOT.SKIN_LO);
  }
  if (w.hoodie) {
    // The hood forms a bump behind the nape, the drawstring hangs in front.
    const hood = newMask();
    const [b] = m.side[0];
    hood.span(c.shoulderY - 1, cx + b, cx + b + 1);
    hood.span(c.shoulderY, cx + b - 1, cx + b + 2);
    hood.span(c.shoulderY + 1, cx + b - 1, cx + b + 2);
    hood.span(c.shoulderY + 2, cx + b - 1, cx + b + 1);
    paint(c.ix, hood, TOP, {
      tone: (x, y, ma) => (!ma.has(x, y + 1) ? TOP.lo : !ma.has(x - L, y) ? TOP.lo : !ma.has(x, y - 1) ? TOP.hi : TOP.base),
    });
    c.ix.put(fr(1), c.shoulderY + 2, TOP.hi);
    c.ix.put(fr(1), c.shoulderY + 3, TOP.hi);
  }
  if (w.badge) {
    c.ix.put(fr(1), c.shoulderY + 1, ACC.base);
    c.ix.put(fr(2), c.shoulderY + 2, ACC.base);
    c.ix.put(fr(3), c.shoulderY + 3, SLOT.PAPER);
    c.ix.put(fr(3), c.shoulderY + 4, SLOT.PAPER_LO);
  }
  if (w.tie) {
    // In profile, only a thin edge of the tie shows under the collar.
    c.ix.put(fr(1), c.shoulderY + 1, SHIRT.base);
    c.ix.put(fr(1), c.shoulderY + 2, ACC.base);
    c.ix.put(fr(2), c.shoulderY + 3, ACC.lo);
  }
};

// ---------------------------------------------------------------------------------------------
// Arms and hands
// ---------------------------------------------------------------------------------------------

/** Hand in the arm's frame of reference: `o` inner column of the wrist, direction given by the last step. */
const buildHand = (add: (o: number, y: number) => void, kind: HandKind, end: Step, prev: Step | undefined, w: number, profile = false): void => {
  if (kind === 'none') return;
  const up = prev ? end.y < prev.y : false;
  const horizontal = end.mode === 'h';
  const { o, y } = end;
  const dir = prev && horizontal ? Math.sign(end.o - prev.o) || 1 : 1;
  if (horizontal) {
    // Forearm lying flat: the hand extends the wrist, the thumb above.
    const hx = dir > 0 ? o + 1 : o - 1;
    const len = kind === 'fist' ? 2 : 3;
    for (let i = 0; i < len; i++) {
      for (let j = 0; j < w; j++) add(hx + dir * i, y + j);
    }
    if (kind === 'flat' || kind === 'open') add(hx, y - 1);
    return;
  }
  if (up) {
    if (kind === 'open') {
      // Open hand, 3 x 3, thumb towards the head.
      for (let j = 1; j <= 3; j++) for (let i = 0; i < 3; i++) add(o + i, y - j);
      add(o - 1, y - 2);
      return;
    }
    if (kind === 'palm') {
      for (let j = 1; j <= 2; j++) for (let i = 0; i < 3; i++) add(o + i, y - j);
      add(o - 1, y - 1);
      return;
    }
    const x0 = w >= 3 ? o : o - 1;
    for (let j = 1; j <= 2; j++) for (let i = 0; i < 3; i++) add(x0 + i, y - j);
    return;
  }
  if (kind === 'rest') {
    // Hand along the body: the thumb stands out by one pixel towards the inside. In profile, it faces forward.
    for (let i = profile ? 0 : -1; i < (profile ? w + 1 : w); i++) add(o + i, y + 1);
    for (let i = 0; i < w; i++) add(o + i, y + 2);
    return;
  }
  if (kind === 'open') {
    for (let j = 1; j <= 3; j++) for (let i = 0; i < 3; i++) add(o + i, y + j);
    add(o - 1, y + 2);
    return;
  }
  if (kind === 'palm') {
    for (let j = 1; j <= 2; j++) for (let i = 0; i < 3; i++) add(o + i, y + j);
    return;
  }
  // Fist or hand on the keyboard: three wide, two high.
  for (let j = 1; j <= 2; j++) for (let i = -1; i < w; i++) add(o + i, y + j);
};

const drawArm = (c: Ctx, index: number, side: number, a: Arm, far: boolean): void => {
  const m = c.m;
  const isSide = c.k.view === 'e';
  const w = a.over ? m.armW + 1 : m.armW;
  const ax = CX + c.sway + Math.round(c.lean);
  const y0 = c.shoulderY + 1;
  const o0 = isSide ? (far ? 0 : -1) : m.armStart;
  const raw = typeof a.path === 'function' ? a.path(m) : a.path;
  // In profile, the far arm stands out from the near arm: one pixel further, one pixel higher.
  const off = isSide && far && (a.abs || a.over) ? 1 : 0;
  const pts: ArmPoint[] = raw
    ? raw.map(([o, y]) => [o + off, (a.abs ? y : c.shoulderY + y) - off] as const)
    : [[(isSide ? o0 : m.armO) + (a.dx ?? 0), c.shoulderY + m.armLen + (a.dy ?? 0)]];
  const steps = route(o0, y0, pts);
  const colOf = (o: number): number => (side > 0 ? ax + o : ax - o);
  const stamp = (mask: Mask, s: Step): void => {
    if (s.mode === 'v') {
      for (let i = 0; i < w; i++) mask.add(colOf(s.o + i), s.y);
    } else {
      for (let j = 0; j < m.armW; j++) mask.add(colOf(s.o), s.y + j);
    }
  };

  const end = steps[steps.length - 1];
  const prev = steps[steps.length - 2];
  c.hands[index] = [colOf(end.o), end.y];

  const wear = c.wear;
  const fullSleeve = wear.sleeves || wear.jacket || wear.blazer || wear.hoodie || wear.trench || wear.caban;
  const sleeveFrac = fullSleeve ? 1 : wear.shirt ? 0.58 : 0.36;
  const cut = fullSleeve ? steps.length : Math.max(2, Math.round(steps.length * sleeveFrac));
  const topMat = far ? darker(TOP) : TOP;
  const skinMat = far ? darker(SKIN) : SKIN;

  const sleeve = newMask();
  const bare = newMask();
  steps.forEach((s, i) => stamp(i < cut ? sleeve : bare, s));
  const handMask = newMask();
  buildHand((o, y) => handMask.add(colOf(o), y), a.hand ?? 'rest', end, prev, w, isSide);

  const L = c.lit;
  const limbTone = (mat: Mat): Tone => (x, y, ma) => {
    if (!ma.has(x - L, y)) return mat.lo;
    if (!ma.has(x, y + 1) && ma.has(x + L, y)) return mat.lo;
    if (!ma.has(x, y - 1) && y <= y0 + 1) return mat.hi;
    return mat.base;
  };
  const holeCols = a.holes ? a.holes(m).map(([o, y]) => [colOf(o), c.shoulderY + y] as const) : [];
  const isHole = (x: number, y: number): boolean => holeCols.some(([hx, hy]) => hx === x && hy === y);

  const paintInto = (canvas: Ix, under: Ix | undefined, rowMin: number, edge: boolean): void => {
    const clip = (src: Mask): Mask => {
      if (rowMin <= -100) return src;
      const out = newMask();
      src.forEach((x, y) => { if (y >= rowMin) out.add(x, y); });
      return out;
    };
    const skinPart = clip(bare), sleevePart = clip(sleeve), handPart = clip(handMask);
    const visible = (x: number, y: number): boolean => y >= rowMin && !isHole(x, y);
    const headLine = (mat: Mat, edgeSlot: number) => (x: number, y: number): number => {
      // Arm in front of the head: the inner outline becomes a thin edge, so it never blends into the hair.
      if (!edge) return mat.line;
      const inner = side * (x - ax) >= 0 ? (sleevePart.has(x + side, y) || skinPart.has(x + side, y) || handPart.has(x + side, y)) : false;
      if (inner && y >= c.headY - 3 && y <= c.headY + 9) return edgeSlot;
      return mat.line;
    };
    if (!skinPart.isEmpty()) {
      paint(canvas, skinPart, skinMat, { under, outline: visible, tone: limbTone(skinMat), line: headLine(skinMat, SLOT.EDGE_SKIN) });
    }
    if (!sleevePart.isEmpty()) {
      paint(canvas, sleevePart, topMat, {
        under,
        outline: (x, y) => visible(x, y) && !skinPart.has(x, y) && !handPart.has(x, y),
        tone: limbTone(topMat),
        line: headLine(topMat, SLOT.EDGE_TOP),
      });
      if (!far) {
        // Wrist, or edge of a rolled-up sleeve: a clean hem.
        const last = steps[cut - 1];
        const tone = wear.shirt ? TOP.hi : TOP.lo;
        if (last.mode === 'v') {
          for (let i = 0; i < w; i++) if (last.y >= rowMin) canvas.put(colOf(last.o + i), last.y, tone);
        } else {
          for (let j = 0; j < w; j++) if (last.y + j >= rowMin) canvas.put(colOf(last.o), last.y + j, tone);
        }
      }
    }
    if (!handPart.isEmpty() && !a.handFore) {
      paint(canvas, handPart, skinMat, { under, outline: visible, tone: limbTone(skinMat), line: headLine(skinMat, SLOT.EDGE_SKIN) });
    }
    // Bare wrist: a fold of shadow separates the hand from the forearm, whatever its width.
    if (!fullSleeve && !skinPart.isEmpty() && end.mode === 'v' && (a.hand ?? 'rest') !== 'none' && end.y >= rowMin) {
      for (let i = 0; i < w; i++) if (canvas.at(colOf(end.o + i), end.y) === skinMat.base || canvas.at(colOf(end.o + i), end.y) === skinMat.hi) canvas.put(colOf(end.o + i), end.y, skinMat.lo);
    }
  };

  if (a.over) paintInto(c.fore, c.ix, -100, true);
  else paintInto(c.ix, undefined, -100, false);
  if (a.handFore) paint(c.fore, handMask, skinMat, { under: c.ix, tone: limbTone(skinMat) });
};

const armFront = (c: Ctx, side: number, a: Arm): void => {
  drawArm(c, side < 0 ? 0 : 1, side, a, false);
};

const armSide = (c: Ctx, a: Arm, far: boolean): void => {
  // The far arm, along the body, is hidden: its outlines must not stick out of the silhouette.
  if (far && !a.path && Math.abs(a.dx ?? 0) < 2) return;
  drawArm(c, far ? 0 : 1, 1, a, far);
};

// ---------------------------------------------------------------------------------------------
// Neck, scarf and body-related accessories
// ---------------------------------------------------------------------------------------------

const neck = (c: Ctx, view: BodyView): void => {
  const chin = c.headY + 10;
  const end = c.shoulderY;
  const cx = view === 'e' ? CX + c.sway + Math.round(c.lean) : c.headX + 5;
  for (let y = chin; y <= end; y++) {
    c.ix.put(cx - 1, y, SLOT.SKIN_LO);
    c.ix.put(cx, y, SLOT.SKIN_LO);
    c.ix.put(cx + 1, y, SLOT.SKIN_LO);
    if (y < end) {
      c.ix.put(cx - 2, y, SLOT.SKIN_LN);
      c.ix.put(cx + 2, y, SLOT.SKIN_LN);
    }
  }
};

/** Front scarf: a turn around the neck, a knot, two uneven tails. */
const scarfFront = (c: Ctx): void => {
  const y = c.headY + 10;
  const cx = c.headX + 5;
  const L = c.lit;
  const mask = newMask();
  mask.span(y, cx - 3, cx + 3);
  mask.span(y + 1, cx - 4, cx + 4);
  mask.span(y + 2, cx - 3, cx + 3);
  paint(c.ix, mask, ACC, {
    tone: (x, yy, ma) => {
      if (!ma.has(x, yy + 1)) return ACC.lo;
      if (!ma.has(x - L, yy)) return ACC.lo;
      if (!ma.has(x, yy - 1)) return ACC.hi;
      return ACC.base;
    },
  });
  // Long tail: it follows the body one frame late. Short tail right next to it.
  const [tx, ty] = c.trail;
  const long = newMask();
  const longLen = 6 + ty;
  const sx = cx - 2;
  for (let i = 0; i < longLen; i++) {
    const off = Math.round((tx * (i + 1)) / longLen);
    long.span(y + 3 + i, sx + off, sx + off + 1);
  }
  paint(c.ix, long, ACC, {
    tone: (x, yy, ma) => {
      if (!ma.has(x, yy + 1)) return ACC.hi;
      if (!ma.has(x - L, yy)) return ACC.lo;
      return ACC.base;
    },
  });
  const short = newMask();
  short.span(y + 3, cx + 1, cx + 2);
  short.span(y + 4, cx + 1, cx + 2);
  short.span(y + 5, cx + 1, cx + 2);
  paint(c.ix, short, ACC, { tone: (x, yy, ma) => (!ma.has(x, yy + 1) ? ACC.hi : !ma.has(x - L, yy) ? ACC.lo : ACC.base) });
  // The knot, a touch lighter.
  c.ix.put(cx, y + 2, ACC.hi);
  c.ix.put(cx + 1, y + 2, ACC.base);
};

/** Back scarf: only the turn around the neck shows. */
const scarfBack = (c: Ctx): void => {
  const y = c.headY + 10;
  const cx = c.headX + 5;
  const L = c.lit;
  const mask = newMask();
  mask.span(y, cx - 3, cx + 3);
  mask.span(y + 1, cx - 4, cx + 4);
  paint(c.ix, mask, ACC, {
    tone: (x, yy, ma) => {
      if (!ma.has(x, yy + 1)) return ACC.lo;
      if (!ma.has(x - L, yy)) return ACC.lo;
      if (!ma.has(x, yy - 1)) return ACC.hi;
      return ACC.base;
    },
  });
};

const scarfSide = (c: Ctx): void => {
  const y = c.headY + 10;
  const cx = c.headX + 4;
  const L = c.lit;
  const mask = newMask();
  mask.span(y, cx - 3, cx + 3);
  mask.span(y + 1, cx - 3, cx + 3);
  mask.span(y + 2, cx - 2, cx + 2);
  paint(c.ix, mask, ACC, {
    tone: (x, yy, ma) => {
      if (!ma.has(x, yy + 1)) return ACC.lo;
      if (!ma.has(x - L, yy)) return ACC.lo;
      if (!ma.has(x, yy - 1)) return ACC.hi;
      return ACC.base;
    },
  });
  // The tail floats behind in the direction of travel; at rest it hangs in front.
  const [tx, ty] = c.trail;
  const tail = newMask();
  if (tx !== 0) {
    const tailLen = 4 + ty;
    const sx = cx - 3;
    for (let i = 0; i < tailLen; i++) {
      const off = Math.round((tx * (i + 1)) / Math.max(1, tailLen - 1));
      tail.span(y + 2 + i, sx + off, sx + off + 1);
    }
  } else {
    for (let i = 0; i < 4; i++) tail.span(y + 3 + i, cx + 1, cx + 2);
  }
  paint(c.ix, tail, ACC, {
    tone: (x, yy, ma) => (!ma.has(x, yy + 1) ? ACC.hi : !ma.has(x - L, yy) ? ACC.lo : ACC.base),
  });
};

/** Shoulder bag with a strap: a one-pixel strap, the pocket on the left hip of the image. */
const bagFront = (c: Ctx, back: boolean): void => {
  if (c.k.seated) return;
  const m = c.m;
  const cx = CX + c.sway;
  const top = c.shoulderY;
  const bottom = torsoBottom(c);
  const L = c.lit;
  // Strap: goes down from the right shoulder of the image to the left hip, in regular steps.
  const hw = m.torso[Math.min(1, m.torso.length - 1)];
  const span = bottom - top;
  for (let i = 0; i <= span; i++) {
    const x = cx + hw - Math.round(((2 * hw) * i) / Math.max(1, span));
    c.ix.put(x, top + i, SLOT.BAG_LO);
  }
  const pouch = newMask();
  const px0 = cx - m.hips[0] - 3;
  const py0 = c.hipY;
  pouch.rect(px0, py0, 6, 4);
  paint(c.ix, pouch, BAG, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y + 1)) return BAG.lo;
      if (!ma.has(x - L, y)) return BAG.lo;
      if (!ma.has(x, y - 1)) return BAG.hi;
      if (y === py0 + 1 && !back) return BAG.lo;
      return BAG.base;
    },
  });
  if (!back) c.ix.put(px0 + 3, py0 + 1, SLOT.METAL);
};

const bagSide = (c: Ctx): void => {
  if (c.k.seated) return;
  const m = c.m;
  const cx = CX + c.sway;
  const L = c.lit;
  // In profile, the strap cuts across the torso and the pocket hangs on the hip, on the back side.
  for (let y = c.shoulderY; y < c.hipY; y++) c.ix.put(cx, y, SLOT.BAG_LO);
  const pouch = newMask();
  pouch.rect(cx + m.sideHips[0][0] - 2, c.hipY, 6, 4);
  paint(c.ix, pouch, BAG, {
    tone: (x, y, ma) => (!ma.has(x, y + 1) ? BAG.lo : !ma.has(x - L, y) ? BAG.lo : !ma.has(x, y - 1) ? BAG.hi : BAG.base),
  });
};

/** Takeaway cup: dark lid, coloured sleeve, held in the right hand of the image. */
const cupInHand = (c: Ctx): void => {
  if (c.k.seated) return;
  const [hx, hy] = c.hands[1];
  if (hy < c.shoulderY) return;
  const x = hx - 1, y = hy + 1;
  const rows = [
    '.lll.',
    'ltttl',
    'lpppl',
    'laaal',
    'lqqql',
    '.lll.',
  ];
  c.ix.rows(x, y - 1, rows, { l: SLOT.PAPER_LN, t: SLOT.PAPER_LO, p: SLOT.PAPER, q: SLOT.PAPER_LO, a: SLOT.ACC });
};

// ---------------------------------------------------------------------------------------------
// Hand-held accessories
// ---------------------------------------------------------------------------------------------

const MUG_MAP: Record<string, number> = {
  l: SLOT.MUG_LN, m: SLOT.MUG, d: SLOT.MUG_LO, c: SLOT.COFFEE,
};

/** 5 x 5 mug, dark outline, handle detached by two pixels, wisp of steam above. */
const drawMug = (t: Ix, x: number, y: number, steam: number | undefined, flip = false): void => {
  // Handle detached by two pixels; flipped when the hand holds the mug from the other side.
  const rows = [
    'lllll..',
    'lcccl..',
    'lmmmlll',
    'lmmml.l',
    'lmmdlll',
    'ldddl..',
    '.lll...',
  ];
  t.rows(x, y, flip ? rows.map((r) => [...r].reverse().join('')) : rows, MUG_MAP);
  if (steam !== undefined) {
    const s = steam % 2;
    const S = SLOT.STEAM;
    const b = flip ? x + 2 : x;
    t.put(b + 2 + s, y - 1, S);
    t.put(b + 3 - s, y - 2, S);
    t.put(b + 2 + s, y - 3, S);
  }
};

const drawProp = (c: Ctx, p: Prop): void => {
  if (p.kind === 'mug') {
    const [hx, hy] = c.hands[p.hand];
    drawMug(c.fore, Math.round(hx) + p.dx, Math.round(hy) + p.dy, p.steam, p.flip);
    return;
  }
  if (p.kind === 'book') {
    // In profile: the book opens towards the reader. Its cover in the foreground, the edge of the pages above.
    const [hx] = c.hands[1];
    c.fore.rows(hx - 1, p.y, [
      '...lll',
      '..lppl',
      '.lAaql',
      'lAaal.',
      'lbbl..',
      '.ll...',
    ], { l: SLOT.ACC_LN, A: SLOT.ACC_HI, a: SLOT.ACC, b: SLOT.ACC_LO, p: SLOT.PAPER, q: SLOT.PAPER_LO });
    return;
  }
  if (p.kind === 'bubble') {
    const t = c.fore;
    const S = SLOT.STEAM, Q = SLOT.STEAM_LO;
    const bx = c.headX + p.x, by = c.headY + p.y;
    if (p.r <= 0) {
      t.put(bx, by, S);
    } else if (p.r === 1) {
      t.rows(bx, by - 1, ['.S.', 'S.Q', '.Q.'], { S, Q });
    } else {
      t.rows(bx, by - 2, ['.SS.', 'S..Q', 'S..Q', '.QQ.'], { S, Q });
    }
    return;
  }
  const x = 12 + (c.k.sway ?? 0) + p.dx;
  const y = c.hipY + p.dy;
  drawCarton(p.behind ? c.ix : c.fore, x, y, c.k.view, c.m.armO + 3);
};

const CARTON_MAP: Record<string, number> = {
  l: SLOT.CARD_LN, H: SLOT.CARD_HI, c: SLOT.CARD, d: SLOT.CARD_LO, t: SLOT.TAPE,
  g: SLOT.LEAF, G: SLOT.LEAF_LO, p: SLOT.PAPER, q: SLOT.PAPER_LO, a: SLOT.ACC,
};

/** The box is centred on (x, y) in width: x is its central column, y its top row. */
const drawCarton = (t: Ix, x: number, y: number, view: BodyView, backHw: number): void => {
  if (view === 's') {
    t.rows(x - 7, y - 3, [
      '....g.g........',
      '...gGgGg..ppp..',
      '....Gg.G..pqp..',
      '.lllllllllllll.',
      'lHHHHHHttHHHHHl',
      'lccccccttccccdl',
      'lccccccttccccdl',
      'lccccccttccccdl',
      'lccccccttccccdl',
      'ldddddddddddddl',
      '.lllllllllllll.',
    ], CARTON_MAP);
  } else if (view === 'n') {
    // From behind, the box is in front of the body: same height as from the front, only its corners stick out past the elbows.
    const mask = newMask();
    mask.rect(x - backHw, y + 1, 2 * backHw + 1, 6);
    paint(t, mask, { hi: SLOT.CARD_HI, base: SLOT.CARD, lo: SLOT.CARD_LO, line: SLOT.CARD_LN }, {
      tone: (px, py, ma) => (!ma.has(px, py - 1) ? SLOT.CARD_HI : !ma.has(px, py + 1) ? SLOT.CARD_LO : !ma.has(px + 1, py) ? SLOT.CARD_LO : SLOT.CARD),
    });
  } else {
    t.rows(x - 5, y - 3, [
      '...g.g......',
      '..gGgGg.pp..',
      '...Gg.G.pq..',
      '.llllllllll.',
      'lHHHHHHHHHHl',
      'lcccccccccdl',
      'lcTTcccccccl'.replace('cl', 'dl'),
      'lcccccccccdl',
      'lcccccccccdl',
      'lddddddddddl',
      '.llllllllll.',
    ], { ...CARTON_MAP, T: SLOT.TAPE });
  }
};

// ---------------------------------------------------------------------------------------------
// Slumped, seen from the front or back: the back rounds, the head sinks between the shoulders
// ---------------------------------------------------------------------------------------------

const drawHump = (c: Ctx, t: Ix, top: number, bottom: number): void => {
  const L = c.lit;
  const hw = c.m.armO + 2;
  const back = newMask();
  for (let y = top; y <= bottom; y++) {
    const i = y - top;
    const w = i === 0 ? hw - 3 : i === 1 ? hw - 1 : hw;
    back.span(y, CX - w, CX + w);
  }
  paint(t, back, TOP, {
    tone: (x, y, ma) => {
      if (!ma.has(x - L, y)) return TOP.lo;
      if (!ma.has(x, y - 1)) return TOP.hi;
      if (!ma.has(x + L, y)) return TOP.hi;
      return TOP.base;
    },
  });
};

// ---------------------------------------------------------------------------------------------
// Assembling a frame
// ---------------------------------------------------------------------------------------------

export const renderKey = (m: MorphDef, k: Key, wear: Wear = {}, lit = -1): Rendered => {
  const seatFrac = k.seatFrac ?? (k.seated ? 1 : 0);
  const drop = k.hipRow !== undefined ? k.hipRow - m.hip : Math.round(seatDrop(m) * seatFrac);
  const bob = (k.bob ?? 0) + drop;
  const sway = k.sway ?? 0;
  const lean = k.lean ?? 0;
  const chest = k.chest ?? 0;
  const view = k.view;
  const headView = k.head ?? view;
  const hipY = m.hip + bob;
  const shoulderY = m.shoulder + bob + chest;
  const headY = m.headTop + bob + chest + (k.hdy ?? 0);
  const baseHeadX = view === 'e' ? CX - 4 : CX - 5;
  const headX = baseHeadX + sway + Math.round(lean) + (k.hdx ?? 0);
  const ix = new Ix();
  const fore = new Ix();
  const c: Ctx = {
    m, k, wear, ix, fore, lit, bob, sway, lean, chest, hipY, shoulderY, headX, headY, headView,
    trail: k.trail ?? [0, 0],
    hands: [[0, 0], [0, 0]],
  };
  const propsBehind = (k.props ?? []).filter((p) => p.kind === 'carton' && p.behind);
  const cartons = (k.props ?? []).filter((p) => p.kind === 'carton' && !p.behind);
  const propsFront = (k.props ?? []).filter((p) => p.kind !== 'carton');

  if (k.slump) {
    // The back breathes, the head no longer moves. From the front, the whole lower part is hidden by the screen. From behind, the shoulders pass in front of the nape.
    const breath = chest;
    if (view === 'n') {
      c.headY = m.headTop + bob + (k.hdy ?? 0);
      drawHead(ix, headX, c.headY, 'n', k.face, lit);
      drawHump(c, fore, c.headY + 9 + breath, c.headY + 17);
    } else {
      c.headY = m.headTop + bob + (k.hdy ?? 0);
      drawHump(c, ix, c.headY - 2 + breath, c.headY + 11);
      drawHead(ix, headX, c.headY, 's', k.face, lit);
    }
    for (const p of propsFront) drawProp(c, p);
    return { body: ix, fore, headX, headY: c.headY, headView: view === 'n' ? 'n' : 's' };
  }

  if (view === 'e') {
    armSide(c, k.arms[0], true);
    if (k.seated) {
      seatedLegSide(c, k.feet[0], true);
      seatedLegSide(c, k.feet[1], false);
    } else {
      legSide(c, k.feet[0], true);
      legSide(c, k.feet[1], false);
    }
    hipsSide(c);
    if (k.seated) {
      if (wear.pencil) seatedLapSide(c, BOT, 5, 0);
      if (wear.skirt) seatedLapSide(c, BOT, 6, 1);
      if (hasCoatSkirt(wear)) seatedLapSide(c, TOP, wear.trench ? 4 : 2, 0);
    } else {
      if (wear.pencil) pencilSide(c);
      if (wear.skirt) skirtSide(c);
      if (hasCoatSkirt(wear)) coatSkirtSide(c);
    }
    torsoSide(c);
    neck(c, 'e');
    if (wear.scarf) scarfSide(c);
    if (wear.bag) bagSide(c);
    drawHead(ix, headX, headY, headView, k.face, lit);
    for (const p of cartons) drawProp(c, p);
    armSide(c, k.arms[1], false);
    if (wear.cup) cupInHand(c);
  } else {
    const back = view === 'n';
    // Seen from behind, what is worn is in front of the body: it is laid down before everything else.
    for (const p of propsBehind) drawProp(c, p);
    if (k.arms[0].behind) armFront(c, -1, k.arms[0]);
    if (k.arms[1].behind) armFront(c, 1, k.arms[1]);
    if (k.crossed) seatedCrossed(c, back);
    else if (!k.seated) {
      legFront(c, -1, k.feet[0], back);
      legFront(c, 1, k.feet[1], back);
    }
    hipsFront(c);
    if (k.seated && !k.crossed) seatPelvis(c);
    if (wear.pencil) pencilFront(c);
    if (wear.skirt) skirtFront(c);
    if (hasCoatSkirt(wear)) coatSkirtFront(c, back);
    neck(c, view);
    torsoFront(c, back);
    if (wear.scarf) {
      if (back) scarfBack(c);
      else scarfFront(c);
    }
    if (k.arms[0].underHead) armFront(c, -1, k.arms[0]);
    if (k.arms[1].underHead) armFront(c, 1, k.arms[1]);
    drawHead(ix, headX, headY, headView, k.face, lit);
    for (const p of cartons) drawProp(c, p);
    if (!k.arms[0].behind && !k.arms[0].underHead) armFront(c, -1, k.arms[0]);
    if (!k.arms[1].behind && !k.arms[1].underHead) armFront(c, 1, k.arms[1]);
    if (wear.bag) bagFront(c, back);
    if (wear.cup) cupInHand(c);
  }
  for (const p of propsFront) drawProp(c, p);
  return { body: ix, fore, headX, headY, headView };
};
