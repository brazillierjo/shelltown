// The interface's tooltips (tooltip.ts draws them), their pure logic: what a control's tip says, when it shows and where it goes.

/** A box on screen, in CSS px from the window's top left. */
export interface Box { left: number; top: number; width: number; height: number }

/** The first tip waits this long under a still pointer, as a desktop app's; the next ones show at once while the pointer moves from
 *  control to control within `WARM_MS` of the last one hiding. */
export const TIP_DELAY_MS = 450;
export const WARM_MS = 700;

/** How long to wait before showing a tip, `now` and `lastHidden` in ms (null: no tip shown yet). */
export const tipDelay = (now: number, lastHidden: number | null): number => (lastHidden !== null && now - lastHidden <= WARM_MS ? 0 : TIP_DELAY_MS);

/** What a control's tip says, from its own words: its tip (`title`, moved aside while it shows), else the accessible name of a control
 *  that shows no text of its own (an icon button). A control whose visible text already says it all has no tip. `keys`: its shortcut
 *  as the person reads it (⌘T), added after the text unless the text already names it. Null: no tip. */
export function tipText(o: { tip: string | null; label: string | null; visibleText: string; keys: string | null }): string | null {
  const own = (o.tip ?? '').trim();
  const label = (o.label ?? '').trim();
  const text = own !== '' ? own : o.visibleText.trim() === '' ? label : '';
  if (text === '') return null;
  // A tip that only repeats the words on the control helps no one.
  if (own !== '' && own === o.visibleText.trim()) return null;
  const keys = o.keys ?? '';
  return keys !== '' && !text.includes(keys) ? `${text} (${keys})` : text;
}

/** Where a tip `w`×`h` goes for a control: centred under it, `gap` px away; above it when it would leave the window's bottom; always
 *  inside the window with `margin` px around. */
export function placeTip(target: Box, w: number, h: number, vw: number, vh: number, gap = 6, margin = 6): { x: number; y: number; below: boolean } {
  const below = target.top + target.height + gap + h + margin <= vh || target.top - gap - h < margin;
  const y = below ? target.top + target.height + gap : target.top - gap - h;
  const x = Math.round(Math.max(margin, Math.min(vw - w - margin, target.left + target.width / 2 - w / 2)));
  return { x, y: Math.round(Math.max(margin, Math.min(vh - h - margin, y))), below };
}
