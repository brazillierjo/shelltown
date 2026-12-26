// Choosing an agent with the keyboard: the floor's agents in reading order (Tab), the nearest one in a direction (the arrows), the one
// nearest the view's centre to start from. Apart from world.ts because it is plain geometry over the characters, tested on its own.
import type { PxAgent } from './agent.ts';

type Placed = Pick<PxAgent, 'ux' | 'uy'>;

/** The floor's agents in reading order: room by room (top to bottom, left to right), then by seat. Assistants and the cat are not part of it. */
export function readingOrder(agents: Iterable<PxAgent>, rooms: ReadonlyMap<string, { x: number; z: number }> | undefined): string[] {
  const at = (a: PxAgent): number[] => { const r = a.roomId === null ? undefined : rooms?.get(a.roomId); return [r?.z ?? 0, r?.x ?? 0, a.uy, a.ux]; };
  return [...agents].filter((a) => a.kind === 'session' && !a.gone).sort((a, b) => { const x = at(a), y = at(b); for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i] - y[i]; return a.id.localeCompare(b.id); }).map((a) => a.id);
}

/** The agent nearest a point of the floor (units): with no agent chosen yet, the arrows start from the one at the centre of the
 *  screen. `list` is not empty; the first one wins a tie. */
export function closestTo<T extends Placed>(list: readonly T[], cx: number, cz: number): T {
  return list.reduce((best, a) => (Math.hypot(a.ux - cx, a.uy - cz) < Math.hypot(best.ux - cx, best.uy - cz) ? a : best));
}

/** The nearest agent in a direction from `from`: ahead of it, a sideways offset costing twice a step ahead; null when none is ahead. */
export function nextToward<T extends Placed>(list: readonly T[], from: T, dir: 'left' | 'right' | 'up' | 'down'): T | null {
  const sx = dir === 'left' ? -1 : dir === 'right' ? 1 : 0, sy = dir === 'up' ? -1 : dir === 'down' ? 1 : 0;
  let best: T | null = null, bestCost = Infinity;
  for (const a of list) {
    if (a === from) continue;
    const along = (a.ux - from.ux) * sx + (a.uy - from.uy) * sy, across = Math.abs((a.ux - from.ux) * sy + (a.uy - from.uy) * sx);
    if (along <= 0.05) continue;
    const cost = along + 2 * across;
    if (cost < bestCost) { best = a; bestCost = cost; }
  }
  return best;
}
