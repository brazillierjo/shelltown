// Manhattan (issues #50 and #135): the island's frame for a window, stable seeded painting that follows the ambience, and the cache
// of the painted picture. Logic only: the picture itself is looked at in the real app.
import { describe, expect, it, vi } from 'vitest';
import { cityFrame, type Viewport } from './frame.ts';
import { paintCity } from './paint.ts';
import { CityView } from './city.ts';
import { DIRECTIONS, type Theme } from '../directions.ts';

const windows: Viewport[] = [{ width: 1600, height: 1000, dpr: 2 }, { width: 640, height: 420, dpr: 2 }, { width: 2560, height: 1440, dpr: 1 }, { width: 835, height: 1000, dpr: 2 }, { width: 3840, height: 2160, dpr: 2 }];
const night = { ...(JSON.parse(JSON.stringify(DIRECTIONS['1c'])) as Theme), night: true };

describe('the island\'s frame', () => {
  for (const vp of windows) it(`covers the window at whole device pixels, bounded in size (${vp.width}×${vp.height} @${vp.dpr})`, () => {
    const f = cityFrame(vp);
    expect(Number.isInteger(f.px)).toBe(true);
    expect(f.px).toBeGreaterThanOrEqual(Math.round(vp.dpr));
    expect(Math.max(f.w, f.h)).toBeLessThanOrEqual(2048);
    // The raster is at least the window at rest, plus a hidden margin on every side.
    expect(f.w * f.px).toBeGreaterThanOrEqual(vp.width * vp.dpr);
    expect(f.h * f.px).toBeGreaterThanOrEqual(vp.height * vp.dpr);
  });
});

describe('painting', () => {
  const vp = { width: 360, height: 240, dpr: 1 }, f = cityFrame(vp);
  const sum = (T: unknown): number => paintCity(f, T).data.reduce((a, v) => (a * 31 + v) >>> 0, 7);
  it('is the same picture on every run: seeded, no randomness', async () => {
    expect(paintCity(f, DIRECTIONS['1a']).data).toEqual(paintCity(f, DIRECTIONS['1a']).data);
    // A fresh copy of the modules (another run) builds the same city.
    vi.resetModules();
    const again = await import('./paint.ts');
    expect(again.paintCity(f, DIRECTIONS['1a']).data).toEqual(paintCity(f, DIRECTIONS['1a']).data);
  });
  it('follows the ambience: morning, afternoon, golden hour and night are different pictures', () => {
    expect(new Set([DIRECTIONS['1b'], DIRECTIONS['1a'], DIRECTIONS['1c'], night].map(sum)).size).toBe(4);
  });
});

describe('cache of the painted island', () => {
  /** A worker stand-in: records the jobs, answers on demand with bitmaps that record their release. */
  function fakeWorker() {
    type Job = { generation: number };
    const jobs: Job[] = [], stopped = { count: 0 };
    const w = { onmessage: null as ((e: { data: unknown }) => void) | null, postMessage: (m: Job) => jobs.push(m), terminate: () => { stopped.count++; } };
    const answer = (job: Job): { closed: boolean } => { const bitmap = { closed: false, close() { this.closed = true; } }; w.onmessage?.({ data: { generation: job.generation, bitmap } }); return bitmap; };
    return { w, jobs, answer, stopped };
  }
  it('paints it once per ambience and window size, and drops it when either changes', () => {
    const fw = fakeWorker(), view = new CityView(() => fw.w as unknown as Worker), ready = vi.fn();
    view.onReady = ready;
    view.setup(windows[0], DIRECTIONS['1a'], '1a');
    view.prebake(); view.prebake();
    expect(fw.jobs.length).toBe(1);
    const first = fw.answer(fw.jobs[0]);
    expect(view.ready).toBe(true); expect(ready).toHaveBeenCalledTimes(1);
    // Once it is painted the worker is let go.
    expect(fw.stopped.count).toBe(1);
    // Same look and size: nothing to repaint.
    view.setup(windows[0], DIRECTIONS['1a'], '1a'); view.prebake();
    expect(fw.jobs.length).toBe(1); expect(view.ready).toBe(true);
    // Night falls: the picture is released and painted again; an answer for the old look is thrown away.
    view.setup(windows[0], night, 'night');
    expect(first.closed).toBe(true); expect(view.ready).toBe(false);
    view.prebake(); expect(fw.jobs.length).toBe(2);
    expect(fw.answer(fw.jobs[0]).closed).toBe(true); expect(view.ready).toBe(false);
    fw.answer(fw.jobs[1]);
    expect(view.ready).toBe(true); expect(view.bakes).toBe(2);
    // A new window size drops it too; a painting on its way when the size changes again is stopped and asked anew.
    view.setup(windows[1], night, 'night'); expect(view.ready).toBe(false);
    view.prebake(); const stops = fw.stopped.count;
    view.setup(windows[2], night, 'night'); expect(fw.stopped.count).toBe(stops + 1);
    view.prebake(); expect(fw.jobs.length).toBe(4);
    expect(fw.answer(fw.jobs[2]).closed).toBe(true); fw.answer(fw.jobs[3]); expect(view.ready).toBe(true);
  });
});
