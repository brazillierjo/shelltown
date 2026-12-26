// The internal counters' figures: once a second of frames, the rate, the average and the 99th percentile of the last 240 frames.
import { describe, expect, it } from 'vitest';
import { PerfMeter } from './perf.ts';

describe('the frame meter', () => {
  it('says nothing until a second of frames has passed, then the rate and the durations', () => {
    const m = new PerfMeter();
    for (let i = 0; i < 59; i++) expect(m.add(1 / 60)).toBeNull();
    const out = m.add(1 / 60 + 1e-9);
    expect(out?.fps).toBe(60);
    expect(out?.avg).toBeCloseTo(1000 / 60);
    expect(out?.p99).toBeCloseTo(1000 / 60, 3);
  });
  it('counts the next second afresh, and keeps the last 240 frames for the durations', () => {
    const m = new PerfMeter();
    for (let i = 0; i < 4; i++) m.add(0.25);
    for (let i = 0; i < 300; i++) m.add(0.01);
    let out = null;
    for (let i = 0; out === null && i < 100; i++) out = m.add(0.01);
    expect(out?.fps).toBe(100);
    // The four slow frames have left the window of 240: only 10 ms frames remain.
    expect(out?.p99).toBeCloseTo(10);
  });
});
