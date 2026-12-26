// Pointing at what can be clicked, without clicking: Option held, and the help's "Show". Apart from index.ts because the two share
// one state (a reveal the person holds outlives the end of a "Show") and their own keys.
import { isTextField } from '../core/dom.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import type { ShowTarget } from './help-model.ts';

/** `dashboard`: the corner button "Show" rings for the dashboard. */
export function mountPointing(d: { root: HTMLElement; world: World; dashboard: HTMLElement }): { pointAt(to: ShowTarget): void } {
  const { root, world } = d;
  // Option held, outside a text field and the terminal: everything that can be clicked in the office shows at once (the agents'
  // markers, the cabinets with their names, the rooms' names).
  const reveal = (on: boolean): void => { if (world.reveal === on) return; world.reveal = on; root.classList.toggle('reveal', on); };
  // Option alone: a shortcut that holds it (⌥⌘…) turns the reveal off at its next key. `optionHeld`: the end of the help's "Show"
  // leaves a reveal the person holds.
  let optionHeld = false;
  window.addEventListener('keydown', (e) => { optionHeld = e.key === 'Alt'; if (e.key !== 'Alt') { reveal(false); return; } if (!e.repeat && !isTextField(document.activeElement)) reveal(true); });
  window.addEventListener('keyup', (e) => { if (e.key === 'Alt') { optionHeld = false; reveal(false); } });
  window.addEventListener('blur', () => { optionHeld = false; reveal(false); });
  // "Show" in the help: a corner button rings for a moment, or the office shows what can be clicked (the rooms' names, the memory
  // cabinets). Pointing only: nothing opens, nothing runs. One pointing at a time: a new one ends the previous one first.
  let unpoint: (() => void) | null = null;
  let pointTimer = 0;
  function pointAt(to: ShowTarget): void {
    window.clearTimeout(pointTimer);
    unpoint?.();
    unpoint = null;
    if (to === 'reveal') {
      reveal(true);
      unpoint = () => { if (!optionHeld) reveal(false); };
    } else {
      const el = d.dashboard;
      void el.offsetWidth; // the ring starts again when the same button is pointed at twice
      el.classList.add('pointed');
      unpoint = () => el.classList.remove('pointed');
    }
    pointTimer = window.setTimeout(() => { unpoint?.(); unpoint = null; }, 2600);
  }
  return { pointAt };
}
