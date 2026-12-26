// Geometry of the conversation panel, docked on the right of the window beside the stage: pure, tested.

/** The panel is never narrower than this: about fifty columns of the CLI. */
export const DOCK_MIN = 420;
/** What the stage keeps beside the panel, so that the office stays in view. */
export const STAGE_MIN = 360;
/** A width chosen by dragging moves by this much per arrow key (four times as much with Shift). */
export const DOCK_STEP = 24;

const clamp = (v: number, a: number, b: number): number => Math.min(b, Math.max(a, v));

/** What the panel takes by default: 45 % of the room it shares with the stage, at most 760 px; never under this while the stage keeps
 *  its share, so the CLI keeps about sixty-five columns when the tools' dock takes room too. */
const DOCK_DEFAULT_MIN = 520;

/** The width the panel takes in a room `W` wide (the window less the sidebar and the tools' dock), from the width the person chose
 *  (null: never chose). `cover`: the room is too narrow to share, the panel covers it and the stage keeps its width underneath. */
export function dockFor(chosen: number | null, W: number): { width: number; cover: boolean } {
  const max = W - STAGE_MIN;
  if (max < DOCK_MIN) return { width: W, cover: true };
  const want = chosen ?? Math.min(760, Math.max(W * 0.45, DOCK_DEFAULT_MIN));
  return { width: Math.round(clamp(want, DOCK_MIN, max)), cover: false };
}
