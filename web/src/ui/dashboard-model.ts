// Projects dashboard: what the panel says about the world, without DOM, so it can be tested. The same data as the floor (the client
// model), computed in place: no extra request. The same counting rules as the counters at the top of the screen.
import type { SessionState } from '../../../shared/protocol/protocol.d.ts';
import type { Session, WorldModel } from '../core/client.ts';
import { teamOf } from '../core/team.ts';

/** The counters at the top of the screen, named by their tone (the dots draw it): the agents working, at rest, waiting. */
export const TONES = ['work', 'rest', 'wait'] as const;
export type Tone = typeof TONES[number];
/** `assistants`: its subagents at work now (they sit beside it in the office). `tone`: the counter it counts in, if any. */
export interface AgentRow { id: string; title: string | null; state: SessionState; tone: Tone | null; branch: string | null; since: number; role: string | null; assistants: number }
export interface ProjectRow {
  roomId: string;
  projectId: string | null;
  name: string;
  hint: string | null;
  /** A folder in which to start a session: false for a project without a folder (the demo's). */
  canLaunch: boolean;
  working: number;
  paused: number;
  waiting: number;
  /** Done, in error, stopped or of unknown state: counted apart, never among the other three. */
  other: number;
  /** Sum of the known costs, in dollars; null when no agent has one (never 0 by default). */
  costUsd: number | null;
  costKnown: number;
  lastActiveAt: number | null;
  /** The branches of the agents still running, with the number of agents on each. */
  branches: { name: string; count: number }[];
  agents: AgentRow[];
}

export const isWorking = (s: SessionState): boolean => s === 'working' || s === 'tool';
const isPaused = (s: SessionState): boolean => s === 'idle' || s === 'break';
const isOver = (s: SessionState): boolean => s === 'done' || s === 'stopped' || s === 'error' || s === 'unknown';
/** The "waiting" counter's rule, shared by the dashboard and the rows under the counters: neither working nor at rest, and waiting for someone. */
export const isWaiting = <T extends Pick<Session, 'state' | 'waiting'>>(s: T): s is T & { waiting: NonNullable<Session['waiting']> } =>
  !isWorking(s.state) && !isPaused(s.state) && s.waiting !== null;
/** The counter an agent counts in; null for the others (done, in error, stopped, of unknown state), counted in none. */
export const toneOf = (s: Pick<Session, 'state' | 'waiting'>): Tone | null => (isWorking(s.state) ? 'work' : isPaused(s.state) ? 'rest' : isWaiting(s) ? 'wait' : null);
/** The counters' numbers: the sessions still in the office (an archived one is nobody's colleague any more), by tone. */
export function toneCounts(sessions: Iterable<Pick<Session, 'state' | 'waiting' | 'archived'>>): Record<Tone, number> {
  const n: Record<Tone, number> = { work: 0, rest: 0, wait: 0 };
  for (const s of sessions) { const k = s.archived ? null : toneOf(s); if (k !== null) n[k]++; }
  return n;
}

/** The conversations of a room no project card lists (the Hot desks, the meeting room…), listed after the projects. */
export interface GroupRow { roomId: string; kind: string; name: string; agents: AgentRow[] }

/** The sessions on the floor (not archived), by room. Built once for what reads it together (`projectRows` and `groupRows`). */
export function sessionsByRoom(model: Pick<WorldModel, 'sessions'>): Map<string, Session[]> {
  const byRoom = new Map<string, Session[]>();
  for (const s of model.sessions.values()) {
    if (s.archived) continue;
    const list = byRoom.get(s.roomId);
    if (list === undefined) byRoom.set(s.roomId, [s]); else list.push(s);
  }
  return byRoom;
}

const agentRow = (s: Session): AgentRow =>
  ({ id: s.id, title: s.title, state: s.state, tone: toneOf(s), branch: s.branch, since: s.stateSince, role: s.persona?.role ?? null, assistants: teamOf(s.subagents).running.length });

/** Within a room: those waiting, then those working, then the rest; the latest change first. */
const byRank = (a: AgentRow, b: AgentRow): number => {
  const rank = (x: AgentRow): number => (x.tone === 'wait' ? 0 : x.tone === 'work' ? 1 : x.tone === 'rest' ? 2 : 3);
  return rank(a) - rank(b) || b.since - a.since || a.id.localeCompare(b.id);
};

/** One row per project room: those with something waiting first, then those working, then the most recent. */
export function projectRows(model: Pick<WorldModel, 'rooms' | 'sessions' | 'projects'>, byRoom = sessionsByRoom(model)): ProjectRow[] {
  const rows: ProjectRow[] = [];
  for (const room of model.rooms.values()) {
    if (room.kind !== 'project') continue;
    const project = room.projectId === null ? undefined : model.projects.get(room.projectId);
    const row: ProjectRow = { roomId: room.id, projectId: room.projectId, name: room.name, hint: project?.hint ?? null, canLaunch: project !== undefined && project.kind !== 'virtual',
      working: 0, paused: 0, waiting: 0, other: 0, costUsd: null, costKnown: 0, lastActiveAt: project?.lastActiveAt ?? null, branches: [], agents: [] };
    const branches = new Map<string, number>();
    for (const s of byRoom.get(room.id) ?? []) {
      const agent = agentRow(s);
      if (agent.tone === 'work') row.working++; else if (agent.tone === 'rest') row.paused++; else if (agent.tone === 'wait') row.waiting++; else row.other++;
      if (s.cost !== null) { row.costUsd = (row.costUsd ?? 0) + s.cost.usd; row.costKnown++; }
      const at = s.lastSignalAt ?? s.stateSince;
      if (row.lastActiveAt === null || at > row.lastActiveAt) row.lastActiveAt = at;
      if (s.branch !== null && !isOver(s.state)) branches.set(s.branch, (branches.get(s.branch) ?? 0) + 1);
      row.agents.push(agent);
    }
    row.branches = [...branches].map(([name, count]) => ({ name, count })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
    row.agents.sort(byRank);
    rows.push(row);
  }
  return rows.sort((a, b) => b.waiting - a.waiting || b.working - a.working || (b.lastActiveAt ?? 0) - (a.lastActiveAt ?? 0) || a.name.localeCompare(b.name));
}

/** The order of the groups after the projects: the Hot desks first, then the meeting rooms. */
const GROUP_RANK: Record<string, number> = { hotdesks: 0, meeting: 1 };

/** The conversations the project cards do not list, one group per room that holds some (every room but the projects' and the break
 *  room), so that every conversation is in the dashboard: the Hot desks first. */
export function groupRows(model: Pick<WorldModel, 'rooms' | 'sessions'>, byRoom = sessionsByRoom(model)): GroupRow[] {
  const groups: GroupRow[] = [];
  for (const room of model.rooms.values()) {
    if (room.kind === 'project' || room.kind === 'break') continue;
    const agents = (byRoom.get(room.id) ?? []).map(agentRow).sort(byRank);
    if (agents.length > 0) groups.push({ roomId: room.id, kind: room.kind, name: room.name, agents });
  }
  const rank = (g: GroupRow): number => GROUP_RANK[g.kind] ?? 3;
  return groups.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name) || a.roomId.localeCompare(b.roomId));
}

/** The counter of each state, named as at the top of the screen. */
export const TONE_LABEL = { work: 'counter.working', rest: 'counter.break', wait: 'counter.waiting' } as const satisfies Record<Tone, string>;

/** What the panel draws of these rows, as one string: the same string, the same panel, so nothing is rebuilt. A moment and a cost
 *  enter it as the words the panel writes (`words`: "4 min ago", "$1.25"), never raw: `lastActiveAt`, `since` and the cost move
 *  with every `session.updated`, their words once a minute or a cent. `unfolded`: the rooms whose agents are listed; a folded card
 *  only counts them. */
export function shownSignature(rows: readonly ProjectRow[], groups: readonly GroupRow[], unfolded: ReadonlySet<string>,
  words: { ago(at: number | null): string; money(usd: number): string }): string {
  const agent = (a: AgentRow): unknown[] => [a.id, a.title, a.role, a.state, a.tone, a.branch, words.ago(a.since), a.assistants];
  return JSON.stringify([
    rows.map((r) => [r.roomId, r.projectId, r.name, r.hint, r.canLaunch, r.working, r.paused, r.waiting,
      r.costUsd === null ? null : words.money(r.costUsd), r.costKnown, r.agents.length, words.ago(r.lastActiveAt),
      r.branches.map((b) => [b.name, b.count]), unfolded.has(r.roomId) ? r.agents.map(agent) : null]),
    groups.map((g) => [g.roomId, g.name, g.agents.map(agent)]),
  ]);
}
