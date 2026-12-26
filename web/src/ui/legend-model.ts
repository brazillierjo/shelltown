// Legend: what it describes, without DOM, so it can be tested. The visual signs point to the same definitions as the rendering
// (protocol states, `state.*` and `counter.*` keys, glyphs, agent colours, AI badges, pixel icons): it cannot drift from the app.
import type { SessionState } from '../../../shared/protocol/protocol.d.ts';
import type { Ai } from '../core/ai.ts';
import type { Key } from '../core/i18n.ts';
import type { GlyphName } from './glyphs.ts';
import type { Tone } from './dashboard-model.ts';

/** The name of each session state, in the app's language. One entry per protocol state (a test checks it). */
export const STATE_KEY: Record<SessionState, Key> = {
  working: 'state.working', tool: 'state.tool', waiting_permission: 'state.waiting_permission', waiting_answer: 'state.waiting_answer', idle: 'state.idle',
  break: 'state.break', done: 'state.done', error: 'state.error', stopped: 'state.stopped', unknown: 'state.unknown',
};

/** What is drawn in front of the text: always accompanied by its name, colour never speaks alone. */
export type Sign =
  | { k: 'dot'; tone: Tone | 'mute' }
  | { k: 'bubble'; tone: 'tool' | 'error' | 'wait' | 'unknown'; icon?: string }
  | { k: 'glyph'; name: GlyphName }
  | { k: 'pixel'; icon: string }
  | { k: 'ai'; ai: Ai }
  | { k: 'colors' }
  | { k: 'keys'; keys: string[] } // a key that carries a language name is a `legend.*` key
  | { k: 'chip'; text: Key }
  | { k: 'plate' }
  | { k: 'map' }
  | { k: 'notch' }
  | { k: 'pennant' }
  | { k: 'cabinet' };

export interface Entry { id: string; sign: Sign; name: Key; text: Key }
export interface Section { id: string; title: Key; entries: Entry[] }

/** The order of the states: those working, those waiting, those doing nothing, then the anomalies. */
export const STATE_ORDER: readonly SessionState[] = ['working', 'tool', 'waiting_permission', 'waiting_answer', 'idle', 'break', 'done', 'error', 'stopped', 'unknown'];

/** The sign of each state: the counters' dot, or the bubble placed above the agent (tool in progress, error). */
const STATE_SIGN: Record<SessionState, Sign> = {
  working: { k: 'dot', tone: 'work' }, tool: { k: 'bubble', tone: 'tool', icon: 'terminal' },
  waiting_permission: { k: 'bubble', tone: 'wait' }, waiting_answer: { k: 'dot', tone: 'wait' },
  idle: { k: 'dot', tone: 'rest' }, break: { k: 'dot', tone: 'rest' }, done: { k: 'dot', tone: 'mute' },
  error: { k: 'bubble', tone: 'error', icon: 'error' }, stopped: { k: 'dot', tone: 'mute' }, unknown: { k: 'bubble', tone: 'unknown' },
};

const g = (name: GlyphName): Sign => ({ k: 'glyph', name });
const e = (id: string, sign: Sign, name: Key, text: Key): Entry => ({ id, sign, name, text });

export const LEGEND_STATES: Entry[] = STATE_ORDER.map((s) => e(`state.${s}`, STATE_SIGN[s], STATE_KEY[s], `legend.state.${s}` as Key));

/** One bubble per tool icon drawn above an agent (protocol `ToolIcon` families sharing an icon share an entry). */
export const LEGEND_TOOL_ICONS = ['terminal', 'file-read', 'file-edit', 'file-search', 'web-search', 'agent', 'plan', 'question', 'schedule', 'worktree', 'message', 'skill', 'mcp'] as const;
const LEGEND_TOOLS: Entry[] = LEGEND_TOOL_ICONS.map((icon) => e(`tool.${icon}`, { k: 'bubble', tone: 'tool', icon }, `legend.tool.${icon}` as Key, `legend.tool.${icon}.t` as Key));

export const LEGEND_SECTIONS: Section[] = [
  { id: 'places', title: 'legend.sec.places', entries: [
    e('office', g('layers'), 'legend.office', 'legend.office.t'),
    e('plate', { k: 'plate' }, 'legend.plate', 'legend.plate.t'),
  ] },
  { id: 'agents', title: 'legend.sec.agents', entries: [
    e('agent', g('person'), 'legend.agent', 'legend.agent.t'),
    e('subagent', { k: 'pixel', icon: 'agent' }, 'legend.subagent', 'legend.subagent.t'),
    e('color', { k: 'colors' }, 'legend.color', 'legend.color.t'),
    e('claude', { k: 'ai', ai: 'claude' }, 'legend.claude', 'legend.claude.t'),
    e('codex', { k: 'ai', ai: 'codex' }, 'legend.codex', 'legend.codex.t'),
    e('pennant', { k: 'pennant' }, 'legend.pennant', 'legend.pennant.t'),
    e('thread', { k: 'pennant' }, 'legend.thread', 'legend.thread.t'),
    e('cabinet', { k: 'cabinet' }, 'legend.cabinet', 'legend.cabinet.t'),
  ] },
  { id: 'states', title: 'legend.sec.states', entries: LEGEND_STATES },
  { id: 'tools', title: 'legend.sec.tools', entries: LEGEND_TOOLS },
  { id: 'counters', title: 'legend.sec.counters', entries: [
    e('counter.working', { k: 'dot', tone: 'work' }, 'counter.working', 'legend.counter.working'),
    e('counter.break', { k: 'dot', tone: 'rest' }, 'counter.break', 'legend.counter.break'),
    e('counter.waiting', { k: 'dot', tone: 'wait' }, 'counter.waiting', 'legend.counter.waiting'),
  ] },
  { id: 'ui', title: 'legend.sec.ui', entries: [
    e('search', g('search'), 'legend.search', 'legend.search.t'),
    e('new', g('plus'), 'legend.new', 'legend.new.t'),
    e('dashboard', g('dashboard'), 'legend.dashboard', 'legend.dashboard.t'),
    e('archive', g('archive'), 'archive', 'legend.archive.t'),
    e('sound', g('sound-on'), 'legend.sound', 'legend.sound.t'),
    e('quota', g('gauge'), 'legend.quota', 'legend.quota.t'),
    e('help', g('question'), 'help.title', 'legend.legend.t'),
    e('settings', g('gear'), 'legend.settings', 'legend.settings.t'),
    e('toolbar', g('toolbox'), 'toolbar.label', 'legend.toolbar.t'),
    e('role', { k: 'chip', text: 'legend.role.chip' }, 'legend.role', 'legend.role.t'),
    e('tools', { k: 'chip', text: 'legend.tools' }, 'legend.tools', 'legend.tools.t'),
    e('minimap', { k: 'map' }, 'legend.minimap', 'legend.minimap.t'),
    e('demo', { k: 'chip', text: 'demo.banner' }, 'legend.demo', 'legend.demo.t'),
  ] },
  { id: 'chat', title: 'legend.sec.chat', entries: [
    e('chat.open', g('message'), 'legend.chat.open', 'legend.chat.open.t'),
    e('chat.changes', g('pencil'), 'legend.changes', 'legend.changes.t'),
    e('chat.deliverables', g('file'), 'legend.deliverables', 'legend.deliverables.t'),
    e('chat.perm', g('lock'), 'legend.chat.perm', 'legend.chat.perm.t'),
    e('chat.question', g('question'), 'legend.chat.question', 'legend.chat.question.t'),
  ] },
  { id: 'notch', title: 'legend.sec.notch', entries: [
    e('notch.perm', g('lock'), 'legend.notch.perm', 'legend.notch.perm.t'),
    e('notch.question', g('question'), 'legend.notch.question', 'legend.notch.question.t'),
    e('notch.gesture', g('gear'), 'legend.notch.gesture', 'legend.notch.gesture.t'),
    e('notch.answer', { k: 'notch' }, 'legend.notch.answer', 'legend.notch.answer.t'),
  ] },
  { id: 'privacy', title: 'legend.sec.privacy', entries: [
    e('privacy', g('info'), 'legend.privacy', 'legend.privacy.t'),
  ] },
];

/** Shelltown's keys: a section of their own in the help, beside the signs. */
export const LEGEND_KEYS: Entry[] = [
  e('key.move', { k: 'keys', keys: ['← ↑ → ↓', 'WASD'] }, 'legend.key.move', 'legend.key.move.t'),
  e('key.agents', { k: 'keys', keys: ['⇥', '⇧⇥'] }, 'legend.key.agents', 'legend.key.agents.t'),
  e('key.open', { k: 'keys', keys: ['↩'] }, 'legend.key.open', 'legend.key.open.t'),
  e('key.reveal', { k: 'keys', keys: ['⌥'] }, 'legend.key.reveal', 'legend.key.reveal.t'),
  e('key.fill', { k: 'keys', keys: ['0'] }, 'legend.key.fill', 'legend.key.fill.t'),
  e('key.waiting', { k: 'keys', keys: ['⌘J'] }, 'legend.key.waiting', 'legend.key.waiting.t'),
  e('key.talk', { k: 'keys', keys: ['E'] }, 'legend.key.talk', 'legend.key.talk.t'),
  e('key.search', { k: 'keys', keys: ['⌘K'] }, 'legend.key.search', 'legend.key.search.t'),
  e('key.back', { k: 'keys', keys: ['legend.esc'] }, 'legend.key.back', 'legend.key.back.t'),
  e('key.dashboard', { k: 'keys', keys: ['⌘D'] }, 'legend.key.dashboard', 'legend.key.dashboard.t'),
  e('key.new', { k: 'keys', keys: ['⌘N'] }, 'legend.key.new', 'legend.key.new.t'),
  e('key.terminal', { k: 'keys', keys: ['⇧⎋'] }, 'legend.key.terminal', 'legend.key.terminal.t'),
  e('key.help', { k: 'keys', keys: ['?'] }, 'help.title', 'legend.key.legend.t'),
];
