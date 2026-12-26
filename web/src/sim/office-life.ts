// Office life (#82): a few small true things the floor tells about the work, beside the truth rule (truth.ts). Pure: tested by
// office-life.test.ts. Each one reads only what the model says (a wait's start, a tool's start, the session's state and since when)
// and what the page itself saw; none says more than that.
import { IDLE_BREAK_MIN_MS, type Intent } from './truth.ts';

/** P11: an agent that has waited this long for the person gets the cat's visit. */
export const CAT_VISIT_MS = 3 * 60_000;
/** P2: a tool running this long: its agent leans back and watches it. */
export const LONG_TOOL_MS = 20_000;
/** P5: work without a break before the first empty mug on the desk, then one more each hour, three at most. */
export const WEAR_FIRST_MUG_MS = 2 * 3_600_000;
const WEAR_MUG_STEP_MS = 3_600_000;
const WEAR_MUGS_MAX = 3;

/** P11: whom the cat sits by, among the agents waiting for the person: the one that has waited longest, once it has waited
 *  `CAT_VISIT_MS` (ties: the first id, so the choice never flickers). Null: nobody has waited that long. */
export function catVisitOf(waits: Iterable<{ id: string; since: number }>, now: number): string | null {
  let best: { id: string; since: number } | null = null;
  for (const w of waits) {
    if (now - w.since < CAT_VISIT_MS) continue;
    if (best === null || w.since < best.since || (w.since === best.since && w.id < best.id)) best = w;
  }
  return best?.id ?? null;
}

/** P2: the agent leans back while a tool has been running `LONG_TOOL_MS` or more. The start is the tool's own (`ToolActivity.startedAt`,
 *  from the engine), not when the page first saw it: an agent shown after a reload leans back at once over a build already running. */
export const leansBack = (i: Intent, now: number): boolean => i.kind === 'tool' && now - i.since >= LONG_TOOL_MS;

/** P5: the work an agent did without a break, as the page could measure it. `at`: the last look (wall ms), `null` before the first. */
export interface Wear { ms: number; at: number | null }

const working = (i: Intent): boolean => i.kind === 'type' || i.kind === 'tool';

/** P5: brings a wear up to date at a look (`now`, wall ms). Only what is known counts:
 *  - at the first look, the current state's own time if it is work (`stateSince`, from the engine): it has worked at least since then;
 *  - then the time between two looks while the state is work and has not changed between them (`stateSince` not after the last look);
 *    when it changed meanwhile, only the time since the change;
 *  - a break (the agent goes to the break room, or leaves) clears it, and so does a gap with no look (the window hidden, the city
 *    shown) long enough for a break to have come and gone unseen, when the state changed meanwhile.
 *  A wait, an error, a turn just ended neither count nor clear. Mutates `w` (called at every frame for every agent: no allocation). */
export function wearStep(w: Wear, i: Intent, stateSince: number, now: number): void {
  if (i.kind === 'pause' || i.kind === 'leave') { w.ms = 0; w.at = now; return; }
  if (w.at === null) { w.ms = working(i) ? Math.max(0, now - stateSince) : 0; w.at = now; return; }
  const changed = stateSince > w.at;
  if (changed && now - w.at >= IDLE_BREAK_MIN_MS) w.ms = 0;
  if (working(i)) w.ms += Math.max(0, now - (changed ? stateSince : w.at));
  w.at = now;
}

/** P5: the empty mugs on the desk for that much work without a break: none before two hours, then one an hour, three at most. */
export const mugsFor = (ms: number): number => (ms < WEAR_FIRST_MUG_MS ? 0 : Math.min(WEAR_MUGS_MAX, 1 + Math.floor((ms - WEAR_FIRST_MUG_MS) / WEAR_MUG_STEP_MS)));
