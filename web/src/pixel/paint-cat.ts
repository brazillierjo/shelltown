// The office cat as painted: a ginger tabby in profile that walks, sits or sleeps, sits by an agent that waits, and rolls or puffs
// when patted. Apart from world.ts and the other characters because it is drawn pixel by pixel, from its own state alone.
import type { CatPet, PxAgent } from './agent.ts';
import * as N from './nyc.ts';
import { RAMPS } from './palette.ts';

/** The ink keyline around the cat's heart (5 × 4 pixels): its four-neighbours outside it. */
const HEART_LINE: readonly (readonly [number, number])[] = [[1, -1], [3, -1], [0, 0], [2, 0], [4, 0], [-1, 1], [5, 1], [0, 2], [4, 2], [1, 3], [3, 3], [2, 4]];

/** The office cat, in profile: ginger tabby, it walks, sits or sleeps curled up with rising "z"s. By an agent that waits for the
 *  person it sits facing the room (#82, P11); patted, it rolls on its back under a small heart, or puffs when woken (P12). The
 *  heart and the puff rise one pixel a quarter second (the cat is drawn at the animation tick), and stay still with reduced motion. */
export function drawCat(c: CanvasRenderingContext2D, T: any, a: PxAgent, t: number, pet: CatPet | null, still: boolean): void {
  const X = N.sx(a.ux), Y = N.sy(a.uy), f = Math.floor(t * 8), fur = RAMPS.oak[3], dark = N.mix(fur, T.shadow, 0.4), light = N.mix(fur, T.cream, 0.5), e = a.face === 'W' ? -1 : 1;
  const rise = pet === null || still ? 0 : Math.min(4, Math.floor((performance.now() - pet.at) / 250));
  c.globalAlpha = 0.3; N.R(c, X - 4, Y - 1, 8, 2, T.shadow); c.globalAlpha = 1;
  if (a.cur === 'visit') {
    // Facing the room, still: body and white chest, front paws, the tail curled at its side, head, ears, a stripe, eyes, muzzle.
    N.R(c, X - 3, Y - 5, 6, 4, fur); N.R(c, X - 1, Y - 5, 2, 3, light); N.P(c, X - 2, Y - 1, light); N.P(c, X + 1, Y - 1, light);
    N.R(c, X + 3, Y - 2, 2, 1, dark); N.P(c, X + 4, Y - 3, dark);
    N.R(c, X - 3, Y - 9, 6, 4, fur); N.P(c, X - 3, Y - 10, fur); N.P(c, X + 2, Y - 10, fur); N.R(c, X - 1, Y - 9, 2, 1, dark);
    N.P(c, X - 2, Y - 8, T.ink); N.P(c, X + 1, Y - 8, T.ink); N.R(c, X - 1, Y - 6, 2, 1, light);
    return;
  }
  if (a.cur === 'roll') {
    // On its back, the belly up and the paws in the air (they paddle, unless motion is reduced), the head at one end.
    const w = still ? 0 : f % 4 < 2 ? 0 : 1, hx = X + (e > 0 ? 4 : -6);
    N.R(c, X - 3, Y - 4, 7, 3, fur); N.R(c, X - 2, Y - 5, 5, 1, light);
    N.P(c, X - 2, Y - 6 - w, dark); N.P(c, X, Y - 6, dark); N.P(c, X + 2, Y - 6 - w, dark);
    N.R(c, hx, Y - 4, 3, 3, fur); N.P(c, hx + (e > 0 ? 2 : 0), Y - 5, fur); N.P(c, hx + 1, Y - 3, T.ink); N.R(c, X + (e > 0 ? -5 : 4), Y - 3, 2, 1, dark);
    drawHeart(c, T, X, Y - 14 - rise);
    return;
  }
  if (a.cur === 'sleep' && !a.moving) {
    N.R(c, X - 4, Y - 4, 8, 3, fur); N.R(c, X - 3, Y - 5, 6, 1, fur); N.R(c, X - 2, Y - 4, 1, 3, dark); N.R(c, X + 1, Y - 4, 1, 3, dark);
    N.R(c, X - 4, Y - 2, 8, 1, light); N.R(c, X + 3 * e - (e < 0 ? 1 : 0), Y - 5, 2, 2, fur); N.P(c, X + 4 * e - (e < 0 ? 1 : 0), Y - 6, dark);
    const z = Math.floor(t * 1.5) % 3; c.globalAlpha = 0.8; N.P(c, X + 4 + z, Y - 8 - z * 2, T.cream); N.R(c, X + 5 + z, Y - 11 - z * 2, 2, 1, T.cream); c.globalAlpha = 1;
    return;
  }
  const walk = a.moving, lg = walk ? f % 2 : 0, sit = !walk;
  N.R(c, X - 3, Y - 5 + (sit ? 1 : 0), 6, 3, fur); N.R(c, X - 1, Y - 5 + (sit ? 1 : 0), 1, 3, dark); N.R(c, X + 1, Y - 5 + (sit ? 1 : 0), 1, 3, dark); N.R(c, X - 3, Y - 3, 6, 1, light);
  if (!sit) { N.R(c, X - 3 + lg, Y - 2, 1, 2, dark); N.R(c, X + 2 - lg, Y - 2, 1, 2, dark); } else { N.R(c, X - 3, Y - 2, 2, 1, dark); N.R(c, X + 1, Y - 2, 2, 1, dark); }
  const hx = X + (e > 0 ? 2 : -5), huff = a.cur === 'huff';
  // Woken from its nap, the ears go flat and a small grey puff comes out.
  N.R(c, hx, Y - 8 + (sit ? 1 : 0), 3, 3, fur); N.P(c, hx + (e > 0 ? 2 : 0), Y - 7 + (sit ? 1 : 0), T.ink);
  if (!huff) { N.P(c, hx, Y - 9 + (sit ? 1 : 0), fur); N.P(c, hx + 2, Y - 9 + (sit ? 1 : 0), fur); }
  const tx = X + (e > 0 ? -4 : 3), sw = huff ? 0 : f % 8 < 4 ? 0 : 1;
  N.R(c, tx, Y - 7 + sw, 1, 3, dark); N.P(c, tx + (e > 0 ? -1 : 1) * sw, Y - 8 + sw, dark);
  if (huff) { const px = hx + (e > 0 ? 4 : -4), py = Y - 9 - rise; N.R(c, px, py, 3, 2, RAMPS.stone[4]); N.R(c, px, py + 1, 3, 1, RAMPS.stone[2]); N.P(c, px + 1, py - 1, RAMPS.stone[4]); N.P(c, px + (e > 0 ? 3 : -1), py - 2, RAMPS.stone[3]); }
}
/** A small pixel heart with an ink keyline (#82, P12): its top at `y`, centred on `X`. */
function drawHeart(c: CanvasRenderingContext2D, T: any, X: number, y: number): void {
  const x = X - 2, rose = N.mix(RAMPS.brick[4], RAMPS.brick[5], 0.35);
  for (const [dx, dy] of HEART_LINE) N.P(c, x + dx, y + dy, T.ink);
  N.P(c, x + 1, y, RAMPS.brick[5]); N.P(c, x + 3, y, rose); N.R(c, x, y + 1, 5, 1, rose); N.R(c, x + 1, y + 2, 3, 1, rose); N.P(c, x + 2, y + 3, rose);
}
