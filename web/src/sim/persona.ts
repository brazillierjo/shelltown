// Look, role and desk of an agent (issue #2). Pure: no DOM, tested in persona.test.ts.
// The choice lives in the engine (`Session.persona`); here it is translated into a look array for drawing the pixel world.
import type { AgentLook, DeskItem, Session } from '../../../shared/protocol/protocol.d.ts';

export const STYLES: readonly AgentLook['style'][] = ['short', 'bun', 'curly', 'long', 'bob', 'cap', 'bald'];
export const ACCESSORIES: readonly AgentLook['accessory'][] = ['none', 'glasses', 'phones'];
export const DESK_ITEMS: readonly DeskItem[] = ['plant', 'photo', 'mug', 'lamp', 'books', 'cactus'];
export const DESK_MAX = 3;
export const ROLE_MAX = 24;

/** A number drawn from the seed for the key `k`: the same seed always gives the same draws. */
const drawn = (seed: number, k: number): number => Math.imul((seed | 0) ^ Math.imul(k, 0x9e3779b1), 0x85ebca6b) >>> 7;

/** Look drawn from the seed: same session, same character. Format of the mockup's looks: skin, hair, cut, top, bottom, accessory, tie. */
export function lookOf(seed: number): unknown[] {
  const h = (k: number): number => drawn(seed, k);
  const acc = h(6) % 7 === 0 ? 'glasses' : h(6) % 7 === 1 ? 'phones' : 0;
  return [h(1) % 5, h(2) % 6, STYLES[h(3) % STYLES.length], h(4) % 7, h(5) % 3, acc, h(7) % 4 === 0 ? 1 + (h(8) % 6) : 0];
}

export function lookToArray(l: AgentLook): unknown[] {
  return [l.skin, l.hair, l.style, l.shirt, l.pants, l.accessory === 'none' ? 0 : l.accessory, l.tie];
}

export function lookFromArray(a: readonly unknown[]): AgentLook {
  const n = (v: unknown, max: number): number => (typeof v === 'number' && Number.isInteger(v) ? Math.max(0, Math.min(max, v)) : 0);
  const style = STYLES.find((s) => s === a[2]) ?? 'short';
  const accessory = a[5] === 'glasses' || a[5] === 'phones' ? a[5] : 'none';
  return { skin: n(a[0], 4), hair: n(a[1], 5), style, shirt: n(a[3], 6), pants: n(a[4], 2), accessory, tie: n(a[6], 6) };
}

/** A session's look: the chosen one, otherwise the seed's. */
export function lookFor(s: Pick<Session, 'appearanceSeed' | 'persona'>): unknown[] {
  const l = s.persona?.look;
  return l !== null && l !== undefined ? lookToArray(l) : lookOf(s.appearanceSeed);
}

/** Desk objects drawn from the seed (issue #79): one to three, all different, the same for the same agent from one launch to the next.
 *  The order is where they stand on the desk: left, right, then a third beside the screen (`desk` in nyc.ts). */
export function deskDraw(seed: number): DeskItem[] {
  const pool = [...DESK_ITEMS], out: DeskItem[] = [];
  for (let i = 0, n = 1 + (drawn(seed, 9) % DESK_MAX); i < n; i++) out.push(...pool.splice(drawn(seed, 10 + i) % pool.length, 1));
  return out;
}

/** A session's desk: the chosen objects (an empty list is a bare desk, kept bare), otherwise the seed's. */
export const deskOf = (s: Pick<Session, 'appearanceSeed' | 'persona'>): readonly DeskItem[] => s.persona?.desk ?? deskDraw(s.appearanceSeed);
export const roleOf = (s: Pick<Session, 'persona'>): string | null => s.persona?.role ?? null;

/** Suggested roles, one click. The field stays free (24 characters). */
export const ROLE_PRESETS = ['architect', 'debugger', 'reviewer', 'tester', 'writer', 'scout'] as const;

/** Adds or removes a desk object, three at most: a fourth is not added. */
export function toggleDesk(current: readonly DeskItem[], item: DeskItem): DeskItem[] {
  if (current.includes(item)) return current.filter((x) => x !== item);
  return current.length >= DESK_MAX ? [...current] : [...current, item];
}
