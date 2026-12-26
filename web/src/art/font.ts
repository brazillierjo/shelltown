// Shelltown's original pixel font: tall-waisted capitals, in the manner of a thirties New York shop sign,
// digits and French accents included. Three native sizes: the larger sizes are smoothed at the texel level, never scaled up.
import { Pixels } from './pixel.ts';
import type { Color } from './pixel.ts';

type Rows = readonly string[];

// 7-row grid. The tall waist (bar at the upper third) gives the font its character.
const BASE: Readonly<Record<string, Rows>> = {
  A: ['.###.', '#...#', '#####', '#...#', '#...#', '#...#', '#...#'],
  B: ['####.', '#...#', '####.', '#...#', '#...#', '#...#', '####.'],
  C: ['.####', '#....', '#....', '#....', '#....', '#....', '.####'],
  D: ['####.', '#...#', '#...#', '#...#', '#...#', '#...#', '####.'],
  E: ['#####', '#....', '####.', '#....', '#....', '#....', '#####'],
  F: ['#####', '#....', '####.', '#....', '#....', '#....', '#....'],
  G: ['.####', '#....', '#....', '#..##', '#...#', '#...#', '.####'],
  H: ['#...#', '#...#', '#####', '#...#', '#...#', '#...#', '#...#'],
  I: ['###', '.#.', '.#.', '.#.', '.#.', '.#.', '###'],
  J: ['..###', '....#', '....#', '....#', '....#', '#...#', '.###.'],
  K: ['#...#', '#..#.', '###..', '#..#.', '#...#', '#...#', '#...#'],
  L: ['#....', '#....', '#....', '#....', '#....', '#....', '#####'],
  M: ['#...#', '##.##', '#.#.#', '#...#', '#...#', '#...#', '#...#'],
  N: ['#...#', '##..#', '#.#.#', '#..##', '#...#', '#...#', '#...#'],
  O: ['.###.', '#...#', '#...#', '#...#', '#...#', '#...#', '.###.'],
  P: ['####.', '#...#', '####.', '#....', '#....', '#....', '#....'],
  Q: ['.###.', '#...#', '#...#', '#...#', '#.#.#', '#..#.', '.##.#'],
  R: ['####.', '#...#', '####.', '#..#.', '#...#', '#...#', '#...#'],
  S: ['.####', '#....', '.###.', '....#', '....#', '....#', '####.'],
  T: ['#####', '..#..', '..#..', '..#..', '..#..', '..#..', '..#..'],
  U: ['#...#', '#...#', '#...#', '#...#', '#...#', '#...#', '.###.'],
  V: ['#...#', '#...#', '#...#', '#...#', '#...#', '.#.#.', '..#..'],
  W: ['#...#', '#...#', '#...#', '#...#', '#.#.#', '##.##', '#...#'],
  X: ['#...#', '#...#', '.#.#.', '..#..', '.#.#.', '#...#', '#...#'],
  Y: ['#...#', '#...#', '.#.#.', '..#..', '..#..', '..#..', '..#..'],
  Z: ['#####', '....#', '...#.', '..#..', '.#...', '#....', '#####'],
  Æ: ['.#####', '#..#..', '#####.', '#..#..', '#..#..', '#..#..', '#..###'],
  Œ: ['.#####', '#..#..', '#..###', '#..#..', '#..#..', '#..#..', '.#####'],
  '0': ['.###.', '#...#', '#..##', '#.#.#', '##..#', '#...#', '.###.'],
  '1': ['.#.', '##.', '.#.', '.#.', '.#.', '.#.', '###'],
  '2': ['.###.', '#...#', '....#', '...#.', '..#..', '.#...', '#####'],
  '3': ['####.', '....#', '..##.', '....#', '....#', '#...#', '.###.'],
  '4': ['...#.', '..##.', '.#.#.', '#..#.', '#####', '...#.', '...#.'],
  '5': ['#####', '#....', '####.', '....#', '....#', '#...#', '.###.'],
  '6': ['.###.', '#....', '####.', '#...#', '#...#', '#...#', '.###.'],
  '7': ['#####', '....#', '...#.', '..#..', '..#..', '..#..', '..#..'],
  '8': ['.###.', '#...#', '.###.', '#...#', '#...#', '#...#', '.###.'],
  '9': ['.###.', '#...#', '#...#', '.####', '....#', '....#', '.###.'],
  '.': ['.', '.', '.', '.', '.', '.', '#'],
  ',': ['..', '..', '..', '..', '..', '.#', '#.'],
  "'": ['#', '#', '.', '.', '.', '.', '.'],
  '’': ['.#', '#.', '..', '..', '..', '..', '..'],
  '"': ['#.#', '#.#', '...', '...', '...', '...', '...'],
  '-': ['...', '...', '...', '###', '...', '...', '...'],
  '–': ['....', '....', '....', '####', '....', '....', '....'],
  _: ['....', '....', '....', '....', '....', '....', '####'],
  ':': ['.', '.', '#', '.', '.', '#', '.'],
  ';': ['..', '..', '.#', '..', '..', '.#', '#.'],
  '!': ['#', '#', '#', '#', '#', '.', '#'],
  '?': ['.###.', '#...#', '...#.', '..#..', '..#..', '.....', '..#..'],
  '&': ['.##..', '#..#.', '.##..', '#.#.#', '#..#.', '#..#.', '.##.#'],
  '/': ['....#', '....#', '...#.', '..#..', '.#...', '#....', '#....'],
  '+': ['.....', '..#..', '..#..', '#####', '..#..', '..#..', '.....'],
  '=': ['....', '....', '####', '....', '####', '....', '....'],
  '#': ['.#.#.', '.#.#.', '#####', '.#.#.', '#####', '.#.#.', '.#.#.'],
  '(': ['.#', '#.', '#.', '#.', '#.', '#.', '.#'],
  ')': ['#.', '.#', '.#', '.#', '.#', '.#', '#.'],
  '[': ['##', '#.', '#.', '#.', '#.', '#.', '##'],
  ']': ['##', '.#', '.#', '.#', '.#', '.#', '##'],
  '%': ['##..#', '##.#.', '...#.', '..#..', '.#...', '.#.##', '#..##'],
  '°': ['###', '#.#', '###', '...', '...', '...', '...'],
  '*': ['.....', '#.#.#', '.###.', '#####', '.###.', '#.#.#', '.....'],
  '<': ['...#', '..#.', '.#..', '#...', '.#..', '..#.', '...#'],
  '>': ['#...', '.#..', '..#.', '...#', '..#.', '.#..', '#...'],
  '@': ['.###.', '#...#', '#.###', '#.#.#', '#.###', '#....', '.####'],
  '·': ['.', '.', '.', '#', '.', '.', '.'],
};

// Accents: placed one texel from the letter, never more. The large size scales them with the same rule.
const ACCENTS: Readonly<Record<string, Rows>> = {
  grave: ['#..', '.#.'],
  aigu: ['..#', '.#.'],
  circ: ['.#.', '#.#'],
  trema: ['#.#', '...'],
};
const ACCENTS_TINY: Readonly<Record<string, Rows>> = {
  grave: ['#..'],
  aigu: ['..#'],
  circ: ['.#.'],
  trema: ['#.#'],
};

const COMPOSED: Readonly<Record<string, [string, keyof typeof ACCENTS]>> = {
  À: ['A', 'grave'], Â: ['A', 'circ'], Ä: ['A', 'trema'], Á: ['A', 'aigu'],
  È: ['E', 'grave'], É: ['E', 'aigu'], Ê: ['E', 'circ'], Ë: ['E', 'trema'],
  Î: ['I', 'circ'], Ï: ['I', 'trema'], Ì: ['I', 'grave'], Í: ['I', 'aigu'],
  Ô: ['O', 'circ'], Ö: ['O', 'trema'], Ò: ['O', 'grave'], Ó: ['O', 'aigu'],
  Ù: ['U', 'grave'], Û: ['U', 'circ'], Ü: ['U', 'trema'], Ú: ['U', 'aigu'],
  Ÿ: ['Y', 'trema'], Ñ: ['N', 'circ'],
};

// Engraved serifs: copper plates, notary-office signs.
const SERIF: Readonly<Record<string, Rows>> = {
  A: ['..#..', '.#.#.', '.#.#.', '#...#', '#####', '#...#', '##.##'],
  B: ['####.', '.#..#', '.#..#', '.###.', '.#..#', '.#..#', '####.'],
  C: ['.###.', '#...#', '#....', '#....', '#....', '#...#', '.###.'],
  D: ['####.', '.#..#', '.#..#', '.#..#', '.#..#', '.#..#', '####.'],
  E: ['#####', '.#..#', '.#...', '.###.', '.#...', '.#..#', '#####'],
  F: ['#####', '.#..#', '.#...', '.###.', '.#...', '.#...', '###..'],
  G: ['.###.', '#...#', '#....', '#.###', '#...#', '#...#', '.###.'],
  H: ['##.##', '.#.#.', '.#.#.', '.###.', '.#.#.', '.#.#.', '##.##'],
  I: ['###', '.#.', '.#.', '.#.', '.#.', '.#.', '###'],
  J: ['..###', '...#.', '...#.', '...#.', '...#.', '#..#.', '.##..'],
  K: ['##.##', '.#.#.', '.##..', '.##..', '.#.#.', '.#.#.', '##.##'],
  L: ['###..', '.#...', '.#...', '.#...', '.#...', '.#..#', '#####'],
  M: ['#...#', '##.##', '##.##', '#.#.#', '#.#.#', '#...#', '##.##'],
  N: ['#..##', '##..#', '##..#', '#.#.#', '#..##', '#..##', '##..#'],
  O: ['.###.', '#...#', '#...#', '#...#', '#...#', '#...#', '.###.'],
  P: ['####.', '.#..#', '.#..#', '.###.', '.#...', '.#...', '###..'],
  Q: ['.###.', '#...#', '#...#', '#...#', '#.#.#', '#..#.', '.##.#'],
  R: ['####.', '.#..#', '.#..#', '.###.', '.#.#.', '.#..#', '##.##'],
  S: ['.####', '#...#', '#....', '.###.', '....#', '#...#', '####.'],
  T: ['#####', '#.#.#', '..#..', '..#..', '..#..', '..#..', '.###.'],
  U: ['##.##', '.#..#', '.#..#', '.#..#', '.#..#', '.#..#', '..##.'],
  V: ['##.##', '.#.#.', '.#.#.', '.#.#.', '.#.#.', '..#..', '..#..'],
  W: ['##.##', '#...#', '#...#', '#.#.#', '#.#.#', '##.##', '#...#'],
  X: ['##.##', '.#.#.', '.#.#.', '..#..', '.#.#.', '.#.#.', '##.##'],
  Y: ['##.##', '.#.#.', '.#.#.', '..#..', '..#..', '..#..', '.###.'],
  Z: ['#####', '#..#.', '...#.', '..#..', '.#...', '.#..#', '#####'],
};

// Art deco: narrow, tall capitals, bars placed very high.
const DECO: Readonly<Record<string, Rows>> = {
  A: ['.##.', '#..#', '####', '#..#', '#..#', '#..#', '#..#'],
  B: ['###.', '#..#', '###.', '#..#', '#..#', '#..#', '###.'],
  C: ['.###', '#...', '#...', '#...', '#...', '#...', '.###'],
  D: ['###.', '#..#', '#..#', '#..#', '#..#', '#..#', '###.'],
  E: ['####', '#...', '##..', '#...', '#...', '#...', '####'],
  F: ['####', '#...', '##..', '#...', '#...', '#...', '#...'],
  G: ['.###', '#...', '#...', '#.##', '#..#', '#..#', '.###'],
  H: ['#..#', '#..#', '####', '#..#', '#..#', '#..#', '#..#'],
  I: ['#', '#', '#', '#', '#', '#', '#'],
  J: ['...#', '...#', '...#', '...#', '...#', '#..#', '.##.'],
  K: ['#..#', '#.#.', '##..', '#.#.', '#..#', '#..#', '#..#'],
  L: ['#...', '#...', '#...', '#...', '#...', '#...', '####'],
  M: ['#...#', '##.##', '#.#.#', '#...#', '#...#', '#...#', '#...#'],
  N: ['#..#', '##.#', '#.##', '#..#', '#..#', '#..#', '#..#'],
  O: ['.##.', '#..#', '#..#', '#..#', '#..#', '#..#', '.##.'],
  P: ['###.', '#..#', '###.', '#...', '#...', '#...', '#...'],
  Q: ['.##.', '#..#', '#..#', '#..#', '#..#', '#.#.', '.#.#'],
  R: ['###.', '#..#', '###.', '#.#.', '#..#', '#..#', '#..#'],
  S: ['.###', '#...', '.##.', '...#', '...#', '...#', '###.'],
  T: ['###', '.#.', '.#.', '.#.', '.#.', '.#.', '.#.'],
  U: ['#..#', '#..#', '#..#', '#..#', '#..#', '#..#', '.##.'],
  V: ['#..#', '#..#', '#..#', '#..#', '#..#', '.##.', '.##.'],
  W: ['#...#', '#...#', '#...#', '#...#', '#.#.#', '##.##', '#...#'],
  X: ['#..#', '#..#', '.##.', '.##.', '#..#', '#..#', '#..#'],
  Y: ['#.#', '#.#', '.#.', '.#.', '.#.', '.#.', '.#.'],
  Z: ['####', '...#', '..#.', '.#..', '#...', '#...', '####'],
};

// Stencil: crates, sheet metal, workshop markings. Each letter keeps its bridges.
const STENCIL: Readonly<Record<string, Rows>> = {
  A: ['.#.#.', '#...#', '##.##', '#...#', '#...#', '#...#', '#...#'],
  B: ['##.#.', '#...#', '##.#.', '#...#', '#...#', '#...#', '##.#.'],
  C: ['.#.##', '#....', '#....', '#....', '#....', '#....', '.#.##'],
  D: ['##.#.', '#...#', '#...#', '#...#', '#...#', '#...#', '##.#.'],
  E: ['#.###', '#....', '#.##.', '#....', '#....', '#....', '#.###'],
  F: ['#.###', '#....', '#.##.', '#....', '#....', '#....', '#....'],
  G: ['.#.##', '#....', '#....', '#.###', '#...#', '#...#', '.#.##'],
  H: ['#...#', '#...#', '##.##', '#...#', '#...#', '#...#', '#...#'],
  I: ['#', '#', '#', '.', '#', '#', '#'],
  J: ['....#', '....#', '....#', '....#', '....#', '#...#', '.#.#.'],
  K: ['#..#.', '#.#..', '#....', '#.#..', '#..#.', '#...#', '#...#'],
  L: ['#....', '#....', '#....', '#....', '#....', '#....', '#.###'],
  M: ['#...#', '##.##', '#.#.#', '#...#', '#...#', '#...#', '#...#'],
  N: ['#...#', '##..#', '#.#.#', '#..##', '#...#', '#...#', '#...#'],
  O: ['.#.#.', '#...#', '#...#', '#...#', '#...#', '#...#', '.#.#.'],
  P: ['##.#.', '#...#', '##.#.', '#....', '#....', '#....', '#....'],
  Q: ['.#.#.', '#...#', '#...#', '#...#', '#...#', '#.#.#', '.#.##'],
  R: ['##.#.', '#...#', '##.#.', '#..#.', '#...#', '#...#', '#...#'],
  S: ['.#.##', '#....', '.#.#.', '....#', '....#', '....#', '##.#.'],
  T: ['##.##', '..#..', '..#..', '..#..', '..#..', '..#..', '..#..'],
  U: ['#...#', '#...#', '#...#', '#...#', '#...#', '#...#', '.#.#.'],
  V: ['#...#', '#...#', '#...#', '#...#', '#...#', '.#.#.', '..#..'],
  W: ['#...#', '#...#', '#...#', '#...#', '#.#.#', '##.##', '#...#'],
  X: ['#...#', '#...#', '.#.#.', '.....', '.#.#.', '#...#', '#...#'],
  Y: ['#...#', '#...#', '.#.#.', '..#..', '..#..', '..#..', '..#..'],
  Z: ['##.##', '....#', '...#.', '..#..', '.#...', '#....', '##.##'],
};

// Neon cursive: lowercase letters joined at the foot, drawn in a single tube.
const SCRIPT: Readonly<Record<string, Rows>> = {
  A: ['.....', '.....', '.....', '.###.', '#..#.', '#..#.', '.##.#'],
  B: ['#....', '#....', '#....', '###..', '#..#.', '#..#.', '###.#'],
  C: ['.....', '.....', '.....', '.##..', '#....', '#....', '.###.'],
  D: ['...#.', '...#.', '...#.', '.###.', '#..#.', '#..#.', '.##.#'],
  E: ['.....', '.....', '.....', '.##..', '#..#.', '###..', '.###.'],
  F: ['..##.', '.#...', '.#...', '###..', '.#...', '.#...', '##..#'],
  G: ['.....', '.....', '.###.', '#..#.', '.###.', '...#.', '###.#'],
  H: ['#....', '#....', '#....', '###..', '#..#.', '#..#.', '#..##'],
  I: ['.#.', '...', '...', '##.', '.#.', '.#.', '.##'],
  J: ['..#', '...', '.##', '..#', '..#', '#.#', '.#.'],
  K: ['#....', '#....', '#..#.', '#.#..', '##...', '#.#..', '#..##'],
  L: ['#..', '#..', '#..', '#..', '#..', '#..', '.##'],
  M: ['.......', '.......', '.......', '.##.##.', '#..#..#', '#..#..#', '#..#..#'],
  N: ['.....', '.....', '.....', '###..', '#..#.', '#..#.', '#..##'],
  O: ['.....', '.....', '.....', '.##..', '#..#.', '#..#.', '.##.#'],
  P: ['.....', '.....', '###..', '#..#.', '###..', '#....', '#...#'],
  Q: ['.....', '.....', '.###.', '#..#.', '.###.', '...#.', '...##'],
  R: ['.....', '.....', '.....', '#.##.', '##...', '#....', '#...#'],
  S: ['.....', '.....', '.....', '.###.', '##...', '..##.', '###.#'],
  T: ['.#..', '.#..', '.#..', '###.', '.#..', '.#..', '..##'],
  U: ['.....', '.....', '.....', '#..#.', '#..#.', '#..#.', '.##.#'],
  V: ['.....', '.....', '.....', '#..#.', '#..#.', '#.#..', '.#..#'],
  W: ['.......', '.......', '.......', '#..#..#', '#..#..#', '#..#..#', '.##.##.'],
  X: ['.....', '.....', '.....', '#..#.', '.##..', '.##..', '#..##'],
  Y: ['.....', '.....', '#..#.', '#..#.', '.###.', '...#.', '###.#'],
  Z: ['.....', '.....', '.....', '####.', '..#..', '.#...', '####.'],
};

// Small 5-row size: door plates, labels, screens.
const TINY: Readonly<Record<string, Rows>> = {
  A: ['.#.', '#.#', '###', '#.#', '#.#'], B: ['##.', '#.#', '##.', '#.#', '##.'], C: ['.##', '#..', '#..', '#..', '.##'],
  D: ['##.', '#.#', '#.#', '#.#', '##.'], E: ['###', '#..', '##.', '#..', '###'], F: ['###', '#..', '##.', '#..', '#..'],
  G: ['.##', '#..', '#.#', '#.#', '.##'], H: ['#.#', '#.#', '###', '#.#', '#.#'], I: ['###', '.#.', '.#.', '.#.', '###'],
  J: ['..#', '..#', '..#', '#.#', '.#.'], K: ['#.#', '#.#', '##.', '#.#', '#.#'], L: ['#..', '#..', '#..', '#..', '###'],
  M: ['#.#', '###', '###', '#.#', '#.#'], N: ['##.', '#.#', '#.#', '#.#', '#.#'], O: ['.#.', '#.#', '#.#', '#.#', '.#.'],
  P: ['##.', '#.#', '##.', '#..', '#..'], Q: ['.#.', '#.#', '#.#', '###', '.##'], R: ['##.', '#.#', '##.', '#.#', '#.#'],
  S: ['.##', '#..', '.#.', '..#', '##.'], T: ['###', '.#.', '.#.', '.#.', '.#.'], U: ['#.#', '#.#', '#.#', '#.#', '###'],
  V: ['#.#', '#.#', '#.#', '#.#', '.#.'], W: ['#.#', '#.#', '###', '###', '#.#'], X: ['#.#', '#.#', '.#.', '#.#', '#.#'],
  Y: ['#.#', '#.#', '.#.', '.#.', '.#.'], Z: ['###', '..#', '.#.', '#..', '###'],
  '0': ['###', '#.#', '#.#', '#.#', '###'], '1': ['.#.', '##.', '.#.', '.#.', '###'], '2': ['##.', '..#', '.#.', '#..', '###'],
  '3': ['##.', '..#', '.#.', '..#', '##.'], '4': ['#.#', '#.#', '###', '..#', '..#'], '5': ['###', '#..', '##.', '..#', '##.'],
  '6': ['.##', '#..', '###', '#.#', '###'], '7': ['###', '..#', '.#.', '.#.', '.#.'], '8': ['###', '#.#', '###', '#.#', '###'],
  '9': ['###', '#.#', '###', '..#', '##.'], '.': ['.', '.', '.', '.', '#'], '-': ['...', '...', '###', '...', '...'],
  '/': ['..#', '..#', '.#.', '#..', '#..'], ':': ['.', '#', '.', '#', '.'], '!': ['#', '#', '#', '.', '#'], '#': ['#.#', '###', '#.#', '###', '#.#'],
  "'": ['#', '#', '.', '.', '.'], '&': ['.#.', '#.#', '.#.', '#.#', '.##'], '+': ['...', '.#.', '###', '.#.', '...'],
};

export type FontId = 'sans' | 'serif' | 'deco' | 'pochoir' | 'cursive' | 'petit';

const TABLES: Readonly<Record<FontId, Readonly<Record<string, Rows>>>> = {
  sans: BASE, serif: SERIF, deco: DECO, pochoir: STENCIL, cursive: SCRIPT, petit: TINY,
};

/** Row of the capital in the glyph grid: accents occupy what lies above it. */
const ACCENT_ROWS: Readonly<Record<FontId, number>> = { sans: 3, serif: 3, deco: 3, pochoir: 3, cursive: 0, petit: 2 };

interface Glyph { rows: boolean[][]; width: number }

const glyphBase = (ch: string, font: FontId): Glyph | null => {
  const table = TABLES[font];
  const AR = ACCENT_ROWS[font];
  const capH = font === 'petit' ? 5 : 7;
  const blank = (w: number): boolean[] => new Array<boolean>(w).fill(false);
  const from = (rows: Rows, accent?: Rows, cedilla = false): Glyph => {
    const w = rows[0].length;
    const out: boolean[][] = [];
    for (let i = 0; i < AR; i++) out.push(blank(w));
    if (accent) {
      const ax = Math.floor((w - accent[0].length) / 2);
      if (font === 'cursive') {
        // On a lowercase letter: the accent sits in the ascender zone, one texel from the letter body.
        const firstInk = rows.findIndex((row) => row.includes('#'));
        const top = Math.max(0, firstInk - 1 - accent.length);
        const local = rows.map((row) => [...row].map((c) => c === '#'));
        accent.forEach((row, j) => { for (let i = 0; i < row.length; i++) if (row[i] === '#' && top + j < local.length) { const px = ax + i; if (px >= 0 && px < w) local[top + j][px] = true; } });
        for (const row of local) out.push(row);
        out.push(blank(w)); out.push(blank(w));
        return { rows: out, width: w };
      }
      // The accent's last row touches AR − 2: a single empty row separates it from the capital.
      const start = AR - 1 - accent.length;
      accent.forEach((row, j) => { for (let i = 0; i < row.length; i++) if (row[i] === '#') { const px = ax + i; if (px >= 0 && px < w && start + j >= 0) out[start + j][px] = true; } });
    }
    for (const row of rows) out.push([...row].map((c) => c === '#'));
    out.push(blank(w)); out.push(blank(w));
    if (cedilla) {
      const cx = Math.floor(w / 2);
      out[AR + capH][cx] = true;
      out[AR + capH + 1][cx] = true;
      if (cx > 0) out[AR + capH + 1][cx - 1] = true;
    }
    return { rows: out, width: w };
  };
  const accents = font === 'petit' ? ACCENTS_TINY : ACCENTS;
  const fallback = (c: string): Rows | undefined => table[c] ?? (font !== 'petit' ? BASE[c] : TINY[c]);
  if (ch === 'Ç') { const c = fallback('C'); return c ? from(c, undefined, font !== 'cursive') : null; }
  const comp = COMPOSED[ch];
  if (comp) { const base = fallback(comp[0]); return base ? from(base, accents[comp[1]]) : null; }
  const b = fallback(ch);
  if (b) {
    if (font === 'petit' || font === 'cursive' || b.length === capH) return from(b);
    return from(b);
  }
  return null;
};

/**
 * Scales ×2 while smoothing diagonals: we only fill the inner corners, like EPX,
 * never cutting a solid corner. Stems stay straight, B and D stay readable.
 */
const epx2 = (g: Glyph): Glyph => {
  const H = g.rows.length, W = g.width;
  const at = (x: number, y: number): boolean => (x >= 0 && y >= 0 && x < W && y < H ? g.rows[y][x] : false);
  const out: boolean[][] = [];
  for (let y = 0; y < H * 2; y++) out.push(new Array<boolean>(W * 2).fill(false));
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const P = at(x, y), A = at(x, y - 1), B = at(x + 1, y), C = at(x - 1, y), D = at(x, y + 1);
    for (let j = 0; j < 2; j++) for (let i = 0; i < 2; i++) out[y * 2 + j][x * 2 + i] = P;
    if (!P) {
      // Inner corner of a diagonal: two lit neighbours, their shared corner off.
      if (C && A && !at(x - 1, y - 1)) out[y * 2][x * 2] = true;
      if (A && B && !at(x + 1, y - 1)) out[y * 2][x * 2 + 1] = true;
      if (D && C && !at(x - 1, y + 1)) out[y * 2 + 1][x * 2] = true;
      if (B && D && !at(x + 1, y + 1)) out[y * 2 + 1][x * 2 + 1] = true;
    }
  }
  return { rows: out, width: W * 2 };
};

/** Scales ×3 with the same rule: we fill, we never cut. */
const epx3 = (g: Glyph): Glyph => {
  const H = g.rows.length, W = g.width;
  const at = (x: number, y: number): boolean => (x >= 0 && y >= 0 && x < W && y < H ? g.rows[y][x] : false);
  const out: boolean[][] = [];
  for (let y = 0; y < H * 3; y++) out.push(new Array<boolean>(W * 3).fill(false));
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const P = at(x, y), A = at(x, y - 1), B = at(x + 1, y), C = at(x - 1, y), D = at(x, y + 1);
    for (let j = 0; j < 3; j++) for (let i = 0; i < 3; i++) out[y * 3 + j][x * 3 + i] = P;
    if (P) continue;
    if (C && A && !at(x - 1, y - 1)) { out[y * 3][x * 3] = true; out[y * 3 + 1][x * 3] = true; out[y * 3][x * 3 + 1] = true; }
    if (A && B && !at(x + 1, y - 1)) { out[y * 3][x * 3 + 2] = true; out[y * 3 + 1][x * 3 + 2] = true; out[y * 3][x * 3 + 1] = true; }
    if (D && C && !at(x - 1, y + 1)) { out[y * 3 + 2][x * 3] = true; out[y * 3 + 1][x * 3] = true; out[y * 3 + 2][x * 3 + 1] = true; }
    if (B && D && !at(x + 1, y + 1)) { out[y * 3 + 2][x * 3 + 2] = true; out[y * 3 + 1][x * 3 + 2] = true; out[y * 3 + 2][x * 3 + 1] = true; }
  }
  return { rows: out, width: W * 3 };
};

const caches = new Map<string, Glyph | null>();

const glyphAt = (ch: string, size: 1 | 2 | 3, font: FontId): Glyph | null => {
  const key = `${font}:${size}:${ch}`;
  if (caches.has(key)) return caches.get(key) ?? null;
  const base = glyphBase(ch, font);
  const g = base === null ? null : size === 1 ? base : size === 2 ? epx2(base) : epx3(base);
  // Whatever the size, the accent stays a single texel from the letter: we lower it back.
  if (g && size > 1 && COMPOSED[ch] && font !== 'cursive') {
    const AR = ACCENT_ROWS[font] * size, drop = size - 1;
    for (let j = AR - 1; j >= 0; j--) {
      g.rows[j] = j - drop >= 0 ? g.rows[j - drop] : new Array<boolean>(g.width).fill(false);
    }
    g.rows = g.rows.map((row) => [...row]);
  }
  caches.set(key, g);
  return g;
};

/** Height of a capital per size, in texels. */
export const capHeight = (size: 1 | 2 | 3, font: FontId = 'sans'): number => (font === 'petit' ? 5 : 7) * size;
/** Height of the accent margin above the capital: the accent and its row of air. */
export const accentHeight = (size: 1 | 2 | 3, font: FontId = 'sans'): number => ACCENT_ROWS[font] * size;

const spaceW = (size: 1 | 2 | 3, font: FontId): number => (font === 'petit' ? 2 : 3) * size;
const gapW = (size: 1 | 2 | 3, font: FontId): number => (font === 'cursive' ? 0 : size);

const normalize = (text: string): string[] =>
  [...text.normalize('NFC').toLocaleUpperCase('fr-FR')].map((c) => (c === 'ß' ? 'S' : c));

/** Width of a string in texels. */
export const textWidth = (text: string, size: 1 | 2 | 3 = 1, tracking = 0, font: FontId = 'sans'): number => {
  let w = 0;
  const chars = normalize(text);
  chars.forEach((ch, i) => {
    if (ch === ' ') { w += spaceW(size, font); return; }
    const g = glyphAt(ch, size, font) ?? glyphAt('?', size, font) ?? glyphAt('-', size, 'petit');
    w += (g as Glyph).width;
    if (i < chars.length - 1) w += gapW(size, font) + tracking;
  });
  return w;
};

/** Walks the texels of a string. `y` is the top of the capital; accents rise above it. */
export const eachTextTexel = (
  text: string, x: number, y: number, size: 1 | 2 | 3, tracking: number,
  cb: (px: number, py: number, u: number, v: number) => void, font: FontId = 'sans',
): void => {
  let cx = x;
  const AR = ACCENT_ROWS[font];
  const top = y - AR * size;
  for (const ch of normalize(text)) {
    if (ch === ' ') { cx += spaceW(size, font); continue; }
    const g = (glyphAt(ch, size, font) ?? glyphAt('?', size, font) ?? glyphAt('-', size, 'petit')) as Glyph;
    for (let j = 0; j < g.rows.length; j++) for (let i = 0; i < g.width; i++) {
      if (g.rows[j][i]) cb(cx + i, top + j, i, j - AR * size);
    }
    cx += g.width + gapW(size, font) + tracking;
  }
};

/** Draws text. `y` is the top of the capital. */
export const drawText = (
  p: Pixels, text: string, x: number, y: number, color: Color,
  o: { size?: 1 | 2 | 3; tracking?: number; shadow?: Color; bevel?: { hi: Color; lo: Color }; font?: FontId } = {},
): number => {
  const size = o.size ?? 1;
  const tracking = o.tracking ?? 0;
  const font = o.font ?? 'sans';
  if (o.shadow !== undefined) {
    eachTextTexel(text, x, y, size, tracking, (px, py) => p.set(px + 1, py + 1, o.shadow as Color), font);
  }
  const cap = capHeight(size, font);
  eachTextTexel(text, x, y, size, tracking, (px, py, _u, v) => {
    let c = color;
    if (o.bevel && size > 1) {
      if (v < size * 0.5 || (v >= 0 && v < 1)) c = o.bevel.hi;
      if (v >= cap - 1 && v < cap + 2 * size) c = o.bevel.lo;
    }
    p.set(px, py, c);
  }, font);
  return textWidth(text, size, tracking, font);
};

/** List of all drawn characters, for the check sheet. */
export const FONT_CHARS: readonly string[] = [...Object.keys(BASE), ...Object.keys(COMPOSED), 'Ç'];
