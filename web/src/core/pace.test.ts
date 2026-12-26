import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { oncePerFrame, throttle } from './pace.ts';

describe('oncePerFrame', () => {
  let frames: (() => void)[] = [];
  const nextFrame = (): void => { for (const f of frames.splice(0)) f(); };
  beforeEach(() => { frames = []; vi.stubGlobal('requestAnimationFrame', (f: () => void) => frames.push(f)); });
  afterEach(() => { vi.unstubAllGlobals(); });

  it('runs once at the next frame, however often it was called', () => {
    const fn = vi.fn(), later = oncePerFrame(fn);
    later(); later(); later();
    expect(fn).not.toHaveBeenCalled();
    expect(frames).toHaveLength(1);
    nextFrame();
    expect(fn).toHaveBeenCalledTimes(1);
  });
  it('asks for a frame again once it ran, also from inside the run', () => {
    let again = true, calls = 0;
    const later = oncePerFrame(() => { calls++; if (again) { again = false; later(); } });
    later();
    nextFrame();
    expect([calls, frames.length]).toEqual([1, 1]);
    nextFrame();
    expect([calls, frames.length]).toEqual([2, 0]);
    later();
    nextFrame();
    expect(calls).toBe(3);
  });
});

describe('throttle', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('runs at once, then once more at the end of the wait for every call made meanwhile', () => {
    const fn = vi.fn(), run = throttle(fn, 250);
    run();
    expect(fn).toHaveBeenCalledTimes(1);
    run(); run(); run();
    expect(fn).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(249);
    expect(fn).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1);
    expect(fn).toHaveBeenCalledTimes(2);
  });
  it('never runs more than once per wait, and not again when nothing called', () => {
    const fn = vi.fn(), run = throttle(fn, 250);
    for (let ms = 0; ms < 1000; ms += 10) { run(); vi.advanceTimersByTime(10); }
    // At 0, 250, 500, 750 and the trailing one at 1000.
    expect(fn).toHaveBeenCalledTimes(5);
    vi.advanceTimersByTime(5000);
    expect(fn).toHaveBeenCalledTimes(5);
    run();
    expect(fn).toHaveBeenCalledTimes(6);
  });
  it('runs at once again after a quiet wait', () => {
    const fn = vi.fn(), run = throttle(fn, 250);
    run();
    vi.advanceTimersByTime(250);
    run();
    expect(fn).toHaveBeenCalledTimes(2);
  });
  it('forgets the waiting run when cancelled', () => {
    const fn = vi.fn(), run = throttle(fn, 250);
    run(); run();
    run.cancel();
    vi.advanceTimersByTime(1000);
    expect(fn).toHaveBeenCalledTimes(1);
    run();
    expect(fn).toHaveBeenCalledTimes(2);
  });
});
