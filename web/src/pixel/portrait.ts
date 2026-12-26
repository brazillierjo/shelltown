// Animated chat portrait, in the mockup's style: the character's bust (same look as on the floor), 8 frames/s.
import * as N from './nyc.ts';
import type { Theme } from './directions.ts';

export interface PixelPortrait { canvas: HTMLCanvasElement; setSeed(seed: number): void; /** Chosen look, which wins over the seed; null: back to the seed. */ setLook(look: unknown[] | null): void; start(): void; stop(): void }

export function createPixelPortrait(theme: () => Theme | null, lookOf: (seed: number) => unknown[]): PixelPortrait {
  const canvas = document.createElement('canvas');
  canvas.width = 24; canvas.height = 26;
  const c = canvas.getContext('2d') as CanvasRenderingContext2D;
  let seed = 0, chosen: unknown[] | null = null, timer: ReturnType<typeof setInterval> | null = null;
  const t0 = performance.now();
  const draw = (): void => {
    const T = theme(); if (T === null || T === undefined) return;
    const t = (performance.now() - t0) / 1000;
    N.R(c, 0, 0, 24, 26, T.wains[0]); N.R(c, 0, 20, 24, 6, T.wains[1]); N.R(c, 0, 19, 24, 1, T.brass[0]);
    const agent = { ux: (12 - N.OX) / N.U, uy: (34 - N.FY) / N.D, face: 'S', pose: 'stand', cur: Math.floor(t / 2.5) % 3 === 1 ? 'talk' : 'idle', look: chosen ?? lookOf(seed), ph: seed % 23, moving: false, noShadow: true };
    N.agentDraw(c, T, agent, t);
  };
  return {
    canvas,
    setSeed(s: number): void { seed = s; draw(); },
    setLook(look: unknown[] | null): void { chosen = look; draw(); },
    start(): void { if (timer === null) timer = setInterval(draw, 125); draw(); },
    stop(): void { if (timer !== null) clearInterval(timer); timer = null; },
  };
}
