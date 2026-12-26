// The camera's spring, on its own: a value that follows its target. Apart from world.ts and rig.ts because it is plain arithmetic,
// tested on its own (spring.test.ts).

/** Critically damped spring, solved exactly (no step-by-step integration): stable whatever the interval between two frames,
 *  even when the governor slows the loop down. A non-finite value is rejected: the camera cannot get lost. */
export class Spring {
  x: number; to: number; v = 0;
  constructor(x: number) { this.x = x; this.to = x; }
  step(dt: number, k: number): boolean {
    if (!Number.isFinite(this.to)) this.to = Number.isFinite(this.x) ? this.x : 0;
    if (!Number.isFinite(this.x) || !Number.isFinite(this.v)) { this.x = this.to; this.v = 0; return false; }
    const d0 = this.x - this.to;
    if (Math.abs(d0) < 1e-4 && Math.abs(this.v) < 1e-4) { this.x = this.to; this.v = 0; return false; }
    const w = Math.sqrt(k), t = Math.max(0, dt), e = Math.exp(-w * t), a = this.v + w * d0;
    this.x = this.to + (d0 + a * t) * e;
    this.v = (this.v - w * a * t) * e;
    return true;
  }
  snap(): void { if (!Number.isFinite(this.to)) this.to = Number.isFinite(this.x) ? this.x : 0; this.x = this.to; this.v = 0; }
}
