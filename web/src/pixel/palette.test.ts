// The master palette and the world: the ramps are ramps, and the pixel world writes no colour of its own.
import { describe, expect, it } from 'vitest';
import { PALETTE, RAMPS, mixHex } from './palette.ts';
import { DIRECTIONS, nightDirection, type Theme } from './directions.ts';

const sources = Object.entries(import.meta.glob<string>(['./**/*.ts', '../sim/**/*.ts'], { query: '?raw', import: 'default', eager: true }))
  .filter(([path]) => !/\.test\.ts$/.test(path) && !path.endsWith('/palette.ts'));
const luminance = (hex: string): number => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

describe('the master palette', () => {
  it('77 distinct colours in thirteen ramps, each one dark to light', () => {
    expect(Object.keys(RAMPS)).toHaveLength(13);
    expect(new Set(PALETTE).size).toBe(77);
    for (const [name, ramp] of Object.entries(RAMPS)) for (let k = 1; k < ramp.length; k++) expect(luminance(ramp[k]), `${name} ${k}`).toBeGreaterThan(luminance(ramp[k - 1]));
  });
  it('uses every added world colour in an ambience material', () => {
    const colours = new Set(JSON.stringify(DIRECTIONS).match(/#[0-9a-f]{6}/g));
    for (const ramp of [RAMPS.mineral, RAMPS.paleOak, RAMPS.masonry, RAMPS.glazing]) for (const c of ramp) expect(colours, c).toContain(c);
  });
  it('keeps ink silhouettes and brass labels legible on the new flat surfaces in all four lights', () => {
    const contrast = (a: string, b: string): number => (Math.max(luminance(a), luminance(b)) + 0.05) / (Math.min(luminance(a), luminance(b)) + 0.05);
    for (const T of [...Object.values(DIRECTIONS), nightDirection()]) {
      // The world draws the beam veil or night wash over people and plates as well as the floor.
      const veil = (c: string): string => T.night ? mixHex(c, T.shadow, 0.24) : mixHex(c, T.sunTint, T.beamA);
      const surfaces = [...Object.values(T.floor).flatMap((f) => [f.c[0], f.l[0]]), ...T.wood.slice(0, 3)];
      for (const surface of surfaces) for (const dark of [T.ink, T.frame[0], T.frame[1]]) expect(contrast(veil(dark), veil(surface)), `${String(T.name)} silhouette / frame on ${surface}`).toBeGreaterThanOrEqual(3);
      expect(contrast(veil(T.brass[0]), veil(T.ink)), `${String(T.name)} +N / Assistant`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(veil(T.cream), veil(T.ink)), `${String(T.name)} enamel sign`).toBeGreaterThanOrEqual(4.5);
    }
  });
  it('no colour written in the pixel world or the simulation outside palette.ts', () => {
    expect(sources.length).toBeGreaterThan(10);
    const offenders = sources.flatMap(([path, text]) => text.split('\n').flatMap((line, i) => (/['"`]#[0-9a-f]{3,8}\b|\brgba?\(\s*\d/i.test(line) ? [`${path}:${i + 1}`] : [])));
    expect(offenders).toEqual([]);
  });
  it('every ambience picks ramp steps for its light and its materials (mixes only for floors, felt and one skin tone)', () => {
    const keys: (keyof Theme)[] = ['sky', 'cloud', 'far', 'mid', 'near', 'brick', 'stone', 'steel', 'brass', 'wood', 'wains', 'frame', 'plant', 'fabric', 'fabric2', 'chair', 'screen', 'code', 'glass', 'hairs', 'shirts', 'pants'];
    const single: (keyof Theme)[] = ['win', 'sunTint', 'haze', 'ink', 'shadow', 'cream', 'paper', 'lamp', 'taxi'];
    for (const T of [...Object.values(DIRECTIONS), nightDirection()]) {
      for (const k of keys) for (const c of T[k] as string[]) expect(PALETTE, `${String(T.name)} ${k}`).toContain(c);
      for (const k of single) expect(PALETTE, `${String(T.name)} ${k}`).toContain(T[k]);
      for (const value of Object.values(T.city)) for (const c of [value].flat(2) as string[]) expect(PALETTE, `${String(T.name)} city`).toContain(c);
    }
  });
});
