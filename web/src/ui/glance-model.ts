// At a glance, under the counters: who waits for the person, then who finished a turn since the person last looked at it. Pure: the
// page feeds it every state it learns and every conversation the person opens; the rules are tested here.
import type { Session, SessionState } from '../../../shared/protocol/protocol.d.ts';
import { isWaiting, type Tone } from './dashboard-model.ts';

type Known = Pick<Session, 'id' | 'state' | 'stateSince' | 'waiting' | 'archived'>;

/** A turn runs, or waits for someone: what a finished turn comes out of. */
const active = (state: SessionState): boolean => state === 'working' || state === 'tool' || state === 'waiting_permission' || state === 'waiting_answer';
/** At rest after a turn. */
const resting = (state: SessionState): boolean => state === 'idle' || state === 'break' || state === 'done';

export interface GlanceRow { id: string; kind: 'wait' | 'done'; since: number }

export class Glance {
  /** Whether each session was last known with a turn running. */
  private wasActive = new Map<string, boolean>();
  /** The turns that finished while the page watched, and when: until the person opens the conversation or the agent starts again. */
  private finished = new Map<string, number>();

  /** A state the page learned (an update, a session added, a snapshot). `open`: the conversation on screen, which the person is reading. */
  learn(s: Known, open: string | null): void {
    if (s.archived) { this.forget(s.id); return; }
    const before = this.wasActive.get(s.id);
    const now = active(s.state);
    this.wasActive.set(s.id, now);
    if (now) this.finished.delete(s.id);
    else if (before === true && resting(s.state) && s.id !== open) this.finished.set(s.id, s.stateSince);
  }
  /** The person opened this conversation. */
  seen(id: string): void { this.finished.delete(id); }
  forget(id: string): void { this.wasActive.delete(id); this.finished.delete(id); }

  /** Those waiting, the longest wait first; then those that finished, the latest first. `tone`: the counter pressed, whose state
   *  alone shows: "waiting" keeps those waiting, "on break" those that finished (at rest), "working" none. */
  rows(sessions: ReadonlyMap<string, Known>, tone: Tone | null = null): GlanceRow[] {
    const wait: GlanceRow[] = [];
    if (tone === null || tone === 'wait') for (const s of sessions.values()) if (!s.archived && isWaiting(s)) wait.push({ id: s.id, kind: 'wait', since: s.waiting.since });
    const done: GlanceRow[] = [];
    if (tone === null || tone === 'rest') for (const [id, since] of this.finished) {
      const s = sessions.get(id);
      // An archived session is forgotten as it is learnt: what stays here is in the office.
      if (s !== undefined && resting(s.state) && !isWaiting(s)) done.push({ id, kind: 'done', since });
    }
    return [...wait.sort((a, b) => a.since - b.since), ...done.sort((a, b) => b.since - a.since)];
  }
}
