// Meeting room (decision 0015): what the page derives from a `Meeting`. Pure, tested by meeting.test.ts. Names come from the
// participants (role or "Agent N"), never from another source; the exchange text is already neutralised by the engine.
import type { Meeting } from '../../../shared/protocol/protocol.d.ts';
import type { Ai } from '../core/ai.ts';

export interface MeetingRow { from: string; to: string | null; excerpt: string; at: number }
export interface Speaking { sessionId: string; speaker: string; addressee: string | null; summarizing: boolean }

const MAX_ROLE = 60;

/** The meeting to show: the running one, otherwise the most recent (the engine keeps only one). */
export function currentMeeting(all: Iterable<Meeting>): Meeting | null {
  let best: Meeting | null = null;
  const rank = (m: Meeting): number => (m.state === 'running' ? Number.MAX_SAFE_INTEGER : m.createdAt);
  for (const m of all) if (best === null || rank(m) > rank(best)) best = m;
  return best;
}

/** Name of a participant; empty if the session is not one of them. */
export function nameOf(m: Meeting, sessionId: string | null): string {
  return m.participants.find((p) => p.sessionId === sessionId)?.name ?? '';
}

/** The exchanges, with names. The order is the engine's: oldest first. */
export function rows(m: Meeting): MeetingRow[] {
  return m.exchanges.map((x) => ({ from: nameOf(m, x.from), to: x.to === null ? null : nameOf(m, x.to), excerpt: x.excerpt, at: x.at }));
}

/** Who speaks and to whom, while the meeting runs. */
export function speaking(m: Meeting): Speaking | null {
  if (m.state !== 'running' || m.speaker === null) return null;
  return { sessionId: m.speaker, speaker: nameOf(m, m.speaker), addressee: m.addressee === null ? null : nameOf(m, m.addressee), summarizing: m.summarizing };
}

/** Fraction of turns used, clamped to [0, 1], for the gauge. */
export function progress(m: Meeting): number {
  return m.maxTurns <= 0 ? 0 : Math.min(1, Math.max(0, m.turnsUsed / m.maxTurns));
}

/** Roles entered in the form: empty ones removed, clamped, one per agent. An empty field lets the engine name the agent. */
export function agentsParam(rows: readonly { role: string; agent: Ai }[]): { role?: string; agent: Ai }[] {
  return rows.map(({ role, agent }) => { const v = role.trim().slice(0, MAX_ROLE); return v === '' ? { agent } : { role: v, agent }; });
}

/** Entered cap: integer clamped to 1-24; 12 if it is not a number. */
export function turnsParam(raw: string): number {
  const n = Math.floor(Number(raw));
  return raw.trim() === '' || !Number.isFinite(n) ? 12 : Math.min(24, Math.max(1, n));
}
