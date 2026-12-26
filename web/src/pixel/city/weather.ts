// The weather over the Manhattan view (issue #135): what the native host last read for the person's city (it alone goes to the
// network, and only once they turned it on), and what it does to the picture: a veil for fog and clouds, rain or snow drawn in
// pixels over the city. Precipitation moves at the animation tick (8 a second) and stands still with reduced motion; the rest is
// still. Pure drawing: the world asks for it after the city, on the same canvas.
import { hash2 } from './raster.ts';

const CONDITIONS = ['clear', 'partly', 'cloudy', 'fog', 'rain', 'sleet', 'snow', 'thunder'] as const;
export type Condition = typeof CONDITIONS[number];
/** One reading: the place the host found for the typed city, the closed condition, whether it is night there, °C, when it was read. */
export interface Reading { city: string; condition: Condition; night: boolean; tempC: number; at: number }

/** The colours the weather takes from the ambience (directions.ts): snow and rain from its cream, the veil from its haze. */
interface Colours { cream: string; ink: string; haze: string }

/** Drops per device pixel of the canvas, at one device pixel per weather pixel (fewer on a denser screen: same look). */
const DENSITY = 1 / 900;
/** The animation tick of the weather, like the office's characters. */
const TICK = 8;

const isCondition = (v: unknown): v is Condition => typeof v === 'string' && (CONDITIONS as readonly string[]).includes(v);

/** A host event (`{type: 'weather', state: 'on', city, condition, night, tempC, at}`) read strictly; null for anything else
 *  (`off`, `error`, a malformed event): no weather is shown. */
export function readingOf(e: { readonly [field: string]: unknown }): Reading | null {
  if (e.type !== 'weather' || e.state !== 'on') return null;
  const { city, condition, night, tempC, at } = e;
  if (typeof city !== 'string' || city.length === 0 || city.length > 80 || !isCondition(condition) || typeof night !== 'boolean') return null;
  if (typeof tempC !== 'number' || !Number.isInteger(tempC) || tempC < -90 || tempC > 60 || typeof at !== 'number' || !Number.isFinite(at)) return null;
  return { city, condition, night, tempC, at };
}

/** The demo's weather: fixed, never read from the network. */
export const DEMO_READING: Reading = { city: 'New York', condition: 'snow', night: false, tempC: -2, at: 0 };

export class CityWeather {
  reading: Reading | null = null;

  set(r: Reading | null): void { this.reading = r; }
  /** Something falls (rain, sleet, snow, a storm's rain). */
  get falls(): boolean { const c = this.reading?.condition; return c === 'rain' || c === 'sleet' || c === 'snow' || c === 'thunder'; }
  /** What the weather looks like at `t` (seconds): the city is drawn again only when it changes, at the tick while something falls
   *  and motion is not reduced. */
  frameKey(t: number, reduce: boolean): string {
    const c = this.reading?.condition ?? 'none';
    return this.falls && !reduce ? `${c}:${Math.floor(t * TICK)}` : c;
  }

  /** Over the city, in device pixels, at `alpha` (the view coming in). `px`: device pixels per weather pixel. */
  draw(ctx: CanvasRenderingContext2D, t: number, alpha: number, reduce: boolean, px: number, T: Colours): void {
    const c = this.reading?.condition;
    if (c === undefined || alpha <= 0) return;
    const W = ctx.canvas.width, H = ctx.canvas.height;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    if (c === 'fog' || c === 'cloudy' || c === 'thunder') {
      ctx.globalAlpha = alpha * (c === 'fog' ? 0.34 : 0.2);
      ctx.fillStyle = c === 'fog' ? T.haze : T.ink;
      ctx.fillRect(0, 0, W, H);
    }
    if (this.falls) {
      // Time stands still with reduced motion: the drops stay where they are.
      const tick = reduce ? 0 : Math.floor(t * TICK) / TICK;
      const n = Math.round((W * H) / (px * px) * DENSITY), snowShare = c === 'snow' ? 1 : c === 'sleet' ? 0.5 : 0;
      ctx.fillStyle = T.cream;
      // One path per kind, the snow then the rain: thousands of drops on a large screen cost two fills, not a change of state each.
      for (const snow of [true, false]) {
        if (snow ? snowShare === 0 : snowShare === 1) continue;
        ctx.globalAlpha = alpha * (snow ? 0.85 : 0.45);
        ctx.beginPath();
        for (let i = 0; i < n; i++) {
          if ((hash2(i, 3, 91) < snowShare) !== snow) continue;
          // Rain falls fast and straight, snow slowly with a little sway; each drop keeps its own column and phase.
          const speed = (snow ? 18 : 140) * px * (0.7 + 0.6 * hash2(i, 5, 92));
          const x0 = hash2(i, 1, 93) * W, y = (hash2(i, 2, 94) * H + tick * speed) % H;
          const x = Math.round(snow ? x0 + Math.sin(tick * 1.3 + i) * 2 * px : x0 + y * 0.18) % W;
          if (snow) ctx.rect(x, Math.round(y), px * 2, px * 2);
          else ctx.rect(x, Math.round(y), px, px * 4);
        }
        ctx.fill();
      }
    }
    ctx.globalAlpha = 1;
  }
}
