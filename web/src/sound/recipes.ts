// Original Brass Night family. The page and native notch render the same bank and envelope.
import bank from '../../../shared/sounds.json';
import type { SoundCue } from '../../../shared/protocol/protocol.d.ts';
export const SAMPLE_RATE = bank.sampleRate;
export type SoundName = SoundCue;
export type Category = keyof typeof bank.categoryGapMs;
export const categoryOf = (name: SoundName): Category => bank.sounds[name].category as Category;

function render(name: SoundName): Float32Array {
  const recipe = bank.sounds[name];
  const out = new Float32Array(Math.ceil(recipe.seconds * SAMPLE_RATE));
  for (let i = 0; i < out.length; i++) {
    const time = i / SAMPLE_RATE;
    let sample = 0;
    for (const [hz, at, level] of recipe.notes) {
      const t = time - at;
      if (t < 0) continue;
      for (const [ratio, amplitude, decay] of bank.partials) {
        sample += level * amplitude * Math.exp(-t / decay) * Math.sin(2 * Math.PI * hz * ratio * t)
          * Math.min(1, t / bank.attackSeconds);
      }
    }
    out[i] = sample * recipe.gain * Math.min(1, (out.length - 1 - i) / (SAMPLE_RATE * bank.releaseSeconds));
  }
  return out;
}
export const RECIPES: Record<SoundName, () => Float32Array> = {
  request: () => render('request'), success: () => render('success'),
  failure: () => render('failure'), interface: () => render('interface'),
  open: () => render('open'), close: () => render('close'),
};
/** Every cue of the bank, in its order. */
export const SOUND_NAMES = Object.keys(RECIPES) as SoundName[];
