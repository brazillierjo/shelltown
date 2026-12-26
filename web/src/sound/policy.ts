// Suppressed events are discarded, never queued for a later burst.
import bank from '../../../shared/sounds.json';
import { categoryOf, type Category, type SoundName } from './recipes.ts';

export class SoundPolicy {
  private lastAny = -Infinity;
  private last = new Map<Category, number>();
  allow(name: SoundName, now: number, foreground: boolean, looking: boolean, preview = false): boolean {
    const category = categoryOf(name);
    if (preview) return true;
    if (looking || (!foreground && category !== 'needsYou')) return false;
    // A request is never dropped by the global gap (another cue must not hide a wait), only by its own category gap. Interface
    // feedback answers the person's own gesture: it neither waits for another cue nor holds one back, only its own gap applies.
    const own = category === 'interface';
    const globalGap = category === 'needsYou' || own ? 0 : bank.globalGapMs;
    if (now - this.lastAny < globalGap || now - (this.last.get(category) ?? -Infinity) < bank.categoryGapMs[category]) return false;
    if (!own) this.lastAny = now;
    this.last.set(category, now);
    return true;
  }
}
