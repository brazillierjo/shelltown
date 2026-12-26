// Tool icons, 16 x 16, generic and original. Same rules as the rest: coloured outlines,
// light from the top, three to five tones per material, never pure black, no logo.
import { alpha, blue, green, hex, mix, Pixels, red, rgba, type AtlasRect, type Color } from '../pixel.ts';
import { RAMPS } from '../../pixel/palette.ts';

export type IconId =
  | 'terminal' | 'file' | 'pencil' | 'search' | 'globe' | 'branch' | 'database' | 'toolbox'
  | 'subagent' | 'card' | 'link' | 'bell' | 'cloud' | 'clock' | 'bolt' | 'warning';

export const ICON_SIZE = 16;

// Saturation lowered by a notch relative to the starting colours: the icons do not shout louder than the sprites.
const calm = (c: Color): Color => {
  const g = Math.round(0.3 * red(c) + 0.59 * green(c) + 0.11 * blue(c));
  return mix(c, rgba(g, g, g, alpha(c)), 0.14);
};

// The icons' colours are steps of the master palette (pixel/palette.ts), like the world they float over.
const { onyx: O, stone: S, brass: Br, brick: K, oak: W, jade: J, steel: L } = RAMPS;
const PAL: Record<string, Color> = Object.fromEntries(Object.entries({
  k: O[5], K: S[0],
  w: S[5], W: S[4], x: S[3],
  g: S[2], G: S[1], h: S[0],
  a: L[6], b: L[5], B: L[3], n: L[2], N: L[1],
  t: J[4], T: J[3], u: J[2],
  y: Br[4], Y: Br[3], o: Br[2], O: Br[1],
  r: K[4], R: K[3], s: K[2],
  v: L[4], V: L[2], z: L[1],
  p: K[5], P: K[3],
  l: J[5], L: J[3], m: J[1],
  c: W[5], C: W[3], d: W[2],
}).map(([k, c]) => [k, calm(hex(c))]));

const ROWS: Record<IconId, readonly string[]> = {
  terminal: [
    '................',
    '.kkkkkkkkkkkkkk.',
    'kggggggggggggggk',
    'kGRGYGLGGGGGGGGk',
    'khhhhhhhhhhhhhhk',
    'kNNNNNNNNNNNNNNk',
    'kNtNNNNNNNNNNNNk',
    'kNNtNNNNNNNNNNNk',
    'kNNNtNNNNNNNNNNk',
    'kNNtNNNNNNNNNNNk',
    'kNtNNNNwwwwNNNNk',
    'kNNNNNNNNNNNNNNk',
    'knnnnnnnnnnnnnnk',
    '.kkkkkkkkkkkkkk.',
    '................',
    '................',
  ],
  file: [
    '...kkkkkkkk.....',
    '..kwwwwwwwkk....',
    '..kwwwwwwwkWk...',
    '..kwwwwwwwkWWk..',
    '..kwWWWWWwkkkk..',
    '..kwwwwwwwwxxk..',
    '..kwWWWWWWWwwk..',
    '..kwwwwwwwwwwk..',
    '..kwWWWWWWWwwk..',
    '..kwwwwwwwwwwk..',
    '..kwWWWWwwwwwk..',
    '..kwwwwwwwwwwk..',
    '..kWWWWWWWWWWk..',
    '..kxxxxxxxxxxk..',
    '...kkkkkkkkkk...',
    '................',
  ],
  pencil: [
    '................',
    '..........kkk...',
    '.........kpppk..',
    '........kpPPPPk.',
    '.......kxkPPPPk.',
    '......kYYxkPPk..',
    '.....kYYYYxkk...',
    '....kYYYYooxk...',
    '...kYYYYoook....',
    '..kcYYYoook.....',
    '..kccYoook......',
    '.kdcccook.......',
    '.kddcckk........',
    '.kkkkk..........',
    '................',
    '................',
  ],
  search: [
    '................',
    '....kkkkkk......',
    '...kGggggGk.....',
    '..kgaawbbbgk....',
    '.kGawwbbbbbGk...',
    '.kgawbbbbbbgk...',
    '.kgbbbbbbbBgk...',
    '.kgbbbbbbBBgk...',
    '.kGbbbbBBBBGk...',
    '..kgBBBBBBgkk...',
    '...kGggggGkOOk..',
    '....kkkkkkkOOOk.',
    '...........kOOOk',
    '............kOok',
    '.............kk.',
    '................',
  ],
  globe: [
    '................',
    '.....kkkkkk.....',
    '...kkaabLLbkk...',
    '..kaabLlLLbbbk..',
    '..kabbLLLLbbbk..',
    '.kabLLLLLbbbLLk.',
    '.kbbLLLLbbbLlLk.',
    '.kbbbLLLbbbLLLk.',
    '.kbbbbLLbbbbLBk.',
    '.kBbbbbLLbbbBBk.',
    '.kBBbbbLLbbBBBk.',
    '..kBBbbLmBBBnk..',
    '..knBBBBBBBnnk..',
    '...kknnnnnnkk...',
    '.....kkkkkk.....',
    '................',
  ],
  branch: [
    '................',
    '...kkk.....kkk..',
    '..ktTTk...kvVVk.',
    '..kTTuk...kVVzk.',
    '..kTuuk...kVzzk.',
    '...kkk.....kkk..',
    '...kTk....kVk...',
    '...kTk...kVVk...',
    '...kTk..kVVk....',
    '...kTkkkVVk.....',
    '...kTTVVVk......',
    '...kTkkkk.......',
    '...kkk..........',
    '..ktTTk.........',
    '..kTuuk.........',
    '...kkk..........',
  ],
  database: [
    '................',
    '....kkkkkkkk....',
    '..kkaaaabbbbkk..',
    '.kaabbbbbbbbbBk.',
    '.kkbbbbbbbbBBkk.',
    '.kBkkkkkkkkkkBk.',
    '.kbbbbbbbbbBBBk.',
    '.kkbbbbbbbBBBkk.',
    '.kBkkkkkkkkkkBk.',
    '.kbbbbbbbbbBBBk.',
    '.kkbbbbbbBBBBkk.',
    '.kBkkkkkkkkkkBk.',
    '.kbbbbbbbBBBBnk.',
    '..kkBBBBBBBnkk..',
    '....kkkkkkkk....',
    '................',
  ],
  toolbox: [
    '................',
    '................',
    '.....kkkkkk.....',
    '....kGgggGGk....',
    '....kGkkkkGk....',
    '.kkkkkkkkkkkkkk.',
    'krrrrrrrrrrrrrrk',
    'kRRRRRRRRRRRRRRk',
    'ksssssskkssssssk',
    'kkkkkkkyYkkkkkkk',
    'kRRRRRRkkRRRRRRk',
    'kRRRRRRRRRRRRRRk',
    'kRRRRRRRRRRRRRRk',
    'ksssssssssssssskk'.slice(0, 16),
    '.kkkkkkkkkkkkkk.',
    '................',
  ],
  subagent: [
    '................',
    '...kVkkkkk......',
    '..kwVwwwwkxk....',
    '..kwVwwwwkxxk...',
    '..kwwwwwwkkkkk..',
    '..kwwwwwwwwwwk..',
    '..kwkkwwwkkwwk..',
    '..kwkkwwwkkwwk..',
    '..kpwwwwwwwpwk..',
    '..kwwwwRRwwwwk..',
    '..kxwwwwwwwwxk..',
    '..kxxxxxxxxxxk..',
    '...kkkkkkkkkk...',
    '....k.....k.....',
    '...kk....kk.....',
    '................',
  ],
  card: [
    '................',
    '.......kkk......',
    '......kRrRk.....',
    '......kRRsk.....',
    '.kkkkkkkskkkkkk.',
    '.kyyyyyyyyyyyyk.',
    '.kYYYYYYYYYYYYk.',
    '.kYoooooooYYYYk.',
    '.kYYYYYYYYYYYYk.',
    '.kYoooooooooYYk.',
    '.kYYYYYYYYYYYYk.',
    '.kYooooooYYYYYk.',
    '.koooooooooooOk.',
    '.kkkkkkkkkkkkkk.',
    '................',
    '................',
  ],
  link: [
    '................',
    '................',
    '................',
    '................',
    '..kkkkkk.kkkkk..',
    '.kaaabbbkkaabbk.',
    'kabkkkkbbbkkkbBk',
    'kbk...kbBk...kBk',
    'kbk...kbBk...kBk',
    'kbBkkkbBBkkkkBBk',
    '.kBBBBkkBBBBBnk.',
    '..kkkkk.kkkkkk..',
    '................',
    '................',
    '................',
    '................',
  ],
  bell: [
    '.......kk.......',
    '......kyYk......',
    '.....kkkkkk.....',
    '....kyyyYYYk....',
    '...kyyYYYYYok...',
    '...kyYYYYYYok...',
    '...kyYYYYYYok...',
    '...kYYYYYYooOk..'.slice(0, 15) + '.',
    '..kyYYYYYYYook..',
    '..kYYYYYYYoooOk.'.slice(0, 15) + '.',
    '.kyYYYYYYYYoooOk',
    '.kooooooooooooOk',
    '.kkkkkkkkkkkkkkk',
    '......kOOOk.....',
    '.......kkk......',
    '................',
  ],
  cloud: [
    '................',
    '................',
    '................',
    '.......kkkk.....',
    '......kwwwwk....',
    '..kkk.kwwwwWk...',
    '.kwwwkwwwwwWkkk.',
    '.kwwwwwwwwwWWWWk',
    'kwwwwwwwwwwwWWWk',
    'kwwwwwwwwwwWWWWk',
    'kWwwwwwwwWWWWWxk',
    'kWWWWWWWWWWWxxxk',
    '.kxxxxxxxxxxxxk.',
    '..kkkkkkkkkkkk..',
    '................',
    '................',
  ],
  clock: [
    '.....kkkkkk.....',
    '...kkYYYYYokk...',
    '..kYYkkkkkkoOk..',
    '.kYkkwwKwwwkkOk.',
    '.kYkwwwKwwwwkOk.',
    'kYkwwwwKwwwwwkOk',
    'kYkwwwwKwwwwwkOk',
    'kYkKwwwKKKwwKkOk',
    'kokwwwwwwwKKwkOk',
    'kokWwwwwwwwwWkOk',
    '.kOkWWwwwwWWkOk.',
    '.kOkkWWKWWWkkOk.',
    '..kOOkkkkkkOOk..',
    '...kkOOOOOOkk...',
    '.....kkkkkk.....',
    '................',
  ],
  bolt: [
    '................',
    '........kkkkk...',
    '.......kyyyYk...',
    '......kyyyYk....',
    '.....kyyyYk.....',
    '....kyyyYkkkk...',
    '...kyyyYYYYYk...',
    '...kkkkkYYYk....',
    '......kYYok.....',
    '.....kYYok......',
    '....kYook.......',
    '....kYok........',
    '...kYok.........',
    '...kok..........',
    '...kk...........',
    '................',
  ],
  warning: [
    '................',
    '.......kk.......',
    '......kyYk......',
    '......kyYk......',
    '.....kyYYYk.....',
    '.....kyKKYk.....',
    '....kyYKKYYk....',
    '....kyYKKYYk....',
    '...kyYYKKYYYk...',
    '...kyYYKKYYYk...',
    '..kyYYYYYYYYok..',
    '..kyYYYKKYYYok..',
    '.kyYYYYKKYYYook.',
    '.kooooooooooooOk'.slice(0, 15) + '.',
    '.kkkkkkkkkkkkkk.',
    '................',
  ],
};

export const ICON_IDS = Object.keys(ROWS) as IconId[];

export const ICON_LABELS: Readonly<Record<IconId, string>> = {
  terminal: 'Terminal', file: 'File', pencil: 'Pencil', search: 'Magnifier', globe: 'Globe', branch: 'Branch',
  database: 'Database', toolbox: 'Toolbox', subagent: 'Sub-agent', card: 'Card', link: 'Link',
  bell: 'Bell', cloud: 'Cloud', clock: 'Clock', bolt: 'Bolt', warning: 'Warning',
};

const rowsOf = (id: IconId): readonly string[] => {
  const rows = ROWS[id];
  if (rows.length !== ICON_SIZE) throw new Error(`Icon ${id}: ${rows.length} rows`);
  rows.forEach((r, j) => {
    if (r.length !== ICON_SIZE) throw new Error(`Icon ${id}, row ${j}: ${r.length} columns`);
  });
  return rows;
};

export const renderIcon = (id: IconId): Pixels => {
  const p = new Pixels(ICON_SIZE, ICON_SIZE);
  p.sprite(0, 0, rowsOf(id), PAL);
  return p;
};

export interface IconAtlas {
  pixels: Pixels;
  rects: Readonly<Record<IconId, AtlasRect>>;
}

/** Atlas of icons in direct colours: one line of 16 cells, with a margin of 1 to avoid bleeding. */
export const buildIconAtlas = (): IconAtlas => {
  const columns = 8;
  const rowsCount = Math.ceil(ICON_IDS.length / columns);
  const pixels = new Pixels(columns * (ICON_SIZE + 2), rowsCount * (ICON_SIZE + 2));
  const rects = {} as Record<IconId, AtlasRect>;
  ICON_IDS.forEach((id, i) => {
    const x = 1 + (i % columns) * (ICON_SIZE + 2);
    const y = 1 + Math.floor(i / columns) * (ICON_SIZE + 2);
    pixels.blit(renderIcon(id), x, y);
    rects[id] = { x, y, w: ICON_SIZE, h: ICON_SIZE };
  });
  return { pixels, rects };
};
