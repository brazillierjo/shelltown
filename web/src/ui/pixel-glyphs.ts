// The conversation panel's pictograms, in pixel art like the office they lie over: 9 × 9 grids, one cell per interface pixel
// (`--px`, 2 CSS px at the usual 18 px), drawn as square runs in the text colour. Original, drawn here; no pack, no font.
const SVG = 'http://www.w3.org/2000/svg';

const GRIDS = {
  // A window inside a window: pop the conversation out over the office.
  popout: [
    '#########',
    '#.......#',
    '#.......#',
    '#.......#',
    '#...#####',
    '#...#####',
    '#...#####',
    '#...#####',
    '#########',
  ],
  // A panel against the right edge: dock it back beside the office.
  dock: [
    '#########',
    '#....####',
    '#....####',
    '#....####',
    '#....####',
    '#....####',
    '#....####',
    '#....####',
    '#########',
  ],
  close: [
    '##.....##',
    '###...###',
    '.###.###.',
    '..#####..',
    '...###...',
    '..#####..',
    '.###.###.',
    '###...###',
    '##.....##',
  ],
  expand: [
    '####.####',
    '##.....##',
    '#.#...#.#',
    '#.......#',
    '.........',
    '#.......#',
    '#.#...#.#',
    '##.....##',
    '####.####',
  ],
  prev: [
    '.....##..',
    '....##...',
    '...##....',
    '..##.....',
    '.##......',
    '..##.....',
    '...##....',
    '....##...',
    '.....##..',
  ],
  next: [
    '..##.....',
    '...##....',
    '....##...',
    '.....##..',
    '......##.',
    '.....##..',
    '....##...',
    '...##....',
    '..##.....',
  ],
  collapse: [
    '#.#...#.#',
    '.##...##.',
    '###...###',
    '.........',
    '.........',
    '.........',
    '###...###',
    '.##...##.',
    '#.#...#.#',
  ],
  more: [
    '.........',
    '.........',
    '.........',
    '##.##.##.',
    '##.##.##.',
    '.........',
    '.........',
    '.........',
    '.........',
  ],
  layers: [
    '.........',
    '.#.......',
    '###.#####',
    '.#.......',
    '.........',
    '.........',
    '###.#####',
    '.........',
    '.........',
  ],
  'file-plus': [
    '.#####...',
    '.#...##..',
    '.#....##.',
    '.#.....#.',
    '.#..#..#.',
    '.#.###.#.',
    '.#..#..#.',
    '.#.....#.',
    '.#######.',
  ],
  swap: [
    '......#..',
    '......##.',
    '#########',
    '......##.',
    '..#...#..',
    '.##......',
    '#########',
    '.##......',
    '..#......',
  ],
  external: [
    '....#####',
    '......###',
    '.....##.#',
    '....##..#',
    '###.#....',
    '#........',
    '#.......#',
    '#.......#',
    '#########',
  ],
  search: [
    '..###....',
    '.#...#...',
    '#.....#..',
    '#.....#..',
    '#.....#..',
    '.#...#...',
    '..####...',
    '......##.',
    '.......##',
  ],
  book: [
    '.........',
    '###...###',
    '#..#.#..#',
    '#...#...#',
    '#...#...#',
    '#...#...#',
    '#...#...#',
    '####.####',
    '.........',
  ],
  toolbox: [
    '.........',
    '...###...',
    '..#...#..',
    '#########',
    '#...#...#',
    '####.####',
    '#...#...#',
    '#########',
    '.........',
  ],
  person: [
    '...###...',
    '..#####..',
    '..#####..',
    '...###...',
    '.........',
    '.#######.',
    '#########',
    '#########',
    '.........',
  ],
  journal: [
    '#######..',
    '.........',
    '#########',
    '.........',
    '#####....',
    '.........',
    '########.',
    '.........',
    '######...',
  ],
  copy: [
    '...######',
    '...#....#',
    '######..#',
    '#....#..#',
    '#....####',
    '#....#...',
    '#....#...',
    '######...',
    '.........',
  ],
  pencil: [
    '......##.',
    '.....####',
    '....#..#.',
    '...#..#..',
    '..#..#...',
    '.#..#....',
    '.#.#.....',
    '.##......',
    '#........',
  ],
  archive: [
    '.........',
    '#########',
    '#########',
    '.#.....#.',
    '.#.###.#.',
    '.#.....#.',
    '.#.....#.',
    '.#######.',
    '.........',
  ],
  branch: [
    '.##...##.',
    '.##...##.',
    '..#...#..',
    '..#..#...',
    '..#.#....',
    '..##.....',
    '..#......',
    '.##......',
    '.##......',
  ],
} as const satisfies Record<string, readonly string[]>;

export type PixelGlyphName = keyof typeof GRIDS;

/** The path of a grid: one rectangle per horizontal run of lit cells. */
export function gridPath(rows: readonly string[]): string {
  let d = '';
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length;) {
      if (row[x] !== '#') { x++; continue; }
      let end = x;
      while (end < row.length && row[end] === '#') end++;
      d += `M${x} ${y}h${end - x}v1h${x - end}z`;
      x = end;
    }
  });
  return d;
}

/** A pixel pictogram, `currentColor`, sized by its class (`gl`: 18 px, two CSS px per cell). */
export function pixelGlyph(name: PixelGlyphName, cls = 'gl'): SVGSVGElement {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 9 9');
  svg.setAttribute('class', `${cls} px-glyph`);
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('shape-rendering', 'crispEdges');
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', gridPath(GRIDS[name]));
  path.setAttribute('fill', 'currentColor');
  svg.append(path);
  return svg;
}

/** Every grid, for the test that keeps them square. */
export const PIXEL_GRIDS: Readonly<Record<PixelGlyphName, readonly string[]>> = GRIDS;
