// No ambience, timers or persistent browser storage. Settings belong to the engine.
import { RECIPES, SAMPLE_RATE, categoryOf, type Category, type SoundName } from './recipes.ts';
import { SoundPolicy } from './policy.ts';

export class SoundEngine {
  enabled = false;
  volume = 0.4;
  categories: Record<Category, boolean> = { needsYou: true, finished: true, interface: true };
  private ctx: AudioContext | null = null;
  private master: GainNode | null = null;
  private buffers = new Map<SoundName, AudioBuffer>();
  private policy = new SoundPolicy();
  private active = new Set<AudioBufferSourceNode>();

  constructor(private nativePlay?: (name: SoundName, looking: boolean, preview: boolean) => void) {
    // Unlock after a direct gesture; restoration itself never makes a sound.
    window.addEventListener('pointerdown', () => { if (this.enabled && this.nativePlay === undefined) void this.ensure(); });
    window.addEventListener('keydown', () => { if (this.enabled && this.nativePlay === undefined) void this.ensure(); });
  }

  private async ensure(): Promise<void> {
    try {
      if (this.ctx === null) {
        this.ctx = new AudioContext({ latencyHint: 'interactive' });
        this.master = this.ctx.createGain();
        this.master.gain.value = this.volume;
        this.master.connect(this.ctx.destination);
      }
      if (this.ctx.state === 'suspended') await this.ctx.resume();
    } catch { /* Audio unavailable: the visual feedback remains. */ }
  }

  play(name: SoundName, looking = false, preview = false): void {
    if (!this.enabled || this.volume === 0 || (!preview && !this.categories[categoryOf(name)])) return;
    if (this.nativePlay === undefined && (this.ctx?.state !== 'running' || this.master === null)) return;
    const foreground = document.visibilityState === 'visible' && document.hasFocus();
    if (!this.policy.allow(name, performance.now(), foreground, looking, preview)) return;
    // Coalesce before IPC too: a burst must not spend the engine's request budget.
    // The helper rechecks its own policy, shared with independently arriving notch requests.
    if (this.nativePlay !== undefined) { this.nativePlay(name, looking, preview); return; }
    if (this.ctx === null || this.master === null) return;
    let buffer = this.buffers.get(name);
    if (buffer === undefined) {
      const data = RECIPES[name]();
      buffer = this.ctx.createBuffer(1, data.length, SAMPLE_RATE);
      buffer.copyToChannel(data as Float32Array<ArrayBuffer>, 0);
      this.buffers.set(name, buffer);
    }
    const source = this.ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(this.master);
    this.active.add(source);
    source.onended = () => { source.disconnect(); this.active.delete(source); };
    source.start();
  }

  async preview(name: SoundName): Promise<void> {
    if (!this.enabled || this.volume === 0) return;
    if (this.nativePlay !== undefined) { this.play(name, false, true); return; }
    await this.ensure();
    this.stop();
    this.play(name, false, true);
  }
  private stop(): void {
    for (const source of this.active) { source.stop(); source.disconnect(); }
    this.active.clear();
  }
  setVolume(value: number): void {
    this.volume = Math.max(0, Math.min(1, value));
    if (this.master !== null) this.master.gain.value = this.enabled ? this.volume : 0;
  }
  restore(on: boolean, volume: number, values: Record<string, unknown> = {}): void {
    this.enabled = on;
    this.setVolume(volume);
    for (const category of Object.keys(this.categories) as Category[]) {
      const value = values[`sound.${category}`];
      if (typeof value === 'boolean') this.categories[category] = value;
    }
  }
  async toggle(): Promise<boolean> { return this.set(!this.enabled); }
  async set(on: boolean): Promise<boolean> {
    this.enabled = on;
    this.setVolume(this.volume);
    if (on && this.nativePlay === undefined) await this.ensure();
    else {
      this.stop();
      if (this.ctx?.state === 'running') { try { await this.ctx.suspend(); } catch { /* Already stopped. */ } }
    }
    return this.enabled;
  }
}
