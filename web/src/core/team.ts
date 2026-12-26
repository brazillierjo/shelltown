// Who works for whom: pure functions on `Session.subagents`, shared by the floor, the cards and the chat.
// A subagent is an "assistant" of its agent; an agent that has some is a "team lead". No state here.
import type { Subagent } from '../../../shared/protocol/protocol.d.ts';

/** Recently finished ones listed in the agent's card. */
export const MAX_RECENT_SHOWN = 3;

const PREFIX = 'asst:';

/** Identifier of an assistant on the floor (same space as the agents: hover, click, card). */
export const assistantId = (sessionId: string, subagentId: string): string => `${PREFIX}${sessionId}:${subagentId}`;

export function parseAssistantId(id: string): { sessionId: string; subagentId: string } | null {
  if (!id.startsWith(PREFIX)) return null;
  const rest = id.slice(PREFIX.length);
  // Session identifiers (`ses_…`) have no ":"; the subagent's may have one.
  const cut = rest.indexOf(':');
  if (cut <= 0 || cut === rest.length - 1) return null;
  return { sessionId: rest.slice(0, cut), subagentId: rest.slice(cut + 1) };
}

export interface Team {
  /** Running, in protocol order. */
  running: Subagent[];
  /** Finished (or failed, stopped), most recent first. */
  recent: Subagent[];
  /** Total number of known assistants, running or not. */
  total: number;
}

const EMPTY: Team = { running: [], recent: [], total: 0 };

export function teamOf(subagents: readonly Subagent[] | undefined): Team {
  if (subagents === undefined || subagents.length === 0) return EMPTY;
  const running: Subagent[] = [];
  const ended: Subagent[] = [];
  for (const s of subagents) (s.state === 'running' ? running : ended).push(s);
  ended.sort((a, b) => (b.endedAt ?? b.startedAt) - (a.endedAt ?? a.startedAt));
  return { running, recent: ended, total: subagents.length };
}

/** Short text saying which one is speaking: the type, then the description if it fits. */
export function assistantTitle(s: Pick<Subagent, 'type' | 'description'>, max = 40): string {
  const type = s.type ?? '';
  const d = (s.description ?? '').replace(/\s+/g, ' ').trim();
  const desc = d.length > max ? `${d.slice(0, max - 1)}…` : d;
  return [type, desc].filter((x) => x !== '').join(' · ');
}
