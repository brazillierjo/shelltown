// Toolbar: the pure logic (who uses what, readable labels), separated from the DOM so it can be tested.
import type { Session, ToolStat } from '../core/client.ts';
import { lookOf } from '../sim/persona.ts';

/** Delay during which a tool that just finished stays visible while fading (avoids flicker). */
export const GRACE_MS = 4000;

/** A count in a few characters, for the "All tools" sheet: 999, 1.2k, 12k. */
export const compact = (n: number): string => (n >= 10000 ? `${Math.floor(n / 1000)}k` : n >= 1000 ? `${(n / 1000).toFixed(1).replace('.0', '')}k` : String(n));

/** An agent's dot: the `--agent-N` token (tokens.css), one per shirt drawn like the character's. */
export const agentColor = (seed: number): string => `var(--agent-${((lookOf(seed)[3] as number) % 7) + 1})`;

/** For each tool in use: the sessions using it (a subagent counts for its session). */
export function liveTools(sessions: Iterable<Session>): Map<string, Session[]> {
  const live = new Map<string, Session[]>();
  for (const s of sessions) {
    const id = s.currentTool?.toolId;
    if (id === undefined) continue;
    const list = live.get(id);
    if (list === undefined) live.set(id, [s]); else list.push(s);
  }
  return live;
}

const words = (s: string): string => s.replace(/[_-]+/g, ' ').replace(/\s+/g, ' ').trim();
/** An MCP server name without technical prefix (`claude_ai_`, `plugin_x_`). */
const prettyServer = (raw: string): string => words(raw.replace(/^claude[_-]ai[_-]/i, '').replace(/^plugin[_-][^_-]+[_-]/i, '')) || words(raw);

/** Readable "server" and "action"; for a built-in tool, the label alone. `full`: the full name, for the tooltip. */
export function prettyTool(tool: Pick<ToolStat, 'name' | 'label' | 'mcpServer'>): { server: string | null; action: string; full: string } {
  const m = /^mcp__(.+?)__(.+)$/.exec(tool.name);
  if (m !== null) return { server: prettyServer(m[1]), action: words(m[2]), full: tool.name };
  if (tool.mcpServer !== null) {
    const i = tool.label.indexOf(' · ');
    const action = i >= 0 ? tool.label.slice(i + 3) : tool.label;
    return { server: prettyServer(tool.mcpServer), action: words(action), full: tool.name };
  }
  return { server: null, action: tool.label, full: tool.name };
}

/**
 * The slots to show: the tools in use and those that just finished. Keeps the order of arrival (the slot does not move),
 * and, if width runs out, the tools with the most agents. `lastLive` is kept up to date by the caller.
 */
export function visibleTools(order: string[], live: Map<string, Session[]>, lastLive: Map<string, number>, now: number, cap: number): { shown: string[]; hidden: number } {
  const on = (id: string): boolean => live.has(id) || now - (lastLive.get(id) ?? -Infinity) < GRACE_MS;
  const active = order.filter(on);
  if (active.length <= cap) return { shown: active, hidden: 0 };
  const rank = (id: string): number => (live.get(id)?.length ?? 0) * 1e3 + (lastLive.get(id) ?? 0) / 1e12;
  const keep = new Set([...active].sort((a, b) => rank(b) - rank(a)).slice(0, cap));
  return { shown: active.filter((id) => keep.has(id)), hidden: active.length - cap };
}
