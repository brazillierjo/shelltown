// The frames' timings behind the internal counters (test build, or ?perf): frames per second, the average and the 99th percentile
// of the last 240 frames, once a second. Apart from world.ts because it is plain arithmetic over the frames, tested on its own.

/** The last frames' durations, and the second being counted. */
export class PerfMeter {
  private readonly times: number[] = [];
  private acc = { t: 0, n: 0 };

  /** One frame of `dt` seconds; once a second (of frames), the figures. */
  add(dt: number): { fps: number; avg: number; p99: number } | null {
    const ft = dt * 1000; this.times.push(ft); if (this.times.length > 240) this.times.shift();
    this.acc.t += dt; this.acc.n++;
    if (this.acc.t < 1) return null;
    const sorted = [...this.times].sort((a, b) => a - b);
    const out = { fps: Math.round(this.acc.n / this.acc.t), avg: sorted.reduce((a, b) => a + b, 0) / sorted.length, p99: sorted[Math.floor(sorted.length * 0.99)] ?? 0 };
    this.acc = { t: 0, n: 0 };
    return out;
  }
}
