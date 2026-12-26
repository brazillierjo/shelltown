// The terminals' wall, its pure logic (wall.ts draws it): which conversations it shows, in which order, how many per page and in what
// grid.
import type { Session } from '../core/client.ts';
import { hasTerminal } from './placard-model.ts';

/** How many terminals a page of the wall may show: the bar offers each count. */
export const WALL_PER_PAGE = [1, 2, 3, 4, 5, 6, 7, 8] as const;

/** A conversation whose CLI runs in a terminal of the engine, working or at rest: the wall shows it, the top bar counts it. */
export const liveTerminal = (s: Session): boolean => !s.archived && hasTerminal(s);

/** The conversations the wall shows (`liveTerminal`). Those it already shows keep their place, a new one goes at the end: a pane
 *  never jumps while the person reads it. */
export function wallOrder(previous: readonly string[], sessions: Iterable<Session>): string[] {
  const live: string[] = [];
  for (const s of sessions) if (liveTerminal(s)) live.push(s.id);
  const kept = previous.filter((id) => live.includes(id));
  for (const id of live) if (!kept.includes(id)) kept.push(id);
  return kept;
}

/** The grid of a page of `k` terminals: side by side up to three, then on two rows (each column split, one above the other). */
export function wallGrid(k: number): { cols: number; rows: number } {
  const n = Math.max(1, Math.min(WALL_PER_PAGE.length, Math.round(Number.isFinite(k) ? k : 1)));
  return n <= 3 ? { cols: n, rows: 1 } : { cols: Math.ceil(n / 2), rows: 2 };
}

/** The pages of `total` terminals at `perPage` a page: how many, the one shown once `page` is kept within them, the slice of the
 *  order it shows, and its grid (a single page fits what there is; with several, every page keeps the grid of a full one, so the
 *  panes keep their size from one page to the next). */
export function wallPage(total: number, perPage: number, page: number): { pages: number; page: number; from: number; to: number; grid: { cols: number; rows: number } } {
  const k = Math.max(1, Math.min(WALL_PER_PAGE.length, Math.round(perPage)));
  const pages = Math.max(1, Math.ceil(total / k));
  const at = Math.min(pages - 1, Math.max(0, Math.round(Number.isFinite(page) ? page : 0)));
  const from = at * k;
  return { pages, page: at, from, to: Math.min(total, from + k), grid: wallGrid(pages === 1 ? Math.max(1, Math.min(total, k)) : k) };
}
