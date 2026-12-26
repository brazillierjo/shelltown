// A character of the floor (an agent, one of its assistants, the avatar, the cat) and the office its rules read. Apart from world.ts
// because the walking, the desks, the life of the characters and their painting all share these shapes.
import type { WorldModel } from '../core/client.ts';
import { parseAssistantId } from '../core/team.ts';
import type { Intent } from '../sim/truth.ts';
import type { Wear } from '../sim/office-life.ts';
import type { PixelPlan, Seat, Spot } from './plan.ts';

/** A point of the floor, in units. */
export interface Pt { x: number; z: number }

export interface PxAgent {
  id: string; kind: 'session' | 'sub' | 'player' | 'cat';
  look: unknown[]; ph: number;
  /** Desk objects, chosen or drawn from the seed (undefined: the room's decor, for a subagent), and the choice they come from (compared by identity). */
  deco?: readonly string[]; pref?: unknown;
  ux: number; uy: number;
  face: 'N' | 'S' | 'E' | 'W'; pose: 'sit' | 'stand' | 'sofa'; cur: string; moving: boolean;
  path: Pt[]; goal: 'seat' | 'spot' | 'exit' | 'free' | 'visit' | null; final: Pt | null;
  seat: Seat | null; spot: Spot | null; roomId: string | null;
  /** Desk held: the room and the index of the seat in it (-1: none). Claimed again in each new plan (an office by its owner). */
  deskRoom: string | null; deskIdx: number;
  intent: Intent; alpha: number; fade?: number; holdUntil: number; gone: boolean;
  /** On its way to its desk with work (#153): it runs, at this speed (units a second) set for the trip. Undefined: it walks. */
  run?: number;
  /** Come up by the elevator and not at its place yet (a new conversation, an archive undone, a conversation resumed or taken over):
   *  it runs to its desk as if it had work (#153). Ends once it sits there, or takes a spot in the break room instead. */
  arriving?: boolean;
  /** The last walk asked for that found no way (its destination cell), and until when (ms) the same one is not tried again. */
  noWay?: { cell: number; until: number };
  /** A session's work without a break, as the page measured it (#82, P5): its empty mugs. */
  wear?: Wear;
  /** On break, a walk to the kitchen counter and back to its spot (#137): `leg` 'go' to the counter, 'wait' there until `until`
   *  (ms), 'back' to the spot. `calm`: a refill, walked at the animation tick, which keeps the office calm (#88); otherwise the
   *  queue on arrival, at walking speed. `tick`: the last tick it stepped at. `at`: the counter's standing place it heads to. */
  errand?: { leg: 'go' | 'wait' | 'back'; until: number; calm: boolean; tick: number; at?: string };
  /** When its next refill may start (ms, the frame's monotonic time). */
  nextErrand?: number;
}

/** A pat on the cat (#82, P12): since and until when (ms), woken from a nap (a puff, not a heart), and whether it sat by an agent. */
export interface CatPet { at: number; until: number; grumpy: boolean; visiting: boolean }

/** What the characters' rules read: the floor's plan (null until it is laid out), its characters by id (the agents and their
 *  assistants; neither the avatar nor the cat) and the engine's model. */
export interface Office { plan: PixelPlan | null; agents: Map<string, PxAgent>; model: WorldModel }

export const PLAYER_LOOK: unknown[] = [4, 5, 'cap', 5, 0, 0, 2];

/** The agent an id works for: its own for an agent, its agent's for one of its assistants. */
export const leadOf = (id: string): string => parseAssistantId(id)?.sessionId ?? id;

/** A character standing at `p`, facing the camera, at rest. */
export function makeAgent(id: string, kind: PxAgent['kind'], look: unknown[], seed: number, p: Pt): PxAgent {
  return { id, kind, look, ph: (seed >>> 3) % 23, ux: p.x, uy: p.z, face: 'S', pose: 'stand', cur: 'idle', moving: false, path: [], goal: null, final: null, seat: null, spot: null, roomId: null, deskRoom: null, deskIdx: -1, intent: { kind: 'unknown' }, alpha: 1, holdUntil: 0, gone: false };
}

/** The office cat, asleep beside the elevator `e`. */
export function makeCat(e: Pt): PxAgent {
  return { id: '__cat', kind: 'cat', look: [], ph: 5, ux: e.x + 2.5, uy: e.z + 1.5, face: 'E', pose: 'stand', cur: 'sleep', moving: false, path: [], goal: null, final: null, seat: null, spot: null, roomId: null, deskRoom: null, deskIdx: -1, intent: { kind: 'unknown' }, alpha: 1, holdUntil: 0, gone: false };
}
