// What an agent did through Shelltown's MCP server (`mcp.notice`), as the page tells it: the text is composed here from the
// setting's own label in Settings and the validated value, never from a text the agent wrote. Changes that follow one another are
// merged per setting, keeping the earliest value before, so that one Undo puts back what the person had; a setting the person
// changed since is no longer the notice's to undo. The engine applied and saved the change: the page follows it without writing
// it back. Pure but for the page's preferences, for its tests; agent-notice.ts mounts it.
import { t, type Key } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';

type AgentName = 'claude_code' | 'codex' | 'agent';
export interface AgentNotice {
  agent: AgentName;
  kind: 'changed' | 'suggested';
  key: string | null;
  value: unknown;
  previous: unknown;
  suggestion: 'tour' | 'demo' | null;
}

/** The comfort settings an agent may change (the engine's allow-list, `mcp/policy.rs`): their label as Settings shows it, how a
 *  value reads, and where the page writes one (Settings' own key, the same path as the Settings window; `null`: a preference of
 *  the page's). */
interface Comfort { label: () => string; value: (v: unknown) => string | null; native: string | null }
const onOff = (v: unknown): string | null => (typeof v === 'boolean' ? t(v ? 'set.on' : 'set.off') : null);
const choice = (names: Record<string, Key>) => (v: unknown): string | null => (typeof v === 'string' && Object.hasOwn(names, v) ? t(names[v]) : null);
const sound = (sub: Key) => (): string => `${t('set.sound')} › ${t(sub)}`;
const COMFORT: Record<string, Comfort> = {
  'ui.ambiance': { label: () => t('set.ambience'), value: choice({ auto: 'set.follows_the_time', '1b': 'set.morning', '1a': 'set.afternoon', '1c': 'set.golden_hour', nuit: 'set.night' }), native: 'ambiance' },
  'motion.mode': { label: () => t('set.animations'), value: choice({ system: 'set.like_the_system', reduced: 'set.reduced', full: 'set.full' }), native: 'motion' },
  'ui.seasonal': { label: () => t('set.seasonal'), value: onOff, native: 'seasonal' },
  'ui.assistants': { label: () => t('set.assistants'), value: onOff, native: 'assistants' },
  'ui.avatar': { label: () => t('set.walking_avatar'), value: onOff, native: 'avatar' },
  'ui.toolbarFolded': { label: () => t('agent.setting.toolbar'), value: onOff, native: null },
  'sound.finished': { label: sound('set.sound.finished'), value: onOff, native: 'sound.finished' },
  'sound.interface': { label: sound('set.sound.interface'), value: onOff, native: 'sound.interface' },
};

const AGENTS = new Set<AgentName>(['claude_code', 'codex', 'agent']);

/** The event's data, read strictly: an unknown agent, kind, setting or value shows nothing. */
export function readNotice(data: unknown): AgentNotice | null {
  if (typeof data !== 'object' || data === null) return null;
  const d = data as Record<string, unknown>;
  if (!AGENTS.has(d.agent as AgentName)) return null;
  const agent = d.agent as AgentName;
  if (d.kind === 'changed' && typeof d.key === 'string' && Object.hasOwn(COMFORT, d.key) && COMFORT[d.key].value(d.value) !== null) {
    return { agent, kind: 'changed', key: d.key, value: d.value, previous: d.previous ?? null, suggestion: null };
  }
  if (d.kind === 'suggested' && (d.suggestion === 'tour' || d.suggestion === 'demo')) {
    return { agent, kind: 'suggested', key: null, value: null, previous: null, suggestion: d.suggestion };
  }
  return null;
}

/** Who acted, by name: the CLIs' own names, otherwise "An agent". */
const agentName = (a: AgentName): string => (a === 'claude_code' ? 'Claude Code' : a === 'codex' ? 'Codex' : t('agent.someone'));

/** One setting an agent changed while the notice shows: the value before the first change, and the last value it set. */
interface Change { previous: unknown; value: unknown; personChanged: boolean }
/** The changes one notice tells, in the order they came. */
export interface Changes { agent: AgentName; byKey: Map<string, Change> }

/** Adds a change to those the notice shows (`null`: none yet). The earliest value before a setting is kept; a setting the person
 *  changed since starts again from the agent's new change. */
export function merge(into: Changes | null, n: AgentNotice): Changes {
  const out: Changes = into === null ? { agent: n.agent, byKey: new Map() } : { agent: into.agent === n.agent ? n.agent : 'agent', byKey: new Map(into.byKey) };
  if (n.kind !== 'changed' || n.key === null) return out;
  const was = out.byKey.get(n.key);
  out.byKey.set(n.key, { previous: was === undefined || was.personChanged ? n.previous : was.previous, value: n.value, personChanged: false });
  return out;
}

/** A setting was written (`settings.updated`): if it is not the value the agent set, the person changed it, and Undo leaves it. */
export function written(changes: Changes, key: string, value: unknown): Changes {
  const was = changes.byKey.get(key);
  if (was === undefined || was.value === value || was.personChanged) return changes;
  const byKey = new Map(changes.byKey);
  byKey.set(key, { ...was, personChanged: true });
  return { ...changes, byKey };
}

/** The notice's sentence: one setting by its label and value, several by their number. Neutral in every language. */
export function changesText(c: Changes): string {
  const agent = agentName(c.agent);
  if (c.byKey.size === 1) {
    const [[key, ch]] = [...c.byKey];
    return t('agent.changed', { agent, setting: COMFORT[key].label(), value: COMFORT[key].value(ch.value) ?? '' });
  }
  return t('agent.changed_many', { agent, n: c.byKey.size });
}

/** What Undo writes: each setting the person has not changed since, back to its earliest value before. */
export function undoWrites(c: Changes): [string, unknown][] {
  return [...c.byKey].filter(([key, ch]) => !ch.personChanged && COMFORT[key].value(ch.previous) !== null).map(([key, ch]) => [key, ch.previous]);
}

/** A suggestion's sentence, which says what Start does. */
export const suggestionText = (n: AgentNotice): string => t(n.suggestion === 'demo' ? 'agent.suggests_demo' : 'agent.suggests_tour', { agent: agentName(n.agent) });

/** Where an agent's change shows in this page: the world, the sounds, the tools bar. */
export interface Follower {
  refreshLook(): void; refreshSeason(): void; setAvatar(on: boolean): void; setAssistants(on: boolean): void; restoreToolbar(): void;
  soundCategories: Record<'needsYou' | 'finished' | 'interface', boolean>;
}

/** Applies in this page what the engine already applied and saved (an agent's change, as `mcp.notice` carries it): this page's
 *  copy only, never written back to the engine, where every write is the person's own choice. */
export function follow(key: string, value: unknown, to: Follower): boolean {
  if (!Object.hasOwn(COMFORT, key) || COMFORT[key].value(value) === null) return false;
  if (key === 'sound.finished' || key === 'sound.interface') {
    to.soundCategories[key === 'sound.finished' ? 'finished' : 'interface'] = value === true;
    return true;
  }
  if (!prefs.follow(key, value)) return false;
  if (key === 'ui.ambiance') to.refreshLook();
  else if (key === 'ui.seasonal') to.refreshSeason();
  else if (key === 'ui.avatar') to.setAvatar(value === true);
  else if (key === 'ui.assistants') to.setAssistants(value === true);
  else if (key === 'ui.toolbarFolded') to.restoreToolbar();
  // `motion.mode`: the world reads it at each frame.
  return true;
}

/** Where the page writes this setting: Settings' key, or `null` for a preference of its own. */
export function nativeWrite(key: string, value: unknown): { key: string; value: unknown } | null {
  const native = Object.hasOwn(COMFORT, key) ? COMFORT[key].native : null;
  return native === null ? null : { key: native, value };
}
