// The lock screen over Manhattan (issue #135), without DOM so it can be tested: the clock's own pixel digits and the little pictures
// (the agents at work, on break, waiting for the person; the weather), the time and the date as the Mac says them, the temperature
// in the person's unit, and when the weather may show. Original art drawn by code: tall digits with a high waist, like the office's
// shop-sign capitals (art/font.ts), never a copy of a system clock.
import type { Condition, Reading } from './weather.ts';

/** Clock digits, 5 × 9 texels, `#` lit; the colon is one texel wide. */
const DIGITS: Readonly<Record<string, readonly string[]>> = {
  '0': ['.###.', '#...#', '#...#', '#...#', '#...#', '#...#', '#...#', '#...#', '.###.'],
  '1': ['..#..', '.##..', '#.#..', '..#..', '..#..', '..#..', '..#..', '..#..', '#####'],
  '2': ['.###.', '#...#', '....#', '....#', '...#.', '..#..', '.#...', '#....', '#####'],
  '3': ['.###.', '#...#', '....#', '..##.', '....#', '....#', '....#', '#...#', '.###.'],
  '4': ['...#.', '..##.', '.#.#.', '#..#.', '#####', '...#.', '...#.', '...#.', '...#.'],
  '5': ['#####', '#....', '#....', '####.', '....#', '....#', '....#', '#...#', '.###.'],
  '6': ['.###.', '#....', '#....', '####.', '#...#', '#...#', '#...#', '#...#', '.###.'],
  '7': ['#####', '....#', '....#', '...#.', '...#.', '..#..', '..#..', '..#..', '..#..'],
  '8': ['.###.', '#...#', '#...#', '.###.', '#...#', '#...#', '#...#', '#...#', '.###.'],
  '9': ['.###.', '#...#', '#...#', '.####', '....#', '....#', '....#', '#...#', '.###.'],
  ':': ['.', '.', '#', '.', '.', '.', '#', '.', '.'],
};
export const DIGIT_ROWS = 9;

/** The texels of a time (`12:05`), left to right with one texel between characters, and its width in texels. */
export function clockTexels(text: string): { cells: [number, number][]; width: number } {
  const cells: [number, number][] = [];
  let x = 0;
  [...text].forEach((ch, k) => {
    const g = DIGITS[ch];
    if (g === undefined) return;
    if (k > 0) x += 1;
    g.forEach((row, y) => { for (let i = 0; i < row.length; i++) if (row[i] === '#') cells.push([x + i, y]); });
    x += g[0].length;
  });
  return { cells, width: x };
}

/** Pictures, 11 texels wide, a letter per colour: X the outline (the stage's black), W white, G at work (jade), B on break (steel),
 *  V waiting (vermilion), Y the sun's brass, D a drop. `.` is empty. */
export const PICTURES = {
  // A screen on its stand: someone at work.
  work: ['XXXXXXXXXXX', 'XGGGGGGGGGX', 'XGWWGWWWGGX', 'XGGGGGGGGGX', 'XGWWWGWWGGX', 'XGGGGGGGGGX', 'XXXXXXXXXXX', '....XWX....', '..XXXXXXX..'],
  // A steaming cup: someone on break.
  rest: ['...W..W....', '....W..W...', '...........', 'XXXXXXXX...', 'XBBBBBBXXX.', 'XBBBBBBX.X.', 'XBBBBBBX.X.', 'XBBBBBBXXX.', '.XBBBBX....', '..XXXX.....'],
  // The waiting sign, the shape of "waiting" everywhere in the app: a diamond with "!".
  wait: ['.....X.....', '....XVX....', '...XVWVX...', '..XVVWVVX..', '.XVVVWVVVX.', 'XVVVVWVVVVX', '.XVVVVVVVX.', '..XVVWVVX..', '...XVVVX...', '....XVX....', '.....X.....'],
} as const;

const SUN = ['.....Y.....', '..Y.....Y..', '....YYY....', '...YYYYY...', 'Y.YYYYYYY.Y', '...YYYYY...', '....YYY....', '..Y.....Y..', '.....Y.....'];
const MOON = ['....WWW....', '...WW......', '..WW.......', '..WW.......', '..WW.......', '..WW.......', '...WW......', '....WWW....', '...........'];
const CLOUD = ['...........', '....WWW....', '..WWWWWWW..', '.WWWWWWWWW.', 'WWWWWWWWWWW', '.WWWWWWWWW.', '...........', '...........', '...........'];
const SMALL_CLOUD = ['...........', '...........', '...........', '...........', '.....WWW...', '...WWWWWWW.', '..WWWWWWWWW', '...WWWWWWW.', '...........'];
const FOG = ['...........', 'WWWWWWWWW..', '...........', '..WWWWWWWWW', '...........', 'WWWWWWWWW..', '...........', '..WWWWWWWWW', '...........'];
const fall = (cloud: readonly string[], rows: readonly string[]): string[] => [...cloud.slice(0, 6), ...rows];
/** The weather's picture: the sky's state, by day or by night (the moon instead of the sun). */
export function weatherPicture(c: Condition, night: boolean): readonly string[] {
  const sky = night ? MOON : SUN;
  switch (c) {
    case 'clear': return sky;
    case 'partly': return sky.map((row, y) => [...row].map((ch, x) => (SMALL_CLOUD[y][x] === 'W' ? 'W' : ch)).join(''));
    case 'cloudy': return CLOUD;
    case 'fog': return FOG;
    case 'rain': return fall(CLOUD, ['..D...D...D', '.D...D...D.', '...........']);
    case 'sleet': return fall(CLOUD, ['..D...W...D', '.D...W...D.', '...........']);
    case 'snow': return fall(CLOUD, ['..W...W...W', '...........', '.W...W...W.']);
    case 'thunder': return fall(CLOUD, ['....YY..D..', '...YY...D..', '..YY.......']);
  }
}

/** The hour as the Mac says it: 24-hour, or 12-hour with its period in the interface's language (`AM`, `午後`…). */
export function clockText(d: Date, h24: boolean, lang: string): { time: string; period: string | null } {
  const m = String(d.getMinutes()).padStart(2, '0');
  if (h24) return { time: `${String(d.getHours()).padStart(2, '0')}:${m}`, period: null };
  const period = new Intl.DateTimeFormat(lang, { hour: 'numeric', hour12: true }).formatToParts(d).find((p) => p.type === 'dayPeriod')?.value ?? null;
  return { time: `${d.getHours() % 12 || 12}:${m}`, period };
}

/** The date, long, in the interface's language: "Saturday 21 November". */
export const dateText = (d: Date, lang: string): string => new Intl.DateTimeFormat(lang, { weekday: 'long', day: 'numeric', month: 'long' }).format(d);

/** Without a word from the host (a browser tab): the interface language's own clock. */
export const h24Of = (lang: string): boolean => {
  const c = new Intl.DateTimeFormat(lang, { hour: 'numeric' }).resolvedOptions().hourCycle;
  return c === 'h23' || c === 'h24';
};

/** A temperature in the person's unit, whole degrees. */
export const tempText = (tempC: number, celsius: boolean): string => `${Math.round(celsius ? tempC : tempC * 9 / 5 + 32)}°`;

/** A reading older than this is not shown (the host says so too). */
const STALE_MS = 3 * 3600 * 1000;
/** The weather shows: a reading from the host that is not stale, or the demo's fixed one (`at` 0). */
export const weatherShown = (r: Reading | null, now: number): r is Reading => r !== null && (r.at === 0 || now - r.at <= STALE_MS);
