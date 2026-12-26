// The bay window while something moves in it (snow, fireworks, bats, blinking bulbs): its sky redrawn behind the frame at the animation
// tick, instead of the baked floor that never changes. Apart from world.ts because it keeps pictures of its own, made once per plan,
// and a key that never draws the same picture twice.
import * as N from './nyc.ts';
import type { PixelPlan } from './plan.ts';
import { SNOW_LAYERS, drawMoon, drawSkyLive, drawWindowBulbs, drawWindowDecor, paintSnow, skyLive, swagLit, type Season } from './seasonal.ts';

export class BayWindow {
  /** While something moves in the bay window: the window's rows (above the floor) drawn from `strip`, kept up to date at the
   *  animation tick, instead of the baked floor, which never changes; the window as baked (`base`), its frame and decorations alone
   *  (`frame`, laid over the sky so snow and fireworks stay behind the mullions; null when only bulbs blink), the snow's layers, each
   *  painted once, and the mullions. Null: nothing moves. */
  private sky: { strip: HTMLCanvasElement; base: HTMLCanvasElement; frame: HTMLCanvasElement | null; snow: HTMLCanvasElement[]; bays: number[] } | null = null;
  /** The picture the window was last brought up to (tick, bulbs' phase, visible span): never drawn twice. */
  private windowKey = '';

  /** What the sky needs each frame while something moves in it: the window's frame and decorations on their own (laid over the
   *  sky, so snow and fireworks stay behind the mullions), and the snow's layers. Nothing while the sky is still. */
  bake(plan: PixelPlan, T: any, bg: HTMLCanvasElement): void {
    this.sky = null; this.windowKey = '';
    const season = plan.season, bays = N.mullions(), live = skyLive(T, season);
    if (!live && !swagLit(season.swag)) return;
    const rows = (): [HTMLCanvasElement, CanvasRenderingContext2D] => {
      const cv = document.createElement('canvas');
      cv.width = plan.fw; cv.height = N.FY;
      return [cv, cv.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D];
    };
    const [strip, sc] = rows(), [base, bc] = rows();
    bc.drawImage(bg, 0, 0);
    if (!live) { sc.drawImage(base, 0, 0); this.sky = { strip, base, frame: null, snow: [], bays }; return; }
    const [frame, fc] = rows();
    N.drawBaie(fc, T, { part: 'frame' });
    drawWindowDecor(fc, T, season, bays, plan.sillFrom);
    // The moon is still: painted once into the window, behind the mullions.
    drawMoon(bc, T, season, N.WX0, N.WX1); bc.drawImage(frame, 0, 0);
    sc.drawImage(base, 0, 0);
    const w = N.WX1 - N.WX0 + 8, h = N.GLASS_Y1 - N.GLASS_Y0;
    const snow = !season.snow ? [] : SNOW_LAYERS.map((_, i) => {
      const layer = document.createElement('canvas');
      layer.width = w; layer.height = h;
      paintSnow(layer.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D, T, 0, 0, w, h, i);
      return layer;
    });
    this.sky = { strip, base, frame, snow, bays };
  }
  /** The season's moving parts, brought up to date in the window's strip (never per frame), over the visible span of glass: the
   *  sky behind the window's frame at each animation tick (still with reduced motion), the bulbs when their phase turns. */
  live(s: Season, T: any, reduce: boolean, t: number, tick: number, vx0: number, vy0: number, vx1: number): void {
    const sky = this.sky;
    if (sky === null || vy0 >= N.FY) return;
    const x0 = Math.max(vx0, N.WX0), x1 = Math.min(vx1, N.WX1), moving = sky.frame !== null && !reduce;
    const key = `${moving ? tick : 0}|${swagLit(s.swag) ? Math.floor(t * 1.2) : 0}|${x0}|${x1}`;
    if (key === this.windowKey) return;
    this.windowKey = key;
    const c = sky.strip.getContext('2d', { willReadFrequently: true }) as CanvasRenderingContext2D, tt = reduce ? 1.4 : t;
    if (sky.frame !== null && x1 > x0) {
      const y0 = N.GLASS_Y0, w = x1 - x0, h = N.GLASS_Y1 - y0;
      c.drawImage(sky.base, x0, y0, w, h, x0, y0, w, h);
      c.save(); c.beginPath(); c.rect(x0, y0, w, h); c.clip();
      sky.snow.forEach((layer, i) => {
        const { speed, sway } = SNOW_LAYERS[i], off = Math.round(tt * speed) % h, dx = Math.round(Math.sin(tt * 0.5 + i * 2) * sway) - 4;
        c.drawImage(layer, N.WX0 + dx, y0 + off - h); c.drawImage(layer, N.WX0 + dx, y0 + off);
      });
      drawSkyLive(c, T, s, N.WX0, N.WX1, tt);
      c.restore();
      c.drawImage(sky.frame, x0, y0, w, h, x0, y0, w, h);
    }
    drawWindowBulbs(c, T, s, sky.bays, t);
  }

  /** The floor under the characters, over the visible span: the window's rows from the live strip while something moves in it, the
   *  rest (all of it otherwise) from the baked floor `bg`. */
  backdrop(c: CanvasRenderingContext2D, bg: HTMLCanvasElement, vx0: number, vy0: number, vx1: number, vy1: number): void {
    const sky = this.sky, split = sky === null ? vy0 : Math.min(Math.max(vy0, N.FY), vy1);
    if (sky !== null && split > vy0) c.drawImage(sky.strip, vx0, vy0, vx1 - vx0, split - vy0, vx0, vy0, vx1 - vx0, split - vy0);
    if (vy1 > split) c.drawImage(bg, vx0, split, vx1 - vx0, vy1 - split, vx0, split, vx1 - vx0, vy1 - split);
  }
}
