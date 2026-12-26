// Manhattan as the world shows it (issue #135), one zoom step out of the office's overview: the whole island over the stage's ink,
// the office shrinking and dissolving over it on the way, the weather above both, and when the picture must be drawn again. Apart
// from world.ts because the city keeps its own picture, its own colours and its own clock (a raster painted off the rendering thread).
import type { CityView } from './city/city.ts';
import type { CityWeather } from './city/weather.ts';
import type { Theme } from './directions.ts';
import type { PixelRig } from './rig.ts';

/** The ambience of the moment: its key, and its theme. */
interface Direction { key: string; T: Theme }

const smooth = (a: number, b: number, t: number): number => { const x = Math.max(0, Math.min(1, (t - a) / (b - a))); return x * x * (3 - 2 * x); };

/** What the picture is made of at a point of the way to Manhattan (`PixelRig.cityProgress`, 0 at the overview, 1 at Manhattan):
 *  the island's alpha and how much larger than at rest it is (it settles as it comes in), the office's alpha (gone by 0.6), and
 *  the lock screen's opacity (city/lock.ts: it comes in over the second half of the way). */
export function cityMix(p: number): { city: number; grow: number; office: number; lock: number } {
  return { city: smooth(0.25, 1, p), grow: 1 + 0.12 * (1 - smooth(0, 1, p)), office: 1 - smooth(0, 0.6, p), lock: smooth(0.5, 1, p) };
}

export class CityLink {
  /** What the city last drew: nothing is redrawn while it stays the same. */
  private drawn = '';
  private prebakeTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly city: CityView, private readonly weather: CityWeather) {}

  /** The picture must be drawn again: the office was drawn instead, a dissolve went over it, the raster is ready. */
  redraw(): void { this.drawn = ''; }

  /** The island for this window and ambience, its raster painted in the background. */
  setup(rig: PixelRig, dpr: number, dir: Direction): void {
    this.city.setup({ width: rig.width, height: rig.height, dpr }, dir.T, dir.key);
    this.drawn = '';
    // Painted a moment after the office is shown (or the window settles), off the rendering thread: ready before the first zoom-out.
    // Out in the city (the hour changed, the window was resized) it is painted again at once.
    // A busy office rebuilds often: the timer is not restarted each time, or it would never fire.
    if (rig.inCity) this.city.prebake();
    else if (this.prebakeTimer === null) this.prebakeTimer = setTimeout(() => { this.prebakeTimer = null; this.city.prebake(); }, 1500);
  }

  /** The city: the island at its rest framing (slightly larger while it comes in), the office over it at the camera (`office`
   *  draws it at an alpha) while it dissolves, then the weather. Nothing is redrawn while the camera rests and the weather stands
   *  still: the frame is a blit or nothing. */
  draw(ctx: CanvasRenderingContext2D, rig: PixelRig, dpr: number, dir: Direction, t: number, office: (alpha: number) => void): void {
    const W = ctx.canvas.width, Hc = ctx.canvas.height, p = rig.cityProgress, mix = cityMix(p);
    const key = `${p.toFixed(4)}|${W}x${Hc}|${dir.key}|${this.weather.frameKey(t, rig.reduce)}`;
    if (mix.office <= 0 && key === this.drawn) return;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = dir.T.ink; ctx.fillRect(0, 0, W, Hc);
    if (mix.city > 0) this.city.draw(ctx, mix.city, mix.grow);
    if (mix.office > 0) office(mix.office);
    this.weather.draw(ctx, t, mix.city, rig.reduce, Math.max(1, Math.round(dpr)), dir.T);
    this.drawn = key;
  }

  /** No raster is painted after this. */
  dispose(): void { if (this.prebakeTimer !== null) clearTimeout(this.prebakeTimer); }
}
