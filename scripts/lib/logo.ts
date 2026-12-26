import { type Fill, type Shape, xf } from './scene.ts';

// The symbol: a white plate, like the other apps of the Dock; on it, a Manhattan business district
// drawn on a pixel grid in two greys (the towers behind pale, the low blocks in front darker), and in front of it the tower,
// Shelltown itself, in black, cut out from its neighbours by a thin gap in the plate's colour. Vector, drawn by code in a 1024
// canvas, macOS template: plate of 832 (superellipse n = 5), soft shadow, a hairline rim so that the white plate holds on a
// white page.
export const INK = '#141416';
export const PAPER = '#f7f7f5';
/** The plate's side and its offset in the 1024 canvas. */
export const PLATE_SIZE = 832;
const PLATE_OFF = (1024 - PLATE_SIZE) / 2;
const PLATE: Fill = { x0: 0, y0: PLATE_OFF, x1: 0, y1: 1024 - PLATE_OFF, stops: [[0, '#ffffff'], [0.5, '#fbfbfa'], [1, '#efeeeb']] };

// The district's grid: 32 px cells, column 10 centred on x = 512, rows counted up from the ground at y = 790. A cell
// [c0, c1, r0, r1] spans columns c0..c1 and rows r0..r1; each overlaps its neighbours by half a pixel, so no seam shows.
const U = 32, X0 = 512 - 10.5 * U, GROUND = 790;
const cells = (list: number[][], f: string): Shape[] => list.map(([c0, c1, r0, r1]) =>
  ({ t: 'rect', x: X0 + U * c0 - 0.5, y: GROUND - U * (r1 + 1) - 0.5, w: U * (c1 - c0 + 1) + 1, h: U * (r1 - r0 + 1) + 1, r: 0, f }));
// Two towers behind, then two low blocks with a rooftop box in front, either side of the tower.
const BACK = [[3, 6, 0, 11], [4, 5, 12, 13], [14, 17, 0, 13], [15, 16, 14, 14]];
const LOW = [[0, 3, 0, 6], [1, 2, 7, 7], [17, 20, 0, 5], [18, 19, 6, 6]];
// The tower's tiers [top, width], centred on x = 512 and standing on the ground (the lower three span 7, 5 and 3 columns of
// the grid, so its base meets the towers behind), then its needle on the last one.
const TIERS: [number, number][] = [[598, 224], [470, 160], [374, 96], [318, 56]];
const NEEDLE = { w: 24, top: 214 };
const GAP = 8;

/** Full symbol in the 1024 canvas: shadow, rim, the white plate, the district, the gap, the tower. */
export function symbol(shadow = true): Shape[] {
  const out: Shape[] = [];
  if (shadow) for (let i = 0; i < 10; i++) out.push({ t: 'sq', cx: 512, cy: 512 + 18, a: 404 + i * 5, n: 5, f: '#00000006' });
  out.push({ t: 'sq', cx: 512, cy: 512, a: PLATE_SIZE / 2 + 1.5, n: 5, f: '#00000014' });
  out.push({ t: 'sq', cx: 512, cy: 512, a: PLATE_SIZE / 2, n: 5, f: PLATE });
  out.push(...cells(BACK, '#d9d9dd'), ...cells(LOW, '#a5a5ab'));
  // The gap: each tier widened by GAP in the plate's own gradient, so the tower stands clear of the blocks it touches.
  for (const [top, w] of TIERS) out.push({ t: 'rect', x: 512 - w / 2 - GAP, y: top - GAP, w: w + 2 * GAP, h: GROUND - top + GAP, r: 0, f: PLATE });
  for (const [top, w] of TIERS) out.push({ t: 'rect', x: 512 - w / 2, y: top, w, h: GROUND - top, r: 0, f: INK });
  const base = TIERS[TIERS.length - 1][0] + 1;
  out.push({ t: 'poly', p: [[512 - NEEDLE.w / 2, base], [512 + NEEDLE.w / 2, base], [512, NEEDLE.top]], f: INK });
  return out;
}

/** The symbol cropped to its plate, without its shadow, in a PLATE_SIZE square: the logotype. */
export const plate = (): Shape[] => xf(symbol(false), 1, -PLATE_OFF, -PLATE_OFF);
