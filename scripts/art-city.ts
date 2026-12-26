// City level check sheets (issue #50): node scripts/art-city.ts [width height dpr]
// Paints the island, the Financial District and our block for a window, in each ambience, at their device-pixel scale.
import { Pixels } from '../web/src/art/pixel.ts';
import { writePng } from './lib/png.ts';
import { DIRECTIONS, nightDirection } from '../web/src/pixel/directions.ts';
import { paintLevel } from '../web/src/pixel/city/paint.ts';
import { levelFrame } from '../web/src/pixel/city/levels.ts';

const [width, height, dpr] = [Number(process.argv[2] ?? 1600), Number(process.argv[3] ?? 1000), Number(process.argv[4] ?? 1)];
const looks: Record<string, unknown> = { '1a': DIRECTIONS['1a'], '1b': DIRECTIONS['1b'], '1c': DIRECTIONS['1c'], nuit: nightDirection() };
const only = process.argv[5];
for (const [key, T] of Object.entries(looks)) {
  if (only !== undefined && only !== key) continue;
  for (const level of [0, 1, 2] as const) {
    const f = levelFrame(level, { width, height, dpr }), t0 = performance.now();
    const out = paintLevel(f, T), ms = performance.now() - t0;
    const p = new Pixels(out.w, out.h);
    p.data.set(out.data);
    const path = `build/evidence/art/city/level-${level}-${key}.png`;
    writePng(path, p, f.px);
    console.log(`${path}: ${out.w}×${out.h} px, ${f.mpp.toFixed(2)} m/px, ${ms.toFixed(0)} ms`);
  }
}

/** Close-up of a painted level (CHECK=x,y,w,h,scale,level,look). */
const check = process.env.CHECK;
if (check !== undefined) {
  const [x, y, cw, ch, s, level, key] = check.split(',');
  const f = levelFrame(Number(level) as 0 | 1 | 2, { width, height, dpr });
  const out = paintLevel(f, looks[key ?? '1a']);
  const p = new Pixels(Number(cw), Number(ch));
  for (let j = 0; j < p.height; j++) for (let i = 0; i < p.width; i++) {
    const o = ((Number(y) + j) * out.w + Number(x) + i) * 4;
    p.data.set(out.data.subarray(o, o + 4), (j * p.width + i) * 4);
  }
  writePng(`build/evidence/art/city/check.png`, p, Number(s));
}
