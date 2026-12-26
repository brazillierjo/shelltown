// Two small office residents: the paper sheet (temporary assistant) and the house cat.
// Both go through the indexed atlas. The sheet borrows its agent's palette (its bow tie takes the accessory
// colour); the cat has its own palette row.
import { hex } from '../pixel.ts';
import { SCREEN_CALM, SKIN, SLOT, type CharacterPalette, type Mat } from './slots.ts';
import { Ix, Mask, paint } from './ix.ts';

interface CreatureFrameSpec { ix: Ix; ms: number; dy?: number }
export interface CreaturePose { id: string; label: string; loop: boolean; frames: readonly CreatureFrameSpec[] }

// ---------------------------------------------------------------------------------------------
// The sheet: a folded sheet of paper with eyes, a bow tie and two line legs.
// 12 x 14 cell. When its task is done, it folds into a plane and flies away.
// ---------------------------------------------------------------------------------------------

export const PLI_W = 12;
export const PLI_H = 14;

const PLI_MAP: Record<string, number> = {
  L: SLOT.PAPER_LN, p: SLOT.PAPER, q: SLOT.PAPER_LO,
  w: SLOT.PAPER, e: SLOT.EYE, b: SLOT.PAPER_PINK, m: SLOT.MOUTH_IN,
  A: SLOT.ACC_HI, a: SLOT.ACC, c: SLOT.ACC_LO, k: SLOT.ACC_LN,
};

// Eleven body rows and two leg rows: the stretch adds a row without ever leaving the cell.
const PLI_FLEX_ROW = 7;

// The corner fold stops one row higher: a pixel of paper remains above the two eyes.
// Each eye has its highlight. The state colour is no longer on the face: it is the paper clip, top left.
const PLI_FRONT = [
  '..LaLLLL....',
  '.LpapppLqL..',
  '.LpapppLLLL.',
  '.LppppppppL.',
  '.LpewppewpL.',
  '.LpeeppeepL.',
  '.LbppmmppbL.',
  '.LppppppppL.',
  '.LppppppppL.',
  '.LqqqqqqqqL.',
  '.LLLLLLLLLL.',
];

const PLI_BACK = [
  '....LLLLaLL.',
  '..LqLpppapL.',
  '.LLLLpppapL.',
  '.LppppppppL.',
  '.LpqqqqqqpL.',
  '.LppppppppL.',
  '.LpqqqqqqpL.',
  '.LppppppppL.',
  '.LpqqqqpppL.',
  '.LqqqqqqqqL.',
  '.LLLLLLLLLL.',
];

const PLI_SIDE = [
  '..LaLLL.....',
  '..LappLqL...',
  '..LappLLLL..',
  '..LqpppppL..',
  '..LqpppewpL.',
  '..LqpppeepL.',
  '..LqpbpppmL.',
  '..LqpppppL..',
  '..LqpppppL..',
  '..LqqqqqqL..',
  '..LLLLLLLL..',
];

type PliFace = 'open' | 'blink' | 'happy' | 'look' | 'worry';

interface PliSpec {
  view: 's' | 'n' | 'e';
  /** -1: squashed by one row. 1: stretched by one row. */
  squash?: number;
  legs?: readonly [number, number];
  arms?: 'down' | 'up' | 'out' | 'write1' | 'write2' | 'wave';
  face?: PliFace;
}

const pliFrame = (s: PliSpec): Ix => {
  const ix = new Ix();
  const base = s.view === 's' ? PLI_FRONT : s.view === 'n' ? PLI_BACK : PLI_SIDE;
  const rows: string[] = [];
  base.forEach((r, i) => {
    if (s.squash === -1 && i === PLI_FLEX_ROW) return;
    rows.push(r);
    if (s.squash === 1 && i === PLI_FLEX_ROW) rows.push(r);
  });
  const bodyH = rows.length;
  const top = PLI_H - 2 - bodyH;
  ix.rows(0, top, rows, PLI_MAP);

  // Face
  const faceY = top + 4;
  const face = s.face ?? 'open';
  if (s.view === 's') {
    if (face === 'blink') {
      ix.rows(2, faceY, ['pppppppp', 'peeppeep'], PLI_MAP);
    } else if (face === 'happy') {
      ix.rows(2, faceY, ['ppeppepp', 'peppppep'], PLI_MAP);
    } else if (face === 'look') {
      ix.rows(2, faceY, ['ppewppew', 'ppeeppee'], PLI_MAP);
    } else if (face === 'worry') {
      ix.rows(2, faceY - 1, ['pLpppLpp', 'pewppewp', 'peeppeep'], PLI_MAP);
    }
  } else if (s.view === 'e') {
    if (face === 'blink') ix.rows(7, faceY, ['pp', 'ee'], PLI_MAP);
    if (face === 'happy') ix.rows(7, faceY, ['ep', 'pe'], PLI_MAP);
  }

  // Legs: two lines, the raised foot shortens.
  const groundY = PLI_H - 2;
  const legX: readonly [number, number] = s.view === 'e' ? [4, 7] : [3, 8];
  const legs = s.legs ?? [0, 0];
  for (let i = 0; i < 2; i++) {
    const x = legX[i];
    const lift = legs[i];
    if (lift < 2) ix.put(x, groundY, SLOT.PAPER_LN);
    if (lift < 1) {
      ix.put(x, groundY + 1, SLOT.PAPER_LN);
      ix.put(x + (s.view === 'e' ? 1 : i === 0 ? -1 : 1), groundY + 1, SLOT.PAPER_LN);
    } else if (lift === 1) {
      ix.put(x + (s.view === 'e' ? 1 : i === 0 ? -1 : 1), groundY, SLOT.PAPER_LN);
    }
  }

  // Arms: a line too, following the mood.
  const ay = top + 7 + (s.squash === -1 ? -1 : s.squash === 1 ? 1 : 0);
  const arms = s.arms ?? 'down';
  const put = (x: number, y: number) => ix.put(x, y, SLOT.PAPER_LN);
  if (s.view !== 'e') {
    if (arms === 'down') { put(0, ay); put(0, ay + 1); put(11, ay); put(11, ay + 1); }
    else if (arms === 'up') { put(0, ay - 1); put(0, ay - 2); put(11, ay - 1); put(11, ay - 2); }
    else if (arms === 'out') { put(0, ay); put(11, ay); }
    else if (arms === 'wave') { put(0, ay); put(0, ay + 1); put(11, ay - 1); put(11, ay - 2); put(11, ay - 3); }
    else if (arms === 'write1') { put(0, ay + 1); put(11, ay + 1); }
    else if (arms === 'write2') { put(0, ay); put(11, ay + 2); }
  } else {
    if (arms === 'up') { put(10, ay - 1); put(11, ay - 2); }
    else if (arms === 'write1') { put(10, ay + 1); put(11, ay + 1); }
    else if (arms === 'write2') { put(10, ay); put(11, ay); }
    else { put(11, ay); put(11, ay + 1); put(1, ay); put(1, ay + 1); }
  }
  return ix;
};

const PLI_FOLD_A = [
  '......L.....',
  '.....LpL....',
  '....LpqpL...',
  '...LpqqqpL..',
  '..LpqpppqpL.',
  '.LppppppppL.',
  '.LpewppewpL.',
  '.LpeeppeepL.',
  '.LbppmmppbL.',
  '.LqqqqqqqqL.',
  '.LLLLLLLLLL.',
];

const PLI_FOLD_B = [
  '......L.....',
  '.....LpL....',
  '.....LpqL...',
  '....LppqL...',
  '....LppqL...',
  '...LepeqqL..',
  '...LpppqqL..',
  '...LpaAqqL..',
  '....LppqL...',
  '....LppqL...',
  '.....LpL....',
  '......L.....',
];

const PLANE = [
  '...........L',
  '........LLpL',
  '.....LLppqL.',
  '..LLpppqqL..',
  'LLpppqqaL...',
  '.LLqqqqAL...',
  '...LLqL.....',
  '.....L......',
];

const rowsFrame = (rows: readonly string[], y: number): Ix => {
  const ix = new Ix();
  ix.rows(0, y, rows, PLI_MAP);
  return ix;
};

export const buildAssistantPoses = (): CreaturePose[] => {
  const walk = (view: 's' | 'n' | 'e'): CreatureFrameSpec[] => [
    { ix: pliFrame({ view, legs: [0, 1], arms: 'out' }), ms: 110 },
    { ix: pliFrame({ view, squash: 1, legs: [0, 0] }), ms: 100, dy: -1 },
    { ix: pliFrame({ view, legs: [1, 0], arms: 'out' }), ms: 110 },
    { ix: pliFrame({ view, squash: -1, legs: [0, 0] }), ms: 100 },
  ];
  const mirror = (frames: CreatureFrameSpec[]): CreatureFrameSpec[] => frames.map((f) => ({ ...f, ix: flip12(f.ix) }));
  return [
    {
      id: 'idle', label: 'Waits', loop: true,
      frames: [
        { ix: pliFrame({ view: 's' }), ms: 600 },
        { ix: pliFrame({ view: 's', squash: -1 }), ms: 160 },
        { ix: pliFrame({ view: 's', squash: 1 }), ms: 180, dy: -1 },
        { ix: pliFrame({ view: 's', face: 'blink' }), ms: 120 },
      ],
    },
    { id: 'walk_s', label: 'Walk, front', loop: true, frames: walk('s') },
    { id: 'walk_n', label: 'Walk, back', loop: true, frames: walk('n') },
    { id: 'walk_e', label: 'Walk, right', loop: true, frames: walk('e') },
    { id: 'walk_w', label: 'Walk, left', loop: true, frames: mirror(walk('e')) },
    {
      id: 'work', label: 'Scribbles', loop: true,
      frames: [
        { ix: pliFrame({ view: 's', arms: 'write1', face: 'look' }), ms: 120 },
        { ix: pliFrame({ view: 's', arms: 'write2', face: 'look' }), ms: 120 },
        { ix: pliFrame({ view: 's', arms: 'write1', squash: -1, face: 'look' }), ms: 120 },
        { ix: pliFrame({ view: 's', arms: 'write2', face: 'blink' }), ms: 120 },
      ],
    },
    {
      id: 'wait', label: 'Waits for an answer', loop: true,
      frames: [
        { ix: pliFrame({ view: 's', arms: 'wave', face: 'worry' }), ms: 220 },
        { ix: pliFrame({ view: 's', arms: 'wave', squash: 1, face: 'worry' }), ms: 180, dy: -1 },
      ],
    },
    {
      id: 'happy', label: 'Happy', loop: true,
      frames: [
        { ix: pliFrame({ view: 's', squash: -1, arms: 'out', face: 'happy' }), ms: 110 },
        { ix: pliFrame({ view: 's', squash: 1, arms: 'up', legs: [1, 1], face: 'happy' }), ms: 140, dy: -2 },
      ],
    },
    {
      // The plane lands and unfolds.
      id: 'appear', label: 'Arrives', loop: false,
      frames: [
        { ix: rowsFrame(PLANE, 3), ms: 90, dy: -5 },
        { ix: rowsFrame(PLI_FOLD_B, 1), ms: 90 },
        { ix: rowsFrame(PLI_FOLD_A, 1), ms: 90 },
        { ix: pliFrame({ view: 's', squash: -1, face: 'blink' }), ms: 100 },
      ],
    },
    {
      // It folds up, winks goodbye, then flies off.
      id: 'vanish', label: 'Leaves by plane', loop: false,
      frames: [
        { ix: pliFrame({ view: 's', squash: -1, face: 'happy' }), ms: 110 },
        { ix: rowsFrame(PLI_FOLD_A, 1), ms: 90 },
        { ix: rowsFrame(PLI_FOLD_B, 1), ms: 90 },
        { ix: rowsFrame(PLANE, 3), ms: 110, dy: -3 },
        { ix: rowsFrame(PLANE, 3), ms: 110, dy: -9 },
      ],
    },
  ];
};

const flip12 = (ix: Ix): Ix => {
  const o = new Ix();
  for (let y = -2; y < PLI_H + 2; y++) for (let x = 0; x < PLI_W; x++) o.put(PLI_W - 1 - x, y, ix.at(x, y));
  return o;
};

// ---------------------------------------------------------------------------------------------
// The cat: a tricolour. Cream, a ginger saddle, a dark patch, a red collar with a tag.
// 24 x 18 cell, floor at row 16: about 14 texels tall, half a character.
// Its own palette row (CAT_PALETTE).
// ---------------------------------------------------------------------------------------------

export const CAT_W = 24;
export const CAT_H = 18;

export const CAT_PALETTE: CharacterPalette = {
  skin: hex('#f6ead7'), skinDark: hex('#d6c2b0'),
  hair: hex('#e0914a'), hairDark: hex('#ad5f38'),
  top: hex('#54465a'), topDark: hex('#3b3147'),
  bottom: hex('#f6ead7'), bottomDark: hex('#d6c2b0'),
  shoes: hex('#ec9aa6'),
  accessory: hex('#d4504e'),
  screen: SCREEN_CALM,
};

const CREAM: Mat = SKIN;
const CAT_MAP: Record<string, number> = {
  l: SLOT.SKIN_LN, c: SLOT.SKIN, C: SLOT.SKIN_LO, h: SLOT.SKIN_HI,
  o: SLOT.HAIR, O: SLOT.HAIR_LO, H: SLOT.HAIR_HI,
  d: SLOT.TOP, D: SLOT.TOP_LO,
  e: SLOT.EYE, n: SLOT.SHOE, m: SLOT.MOUTH_IN,
  a: SLOT.ACC, A: SLOT.ACC_HI, g: SLOT.METAL,
};

type CatEyes = 'open' | 'blink';

/** Last paw row: the outline passes underneath, on the floor. */
const CAT_GROUND = 15;

/** Head seen from the front: 9 x 8. It looks at the camera, which is what makes it endearing. */
const catHead = (ix: Ix, x: number, y: number, eyes: CatEyes = 'open', mouth = false): void => {
  ix.rows(x, y, [
    '.l.....l.',
    'lol...lcl',
    'lOOllldCl',
    'looocccdl',
    'looccccCl',
    'lcccccccl',
    '.lcccccl.',
    '..lllll..',
  ], CAT_MAP);
  const ey = y + 4;
  if (eyes === 'open') {
    ix.put(x + 2, ey, SLOT.EYE); ix.put(x + 2, ey + 1, SLOT.EYE);
    ix.put(x + 6, ey, SLOT.EYE); ix.put(x + 6, ey + 1, SLOT.EYE);
  } else {
    ix.put(x + 1, ey + 1, SLOT.EYE); ix.put(x + 2, ey + 1, SLOT.EYE);
    ix.put(x + 6, ey + 1, SLOT.EYE); ix.put(x + 7, ey + 1, SLOT.EYE);
  }
  ix.put(x + 4, y + 5, SLOT.SHOE);
  if (mouth) {
    ix.put(x + 4, y + 6, SLOT.MOUTH_IN);
  }
};

/** The top of the cat in profile: back slightly arched, head turned in the walking direction, thin collar. */
const CAT_UPPER: readonly string[] = [
  '..............l...l.....',
  '.............lol.lcl....',
  '.............lollcccl...',
  '.....lllllll.looccccl...',
  '....lddoHHoollooocecl...',
  '...lDddooooooooocccccnl.'.slice(0, 24),
  '...lDdcoooooocagccccml..',
  '...lDccccooccccaclllll..'.slice(0, 24),
  '...lCcccccccccccCl......',
  '....lCCCCCCCCCCCl.......',
];

const CAT_UPPER_BLINK: readonly string[] = [
  '..............l...l.....',
  '.............lol.lcl....',
  '.............lollcccl...',
  '.....lllllll.looccccl...',
  '....lddoHHoollooocccl...',
  '...lDddooooooooocceecnl.'.slice(0, 24),
  '...lDdcoooooocagccccml..',
  '...lDccccooccccaclllll..'.slice(0, 24),
  '...lCcccccccccccCl......',
  '....lCCCCCCCCCCCl.......',
];

/** Raised tail, three positions: it sways one frame behind. */
const CAT_TAILS: readonly (readonly string[])[] = [
  ['...lll', '..loOl', '..lool', '...lol', '...lol', '...lol'],
  ['..lll.', '.loOl.', '.lool.', '..lool', '...lol', '...lol'],
  ['....ll', '...loO', '...lol', '...lol', '...lol', '...lol'],
];

const CAT_TAIL_MAP: Record<string, number> = { l: SLOT.SKIN_LN, o: SLOT.HAIR, O: SLOT.TOP_LO };

/** A paw: two pixels wide, an outer outline and the underside. No outline on the empty side. */
const catPaw = (ix: Ix, x: number, top: number, lift: number, far: boolean, outer: number): void => {
  const c = far ? SLOT.SKIN_LO : SLOT.SKIN;
  const bottom = CAT_GROUND - lift;
  for (let y = top; y <= bottom; y++) {
    ix.put(x, y, c);
    ix.put(x + 1, y, y === bottom && !far ? SLOT.SKIN_LO : c);
    ix.put(outer < 0 ? x - 1 : x + 2, y, SLOT.SKIN_LN);
  }
  ix.put(x, bottom + 1, SLOT.SKIN_LN);
  ix.put(x + 1, bottom + 1, SLOT.SKIN_LN);
};

interface CatLegs {
  /** Column of each paw: [far hind, near hind, far front, near front]. */
  x: readonly [number, number, number, number];
  /** Lift of each paw. */
  lift: readonly [number, number, number, number];
}

interface CatSideSpec {
  bob?: number;
  legs: CatLegs;
  tail?: number;
  blink?: boolean;
}

/** Cat in profile, facing right. Four distinct paws, separated by one empty pixel. */
const catSide = (s: CatSideSpec): Ix => {
  const ix = new Ix();
  const bob = s.bob ?? 0;
  const top = 13;
  const [fb, nb, ff, nf] = s.legs.x;
  const [lfb, lnb, lff, lnf] = s.legs.lift;
  // Far paws first, darker.
  catPaw(ix, fb, top + bob, lfb, true, -1);
  catPaw(ix, ff, top + bob, lff, true, -1);
  catPaw(ix, nb, top + bob, lnb, false, 1);
  catPaw(ix, nf, top + bob, lnf, false, 1);
  ix.rows(0, 3 + bob, s.blink ? CAT_UPPER_BLINK : CAT_UPPER, CAT_MAP);
  ix.rows(1, 1 + bob, CAT_TAILS[s.tail ?? 0], CAT_TAIL_MAP);
  return ix;
};

/**
 * Paws seen from the front or back: two large ones in the middle, one empty pixel between them,
 * two small ones set back on each side. A lifted paw shortens, it does not leave its column.
 */
const catFourPaws = (ix: Ix, top: number, x: number, lifts: readonly [number, number, number, number]): void => {
  const [hl, hr, fl, fr] = lifts;
  const L = SLOT.SKIN_LN;
  const column = (col: number, fill: readonly number[], lift: number, outer: readonly number[]): void => {
    const bottom = CAT_GROUND - lift;
    for (let y = top; y <= bottom; y++) {
      fill.forEach((c, i) => ix.put(col + i, y, y === bottom ? SLOT.SKIN_LO : c));
    }
    fill.forEach((_, i) => ix.put(col + i, bottom + 1, L));
    for (const o of outer) for (let y = top; y <= bottom + 1; y++) ix.put(o, y, L);
  };
  // Set-back paws: one pixel wide, darker.
  column(x + 1, [SLOT.SKIN_LO], hl, [x, x + 2]);
  column(x + 9, [SLOT.SKIN_LO], hr, [x + 8, x + 10]);
  // Near paws, separated by one empty pixel.
  column(x + 3, [SLOT.SKIN, SLOT.SKIN], fl, []);
  column(x + 6, [SLOT.SKIN, SLOT.SKIN_LO], fr, []);
};

const FRONT_LIFTS: readonly (readonly [number, number, number, number])[] = [
  [0, 1, 0, 0], [0, 0, 0, 2], [1, 0, 0, 0], [0, 0, 2, 0],
];

/** From the front, walking toward the camera: the head, the collar, a narrow chest, four well-separated paws. */
const catFrontWalk = (step: number, bob: number, blink = false): Ix => {
  const ix = new Ix();
  catFourPaws(ix, 13 + bob, 7, FRONT_LIFTS[step % 4]);
  ix.rows(7, 10 + bob, [
    '...laagal..',
    '..lddcccCl.',
    '.llDdcccCll',
  ], CAT_MAP);
  catHead(ix, 8, 2 + bob, blink ? 'blink' : 'open');
  return ix;
};

/** From behind, walking away: the ears stick out, the rump takes the foreground, the tail rises at the side. */
const catBackWalk = (step: number, bob: number): Ix => {
  const ix = new Ix();
  ix.rows(7, 4 + bob, [
    '..l.....l..',
    '.lcl...lol.',
    '.lCClllOOl.',
    '.ldcccoool.',
    '.lDccccool.',
  ], CAT_MAP);
  ix.rows(7, 9 + bob, [
    '.lllllllll.',
    'lddcoooHcCl',
    'lDddoooocCl',
    'lDdccoocCCl',
    '.lCCcccCCl.',
  ], CAT_MAP);
  catFourPaws(ix, 14 + bob, 7, FRONT_LIFTS[(step + 1) % 4]);
  // The tail rises along the rump and sways by one pixel, one frame behind.
  const sway = [0, 1, 0, -1][step % 4];
  ix.rows(16 + sway, 3 + bob, ['.ll.', 'lddl', 'lool', 'lol.', 'lol.', 'lol.', 'lol.'], { ...CAT_TAIL_MAP, d: SLOT.TOP });
  return ix;
};

/** Sitting, from the front: pear-shaped torso, paws together, the tail coming back around the front. */
const catSit = (opts: { eyes?: CatEyes; tail?: number; headDy?: number; mouth?: boolean }): Ix => {
  const ix = new Ix();
  ix.rows(8, 10, [
    '.laaggal.',
    'lddcccCCl',
    'lDdcccCCl',
    'lDccclcCl',
    'lCcclccCl',
    'lCcclccCl',
    '.lllllll.',
  ], CAT_MAP);
  const t = opts.tail ?? 1;
  ix.rows(17, t > 0 ? 12 : 13, t > 0
    ? ['.ll', 'lol', 'lol', 'lOl', 'll.']
    : ['...', 'll.', 'ool', 'lOl'].map((r) => r), CAT_TAIL_MAP);
  catHead(ix, 8, 3 + (opts.headDy ?? 0), opts.eyes ?? 'open', opts.mouth);
  return ix;
};

/** Asleep: a tight crescent, the head resting on the paws, the tail wrapping around. The back breathes by one pixel. */
const catSleep = (breath: number, eyes: 'closed' | 'peek', earTwitch: boolean): Ix => {
  const ix = new Ix();
  const y0 = 7;
  const rows: readonly (readonly [number, number])[] = [
    [8, 15], [6, 17], [5, 18], [4, 19], [4, 19], [4, 19], [4, 19], [4, 19], [5, 18],
  ];
  const body = new Mask();
  rows.forEach(([a, b], i) => {
    // Only the top of the back rises and falls: the belly stays on the floor.
    const lift = i < 3 ? breath : 0;
    body.span(y0 + i - lift, a, b);
    if (lift) body.span(y0 + i, a, b);
  });
  paint(ix, body, CREAM, {
    tone: (x, y, ma) => {
      if (!ma.has(x, y - 1)) return SLOT.SKIN_HI;
      if (!ma.has(x + 1, y)) return SLOT.SKIN_LO;
      if (!ma.has(x, y + 1)) return SLOT.SKIN_LO;
      return SLOT.SKIN;
    },
  });
  // The ginger saddle follows the back, the dark patch covers the rump: no straight band.
  body.forEach((x, y) => {
    let depth = 0;
    while (body.has(x, y - depth - 1)) depth++;
    const saddle = x >= 8 && x <= 13 && depth <= (x === 8 || x === 13 ? 1 : x === 9 || x === 12 ? 2 : 3);
    if (saddle) ix.put(x, y, depth === 0 ? SLOT.HAIR_HI : depth >= 3 ? SLOT.HAIR_LO : SLOT.HAIR);
    const dark = x <= 6 && depth >= 1 && depth <= (x === 4 ? 3 : x === 5 ? 3 : 2);
    if (dark) ix.put(x, y, x === 4 ? SLOT.TOP_LO : SLOT.TOP);
  });
  // The thigh: a single arc of shadow, which says the body is curled up.
  for (const [x, y] of [[8, y0 + 5], [9, y0 + 4], [10, y0 + 4], [11, y0 + 5]] as const) ix.put(x, y, SLOT.SKIN_LO);
  // The tail starts at the rump, goes around the bottom and comes back under the chin.
  const tail = new Mask();
  tail.add(5, y0 + 5);
  tail.span(y0 + 6, 5, 6);
  tail.span(y0 + 7, 6, 8);
  tail.span(y0 + 8, 8, 13);
  paint(ix, tail, { hi: SLOT.HAIR, base: SLOT.HAIR, lo: SLOT.HAIR_LO, line: SLOT.SKIN_LN }, {
    outline: (x, y) => body.has(x, y) && y < y0 + 9,
    line: () => SLOT.HAIR_LO,
    tone: (x) => (x >= 12 ? SLOT.TOP : SLOT.HAIR),
  });
  // The head, resting on the paws.
  const hx = 12, hy = 8;
  ix.rows(hx, hy, [
    '.l.....l.',
    'lol...lcl',
    'lOOllldCl',
    'looocccdl',
    'looccccCl',
    'lcccccccl',
    '.lcccccl.',
    '..lllll..',
  ], CAT_MAP);
  ix.put(hx + 1, hy + 5, SLOT.EYE); ix.put(hx + 2, hy + 5, SLOT.EYE);
  ix.put(hx + 6, hy + 5, SLOT.EYE); ix.put(hx + 7, hy + 5, SLOT.EYE);
  if (eyes === 'peek') { ix.put(hx + 7, hy + 4, SLOT.EYE); }
  ix.put(hx + 4, hy + 6, SLOT.SHOE);
  // One paw sticks out under the chin.
  ix.rows(hx + 2, hy + 7, ['lccccl', '.llll.'], CAT_MAP);
  if (earTwitch) {
    // The ear twitches: it lies down by one pixel, the back stays solid behind it.
    ix.put(hx + 1, hy, SLOT.HAIR);
    ix.put(hx, hy + 1, SLOT.HAIR);
    ix.put(hx + 1, hy + 1, SLOT.SKIN_LN);
  }
  return ix;
};

/** Stretch: hindquarters in the air, front paws extended, head low. */
const catStretch = (phase: number): Ix => {
  const ix = new Ix();
  if (phase === 1) {
    ix.rows(0, 1, ['...lll', '..loOl', '..lool', '...lol', '...lol'], CAT_TAIL_MAP);
    ix.rows(0, 5, [
      '..llllll................',
      '.lddooHHll..............',
      '.lDdooooocll............',
      '.lDdcooooocclll.l...l...',
      '.lCccooooooccclol.lcl...',
      '..lCcccoooocccclollccl..',
      '..lCl.lCCCccccclooocccl.',
      '..lCl...lllcccclooecccnl'.slice(0, 24),
      '..lCl......llccclccccml.',
      '..lCl.......lcccclllll..',
      '..lll......lcccccl......',
      '...........lllllll......',
    ], CAT_MAP);
    return ix;
  }
  // Phase 2: it straightens up, a hind paw stretches far behind.
  ix.rows(0, 2, ['...lll', '..loOl', '..lool'], CAT_TAIL_MAP);
  ix.rows(0, 4, [
    '..............l...l.....',
    '....lllllllll.lol.lcl...',
    '...lddoooHHoollollcccl..',
    '..lDddoooooooolooccccl..',
    '..lDdccooocccclooecccnl.',
    '..lCcccccccccccccccccml.',
    '.llCCCCCCCCCCCCCCCclll..',
    'lccl..lCl......lCl.lcl..',
    'lccl..lCl......lCl.lcl..',
    '.ll...lCl......lCl.lcl..',
    '......lll......lll.lll..',
  ].map((r) => r), CAT_MAP);
  return ix;
};

/** Recentres a drawing on column 12, the axis shared by all creatures and characters. */
const centerCat = (ix: Ix): Ix => ix;

export const buildCatPoses = (): CreaturePose[] => {
  // Four-beat walk: only one paw in the air at a time, the other pair stays on the floor.
  const walkE = (): CreatureFrameSpec[] => [
    { ix: catSide({ legs: { x: [4, 8, 11, 15], lift: [0, 0, 0, 2] }, tail: 0 }), ms: 130 },
    { ix: catSide({ bob: -1, legs: { x: [3, 8, 11, 15], lift: [2, 0, 0, 0] }, tail: 1 }), ms: 110 },
    { ix: catSide({ legs: { x: [4, 7, 10, 14], lift: [0, 0, 2, 0] }, tail: 2 }), ms: 130 },
    { ix: catSide({ bob: -1, legs: { x: [4, 7, 11, 14], lift: [0, 2, 0, 0] }, tail: 1 }), ms: 110 },
  ];
  const poses: CreaturePose[] = [
    { id: 'walk_e', label: 'Walk, right', loop: true, frames: walkE() },
    {
      id: 'walk_s', label: 'Walk, front', loop: true,
      frames: [
        { ix: catFrontWalk(0, 0), ms: 130 },
        { ix: catFrontWalk(1, -1), ms: 110 },
        { ix: catFrontWalk(2, 0), ms: 130 },
        { ix: catFrontWalk(3, -1), ms: 110 },
      ],
    },
    {
      id: 'walk_n', label: 'Walk, back', loop: true,
      frames: [
        { ix: catBackWalk(0, 0), ms: 130 },
        { ix: catBackWalk(1, -1), ms: 110 },
        { ix: catBackWalk(2, 0), ms: 130 },
        { ix: catBackWalk(3, -1), ms: 110 },
      ],
    },
    {
      // Transition: it slows down, tucks in its hindquarters, then the tail comes to rest.
      id: 'sit_down', label: "Sits down", loop: false,
      frames: [
        { ix: catFrontWalk(0, 1), ms: 120 },
        { ix: catSit({ tail: 0, headDy: 1 }), ms: 140 },
      ],
    },
    {
      id: 'sit', label: 'Sitting', loop: true,
      frames: [
        { ix: catSit({ tail: 1 }), ms: 1400 },
        { ix: catSit({ tail: 0 }), ms: 300 },
        { ix: catSit({ tail: 1, eyes: 'blink' }), ms: 140 },
        { ix: catSit({ tail: 1, headDy: 1 }), ms: 900 },
      ],
    },
    {
      // Transition: it lies down, the head going down last.
      id: 'lie_down', label: 'Lies down', loop: false,
      frames: [
        { ix: catSit({ tail: 0, headDy: 1, eyes: 'blink' }), ms: 160 },
        { ix: catSleep(1, 'peek', false), ms: 200 },
      ],
    },
    {
      id: 'sleep', label: 'Sleeps', loop: true,
      frames: [
        { ix: catSleep(0, 'closed', false), ms: 1200 },
        { ix: catSleep(1, 'closed', false), ms: 1300 },
        { ix: catSleep(0, 'closed', true), ms: 400 },
        { ix: catSleep(1, 'peek', false), ms: 500 },
      ],
    },
    {
      id: 'stretch', label: "Stretches", loop: false,
      frames: [
        { ix: catSide({ legs: { x: [4, 8, 11, 15], lift: [0, 0, 0, 0] }, tail: 0, blink: true }), ms: 180 },
        { ix: catStretch(1), ms: 320 },
        { ix: catStretch(1), ms: 620 },
        { ix: catStretch(2), ms: 260 },
      ],
    },
  ];
  const centered = poses.map((p) => ({ ...p, frames: p.frames.map((f) => ({ ...f, ix: centerCat(f.ix) })) }));
  const walkEast = centered[0];
  return [
    walkEast,
    { id: 'walk_w', label: 'Walk, left', loop: true, frames: walkEast.frames.map((f) => ({ ...f, ix: f.ix.flipped() })) },
    ...centered.slice(1),
  ];
};
