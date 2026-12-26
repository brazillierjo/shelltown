// The characters' life on the floor: the assistants who come in by the elevator, everyone finding their place again in a new plan,
// what each agent does this frame from what its session says (sim/truth.ts), the avatar walking by the keys. Apart from world.ts
// because it only reads the office (agent.ts) and moves its characters.
import type { Session } from '../core/client.ts';
import { assistantId, teamOf } from '../core/team.ts';
import { deskOf, lookFor, lookOf } from '../sim/persona.ts';
import { leansBack, mugsFor, wearStep } from '../sim/office-life.ts';
import { intentOf, type Intent } from '../sim/truth.ts';
import { makeAgent, type Office, type PxAgent } from './agent.ts';
import { assistantDone, breakQueue, claimSeat, deskSubs, leave, placeAtSeat, releaseDesk, takeSpot } from './desks.ts';
import type { PixelPlan, Spot } from './plan.ts';
import { cellOf, freeCell, go, step, unstick, wayLeft, type Walkable } from './walking.ts';

/** The calm pace of a walk (units a second): an idle agent, a walk to the break room or out of the office. */
const WALK_SPEED = 2;
/** An agent with work runs to its desk (#153): the way takes about `RUN_TRIP_S` seconds, at `RUN_MIN` to `RUN_MAX` units a second,
 *  so that a new conversation's agent sits within a couple of seconds on a typical floor (its way from the elevator is 15 to 70
 *  units), and a desk close by is no jump. */
const RUN_TRIP_S = 2, RUN_MIN = 5, RUN_MAX = 32;
/** An agent has work to run to its desk for: a turn, a tool running, a question waiting for the person; an assistant always has its
 *  own. One coming up by the elevator runs there too (`arriving`): its CLI is starting, or waits for the first task the person is
 *  typing. */
function hasWork(i: Intent): boolean {
  return i.kind === 'type' || i.kind === 'tool' || i.kind === 'wait';
}

/** Running subagents take an open desk nearest their manager's cabin door, in the same room, including during the manager's break.
 *  They arrive by the elevator, except on load where, like their managers, they are already at their desks; they leave by the
 *  elevator when done. `counts`: how many assistants each agent has at work, filled again. */
export function arriveAssistants(o: Office & { plan: PixelPlan }, counts: Map<string, number>, showAssistants: boolean, initial: boolean): void {
  let arriving = 0;
  for (const x of o.agents.values()) if (x.holdUntil > performance.now()) arriving++;
  counts.clear();
  for (const a of [...o.agents.values()]) {
    if (a.kind !== 'session' || a.gone) continue;
    const s = o.model.sessions.get(a.id);
    if (s === undefined) continue;
    // All of them, wherever the agent is: the same number as the project card's.
    const team = teamOf(s.subagents);
    if (team.running.length > 0) counts.set(a.id, team.running.length);
    for (const sub of deskSubs(team, showAssistants)) {
      const id = assistantId(s.id, sub.id);
      if (o.agents.has(id)) continue;
      const c = makeAgent(id, 'sub', lookOf(sub.appearanceSeed), sub.appearanceSeed, o.plan.elevator);
      o.agents.set(id, c);
      c.roomId = s.roomId; c.seat = claimSeat(o, c);
      if (initial && c.seat !== null) placeAtSeat(c);
      else c.holdUntil = performance.now() + 200 * arriving++;
    }
  }
}

/** Characters find their seat or their spot again in the new plan (the rooms moved or changed size as a whole). */
export function reseat(o: Office & { plan: PixelPlan }): void {
  const plan = o.plan;
  const spotsById = new Map(plan.spots.map((p) => [p.id, p]));
  const seated = new Set<string>();
  for (const a of o.agents.values()) {
    if (a.seat !== null && a.goal === null && a.pose === 'sit') seated.add(a.id);
    releaseDesk(a); a.noWay = undefined; a.errand = undefined;
  }
  // The agents first, their assistants after: an assistant seeks the desk nearest its agent's, which must be known by then.
  for (const a of [...o.agents.values()].sort((p, q) => Number(p.kind === 'sub') - Number(q.kind === 'sub'))) {
    if (a.kind === 'player') continue;
    const sp = a.spot === null ? undefined : spotsById.get(a.spot.id);
    a.spot = null;
    if (a.kind === 'sub' && !a.gone && assistantDone(o, a)) { leave(o.plan, a); continue; }
    if (a.gone) { unstick(plan, a); go(plan, a, plan.elevator, 'exit', null); continue; }
    if (sp !== undefined && sp.taken === null) { sp.taken = a.id; a.spot = sp; a.ux = sp.x; a.uy = sp.z; a.pose = sp.pose; a.face = sp.face; a.cur = sp.act; a.path = []; a.goal = null; a.moving = false; continue; }
    // Cabin ownership is independent of a seat reservation; assistants are repacked nearest their manager's door.
    a.seat = claimSeat(o, a);
    if (seated.has(a.id) && a.seat !== null) placeAtSeat(a);
    else { a.path = []; a.goal = null; if (a.pose === 'sit') a.pose = 'stand'; unstick(plan, a); }
  }
}

/** On break (#137): how long a refill waits at the counter, and an arrival queues there before it sits (ms). */
const ERRAND_WAIT_MS = 4000, QUEUE_WAIT_MS = 2500;
/** At most this many refills walk at once: the room stays calm. */
const ERRANDS_AT_ONCE = 2;
/** A refill's walking speed (units a second), stepped at the animation tick (8 a second). */
const ERRAND_SPEED = 1;
/** Time between two refills of one agent (ms): 45 to 90 s, spread by its phase. */
function errandGap(a: PxAgent): number { return 45000 + ((a.ph * 0.618 + a.id.length * 0.137) % 1) * 45000; }

/** Where an agent of the break room `sp` belongs to stands at the counter: the standing place with the fewest people heading
 *  there or waiting at it (`held`, by spot id, counted in), its own by its phase on a tie, in a short line behind them. */
function counterPoint(plan: PixelPlan, a: PxAgent, sp: Spot, held: Map<string, number>): { x: number; z: number; at?: string } {
  const room = sp.id.slice(0, sp.id.lastIndexOf(`:${sp.kind}:`));
  const counter = plan.spots.filter((p) => p.kind === 'coffee' && p.id.startsWith(`${room}:`));
  if (counter.length === 0) return { x: sp.x, z: sp.z };
  let best = counter[0], ahead = Infinity;
  for (let i = 0; i < counter.length; i++) {
    const p = counter[(a.ph + i) % counter.length];
    const n = (held.get(p.id) ?? 0) + (p.taken === null || p.taken === a.id ? 0 : 1);
    if (n < ahead) { best = p; ahead = n; }
  }
  held.set(best.id, (held.get(best.id) ?? 0) + 1);
  return { x: best.x, z: best.z + 0.5 * Math.min(ahead, 2), at: best.id };
}

/** A walk to the counter: from its seat, by the seat's approach (never through the table); from a desk, the usual way. Without a
 *  way there, the agent keeps the walk it had. */
function errandTo(plan: PixelPlan, a: PxAgent, sp: Spot, fromSeat: boolean, calm: boolean, life: BreakLife): void {
  const to = counterPoint(plan, a, sp, life.counter), ap = fromSeat ? sp.approach : undefined;
  const { ux, uy, path, goal, final, moving } = a;
  if (ap !== undefined) { a.ux = ap.x; a.uy = ap.z; }
  const ok = go(plan, a, to, 'free', null);
  a.ux = ux; a.uy = uy;
  if (!ok) { Object.assign(a, { path, goal, final, moving }); return; }
  if (ap !== undefined) { a.path.unshift(ap); a.moving = true; }
  a.errand = { leg: 'go', until: 0, calm, tick: life.tick, at: to.at };
}

/** What the agent does in the break room this frame, at its spot `sp` (#137): it sits and drinks, reads or talks with the one facing
 *  it; now and then it gets up to refill its mug at the counter, and comes back. With reduced motion, nobody gets up and nobody
 *  talks. */
function breakLife(plan: PixelPlan, a: PxAgent, sp: Spot, life: BreakLife): void {
  const e = a.errand;
  if (e !== undefined) {
    if (e.leg === 'go' && !a.moving) {
      e.leg = 'wait'; e.until = life.reduce ? life.perfNow : life.perfNow + (e.calm ? ERRAND_WAIT_MS : QUEUE_WAIT_MS);
      a.goal = null; a.face = 'N';
    }
    if (e.leg === 'wait' && life.perfNow >= e.until) {
      e.leg = 'back';
      if (!go(plan, a, sp.approach ?? { x: sp.x, z: sp.z }, 'spot', { x: sp.x, z: sp.z })) { sp.taken = null; a.spot = null; a.errand = undefined; a.cur = 'idle'; return; }
    }
  }
  if (a.goal === 'spot' && !a.moving) { a.goal = null; a.pose = sp.pose; a.face = sp.face; a.errand = undefined; }
  if (a.moving || a.errand !== undefined) { a.cur = a.errand?.leg === 'wait' ? 'mug' : 'idle'; return; }
  const mate = sp.mate === undefined || life.reduce ? false : life.seated.has(sp.mate);
  // Two at a table take turns: one talks a few seconds, then listens and drinks while the other talks.
  a.cur = mate && Math.floor(life.t / 4 + sp.x * 0.37) % 2 === (sp.face === 'S' ? 0 : 1) ? 'talk' : sp.act;
  if (life.reduce || sp.pose === 'stand' || sp.act !== 'mug') return;
  a.nextErrand ??= life.perfNow + errandGap(a);
  if (life.perfNow < a.nextErrand) return;
  a.nextErrand = life.perfNow + errandGap(a);
  if (life.errands >= ERRANDS_AT_ONCE) return;
  errandTo(plan, a, sp, true, true, life);
  if (a.errand !== undefined) { life.errands++; a.cur = 'idle'; }
}
/** The break room's frame: `seated`, the spots whose agent sits there now; `errands`, how many refills walk now; `counter`, how
 *  many walk to or wait at each standing place of the counter (by spot id). */
interface BreakLife { seated: Set<string>; errands: number; counter: Map<string, number>; reduce: boolean; t: number; tick: number; perfNow: number }

/** One frame of the agents and their assistants: each follows its session's intent (at its desk, on a break, its hand up for the
 *  person, walking out), and each desk shows who sits there. `now`: the wall clock; `t`: the animation's seconds; `perfNow`: the
 *  frame's monotonic time (an arrival waits its turn by it); `reduce`: reduced motion (the break room's life stops, and an agent
 *  with work is at its desk at once instead of running there). */
export function liveAgents(o: Office & { plan: PixelPlan }, dt: number, now: number, t: number, perfNow: number, reduce = false): void {
  const model = o.model;
  const tick = Math.floor(t * 8);
  const life: BreakLife = { seated: new Set(), errands: 0, counter: new Map(), reduce, t, tick, perfNow };
  for (const a of o.agents.values()) {
    if (a.errand?.calm === true) life.errands++;
    if (a.errand?.at !== undefined && a.errand.leg !== 'back') life.counter.set(a.errand.at, (life.counter.get(a.errand.at) ?? 0) + 1);
    if (a.spot !== null && a.goal === null && !a.moving && a.errand === undefined) life.seated.add(a.spot.id);
  }
  // An office keeps its owner's objects while the owner is away; any other desk shows the room's decor unless someone sits there.
  for (const st of o.plan.rooms.values()) for (const s of st.seats) { s.occ.cur = 'off'; s.occ.mugs = 0; s.occ.deco = s.owner === undefined ? undefined : o.agents.get(s.owner)?.deco; }
  for (const a of [...o.agents.values()]) {
    if (a.holdUntil > perfNow) continue;
    const s: Session | undefined = a.kind === 'session' ? model.sessions.get(a.id) : undefined;
    if (a.kind === 'sub' && !a.gone && assistantDone(o, a)) leave(o.plan, a);
    if (a.kind === 'session' && (s === undefined || s.archived) && !a.gone) leave(o.plan, a);
    const intent: Intent = a.gone ? { kind: 'leave' } : a.kind === 'sub' ? { kind: 'type' } : s !== undefined ? intentOf(s, now) : { kind: 'unknown' };
    a.intent = intent;
    if (s !== undefined) wearStep(a.wear ??= { ms: 0, at: null }, intent, s.stateSince, now);
    if (s !== undefined && a.pref !== s.persona) {
      a.look = lookFor(s); a.deco = deskOf(s); a.pref = s.persona;
    }
    // The occupant's objects replace the room's decor on its desk, even none (a bare desk); a subagent keeps the room's.
    if (a.seat !== null && a.deco !== undefined) a.seat.occ.deco = a.deco;
    if (a.gone) {
      if (a.path.length > 0) step(a, dt, 2.2);
      else { a.alpha -= dt * 2.5; if (a.alpha <= 0) { o.agents.delete(a.id); continue; } }
      a.cur = 'idle';
      continue;
    }
    const atSeat = a.seat !== null && a.goal === null && a.pose === 'sit';
    // With work and reduced motion, it does not run: it is simply at its desk (#153).
    const work = hasWork(intent) || a.arriving === true, cut = reduce && work;
    if (intent.kind === 'wait' || intent.kind === 'unknown') {
      // It shows the state at its desk, never in the lobby or the walkway: a new arrival (or one back from the break room) walks to
      // its desk first, then freezes there. Without a desk (the plan grows), it stops where it stands.
      if (a.seat === null) a.seat = claimSeat(o, a);
      let walking = false;
      if (a.seat !== null && !atSeat) {
        if (a.spot !== null) { a.spot.taken = null; a.spot = null; a.errand = undefined; }
        if (a.goal !== 'seat') go(o.plan, a, a.seat.approach, 'seat', { x: a.seat.x, z: a.seat.z });
        if (a.goal === 'seat' && (!a.moving || cut)) placeAtSeat(a);
        walking = a.moving;
      } else if (a.moving) { a.path = []; a.goal = null; a.moving = false; }
      if (!walking && intent.kind === 'wait') {
        if (a.pose === 'sofa') a.pose = 'stand';
        if (a.pose === 'stand') a.face = 'S';
      }
      a.cur = walking ? 'idle' : intent.kind;
    } else if (intent.kind === 'pause') {
      if (a.spot === null) {
        const sp = takeSpot(o.plan, a, false);
        // Coming in to sit: a short stop at the counter first, for a coffee.
        if (sp !== null) { if (!reduce && sp.pose !== 'stand') errandTo(o.plan, a, sp, false, false, life); }
        else {
          // Never fall through to desk assignment. Wait inside the break room until capacity catches up, never in the lobby.
          releaseDesk(a);
          const q = breakQueue(o.plan, a);
          if (a.goal !== 'free' && q !== null) go(o.plan, a, q, 'free', null);
          a.cur = 'idle';
        }
      }
      if (a.spot !== null) breakLife(o.plan, a, a.spot, life);
    } else {
      if (a.spot !== null) { a.spot.taken = null; a.spot = null; a.errand = undefined; }
      if (a.seat === null) a.seat = claimSeat(o, a);
      if (a.seat !== null && !atSeat && a.goal !== 'seat') go(o.plan, a, a.seat.approach, 'seat', { x: a.seat.x, z: a.seat.z });
      if (a.goal === 'seat' && (!a.moving || cut)) placeAtSeat(a);
      const seated = a.pose === 'sit';
      switch (intent.kind) {
        // A tool running long (#82, P2): it leans back and watches, still at its desk, until the tool returns.
        case 'type': case 'tool': a.cur = !seated ? 'idle' : leansBack(intent, now) ? 'lean' : 'type'; break;
        case 'error': a.cur = 'scratch'; break;
        case 'celebrate': a.cur = 'cheer'; break;
        default: { const v = Math.floor(t / 9 + a.ph) % 4; a.cur = a.face === 'S' && seated ? (['idle', 'idle', 'mug', 'read'][v]) : 'idle'; }
      }
    }
    // An agent with work on its way to its desk runs there, at a speed set for the way (#153), and runs on to its chair if the work
    // ends meanwhile (a short turn); every other walk keeps its calm pace.
    a.run = a.moving && a.goal === 'seat' && (work || a.run !== undefined) ? a.run ?? Math.min(RUN_MAX, Math.max(RUN_MIN, wayLeft(a) / RUN_TRIP_S)) : undefined;
    const e = a.errand;
    // A refill walks at the animation tick, as the cat does: the office stays calm (#88).
    if (e?.calm === true) { const n = tick - e.tick; if (n > 0 && a.moving) step(a, Math.min(n, 2) / 8, ERRAND_SPEED); e.tick = tick; }
    else if (a.moving) step(a, dt, a.run ?? WALK_SPEED);
    if (a.seat !== null && a.pose === 'sit' && a.goal === null) { const occ = a.seat.occ; occ.cur = a.cur === 'cheer' ? 'idle' : a.cur; occ.look = a.look; occ.ph = a.ph; occ.mugs = a.wear === undefined ? 0 : mugsFor(a.wear.ms); }
  }
}

/** The avatar walks by the arrow keys held (`keys`), sliding along what blocks it, else along its path. Says whether the keys moved
 *  it: a walk asked before is then given up. */
export function walkAvatar(plan: Walkable, p: PxAgent, dt: number, keys: ReadonlySet<string>): boolean {
  let ix = 0, iz = 0;
  if (keys.has('left')) ix -= 1; if (keys.has('right')) ix += 1; if (keys.has('up')) iz -= 1; if (keys.has('down')) iz += 1;
  const byKeys = ix !== 0 || iz !== 0;
  if (byKeys) {
    p.path = []; p.goal = null;
    const n = Math.hypot(ix, iz), d = 3.2 * dt, nx = p.ux + (ix / n) * d, nz = p.uy + (iz / n) * d;
    if (freeCell(plan, cellOf(plan, { x: nx, z: p.uy }))) p.ux = nx;
    if (freeCell(plan, cellOf(plan, { x: p.ux, z: nz }))) p.uy = nz;
    p.face = Math.abs(ix) >= Math.abs(iz) ? (ix > 0 ? 'E' : 'W') : iz > 0 ? 'S' : 'N';
    p.moving = true;
  } else if (p.path.length > 0) step(p, dt, 3.2);
  else p.moving = false;
  p.cur = 'idle';
  return byKeys;
}
