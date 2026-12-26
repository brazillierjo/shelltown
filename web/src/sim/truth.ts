// Truth rule (brief, section 5): what the character must show according to the real state, and nothing else.
// Never invented activity: `unknown` freezes the character. Pure: tested by truth.test.ts.
import type { Session } from '../core/client.ts';

export type Intent =
  | { kind: 'wait'; since: number }
  | { kind: 'error' }
  | { kind: 'celebrate' }
  | { kind: 'type' }
  | { kind: 'tool'; family: ToolFamily; icon: string; label: string; since: number }
  | { kind: 'sit' }
  | { kind: 'pause' }
  | { kind: 'leave' }
  | { kind: 'unknown' };

export type ToolFamily = 'read' | 'write' | 'command' | 'web' | 'mcp' | 'agent';

/** Idle delay before leaving the desk for the break room (#48: not working means in the break room): 45 to 90 s, drawn once per agent from its seed.
 *  A reply usually comes within a minute of the end of a turn: a shorter delay sent everyone for a walk between two turns, and the floor then read
 *  as "on break" while the person was only reading the answer. */
export const IDLE_BREAK_MIN_MS = 45000;
const IDLE_BREAK_SPREAD_MS = 45000;
export const idleDelayMs = (seed: number): number => IDLE_BREAK_MIN_MS + ((Math.imul(seed | 0, 2654435761) >>> 0) % IDLE_BREAK_SPREAD_MS);
const CELEBRATE_MS = 2200;

export function familyOf(icon: string): ToolFamily {
  switch (icon) {
    case 'terminal': return 'command';
    case 'file-edit': case 'file-write': case 'notebook': return 'write';
    case 'web-search': case 'web-fetch': return 'web';
    case 'mcp': case 'skill': return 'mcp';
    case 'agent': case 'task-list': case 'plan': return 'agent';
    default: return 'read';
  }
}

export function intentOf(s: Pick<Session, 'state' | 'stateSince' | 'currentTool' | 'waiting' | 'archived' | 'appearanceSeed'>, now: number): Intent {
  if (s.archived || s.state === 'stopped') return { kind: 'leave' };
  // Absolute priority: a pending request overrides everything else.
  if (s.waiting !== null || s.state === 'waiting_permission' || s.state === 'waiting_answer') return { kind: 'wait', since: s.waiting?.since ?? s.stateSince };
  switch (s.state) {
    case 'error': return { kind: 'error' };
    case 'done': return now - s.stateSince < CELEBRATE_MS ? { kind: 'celebrate' } : now - s.stateSince < idleDelayMs(s.appearanceSeed) ? { kind: 'sit' } : { kind: 'pause' };
    case 'working': return { kind: 'type' };
    case 'tool': {
      const t = s.currentTool;
      if (t === null) return { kind: 'type' };
      return { kind: 'tool', family: familyOf(t.icon), icon: t.icon, label: t.label, since: t.startedAt };
    }
    case 'idle': return now - s.stateSince >= idleDelayMs(s.appearanceSeed) ? { kind: 'pause' } : { kind: 'sit' };
    case 'break': return { kind: 'pause' };
    case 'unknown': default: return { kind: 'unknown' };
  }
}
