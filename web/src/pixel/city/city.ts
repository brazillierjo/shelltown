// Manhattan at run time (issue #135): one raster of the whole island, painted once per ambience and window size off the rendering
// thread (worker.ts), then only blitted, centred in the window.
import { paintCity, type CityFrame } from './paint.ts';
import { cityFrame, type Viewport } from './frame.ts';

type Raster = HTMLCanvasElement | ImageBitmap;
/** What the worker sends back: a bitmap, or the pixels where the worker cannot make one. */
export type Painting = { generation: number } & ({ bitmap: ImageBitmap } | { w: number; h: number; data: Uint8ClampedArray<ArrayBuffer> });
const release = (r: Raster | null): void => { if (r === null) return; if ('close' in r) r.close(); else { r.width = 1; r.height = 1; } };

export class CityView {
  private key = '';
  private generation = 0;
  private T: unknown = null;
  private frame: CityFrame | null = null;
  private raster: Raster | null = null;
  private pending = false;
  private worker: Worker | null = null;
  private makeWorker: (() => Worker) | null;
  /** Pictures painted since the start (measurements). */
  bakes = 0;
  /** Called when the picture painted off the rendering thread is ready. */
  onReady: (() => void) | null = null;
  /** `makeWorker` paints off the rendering thread; without it (tests, no Worker) the island is painted when first drawn. */
  constructor(makeWorker: (() => Worker) | null = null) { this.makeWorker = makeWorker; }

  /** The window and the ambience. A change of either drops the picture (it is painted again when next needed). */
  setup(vp: Viewport, T: unknown, look: string): void {
    const key = `${look}|${vp.width}x${vp.height}@${vp.dpr}`;
    if (key === this.key) return;
    this.key = key; this.generation++; this.T = T;
    this.frame = cityFrame(vp);
    // Release the old raster at once rather than waiting for the collector, and stop a painting that is now useless.
    release(this.raster);
    this.raster = null;
    if (this.pending) this.stopWorker();
    this.pending = false;
  }
  private stopWorker(): void { this.worker?.terminate(); this.worker = null; }
  /** Releases the raster and the worker (the page is closing the world). */
  dispose(): void { this.stopWorker(); release(this.raster); this.raster = null; this.pending = false; }
  /** True when the island is painted. */
  get ready(): boolean { return this.raster !== null; }

  /** Paints the island off the rendering thread, unless it is painted or on its way. */
  prebake(): void {
    if (this.makeWorker === null || this.frame === null || this.raster !== null || this.pending) return;
    if (this.worker === null) {
      this.worker = this.makeWorker();
      this.worker.onmessage = (e: MessageEvent<Painting>) => this.received(e.data);
      // A worker that cannot run (or fails a painting): the island is painted here from now on, rather than never.
      this.worker.onerror = () => { this.makeWorker = null; this.stopWorker(); this.pending = false; this.onReady?.(); };
    }
    this.pending = true;
    this.worker.postMessage({ generation: this.generation, frame: this.frame, T: this.T });
  }
  private received(m: Painting): void {
    if (m.generation !== this.generation) { if ('bitmap' in m) m.bitmap.close(); return; }
    this.pending = false;
    this.raster = 'bitmap' in m ? m.bitmap : toCanvas(m.data, m.w, m.h);
    this.bakes++;
    // Painted: the worker and its copy of the city are no longer needed.
    this.stopWorker();
    this.onReady?.();
  }

  /** The island's raster; null while it is being painted. With a worker a missing one is asked for, never painted here. */
  private picture(): Raster | null {
    if (this.raster !== null || this.pending || this.frame === null) return this.raster;
    if (this.makeWorker !== null) { this.prebake(); return null; }
    const out = paintCity(this.frame, this.T);
    this.raster = toCanvas(out.data, out.w, out.h);
    this.bakes++;
    return this.raster;
  }

  /** Blits the island centred in the canvas at `alpha`: whole device pixels at rest, `grow` times larger while it comes in. */
  draw(ctx: CanvasRenderingContext2D, alpha: number, grow = 1): void {
    const raster = this.picture(), f = this.frame;
    if (raster === null || f === null) return;
    const scale = f.px * grow, ox = Math.round((ctx.canvas.width - f.w * scale) / 2), oy = Math.round((ctx.canvas.height - f.h * scale) / 2);
    ctx.imageSmoothingEnabled = false;
    ctx.globalAlpha = alpha;
    ctx.setTransform(scale, 0, 0, scale, ox, oy);
    ctx.drawImage(raster, 0, 0);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalAlpha = 1;
  }
}

function toCanvas(data: Uint8ClampedArray<ArrayBuffer>, w: number, h: number): HTMLCanvasElement {
  const cv = document.createElement('canvas');
  cv.width = w; cv.height = h;
  cv.getContext('2d')?.putImageData(new ImageData(data, w, h), 0, 0);
  return cv;
}
