// The head and face: placed pixel by pixel, in rows of characters.
// Shelltown signature: eyes without whites, a line two pixels tall, placed on the lit plane of the face.
// No muzzle or mouth corners: a single shadow pixel for the nose, shifted to the shadow side, and a mouth that changes clearly.
// The light always comes from the same side (the window): `lit` is -1 when it arrives from the left of the final image.
// A mirrored pose is drawn with `lit = 1`, then flipped: the light stays on the left.
import { SLOT } from './slots.ts';
import { Ix } from './ix.ts';

type EyeKind = 'open' | 'closed' | 'half' | 'happy' | 'wide' | 'blink';
type MouthKind = 'smile' | 'flat' | 'open' | 'o' | 'wide' | 'yawnS' | 'yawn' | 'yawnBig' | 'talk' | 'grin' | 'sip' | 'hidden';

export interface Face {
  eyes?: EyeKind;
  /** Gaze, in pixels: -1 toward the left of the screen, 1 toward the right. */
  look?: number;
  /** Vertical gaze: 1 downward, -1 upward. */
  lookY?: number;
  mouth?: MouthKind;
  brow?: 'calm' | 'up' | 'worry' | 'focus' | 'none';
  /** Screen glow on the face: side -1 or 1 of the screen, 2 screen in front, 0 no glow. */
  glow?: number;
  blush?: boolean;
  /** Head tilted back (-1) or lowered (1): the features slide by one pixel. */
  tilt?: number;
  /** No nose (front view). */
  noNose?: boolean;
}

const HEAD_W = 11;

const MAP: Record<string, number> = {
  l: SLOT.SKIN_LN,
  H: SLOT.SKIN_HI,
  S: SLOT.SKIN,
  D: SLOT.SKIN_LO,
};

// An egg rather than a square: the jaw narrows from row 8.
// The lit plane covers forehead, cheekbones and bridge of the nose; the flank opposite the window drops a notch.
const FRONT = [
  '...lllll...',
  '.llHHHHHll.',
  '.lHHHHHHSl.',
  'lHHHHHHHHSl',
  'lHHHHHHHHSl',
  'lHHHHHHHHDl',
  'lSHHHHHHHDl',
  'lSHHHHHHSDl',
  '.lSHHHHSDl.',
  '..lSSSSDl..',
  '...lllll...',
];

// Same face, light on the other side: used for the poses flipped afterwards.
const mirrorRows = (rows: readonly string[]): string[] => rows.map((r) => [...r].reverse().join(''));
const FRONT_R = mirrorRows(FRONT);

const BACK = [
  '...lllll...',
  '.llHHHHHll.',
  '.lHHHHHHSl.',
  'lHHHHHHHSSl',
  'lHHHHHHSSSl',
  'lHHHHHSSSDl',
  'lSSSSSSSSDl',
  'lSSSSSSSSDl',
  '.lSSSSSSDl.',
  '..lDDDDDl..',
  '...lllll...',
];
const BACK_R = mirrorRows(BACK);

// Profile facing right. The light arrives from behind: the forehead keeps its lit plane, the nose stays crisp.
const SIDE = [
  '...llllll...',
  '.llHHHHHHl..',
  '.lHHHHHHHHl.',
  'lHHHHHHHHSl.',
  'lHHHHHHHHSl.',
  'lHHHHHHHHSl.',
  'lSHHHHHHHHSl',
  'lSHHHHHHHSSl',
  '.lSHHHHHHSl.',
  '..lSSSSSSl..',
  '...llllll...',
];

// The same profile, light from the front: it will be flipped afterwards (walking to the left).
const SIDE_R = [
  '...llllll...',
  '.llSHHHHHl..',
  '.lSHHHHHHHl.',
  'lSHHHHHHHHl.',
  'lSHHHHHHHHl.',
  'lSHHHHHHHHl.',
  'lDSHHHHHHHHl',
  'lDSHHHHHHHHl',
  '.lDSHHHHHHl.',
  '..lDSSSSHl..',
  '...llllll...',
];

// Three-quarter view toward the right: the near ear on the left, the face slides toward the right edge.
const QUARTER = [
  '...lllll...',
  '.llHHHHHll.',
  '.lHHHHHHSl.',
  'lSHHHHHHHSl',
  'lSHHHHHHHSl',
  'lSHHHHHHHHl',
  'lSSHHHHHHHl',
  'lDSHHHHHHSl',
  '.lDSHHHHHl.',
  '..lDSSSSl..',
  '...lllll...',
];

const QUARTER_R = [
  '...lllll...',
  '.llSHHHHll.',
  '.lSHHHHHHl.',
  'lDSHHHHHHHl',
  'lDSHHHHHHHl',
  'lDSHHHHHHHl',
  'lDSHHHHHHHl',
  'lDSHHHHHHHl',
  '.lDSHHHHHl.',
  '..lDSHHHHl..'.slice(0, 11),
  '...lllll...',
];

export type DrawnHeadView = 's' | 'n' | 'e' | 'q' | 'p';

/**
 * Draws a head. `w` is obtained by drawing it with `lit = 1`, then flipping the cell.
 * `p`: the three-quarter view `q` mirrored, with the light restored.
 */
export const drawHead = (ix: Ix, x: number, y: number, view: DrawnHeadView, face: Face = {}, lit = -1): void => {
  if (view === 'p') {
    const tmp = new Ix();
    const mirrored: Face = { ...face, look: face.look ? -face.look : face.look, glow: face.glow ? -face.glow : face.glow };
    drawHead(tmp, 14 - x, y, 'q', mirrored, -lit);
    ix.over(tmp.flipped());
    return;
  }
  if (view === 'n') {
    ix.rows(x, y, lit < 0 ? BACK : BACK_R, MAP);
    ear(ix, x - 1, x, y + 5);
    ear(ix, x + HEAD_W, x + HEAD_W - 1, y + 5);
    return;
  }
  if (view === 's') {
    ix.rows(x, y, lit < 0 ? FRONT : FRONT_R, MAP);
    ear(ix, x - 1, x, y + 5);
    ear(ix, x + HEAD_W, x + HEAD_W - 1, y + 5);
    drawFaceFront(ix, x, y, face, 0, lit);
    return;
  }
  if (view === 'q') {
    ix.rows(x, y, lit < 0 ? QUARTER : QUARTER_R, MAP);
    ear(ix, x - 1, x, y + 5);
    drawFaceFront(ix, x, y, face, 1, lit);
    return;
  }
  ix.rows(x, y, lit < 0 ? SIDE : SIDE_R, MAP);
  // Profile ear: 2 x 3, set back, skin colour, no inner outline.
  const a = lit < 0 ? SLOT.SKIN : SLOT.SKIN_LO;
  ix.put(x + 2, y + 5, SLOT.SKIN);
  ix.put(x + 3, y + 5, a);
  ix.put(x + 2, y + 6, SLOT.SKIN);
  ix.put(x + 3, y + 6, SLOT.SKIN_LO);
  ix.put(x + 2, y + 7, SLOT.SKIN_LO);
  ix.put(x + 3, y + 7, SLOT.SKIN_LO);
  drawFaceSide(ix, x, y, face);
};

/** Ear seen from the front or back: the edge of the head opens on a pixel of skin, the outline passes outside. */
const ear = (ix: Ix, outer: number, inner: number, y: number): void => {
  ix.put(inner, y, SLOT.SKIN);
  ix.put(inner, y + 1, SLOT.SKIN);
  ix.put(outer, y, SLOT.SKIN_LN);
  ix.put(outer, y + 1, SLOT.SKIN_LN);
};

/** Eyes of a front face (`turn` 0) or three-quarter face (`turn` 1). */
const drawEyes = (ix: Ix, xl: number, xr: number, ey: number, f: Face): void => {
  const eyes = f.eyes ?? 'open';
  const mid = (xl + xr) / 2;
  for (const ex of [xl, xr]) {
    const out = ex < mid ? -1 : 1;
    switch (eyes) {
      case 'open':
        ix.put(ex, ey, SLOT.EYE);
        ix.put(ex, ey + 1, SLOT.EYE);
        break;
      case 'wide':
        ix.put(ex, ey - 1, SLOT.EYE);
        ix.put(ex, ey, SLOT.EYE);
        ix.put(ex, ey + 1, SLOT.EYE);
        break;
      case 'half':
        // Heavy eyelid: a line above the eye.
        ix.put(ex + out, ey, SLOT.BROW);
        ix.put(ex, ey, SLOT.BROW);
        ix.put(ex, ey + 1, SLOT.EYE);
        break;
      case 'closed':
      case 'blink':
        // A two-pixel line toward the outside: the two eyes never touch.
        ix.put(ex + out, ey + 1, SLOT.EYE);
        ix.put(ex, ey + 1, SLOT.EYE);
        break;
      case 'happy':
        // A three-pixel arc: the smile rises up to the eyes.
        ix.put(ex + out, ey + 1, SLOT.EYE);
        ix.put(ex, ey, SLOT.EYE);
        ix.put(ex - out, ey + 1, SLOT.EYE);
        break;
    }
  }
};

const drawMouthFront = (ix: Ix, cx: number, my: number, kind: MouthKind): void => {
  const M = SLOT.MOUTH, I = SLOT.MOUTH_IN, T = SLOT.TEETH;
  switch (kind) {
    case 'flat':
      ix.put(cx, my, M);
      ix.put(cx + 1, my, M);
      break;
    case 'smile':
      // Smirk, a little crooked: an adult, not a muzzle.
      ix.put(cx - 1, my, M);
      ix.put(cx, my, M);
      ix.put(cx + 1, my - 1, M);
      break;
    case 'grin':
      ix.put(cx - 2, my - 1, M);
      ix.put(cx - 1, my, M);
      ix.put(cx, my, M);
      ix.put(cx + 1, my, M);
      ix.put(cx + 2, my - 1, M);
      break;
    case 'o':
      ix.put(cx, my, I);
      ix.put(cx + 1, my, I);
      break;
    case 'sip':
      ix.put(cx - 1, my, M);
      ix.put(cx, my, M);
      break;
    case 'talk':
      ix.put(cx - 1, my, I);
      ix.put(cx, my, I);
      ix.put(cx + 1, my, I);
      break;
    case 'open':
      // Mouth clearly open: distinguishable from `talk` and `flat` at scale 1.
      ix.put(cx - 1, my - 1, I);
      ix.put(cx, my - 1, I);
      ix.put(cx + 1, my - 1, I);
      ix.put(cx - 1, my, I);
      ix.put(cx, my, I);
      ix.put(cx + 1, my, I);
      ix.put(cx, my + 1, I);
      break;
    case 'wide':
      // Laugh: tinted teeth, ringed by a dark line that separates them from the skin.
      for (let i = -1; i <= 1; i++) ix.put(cx + i, my - 1, I);
      ix.put(cx - 2, my, I);
      for (let i = -1; i <= 1; i++) ix.put(cx + i, my, T);
      ix.put(cx + 2, my, I);
      for (let i = -1; i <= 1; i++) ix.put(cx + i, my + 1, I);
      break;
    case 'yawnS':
      // The yawn is an oval that grows: 2 x 2, then 4 x 3, then 4 x 4, never a cross or a rectangle.
      ix.put(cx, my, I);
      ix.put(cx + 1, my, I);
      ix.put(cx, my + 1, I);
      ix.put(cx + 1, my + 1, I);
      break;
    case 'yawn':
      ix.put(cx, my - 1, I);
      ix.put(cx + 1, my - 1, I);
      for (let i = -1; i <= 2; i++) ix.put(cx + i, my, I);
      ix.put(cx, my + 1, I);
      ix.put(cx + 1, my + 1, I);
      break;
    case 'yawnBig':
      ix.put(cx, my - 1, I);
      ix.put(cx + 1, my - 1, I);
      for (let i = -1; i <= 2; i++) ix.put(cx + i, my, I);
      for (let i = -1; i <= 2; i++) ix.put(cx + i, my + 1, i === 0 || i === 1 ? M : I);
      ix.put(cx, my + 2, I);
      ix.put(cx + 1, my + 2, I);
      break;
    case 'hidden':
      break;
  }
};

const drawFaceFront = (ix: Ix, x: number, y: number, f: Face, turn: number, lit: number): void => {
  const look = f.look ?? 0;
  const tilt = f.tilt ?? 0;
  const ly = (f.lookY ?? 0) + tilt;
  const ey = y + 5 + ly;
  // Three-quarter: the eyes draw closer together and slide toward the edge of the face.
  const xl = turn ? x + 5 : x + 3 + look;
  const xr = turn ? x + 8 : x + 7 + look;

  // Screen glow: the side of the face turned toward it takes the colour of the light.
  if (f.glow === 2) {
    // The screen is right in front: the lower cheeks and the chin take its light.
    for (const [i, j] of [[1, 7], [2, 8], [3, 9], [7, 9], [8, 8], [9, 7]] as const) {
      const v = ix.at(x + i, y + j);
      if (v === SLOT.SKIN || v === SLOT.SKIN_LO || v === SLOT.SKIN_HI) ix.put(x + i, y + j, SLOT.SKIN_GLOW);
    }
  } else if (f.glow) {
    const rim = f.glow > 0 ? x + 9 : x + 1;
    const rim2 = f.glow > 0 ? x + 8 : x + 2;
    for (let j = y + 4; j <= y + 8; j++) {
      const v = ix.at(rim, j);
      if (v === SLOT.SKIN || v === SLOT.SKIN_LO || v === SLOT.SKIN_HI) ix.put(rim, j, SLOT.SKIN_GLOW);
    }
    if (turn) ix.put(rim2, y + 7, SLOT.SKIN_GLOW);
  }

  // Cheeks: just a touch, under the eye.
  if (f.blush !== false) {
    ix.put(turn ? x + 4 : x + 2, y + 7, SLOT.BLUSH);
    if (!turn) ix.put(x + 8, y + 7, SLOT.BLUSH);
  }
  const noseOff = (f.mouth ?? 'smile') === 'smile' || f.mouth === 'grin' || f.mouth === 'wide' || f.mouth === 'open' || f.mouth === 'yawn' || f.mouth === 'yawnBig';

  // Eyebrows
  const brow = f.brow ?? 'calm';
  const by = y + 3 + tilt;
  const B = SLOT.BROW;
  const bl = xl, br = xr;
  if (brow === 'calm') {
    ix.put(bl - 1, by, B); ix.put(bl, by, B);
    ix.put(br, by, B); ix.put(br + 1, by, B);
  } else if (brow === 'up') {
    ix.put(bl - 1, by - 1, B); ix.put(bl, by - 1, B);
    ix.put(br, by - 1, B); ix.put(br + 1, by - 1, B);
  } else if (brow === 'worry') {
    ix.put(bl - 1, by + 1, B); ix.put(bl, by, B);
    ix.put(br, by, B); ix.put(br + 1, by + 1, B);
  } else if (brow === 'focus') {
    ix.put(bl - 1, by, B); ix.put(bl, by + 1, B);
    ix.put(br, by + 1, B); ix.put(br + 1, by, B);
  }

  drawEyes(ix, xl, xr, ey, f);

  // Nose: a single shadow pixel, shifted to the side opposite the light of the final image.
  if (!f.noNose && !noseOff) {
    if (turn) ix.put(x + 8, y + 7 + tilt, SLOT.SKIN_LO);
    else ix.put(lit < 0 ? x + 6 : x + 4, y + 7 + tilt, SLOT.SKIN_LO);
  }

  const cx = turn ? x + 7 : x + 5;
  drawMouthFront(ix, cx, y + 8 + tilt, f.mouth ?? 'smile');
};

const drawFaceSide = (ix: Ix, x: number, y: number, f: Face): void => {
  const tilt = f.tilt ?? 0;
  const ly = (f.lookY ?? 0) + tilt;
  const ex = x + 8;
  const ey = y + 5 + ly;
  const I = SLOT.MOUTH_IN, M = SLOT.MOUTH, B = SLOT.BROW;
  if (f.blush !== false) ix.put(x + 7, y + 7, SLOT.BLUSH);
  // The screen is in front of the face: the forehead, nose and chin take its light.
  if (f.glow) {
    for (const [i, j] of [[9, 3], [9, 4], [9, 5], [10, 6], [10, 7], [9, 8]] as const) {
      const v = ix.at(x + i, y + j);
      if (v === SLOT.SKIN || v === SLOT.SKIN_LO || v === SLOT.SKIN_HI) ix.put(x + i, y + j, SLOT.SKIN_GLOW);
    }
  }

  const brow = f.brow ?? 'calm';
  const by = y + 3 + tilt;
  if (brow === 'calm') { ix.put(ex, by, B); ix.put(ex + 1, by, B); }
  else if (brow === 'up') { ix.put(ex, by - 1, B); ix.put(ex + 1, by - 1, B); }
  else if (brow === 'worry') { ix.put(ex - 1, by + 1, B); ix.put(ex, by, B); ix.put(ex + 1, by, B); }
  else if (brow === 'focus') { ix.put(ex, by, B); ix.put(ex + 1, by + 1, B); }

  const eyes = f.eyes ?? 'open';
  if (eyes === 'open') {
    ix.put(ex, ey, SLOT.EYE);
    ix.put(ex, ey + 1, SLOT.EYE);
  } else if (eyes === 'wide') {
    for (let j = -1; j <= 1; j++) ix.put(ex, ey + j, SLOT.EYE);
  } else if (eyes === 'half') {
    ix.put(ex, ey, B);
    ix.put(ex + 1, ey, B);
    ix.put(ex, ey + 1, SLOT.EYE);
  } else if (eyes === 'closed' || eyes === 'blink') {
    ix.put(ex - 1, ey + 1, SLOT.EYE);
    ix.put(ex, ey + 1, SLOT.EYE);
    ix.put(ex + 1, ey + 1, SLOT.EYE);
  } else if (eyes === 'happy') {
    ix.put(ex - 1, ey + 1, SLOT.EYE);
    ix.put(ex, ey, SLOT.EYE);
    ix.put(ex + 1, ey + 1, SLOT.EYE);
  }

  const mx = x + 9;
  const my = y + 8 + tilt;
  switch (f.mouth ?? 'smile') {
    case 'flat': ix.put(mx, my, M); ix.put(mx - 1, my, M); break;
    case 'smile': ix.put(mx, my - 1, M); ix.put(mx - 1, my, M); ix.put(mx - 2, my, M); break;
    case 'grin': ix.put(mx, my - 1, M); ix.put(mx - 1, my, M); ix.put(mx - 2, my, M); ix.put(mx - 3, my, M); break;
    case 'o': ix.put(mx, my, I); break;
    case 'sip': ix.put(mx, my, M); break;
    case 'talk': ix.put(mx, my, I); ix.put(mx - 1, my, I); break;
    case 'open':
      ix.put(mx, my - 1, I); ix.put(mx - 1, my - 1, I);
      ix.put(mx, my, I); ix.put(mx - 1, my, I); ix.put(mx - 2, my, I);
      ix.put(mx - 1, my + 1, I);
      break;
    case 'wide':
      ix.put(mx, my - 1, I); ix.put(mx - 1, my - 1, I); ix.put(mx - 2, my - 1, I);
      ix.put(mx, my, SLOT.TEETH); ix.put(mx - 1, my, SLOT.TEETH); ix.put(mx - 2, my, I);
      ix.put(mx - 1, my + 1, I);
      break;
    case 'yawnS': ix.put(mx, my, I); ix.put(mx, my + 1, I); break;
    case 'yawn': ix.put(mx, my - 1, I); ix.put(mx, my, I); ix.put(mx - 1, my, I); ix.put(mx, my + 1, I); break;
    case 'yawnBig':
      for (let j = -2; j <= 1; j++) ix.put(mx, my + j, I);
      ix.put(mx - 1, my - 1, I); ix.put(mx - 1, my, I);
      break;
    case 'hidden': break;
  }
};
