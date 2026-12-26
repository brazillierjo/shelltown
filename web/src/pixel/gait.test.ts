// The walk and the run as drawn (#153), on the rectangles the drawing records: no canvas here, the real app shows the picture.
import { describe, expect, it } from 'vitest';
import { DIRECTIONS } from './directions.ts';
import { agentDraw, D, FY, setGeom } from './nyc.ts';
import { opaqueOp, RectRecorder } from './sprites.ts';

const T = DIRECTIONS['1a'];
/** A character standing on (2, 2) of the floor: its feet on the row above `FLOOR`. */
const FLOOR = FY + 2 * D;
/** The rectangles of that character on its way, facing `face`, walking or running (`run`: its speed), at the animation's `t`. */
function drawn(face: string, run: number | undefined, t: number): (string | number)[] {
  setGeom(480, 272, 0);
  const r = new RectRecorder();
  agentDraw(r, T, { look: [1, 2, 'short', 3, 1, 0, 0], ph: 0, cur: 'idle', face, pose: 'stand', moving: true, run, ux: 2, uy: 2 }, t);
  return [...r.ops];
}
/** The row under the lowest opaque rectangle: the floor when a foot stands on it. */
function lowest(ops: (string | number)[]): number {
  let y = -Infinity;
  for (let i = 0; i < ops.length; i += 6) if (opaqueOp(ops, i)) y = Math.max(y, (ops[i + 3] as number) + (ops[i + 5] as number));
  return y;
}
/** The middle of the run's phase `s` (of four), and of the walk's. */
const RUN = (s: number): number => (s + 0.5) / 12, WALK = (s: number): number => (s + 0.5) / 8;

describe('the run (#153)', () => {
  it('is drawn in plain opaque rectangles after its shadow, so that every picture of it is kept in the sprite cache (#87)', () => {
    for (const face of ['E', 'W', 'S', 'N']) for (let s = 0; s < 4; s++) {
      const ops = drawn(face, 8, RUN(s));
      let first = 0;
      while (first < ops.length && !opaqueOp(ops, first)) first += 6;
      expect(first, face).toBeLessThan(ops.length);
      for (let i = first; i < ops.length; i += 6) expect(opaqueOp(ops, i), `${face} ${s}`).toBe(true);
    }
  });
  it('is not the walk: a stride with a foot on the floor, then both feet off it, in turn', () => {
    for (const face of ['E', 'W', 'S', 'N']) for (let s = 0; s < 4; s++) {
      const run = drawn(face, 8, RUN(s));
      expect(run, `${face} ${s}`).not.toEqual(drawn(face, undefined, WALK(s)));
      if (s % 2 === 0) expect(lowest(run), `${face} ${s}`).toBe(FLOOR); else expect(lowest(run), `${face} ${s}`).toBeLessThan(FLOOR);
      expect(lowest(drawn(face, undefined, WALK(s)))).toBe(FLOOR);
    }
  });
  it('steps quicker than the walk: its four pictures in a third of a second, the walk\'s in half a second', () => {
    for (let s = 0; s < 4; s++) {
      expect(drawn('E', 8, RUN(s) + 1 / 3)).toEqual(drawn('E', 8, RUN(s)));
      expect(drawn('E', 8, RUN(s) + 1 / 12)).not.toEqual(drawn('E', 8, RUN(s)));
      expect(drawn('E', undefined, WALK(s) + 1 / 2)).toEqual(drawn('E', undefined, WALK(s)));
    }
  });
  it('is only for a character on its way: standing still, it is drawn as before', () => {
    setGeom(480, 272, 0);
    const still = (run: number | undefined): (string | number)[] => {
      const r = new RectRecorder();
      agentDraw(r, T, { look: [1, 2, 'short', 3, 1, 0, 0], ph: 0, cur: 'idle', face: 'E', pose: 'stand', moving: false, run, ux: 2, uy: 2 }, 0.3);
      return [...r.ops];
    };
    expect(still(8)).toEqual(still(undefined));
  });
});
