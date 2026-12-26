// Haircuts, headwear and head accessories, placed pixel by pixel.
// Hair cell: 24 x 24. The head occupies columns 7 to 17 and rows 6 to 16 (centre column: 12).
// A style has three views (front, back, profile facing right) and up to two layers:
// `front`, drawn after the body, and `behind`, drawn before the body.
// Flexible locks (flex) deform according to the trail: they follow the body one frame behind.
import { SLOT } from './slots.ts';
import { Ix } from './ix.ts';

export const HAIR_CELL_W = 24;
export const HAIR_CELL_H = 24;
/** Position of the head in the hair cell. */
export const HAIR_HEAD_X = 7;
export const HAIR_HEAD_Y = 6;

const MAP: Record<string, number> = {
  l: SLOT.HAIR_LN, H: SLOT.HAIR_HI, h: SLOT.HAIR, d: SLOT.HAIR_LO,
  s: SLOT.SKIN_LO, S: SLOT.SKIN,
  c: SLOT.ACC_LN, A: SLOT.ACC_HI, a: SLOT.ACC, b: SLOT.ACC_LO,
  m: SLOT.METAL, e: SLOT.EYE, w: SLOT.EYE_WHITE, g: SLOT.SKIN_HI,
};

interface Flex {
  /** Lock zone, in cell coordinates. */
  x0: number; y0: number; x1: number; y1: number;
  /** Side of the root: the weight grows with distance from it. */
  root: 'top' | 'bottom' | 'left' | 'right';
  /** Amplitude in pixels for a trail of 1. */
  ax?: number;
  ay?: number;
}

interface Part { y: number; rows: readonly string[] }

interface HairView {
  front?: Part;
  behind?: Part;
  flex?: readonly Flex[];
}

export type HairStyleId =
  | 'court' | 'raie' | 'banane' | 'boucles' | 'afro' | 'carre' | 'long' | 'ondule'
  | 'queue' | 'chignon' | 'tresses' | 'locks' | 'rase' | 'chauve'
  | 'bonnet' | 'casquette' | 'gavroche' | 'feutre' | 'foulard' | 'bandeau';

export interface HairStyle {
  id: HairStyleId;
  label: string;
  hat?: boolean;
  s: HairView;
  n: HairView;
  e: HairView;
  /** Three-quarter view toward the right of the screen. Without it, the front haircut frames the turning gaze. */
  q?: HairView;
}

const part = (y: number, ...rows: string[]): Part => {
  for (const r of rows) if (r.length !== HAIR_CELL_W) throw new Error(`Row of ${r.length}: "${r}"`);
  return { y, rows };
};

// All rows are 24 characters long. The ruler: 012345678901234567890123

const COURT_N = part(4,
  '.........lllllll........',
  '.......llHHHHHHHll......',
  '......lHHHHHHHHHHhl.....',
  '......lhhhHHHHhhhhl.....',
  '......lhhhhhhhhhhhl.....',
  '......lhhhhhhhhhhhl.....',
  '......lhhhhhhhhhhdl.....',
  '......lhhhhhhhhhhdl.....',
  '......ldhhhhhhhhhdl.....',
  '......lddhdhhhdhddl.....',
  '.......ldddddddddl......',
  '.........lllllll........',
);

const LONG_TOP_S = [
  '.........lllllll........',
  '.......llHHHHHHHll......',
  '......lHHHHHHHHHHhl.....',
  '.....lHHHHHhhhhhhhhl....',
  '.....lhhhhhhlhhhhhhl....',
];

const LONG_TOP_N = [
  '.........lllllll........',
  '.......llHHHHHHHll......',
  '......lHHHHHHHHHHhl.....',
  '.....lHHHhhhhhhhhhhl....',
  '.....lhhhhhhhhhhhhhl....',
];

const LONG_TOP_E = [
  '..........lllllll.......',
  '........llHHHHHHHl......',
  '......llHHHHHHHHHHl.....',
  '.....lHHHHHhhhhhhhl.....',
  '.....lhhhhhhhhhhhhhl....',
];

export const HAIR_STYLES: readonly HairStyle[] = [
  {
    id: 'court', label: 'Short',
    s: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhdhhhhhdhdl.....',
        '......ld...sss...dl.....',
        '......ld.........dl.....',
      ),
    },
    n: { front: COURT_N },
    e: {
      front: part(4,
        '..........lllllll.......',
        '........llHHHHHHHl......',
        '......llHHHHHHHHHHl.....',
        '......lHHhhhhhhhhhl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhdd.........',
        '......lhhhhhdd..........',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
    },
  },
  {
    id: 'raie', label: 'Side part',
    s: {
      front: part(3,
        '..........lllllll.......',
        '........llHHHHHHHl......',
        '.......lHHHHHHHHHHl.....',
        '......lhHHHHHHHHHHhl....',
        '......lhhdhhhhhhhhhl....',
        '......lhd..sddhhhhhl....',
        '......ld.......dhhdl....',
        '......ld.........ddl....',
      ),
      flex: [{ x0: 15, y0: 8, x1: 19, y1: 11, root: 'top', ax: 1, ay: 0 }],
    },
    n: {
      front: part(3,
        '..........lllllll.......',
        '........llHHHHHHHl......',
        '.......lHHHHHHHHHHl.....',
        '......lhHHHHHHHHHHhl....',
        '......lhhhhhhhhhhhhl....',
        '......lhhhhhhhhhhhhl....',
        '......lhhhhhhhhhhhdl....',
        '......lhhhhhhhhhhhdl....',
        '......lhhhhhhhhhhhdl....',
        '......lhhhhhhhhhhhdl....',
        '......lddhhhhhhhhddl....',
        '.......lddddddddddl.....',
        '.........lllllll........',
      ),
    },
    e: {
      front: part(3,
        '...........llllll.......',
        '.........llHHHHHHl......',
        '.......llHHHHHHHHHl.....',
        '......lHHHHHHHHHHHl.....',
        '......lhhhhhhhhhhhhl....',
        '......lhhhhhhhhhdddl....',
        '......lhhhhhhdd..dl.....',
        '......lhhhhhdd..........',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
      flex: [{ x0: 16, y0: 7, x1: 19, y1: 9, root: 'left', ax: 1, ay: 0 }],
    },
  },
  {
    id: 'banane', label: 'Quiff',
    s: {
      front: part(1,
        '..........lllll.........',
        '........llHHHHHll.......',
        '.......lHHHHHHHHHl......',
        '......lHHHHHHHHhhhl.....',
        '......lHHhhhhhhhhdl.....',
        '......lhhhhhhhhhddl.....',
        '......ldddddddddddl.....',
        '......ld.sssssss.dl.....',
        '......ld.........dl.....',
        '......ld.........dl.....',
      ),
      flex: [{ x0: 8, y0: 1, x1: 16, y1: 4, root: 'bottom', ax: 1, ay: 1 }],
    },
    n: {
      front: part(2,
        '..........lllll.........',
        '........llHHHHHll.......',
        '.......lHHHHHHHHHl......',
        '......lHHHHHHHHHHhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhhl.....',
        '......ldhhhhhhhhhdl.....',
        '......lddhhhhhhhddl.....',
        '......ldddddddddddl.....',
        '......ldddddddddddl.....',
        '.......ldddddddddl......',
        '.........lllllll........',
      ),
    },
    e: {
      front: part(1,
        '...........lllll........',
        '.........llHHHHHll......',
        '........lHHHHHHHHHl.....',
        '.......lHHHHHHHHHHHl....',
        '......lhHHHHHHHHHhhl....',
        '......lhhhhhhhhhhhhl....',
        '......lhhhhhhhhhddl.....',
        '......lhhhhdd...........',
        '......lddd..............',
        '......lddl..............',
        '......lddl..............',
        '......lddl..............',
        '......lddl..............',
        '.......ll...............',
      ),
      flex: [{ x0: 15, y0: 2, x1: 20, y1: 6, root: 'left', ax: 1, ay: 1 }],
    },
  },
  {
    id: 'boucles', label: 'Curls',
    s: {
      front: part(3,
        '.........ll.l.ll........',
        '.......llHHlHlHHll......',
        '......lHHHHHHHHHHHl.....',
        '.....lHHhHHhHhHHhHHl....',
        '.....lhhhhhdhhhhhhhl....',
        '.....lhhdhhdhdhhdhhl....',
        '.....ldhd.......dhdl....',
        '.....ldd.........ddl....',
        '......ll.........ll.....',
      ),
    },
    n: {
      front: part(3,
        '.........ll.l.ll........',
        '.......llHHlHlHHll......',
        '......lHHHHHHHHHHHl.....',
        '.....lHHhHHhHhHHhHHl....',
        '.....lhhhhhhhhhhhhhl....',
        '.....lhhddhhhhhddhhl....',
        '.....lhhhhhhddhhhhhl....',
        '.....lhddhhhhhhhddhl....',
        '.....lhhhhhddhhhhhhl....',
        '.....lddhhhhhhhhddhl....',
        '......ldddddddddddl.....',
        '.......ll.lllll.ll......',
      ),
    },
    e: {
      front: part(3,
        '...........ll.ll........',
        '.........llHHlHHll......',
        '.......llHHHHHHHHHl.....',
        '......lHHhHHhHHhHHl.....',
        '.....lhhhhhdhhhhhhhl....',
        '.....lhhddhhhhddhdhl....',
        '.....lhhhhhhddd.........',
        '.....lhddhhhdd..........',
        '.....lhhhhl.............',
        '.....lhddhl.............',
        '.....lddhdl.............',
        '......llll..............',
      ),
    },
  },
  {
    id: 'afro', label: 'Afro',
    s: {
      front: part(1,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '.....llHHHHHHHHHHHll....',
        '....lHHHHhHHHHHhHHHHl...',
        '....lHHhhhhhhhhhhhHHl...',
        '...lHhhhhhhhhhhhhhhhhl..',
        '...lhhhhhhhhhhhhhhhhhl..',
        '...lhhhhhdddddddhhhhdl..',
        '...lhhhd.........dhhdl..',
        '...lhhhd.........dhhdl..',
        '...ldhhd.........dhddl..',
        '....lddd.........dddl...',
        '.....ll...........ll....',
      ),
    },
    n: {
      front: part(1,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '.....llHHHHHHHHHHHll....',
        '....lHHHHhHHHHHhHHHHl...',
        '....lHHhhhhhhhhhhhHHl...',
        '...lHhhhhhhhhhhhhhhhhl..',
        '...lhhhhhhddhhhhhhhhhl..',
        '...lhhhhhhhhhhhhddhhdl..',
        '...lhhhddhhhhhhhhhhhdl..',
        '...lhhhhhhhhhhddhhhhdl..',
        '...ldhhhhhhhhhhhhhhddl..',
        '....lddhhhhhhhhhhhddl...',
        '.....ldddddddddddddl....',
        '.......lllllllllll......',
      ),
    },
    e: {
      front: part(1,
        '..........lllllll.......',
        '........llHHHHHHHll.....',
        '......llHHHHHHHHHHHl....',
        '.....lHHHHhHHHHHhHHHl...',
        '....lHHhhhhhhhhhhhHHl...',
        '...lHhhhhhhhhhhhhhhhl...',
        '...lhhhhhhddhhhhhhhhdl..',
        '...lhhhhhhhhhhhhhhddl...',
        '...lhhhddhhhhhhd........',
        '...lhhhhhhhhhhd.........',
        '...ldhhhhhhhhd..........',
        '....lhhhhhhd............',
        '....lddhhddl............',
        '.....lllll..............',
      ),
    },
  },
  {
    id: 'carre', label: 'Square',
    s: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '.....lHHHhhhhhhhhhhl....',
        '.....lhhhhhhhhhhhhhl....',
        '.....lhhdhdhhhdhdhdl....',
        '.....lhd.........ddl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhd.........ddl....',
        '.....lhd.........ddl....',
        '.....ldd.........ddl....',
        '......ll.........ll.....',
      ),
      behind: part(15,
        '......hhhhhhhhhhhhh.....',
        '......ddddddddddddd.....',
        '......ldddddddddddl.....',
        '.......lllllllllll......',
      ),
      flex: [{ x0: 5, y0: 13, x1: 8, y1: 18, root: 'top', ax: 1, ay: 1 }, { x0: 16, y0: 13, x1: 19, y1: 18, root: 'top', ax: 1, ay: 1 }],
    },
    n: {
      front: part(4,
        ...LONG_TOP_N,
        '.....lhhhdhhhhhdhhhl....',
        '.....lhhhdhhhhhdhhdl....',
        '.....lhhhdhhhhhdhhdl....',
        '.....lhhhhhhdhhhhhdl....',
        '.....lhhhhhhdhhhhhdl....',
        '.....lhdhhhhdhhdhhdl....',
        '.....lhdhhhhhhhdhddl....',
        '.....ldddhhddhhddddl....',
        '......llllddllddlll.....',
        '..........ll..ll........',
      ),
      flex: [{ x0: 5, y0: 13, x1: 19, y1: 18, root: 'top', ax: 1, ay: 1 }],
    },
    e: {
      front: part(4,
        ...LONG_TOP_E,
        '.....lhhhhhhhhhdhdl.....',
        '.....lhhhhhhhd..........',
        '.....lhhhhhhd...........',
        '.....lhhhhhhd...........',
        '.....lhhhhhhd...........',
        '.....lhhhhhdd...........',
        '.....lhhhhhdl...........',
        '.....lddddddl...........',
        '......llllll............',
      ),
      flex: [{ x0: 3, y0: 13, x1: 12, y1: 18, root: 'top', ax: 1, ay: 1 }],
    },
  },
  {
    id: 'long', label: 'Long',
    s: {
      front: part(4,
        ...LONG_TOP_S,
        '.....lhhhdd...ddhhdl....',
        '.....lhd.........dhl....',
        '.....lhd.........dhl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '.....lhd.........ddl....',
        '.....ldd.........ddl....',
        '......ll.........ll.....',
      ),
      behind: part(15,
        '......hhhhhhhhhhhhh.....',
        '......hhhhhhhhhhhhh.....',
        '......hhhhhhhhhhhhh.....',
        '......ddddddddddddd.....',
        '......ddddddddddddd.....',
        '......ddddddddddddd.....',
      ),
      flex: [{ x0: 5, y0: 14, x1: 8, y1: 21, root: 'top', ax: 1, ay: 1 }, { x0: 16, y0: 14, x1: 19, y1: 21, root: 'top', ax: 1, ay: 1 }],
    },
    n: {
      // From behind: the tips taper at the shoulder blades, the bottom edge is irregular, the arms stay visible.
      // Three tones and a broken highlight: the locks read as strands, not dots.
      front: part(4,
        ...LONG_TOP_N,
        '.....lhHHhhHhhhhhhdl....',
        '.....lhHhhhHhhdhhhdl....',
        '.....lhhhdhhhhdhhhdl....',
        '.....lhhhdhhhhdhhhdl....',
        '.....lhhhdhhhhdhhddl....',
        '.....lhhhdhhhhhhhddl....',
        '......lhhdhhhdhhddl.....',
        '......lhhdhhhdhhhdl.....',
        '.......lhdhhhdhhdl......',
        '.......lhhhhhdhhdl......',
        '........lhhdhhdhl.......',
        '........lhdllhdl........',
        '.........ll..ll.........',
      ),
      flex: [{ x0: 6, y0: 16, x1: 18, y1: 22, root: 'top', ax: 1, ay: 0 }],
    },
    e: {
      front: part(4,
        ...LONG_TOP_E,
        '.....lhhhhhhhhhdhdl.....',
        '.....lhhhhhhhd..........',
        '.....lhhhhhhd...........',
        '.....lhhhhhhd...........',
        '.....lhhhhhhd...........',
        '.....lhhhhhhd...........',
        '.....lhhhhhhl...........',
        '.....lhhhhhdl...........',
        '.....lhhhhhdl...........',
        '.....ldhhhddl...........',
        '.....lddddddl...........',
        '......llllll............',
      ),
      flex: [{ x0: 3, y0: 13, x1: 12, y1: 21, root: 'top', ax: 1, ay: 1 }],
    },
  },
  {
    id: 'ondule', label: 'Wavy',
    s: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '.....lHHHHhhhhhhhhhl....',
        '.....lhhhhlhhhhhhhhl....',
        '....lhhhd...dddhhhhdl...',
        '....lhhd.........dhhl...',
        '...lhhhd.........dhhhl..',
        '...lhhhh.........hhhdl..',
        '....lhhh.........hhdl...',
        '.....lhh.........hdl....',
        '.....lhh.........hdl....',
        '....lhhh.........hhdl...',
        '....lhhhd.......dhhdl...',
        '.....lhhd.......dhdl....',
        '.....lddd.......dddl....',
        '......lll.......lll.....',
      ),
      behind: part(15,
        '......hhhhhhhhhhhhh.....',
        '......hhhhhhhhhhhhh.....',
        '......ddddddddddddd.....',
        '......ddddddddddddd.....',
        '......ddddddddddddd.....',
      ),
      flex: [{ x0: 3, y0: 14, x1: 8, y1: 21, root: 'top', ax: 1, ay: 1 }, { x0: 16, y0: 14, x1: 21, y1: 21, root: 'top', ax: 1, ay: 1 }],
    },
    n: {
      front: part(4,
        ...LONG_TOP_N,
        '....lhhhhhhhhhhhhhhdl...',
        '....lhhhhhhhhhhhhhhdl...',
        '...lhhhhhhhhhhhhhhhhdl..',
        '...lhhhhhhhhhhhhhhhhdl..',
        '....lhhhhdhhhhhdhhhdl...',
        '.....lhhhhdhhhdhhhdl....',
        '.....lhhhdhhhhhdhhdl....',
        '....lhhhhdhhhhhdhhhdl...',
        '....lhhhhhdhhhdhhhhdl...',
        '.....lhhhhdhhhdhhhdl....',
        '.....ldddhdddddhdddl....',
        '......lllllllllllll.....',
      ),
      flex: [{ x0: 3, y0: 14, x1: 21, y1: 21, root: 'top', ax: 1, ay: 1 }],
    },
    e: {
      front: part(4,
        ...LONG_TOP_E,
        '....lhhhhhhhhhddhd......',
        '...lhhhhhhhhd...........',
        '...lhhhhhhhd............',
        '...lhhhhhhhd............',
        '....lhhhhhhd............',
        '.....lhhhhhd............',
        '.....lhhhhhd............',
        '....lhhhhhhl............',
        '....lhhhhhdl............',
        '.....lhhhhdl............',
        '.....ldddddl............',
        '......lllll.............',
      ),
      flex: [{ x0: 2, y0: 12, x1: 12, y1: 21, root: 'top', ax: 1, ay: 1 }],
    },
  },
  {
    id: 'queue', label: 'Ponytail',
    s: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhdhhhdhhdl.....',
        '......ld...sss...dl.....',
        '.......l.........l......',
      ),
      behind: part(8,
        '...................ll...',
        '..................lHHl..',
        '..................lhhl..',
        '..................lhhl..',
        '..................lhhl..',
        '..................lhdl..',
        '...................ldl..',
        '....................l...',
      ),
      flex: [{ x0: 18, y0: 9, x1: 22, y1: 16, root: 'top', ax: 1, ay: 1 }],
    },
    n: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhaaahhhhl.....',
        '......lhhhlHHHlhhdl.....',
        '......lhhhlhhhlhhdl.....',
        '......lhhhlhhhlhhdl.....',
        '......lddhlhhhlhddl.....',
        '.......lddlhhhlddl......',
        '.........llhhdll........',
        '..........lhhdl.........',
        '..........lhhdl.........',
        '...........lhdl.........',
        '............ll..........',
      ),
      flex: [{ x0: 9, y0: 11, x1: 15, y1: 20, root: 'top', ax: 1, ay: 1 }],
    },
    e: {
      front: part(4,
        '..........lllllll.......',
        '........llHHHHHHHl......',
        '......llHHHHHHHHHHl.....',
        '......lHHhhhhhhhhhl.....',
        '....lllhhhhhhhhhhdl.....',
        '...lHHahhhhhhdd.........',
        '...lhhahhhhhdd..........',
        '...lhhllhhl.............',
        '...lhhl.lhl.............',
        '...lhhl.ldl.............',
        '...lhdl..l..............',
        '....ldl.................',
        '.....l..................',
      ),
      flex: [{ x0: 2, y0: 9, x1: 6, y1: 17, root: 'top', ax: 2, ay: 1 }],
    },
  },
  {
    id: 'chignon', label: 'Bun',
    s: {
      front: part(0,
        '..........lllll.........',
        '.........lHHHHHl........',
        '.........lHHhhhl........',
        '.........lhhhhdl........',
        '.........llaaall........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhdhhlhhdhdl.....',
        '......ld...sss...dl.....',
        '......ld.........dl.....',
      ),
    },
    n: {
      front: part(0,
        '..........lllll.........',
        '.........lHHHHHl........',
        '.........lHHhhhl........',
        '.........lhhhhdl........',
        '.........llaaall........',
        '.......llHHHHHHHll......',
        '......lHHHHHHHHHHhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lddhhhhhhhddl.....',
        '.......ldddddddddl......',
        '.........lllllll........',
      ),
    },
    e: {
      front: part(0,
        '........lllll...........',
        '.......lHHHHHl..........',
        '.......lHHhhhl..........',
        '.......lhhhhdl..........',
        '.......llaaall..........',
        '........llHHHHHHHl......',
        '......llHHHHHHHHHHl.....',
        '......lHHhhhhhhhhhl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhdd.........',
        '......lhhhhhdd..........',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
    },
  },
  {
    id: 'tresses', label: 'Braids',
    s: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHlHHHHhl.....',
        '.....lHHHHHHlHHhhhhl....',
        '.....lhhhhhdldhhhhhl....',
        '.....lhhdd.....ddhdl....',
        '.....lhd.........dhl....',
        '.....lhd.........dhl....',
        '.....lhl.........lhl....',
        '....lhHl.........lHhl...',
        '....lhdl.........lhdl...',
        '....lHhl.........lHhl...',
        '....ldhl.........ldhl...',
        '....lHhl.........lHhl...',
        '....lhdl.........lhdl...',
        '....laal.........laal...',
        '....lhdl.........lhdl...',
        '.....ll...........ll....',
      ),
      flex: [{ x0: 3, y0: 13, x1: 8, y1: 22, root: 'top', ax: 1, ay: 1 }, { x0: 17, y0: 13, x1: 21, y1: 22, root: 'top', ax: 1, ay: 1 }],
    },
    n: {
      front: part(4,
        '.........lllllll........',
        '.......llHHHHHHHll......',
        '......lHHHHHlHHHHhl.....',
        '.....lHHHHHHlHHhhhhl....',
        '.....lhhhhhhlhhhhhhl....',
        '.....lhhhhhhlhhhhhhl....',
        '.....lhhhhhhlhhhhhdl....',
        '.....lhhhhhhlhhhhhdl....',
        '.....lhhhhhhlhhhhhdl....',
        '.....lddhhhdldhhhddl....',
        '......lldhhllhhdll......',
        '.......lHhl..lHhl.......',
        '.......ldhl..ldhl.......',
        '.......lHhl..lHhl.......',
        '.......lhdl..lhdl.......',
        '.......laal..laal.......',
        '........ll....ll........',
      ),
      flex: [{ x0: 6, y0: 15, x1: 18, y1: 21, root: 'top', ax: 1, ay: 1 }],
    },
    e: {
      front: part(4,
        ...LONG_TOP_E,
        '.....lhhhhhhhhhdhdl.....',
        '.....lhhhhhhhd..........',
        '.....lhhhhhhd...........',
        '.....lhhhhhl............',
        '......lllHhl............',
        '.........lhdl...........',
        '.........lHhl...........',
        '.........ldhl...........',
        '.........lHhl...........',
        '.........lhdl...........',
        '.........laal...........',
        '.........lhdl...........',
        '..........ll............',
      ),
      flex: [{ x0: 8, y0: 14, x1: 13, y1: 22, root: 'top', ax: 1, ay: 1 }],
    },
  },
  {
    id: 'locks', label: 'Locs',
    s: {
      front: part(4,
        '.........lllllll........',
        '.......llHHlHlHHll......',
        '......lHHHlHHHlHHHl.....',
        '.....lHHHlHHlHHlHHHl....',
        '.....lhHlhhlhlhhlHhl....',
        '.....lhhlhd...dhlhhl....',
        '.....lhdlh.....hlhdl....',
        '....lhhlhd.....dhlhhl...',
        '....lhhlh.......hlhhl...',
        '....lhhld.......dlhdl...',
        '....lhdlh.......hlhdl...',
        '....lhhl.........lhhl...',
        '....lhhl.........lhhl...',
        '....ldd...........ddl...',
        '.....l.............l....',
      ),
      flex: [{ x0: 3, y0: 12, x1: 9, y1: 19, root: 'top', ax: 1, ay: 1 }, { x0: 15, y0: 12, x1: 21, y1: 19, root: 'top', ax: 1, ay: 1 }],
    },
    n: {
      front: part(4,
        '.........lllllll........',
        '.......llHHlHlHHll......',
        '......lHHHlHHHlHHHl.....',
        '.....lHHHlHHlHHlHHHl....',
        '.....lhHlhhlhlhhlHhl....',
        '.....lhhlhhlhlhhlhhl....',
        '.....lhhlhhlhlhhlhdl....',
        '....lhhhlhhlhlhhlhhdl...',
        '....lhhhlhhlhlhhlhhdl...',
        '....lhhhlhhlhlhhlhhdl...',
        '....lhdhlhhlhlhhlhddl...',
        '....lhhhlhdlhldhlhhdl...',
        '....lhdhlhhlhlhhlhddl...',
        '....lddllddldlddllddl...',
        '.....ll..ll...ll..ll....',
      ),
      flex: [{ x0: 3, y0: 12, x1: 21, y1: 19, root: 'top', ax: 1, ay: 1 }],
    },
    e: {
      front: part(4,
        '..........lllllll.......',
        '........llHHlHHHHl......',
        '......llHHlHHHlHHHl.....',
        '.....lHHlHHHlHHHHHl.....',
        '.....lhhlhhlhhlhhhhl....',
        '.....lhhlhhlhhlhdhdl....',
        '.....lhhlhhlhhd.........',
        '....lhhlhhlhhd..........',
        '....lhhlhhlhd...........',
        '....lhhlhhlh............',
        '....lhdlhdlh............',
        '....lhhlhhlh............',
        '....lhhlhhl.............',
        '....ldd.ldd.............',
        '.....l...l..............',
      ),
      flex: [{ x0: 2, y0: 11, x1: 12, y1: 19, root: 'top', ax: 1, ay: 1 }],
    },
  },
  {
    id: 'rase', label: 'Shaved',
    s: {
      front: part(6,
        '..........lllll.........',
        '........lldddddll.......',
        '........lhhdddhhl.......',
        '.......lh.......hl......',
        '.......l.........l......',
      ),
    },
    n: {
      front: part(6,
        '..........lllll.........',
        '........lldddddll.......',
        '........ldhhhhhdl.......',
        '.......ldhhhhhhhdl......',
        '.......ldhhhhhhhdl......',
        '.......ldddddddddl......',
        '.......ldddddddddl......',
        '.......lsdddddddsl......',
      ),
    },
    e: {
      front: part(6,
        '..........llllll........',
        '........lldddddl........',
        '........lhhhhhdddl......',
        '.......lhhhhhd..........',
        '.......lhhhd............',
        '.......ldd..............',
        '.......ldd..............',
        '.......lds..............',
      ),
    },
  },
  {
    // Balding: the tufts stay within the outline of the head, never lighter than the skin.
    // The draw rejects this style if the hair is lighter than the skin (see looks.ts).
    id: 'chauve', label: 'Balding',
    s: {
      front: part(9,
        '........h.......d.......',
        '........h.......d.......',
        '........d.......d.......',
      ),
    },
    n: {
      front: part(12,
        '........d..h.d..d.......',
        '........hhdhhdhhd.......',
        '.........dhhhhdd........',
      ),
    },
    e: {
      front: part(9,
        '........hd..............',
        '........h...............',
        '........h...............',
        '........d...............',
      ),
    },
    q: {
      // Turned toward the screen, only the tuft on the near side shows.
      front: part(9,
        '........h...............',
        '........h...............',
        '........d...............',
      ),
    },
  },
  {
    id: 'bonnet', label: 'Beanie', hat: true,
    s: {
      front: part(0,
        '...........ccc..........',
        '..........cAAAc.........',
        '..........cAaac.........',
        '.........ccbbbcc........',
        '.......ccAAAAAAAcc......',
        '......cAAaaaaaaaabc.....',
        '......caaaaaaaaaabc.....',
        '......cAaAaAaAaAabc.....',
        '......cbbbbbbbbbbbc.....',
        '......ld...sss...dl.....',
        '.......l.........l......',
      ),
      flex: [{ x0: 9, y0: 0, x1: 15, y1: 3, root: 'bottom', ax: 1, ay: 1 }],
    },
    n: {
      front: part(0,
        '...........ccc..........',
        '..........cAAAc.........',
        '..........cAaac.........',
        '.........ccbbbcc........',
        '.......ccAAAAAAAcc......',
        '......cAAaaaaaaaabc.....',
        '......caaaaaaaaaabc.....',
        '......cAaAaAaAaAabc.....',
        '......cbbbbbbbbbbbc.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lddhhhhhhhddl.....',
        '.......ldddddddddl......',
        '.........lllllll........',
      ),
      flex: [{ x0: 9, y0: 0, x1: 15, y1: 3, root: 'bottom', ax: 1, ay: 1 }],
    },
    e: {
      front: part(0,
        '..........ccc...........',
        '.........cAAAc..........',
        '.........cAaac..........',
        '........ccbbbccc........',
        '........ccAAAAAAAc......',
        '......ccAAaaaaaaaac.....',
        '......cAaaaaaaaaabc.....',
        '......cAaAaAaAaAabc.....',
        '......cbbbbbbbbbbbc.....',
        '......lhhhhhhdd.........',
        '......lhhhhhdd..........',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
      flex: [{ x0: 8, y0: 0, x1: 14, y1: 3, root: 'bottom', ax: 1, ay: 1 }],
    },
  },
  {
    // Soft cap: a low crown, a seam, a curved brim narrower than the head. Never a helmet.
    id: 'casquette', label: 'Cap', hat: true,
    s: {
      front: part(3,
        '..........ccccc.........',
        '........ccAAAaacc.......',
        '.......cAAaaaaaabc......',
        '.......cAaaAaaaabc......',
        '.......caaaAaaabbc......',
        '.......cbbbbbbbbbc......',
        '........cAAAAaaac.......',
        '.........cbbbbbc........',
      ),
    },
    n: {
      front: part(3,
        '..........ccccc.........',
        '........ccAAAaacc.......',
        '.......cAAaaaaaabc......',
        '.......cAaaaaaaabc......',
        '.......caaaaaaabbc......',
        '.......cbbaccabbbc......',
        '......lhhbbbbbbbhhl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lddhhhhhhhddl.....',
        '.......ldddddddddl......',
        '.........lllllll........',
      ),
    },
    e: {
      front: part(3,
        '...........ccccc........',
        '.........ccAAAaacc......',
        '........cAAaaaaaabc.....',
        '.......cAaaaaaaaabc.....',
        '.......caaaaaaaaabc.....',
        '.......cbbbbbbbbbAAAc...',
        '......lhhhhhhdd.cccc....',
        '......lhhhhhdd..........',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
    },
  },
  {
    id: 'gavroche', label: 'Newsboy cap', hat: true,
    s: {
      front: part(3,
        '.........ccccccc........',
        '......cccAAAAAAAccc.....',
        '.....cAAAAAaaaaaaaac....',
        '.....caaaaaaaaaaaaac....',
        '.....cbbaaaaaaaaabbc....',
        '......cbbbbbbbbbbbc.....',
        '.......cAAAAAAAAAc......',
        '......l.cbbbbbbbc.l.....',
        '......ld.........dl.....',
      ),
    },
    n: {
      front: part(3,
        '.........ccccccc........',
        '......cccAAAAAAAccc.....',
        '.....cAAAAAaaaaaaaac....',
        '.....caaaaaaaaaaaaac....',
        '.....cbbaaaaaaaaabbc....',
        '......cbbbbbbbbbbbc.....',
        '......lhhhhhhhhhhhl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lddhhhhhhhddl.....',
        '.......ldddddddddl......',
        '.........lllllll........',
      ),
    },
    e: {
      front: part(3,
        '.........cccccc.........',
        '......cccAAAAAAccc......',
        '.....cAAAAaaaaaaaac.....',
        '.....caaaaaaaaaaaaac....',
        '.....cbbaaaaaaaaaabc....',
        '......cbbbbbbbbbbbcAc...',
        '......lhhhhhd....cbbbc..',
        '......lhhhhd......ccc...',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
    },
  },
  {
    // City fedora: pinched crown, dark ribbon, a one-pixel brim. Charcoal, navy or camel, never straw.
    id: 'feutre', label: 'Fedora', hat: true,
    s: {
      front: part(3,
        '.........ccc.ccc........',
        '........cAAAcAaac.......',
        '........cAAaaaaac.......',
        '........cAaaaaabc.......',
        '........cbbbbbbbc.......',
        '......ccbbbbbbbbbcc.....',
        '......cAAAaaaaaaabc.....',
        '.......ccccccccccc......',
        '......ld.........dl.....',
      ),
    },
    n: {
      front: part(3,
        '.........ccc.ccc........',
        '........cAAAcAaac.......',
        '........cAAaaaaac.......',
        '........cAaaaaabc.......',
        '........cbbbbbbbc.......',
        '......ccbbbbbbbbbcc.....',
        '......cAAAaaaaaaabc.....',
        '.......ccccccccccc......',
        '......lhhhhhhhhhhdl.....',
        '......lhhhhhhhhhhdl.....',
        '......lddhhhhhhhddl.....',
        '.......ldddddddddl......',
        '.........lllllll........',
      ),
    },
    e: {
      front: part(3,
        '..........cccc..........',
        '.........cAAcac.........',
        '.........cAaaaac........',
        '.........cAaaabc........',
        '.........cbbbbbc........',
        '.......ccbbbbbbbcc......',
        '......cAAAaaaaaaaabc....',
        '.......cccccccccccc.....',
        '......lhhhhhd...........',
        '......lhhl..............',
        '......lhhl..............',
        '......lhdl..............',
        '......lddl..............',
        '.......ll...............',
      ),
    },
  },
  {
    // Scarf: it hugs the face, drapes over the shoulders, ends in a point on the chest. Folds start at the chin.
    id: 'foulard', label: 'Headscarf', hat: true,
    s: {
      front: part(4,
        '..........ccccc.........',
        '........ccAAAAacc.......',
        '.......cAAAAaaaaac......',
        '......cAAAaaaaaaabc.....',
        '......cAAaaaaaaaabc.....',
        '......cAabbbbbbbabc.....',
        '......cab.......bac.....',
        '......cab.......bac.....',
        '......cab.......bac.....',
        '......caab.....baac.....',
        '......caab.....baac.....',
        '......caaab...baaac.....',
        '......caaabbbbbaaac.....',
        '.....cAaaaaabaaaaabc....',
        '.....cAaaabaaabaaabc....',
        '.....caaaabaaabaaabc....',
        '......ccaabaaabaacc.....',
        '........caabaaac........',
        '.........caabac.........',
        '..........cac...........',
        '...........c............',
      ),
    },
    n: {
      front: part(4,
        '..........ccccc.........',
        '........ccAAAAacc.......',
        '.......cAAAAaaaaac......',
        '......cAAAaaaaaaabc.....',
        '......cAAaaaaaaaabc.....',
        '......cAaaaaaaaaabc.....',
        '......cAaaaaaaaaabc.....',
        '......caaaaaaaaaabc.....',
        '......caaaaaaaaaabc.....',
        '......caaaaaaaaaabc.....',
        '......caaaaaaaaaabc.....',
        '......caaaabaaaaabc.....',
        '......caaaabaaaaabc.....',
        '.....cAaaaabaaaaaabc....',
        '.....caaaaabaaaaaabc....',
        '.....caaaabaaaaaaabc....',
        '......ccaabaaaaaacc.....',
        '........ccaabaacc.......',
        '..........cacc..........',
      ),
    },
    e: {
      front: part(4,
        '..........cccccc........',
        '........ccAAAAAac.......',
        '.......cAAAAaaaaac......',
        '......cAAAaaaaaaabc.....',
        '......cAaaaaaaaaabc.....',
        '......caaaaaaabbbc......',
        '......caaaaaab..........',
        '......caaaaab...........',
        '......caaaaab...........',
        '......caaaaab...........',
        '......caaaaaab..........',
        '......caaaaaaab.........',
        '......caaabaaaabc.......',
        '......caaabaaaaabc......',
        '.....caaaabaaaaabc......',
        '.....caaabaaaaabc.......',
        '......ccabaaaabc........',
        '........caaabc..........',
        '.........cccc...........',
      ),
    },
  },
  {
    id: 'bandeau', label: 'Headband', hat: true,
    s: {
      front: part(2,
        '.........ll.l.ll........',
        '.......llHHlHlHHll......',
        '......lHHHHHHHHHHHl.....',
        '.....lHHhHHhHhHHhHHl....',
        '.....lhhhhhhhhhhhhhl....',
        '.....caAaAaAaAaAaabc....',
        '.....cbbbbbbbbbbbbbc....',
        '.....ld...........dl....',
        '.....ld...........dl....',
        '......l...........l.....',
      ),
    },
    n: {
      front: part(2,
        '.........ll.l.ll........',
        '.......llHHlHlHHll......',
        '......lHHHHHHHHHHHl.....',
        '.....lHHhHHhHhHHhHHl....',
        '.....lhhhhhhhhhhhhhl....',
        '.....caAaAaAaAaAaabc....',
        '.....cbbbbbbbbbbbbbc....',
        '.....lhhhhhhhhhhhhhl....',
        '.....lhhhddhhhhhhhdl....',
        '.....lhhhhhhhhddhhdl....',
        '.....lddhhhhhhhhhddl....',
        '......ldddddddddddl.....',
        '.......lllllllllll......',
      ),
    },
    e: {
      front: part(2,
        '..........ll.ll.........',
        '........llHHlHHll.......',
        '......llHHHHHHHHHl......',
        '.....lHHhHHhHHhHHl......',
        '.....lhhhhhhhhhhhhl.....',
        '.....caAaAaAaAaAaabc....',
        '.....cbbbbbbbbbbbbbc....',
        '.....lhhhhhhd...........',
        '.....lhdhhhd............',
        '.....lhhhhl.............',
        '.....lhdhhl.............',
        '.....lddhdl.............',
        '......llll..............',
      ),
    },
  },
];

// ---------------------------------------------------------------------------------------------
// Head accessories
// ---------------------------------------------------------------------------------------------

export type HeadAccId = 'lunettes' | 'lunettesCarrees' | 'casque' | 'barbe' | 'moustache' | 'bouc';

export interface HeadAcc {
  id: HeadAccId;
  label: string;
  /** Drawn above the hair (helmet) or beneath it (glasses, beard). */
  overHair: boolean;
  /** Frame: neutral slot, tuned by contrast. */
  glass?: boolean;
  /** Takes the headwear ramp rather than the bright accessory colour. */
  hat?: boolean;
  s: Part | null;
  n: Part | null;
  e: Part | null;
  /** Three-quarter view toward the right of the screen: seated face, turned toward its monitor. */
  q: Part | null;
}

export const HEAD_ACCS: readonly HeadAcc[] = [
  {
    // One-pixel frame, empty lenses: the skin shows. The bridge is one pixel, at eye height. Nothing sticks out of the face.
    id: 'lunettes', label: 'Round glasses', overHair: false, glass: true,
    s: part(10,
      '.........aaa.aaa........',
      '........a...a...a.......',
      '........a.......a.......',
      '.........aaa.aaa........',
    ),
    n: null,
    e: part(10,
      '..............aa........',
      '..........aaaa..a.......',
      '.............a..a.......',
      '..............aa........',
    ),
    q: part(10,
      '...........aaa.a........',
      '........aaa...a.a.......',
      '..........a.....a.......',
      '...........aaa.a........',
    ),
  },
  {
    id: 'lunettesCarrees', label: 'Square glasses', overHair: false, glass: true,
    s: part(10,
      '........aaaa.aaaa.......',
      '........a...a...a.......',
      '........a.......a.......',
      '........aaaa.aaaa.......',
    ),
    n: null,
    e: part(10,
      '.............aaaa.......',
      '..........aaaa..a.......',
      '.............a..a.......',
      '.............aaaa.......',
    ),
    q: part(10,
      '..........aaaa.aa.......',
      '........aaa...a.a.......',
      '..........a.....a.......',
      '..........aaaa.aa.......',
    ),
  },
  {
    id: 'casque', label: 'Headphones', overHair: true, hat: true,
    // A thin band following the head, two earphones at ear height. It sticks out by only one pixel.
    s: part(3,
      '..........ccccc.........',
      '........ccaaaaacc.......',
      '.......caa.....aac......',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '.....cac.........cac....',
      '.....caa.........aac....',
      '.....cAa.........abc....',
      '.....caa.........abc....',
      '.....cbb.........bbc....',
      '......cc.........cc.....',
    ),
    n: part(3,
      '..........ccccc.........',
      '........ccaaaaacc.......',
      '.......caa.....aac......',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '.....cac.........cac....',
      '.....caa.........aac....',
      '.....cAa.........abc....',
      '.....caa.........abc....',
      '.....cbb.........bbc....',
      '......cc.........cc.....',
    ),
    e: part(3,
      '..........cccc..........',
      '.........caaaac.........',
      '.........cacc...........',
      '.........cac............',
      '.........cac............',
      '.........cac............',
      '.........cac............',
      '........caaac...........',
      '........cAabc...........',
      '........caabc...........',
      '........cbbbc...........',
      '.........ccc............',
    ),
    q: part(3,
      '..........ccccc.........',
      '........ccaaaaacc.......',
      '.......caa.....aac......',
      '......ca.........ac.....',
      '......ca.........ac.....',
      '......ca.........c......',
      '......ca................',
      '.....cac................',
      '.....caa................',
      '.....cAa................',
      '.....caa................',
      '.....cbb................',
      '......cc................',
    ),
  },
  {
    id: 'barbe', label: 'Beard', overHair: false,
    s: part(12,
      '........d.......d.......',
      '........hd.hhh.dh.......',
      '.........hh...hh........',
      '..........hhhhh.........',
      '..........lllll.........',
    ),
    n: null,
    e: part(12,
      '...........d............',
      '...........hd..hh.......',
      '..........hhhh..........',
      '..........hhhhhh........',
      '..........llllll........',
    ),
    q: part(12,
      '.........d..............',
      '.........hd..hhh........',
      '.........hhh...h........',
      '..........hhhhh.........',
      '..........lllll.........',
    ),
  },
  {
    id: 'moustache', label: 'Moustache', overHair: false,
    s: part(13,
      '..........dhhhd.........',
    ),
    n: null,
    e: part(13,
      '..............hhh.......',
    ),
    q: part(13,
      '............dhhhd.......',
    ),
  },
  {
    id: 'bouc', label: 'Goatee', overHair: false,
    s: part(15,
      '...........hhh..........',
      '...........lll..........',
    ),
    n: null,
    e: part(15,
      '..............hh........',
      '..............ll........',
    ),
    q: part(15,
      '............hhh.........',
      '............lll.........',
    ),
  },
];

export const HEAD_ACC_BY_ID: Readonly<Record<string, HeadAcc>> = Object.fromEntries(HEAD_ACCS.map((a) => [a.id, a]));

// ---------------------------------------------------------------------------------------------
// Cell rendering
// ---------------------------------------------------------------------------------------------

/** Deforms the flexible zones according to the trail (lx, ly): the tips of the locks move, the root stays. */
const applyFlex = (src: Ix, flex: readonly Flex[], lx: number, ly: number): Ix => {
  if ((lx === 0 && ly === 0) || flex.length === 0) return src;
  const out = src.clone();
  for (const f of flex) {
    const margin = 3;
    const y1 = Math.min(HAIR_CELL_H - 1, f.y1 + margin);
    const x0 = Math.max(0, f.x0 - margin), x1 = Math.min(HAIR_CELL_W - 1, f.x1 + margin);
    const y0 = Math.max(0, f.y0 - margin);
    const inZone = (x: number, y: number) => x >= f.x0 && x <= f.x1 && y >= f.y0 && y <= f.y1;
    // Clears the zone, then reads each destination pixel back by inverse transform.
    for (let y = f.y0; y <= f.y1; y++) for (let x = f.x0; x <= f.x1; x++) out.put(x, y, 0);
    const weight = (x: number, y: number): number => {
      switch (f.root) {
        case 'top': return Math.max(0, Math.min(1, (y - f.y0) / Math.max(1, f.y1 - f.y0)));
        case 'bottom': return Math.max(0, Math.min(1, (f.y1 - y) / Math.max(1, f.y1 - f.y0)));
        case 'left': return Math.max(0, Math.min(1, (x - f.x0) / Math.max(1, f.x1 - f.x0)));
        case 'right': return Math.max(0, Math.min(1, (f.x1 - x) / Math.max(1, f.x1 - f.x0)));
      }
    };
    for (let y = y0; y <= y1; y++) {
      for (let x = x0; x <= x1; x++) {
        const t = weight(x, y);
        const sx = x - Math.round(lx * (f.ax ?? 1) * t);
        const sy = y - Math.round(ly * (f.ay ?? 1) * t);
        if (!inZone(sx, sy)) continue;
        const v = src.at(sx, sy);
        if (v) out.put(x, y, v);
      }
    }
  }
  return out;
};

const HAT_MAP: Record<string, number> = {
  ...MAP,
  c: SLOT.HAT_LN, A: SLOT.HAT_HI, a: SLOT.HAT, b: SLOT.HAT_LO,
};

const GLASS_MAP: Record<string, number> = {
  ...MAP,
  a: SLOT.GLASS, A: SLOT.GLASS_HI, b: SLOT.GLASS,
};

const renderPart = (p: Part | null | undefined, map: Record<string, number> = MAP): Ix | null => {
  if (!p) return null;
  const ix = new Ix();
  ix.rows(0, p.y, p.rows, map);
  return ix;
};

/** Light, base, dark, outline sets of the hair and headwear ramps. */
const RAMPS: ReadonlyArray<readonly [number, number, number, number]> = [
  [SLOT.HAIR_HI, SLOT.HAIR, SLOT.HAIR_LO, SLOT.HAIR_LN],
  [SLOT.HAT_HI, SLOT.HAT, SLOT.HAT_LO, SLOT.HAT_LN],
];

/**
 * Single light: the highlight exists only on the window side, and it breaks up instead of forming a band.
 * The opposite flank drops a notch. Applied after any flip: the light stays on the left of the image.
 */
const relight = (src: Ix | null): Ix | null => {
  if (!src) return null;
  const out = src.clone();
  for (let y = -6; y < 34; y++) {
    let x = -10;
    while (x < 34) {
      const v = src.at(x, y);
      const ramp = RAMPS.find((r) => r[0] === v || r[1] === v || r[2] === v);
      if (!ramp) { x++; continue; }
      let e = x;
      while (e + 1 < 34) {
        const w = src.at(e + 1, y);
        if (w !== ramp[0] && w !== ramp[1] && w !== ramp[2]) break;
        e++;
      }
      const len = e - x + 1;
      if (len >= 3) {
        // Highlight: only in the 55% on the light side, and a step every four pixels.
        for (let i = x; i <= e; i++) {
          if (src.at(i, y) !== ramp[0]) continue;
          const t = (i - x) / len;
          if (t >= 0.55 || (i - x + y) % 4 === 3) out.put(i, y, ramp[1]);
        }
        // The dark edge goes on the side opposite the light.
        if (src.at(x, y) === ramp[2] && src.at(e, y) !== ramp[2]) out.put(x, y, ramp[1]);
        if (src.at(e, y) === ramp[1]) out.put(e, y, ramp[2]);
      }
      x = e + 1;
    }
  }
  return out;
};

export interface HairCells {
  front: Ix | null;
  behind: Ix | null;
}

/** Cell of a style, for a given view and trail. `w` is the mirror of `e`. */
export const renderHair = (style: HairStyle, view: 's' | 'n' | 'e' | 'w' | 'q' | 'p', lx = 0, ly = 0): HairCells => {
  const mirror = view === 'w' || (view === 'p' && !!style.q);
  const v = view === 'w' ? style.e
    : view === 'q' || view === 'p' ? (style.q ?? style.s)
      : style[view];
  // Mirrored view: the trail is inverted first, the image afterwards.
  const tx = mirror ? -lx : lx;
  const map = style.hat ? HAT_MAP : MAP;
  let front = renderPart(v.front, map);
  let behind = renderPart(v.behind, map);
  if (v.flex) {
    if (front) front = applyFlex(front, v.flex, tx, ly);
    if (behind) behind = applyFlex(behind, v.flex, tx, ly);
  }
  if (mirror) {
    front = front ? front.flipped() : null;
    behind = behind ? behind.flipped() : null;
  }
  return { front: relight(front), behind: relight(behind) };
};

export const renderHeadAcc = (acc: HeadAcc, view: 's' | 'n' | 'e' | 'w' | 'q' | 'p'): Ix | null => {
  const mirror = view === 'w' || view === 'p';
  const key = view === 'w' ? 'e' : view === 'p' ? 'q' : view;
  const part_ = acc[key];
  if (!part_) return null;
  const map = acc.glass ? GLASS_MAP : acc.hat ? HAT_MAP : MAP;
  const ix = renderPart(part_, map);
  if (!ix) return null;
  return relight(mirror ? ix.flipped() : ix);
};
