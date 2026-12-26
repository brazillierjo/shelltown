// Handover (issue #42, decision 0028): what the dialog decides, with no DOM so it can be tested. The note itself is built by the
// engine from its own data (quotes fenced and bounded in Rust): the page only lets the person choose what goes in it, read it,
// edit it and send it.
import type { HandoverLink, Requests, Session } from '../../../shared/protocol/protocol.d.ts';
import { aiLabel, aiOf, type Ai } from '../core/ai.ts';
import { CLAUDE_MODEL_IDS } from '../core/claude-models.ts';
import type { Key } from '../core/i18n.ts';
import { byteLength } from '../core/util.ts';

export type Prepared = Requests['handover.prepare']['result'];
export type CodexModels = Requests['codex.models']['result'];
export type WhileSourceRuns = 'stop' | 'keep';

/** The parts of the note the person can leave out, in the order they appear in it. */
export const SECTIONS = ['files', 'checks', 'request', 'reply', 'open', 'notes'] as const;
export type SectionId = (typeof SECTIONS)[number];

/** The biggest note the engine accepts, in bytes: the one size limit of a message (`welcome.limits.maxSendBytes`). */
export const MAX_NOTE_BYTES = 1024 * 1024;
/** Models offered for a Claude Code target (aliases the engine passes on); `''` is Claude Code's own default. A Codex target gets what Codex lists (`codex.models`). */
export const CLAUDE_MODELS: readonly string[] = CLAUDE_MODEL_IDS;
/** The longest goal the notices carry (characters). */
const MAX_GOAL = 200;

/** The agent that receives: always the other one. */
export const otherAgent = (s: Pick<Session, 'source' | 'provider' | 'experimental'>): Ai => (aiOf(s) === 'claude' ? 'codex' : 'claude');

export type NoteProblem = 'empty' | 'too_large';

/** What is wrong with the note before it is sent, or null. The engine checks again. */
export function noteProblem(note: string): NoteProblem | null {
  if (note.trim() === '') return 'empty';
  return byteLength(note) > MAX_NOTE_BYTES ? 'too_large' : null;
}

/** Whether the person still has to answer the question about a working source: only when it is working. */
export const needsChoice = (p: Prepared): boolean => p.sourceRunning;

/** The choices offered for a working source: stop it first (only if Shelltown can) or keep both. */
export const choices = (p: Prepared): WhileSourceRuns[] => (p.sourceCanStop ? ['stop', 'keep'] : ['keep']);

/** The request that prepares (or prepares again) the note. `sections: null` leaves the choice to the engine (everything it holds). */
export function prepareParams(d: { sessionId: string; target: Ai; objective: string; sections: ReadonlySet<SectionId> | null; worktree: boolean }): Record<string, unknown> {
  const p: Record<string, unknown> = { sessionId: d.sessionId, target: d.target };
  const objective = d.objective.trim();
  if (objective !== '') p.objective = objective;
  if (d.sections !== null) p.sections = SECTIONS.filter((s) => d.sections?.has(s) === true);
  if (d.worktree) p.worktree = true;
  return p;
}

/** The sections the engine wrote in the note it returned. */
export const selectedSections = (p: Prepared): Set<SectionId> => new Set(p.sections.filter((s) => s.selected).map((s) => s.id));

/** Whether Shelltown holds something for a part (the person may still choose it: the note then says nothing was seen). */
export const sectionAvailable = (p: Prepared, id: SectionId): boolean => p.sections.find((s) => s.id === id)?.available === true;

/** One line of the person's own words for the notices: the first line that says something. */
export function goalOf(objective: string): string | undefined {
  const line = objective.split('\n').map((l) => l.trim()).find((l) => l !== '');
  return line === undefined ? undefined : line.slice(0, MAX_GOAL);
}

/** What a dialog has when Codex is missing or did not answer: its own default model only. */
export const NO_CODEX_MODELS: CodexModels = { available: false, models: [], defaultModel: null, defaultEffort: null };

/** The models a dialog offers for Codex: what it lists, in its order, each by its name (issue 104: never an empty "default" entry
 *  while there is a list); only when it lists nothing, its own default (`''`, labelled `defaultLabel`). */
export const codexModelOptions = (models: CodexModels | null, defaultLabel: string): [string, string][] => {
  const list = models?.models ?? [];
  return list.length === 0 ? [['', defaultLabel]] : list.map((m): [string, string] => [m.id, m.name]);
};

/** The model shown: the one chosen, else the one Codex runs when none is passed. */
export const codexModelValue = (models: CodexModels | null, chosen: string): string => (chosen !== '' ? chosen : models?.defaultModel ?? '');

/** The efforts the chosen Codex model supports; with Codex's own default model there is none to choose (an effort belongs to a model Shelltown can name). */
export function effortsFor(models: CodexModels, modelId: string): string[] {
  const m = models.models.find((x) => x.id === modelId);
  return m === undefined ? [] : m.efforts;
}

/** The efforts a dialog offers for a Codex model: the model's own when Codex lists it, else Codex's default (`''`, `defaultLabel`). */
export const codexEffortOptions = (models: CodexModels | null, modelId: string, label: (e: string) => string, defaultLabel: string): [string, string][] => {
  const list = models === null ? [] : effortsFor(models, modelId);
  return list.length === 0 ? [['', defaultLabel]] : list.map((e): [string, string] => [e, label(e)]);
};

/** The effort shown for a Codex model: the one chosen when the model supports it, else the one Codex would use with it (the
 *  configured effort when the model supports it, else the model's own default). */
export function codexEffortValue(models: CodexModels | null, modelId: string, chosen: string): string {
  const m = models?.models.find((x) => x.id === modelId);
  if (m === undefined) return '';
  for (const e of [chosen, models?.defaultEffort ?? '', m.defaultEffort ?? '']) if (e !== '' && m.efforts.includes(e)) return e;
  return m.efforts[0] ?? '';
}

/** The `session.create` request. The mode is not sent: the engine decides it, never wider than the source's. */
export function createParams(d: { projectId: string; sessionId: string; target: Ai; note: string; model: string; effort?: string; worktree?: boolean; goal?: string; choice: WhileSourceRuns | null; key: string }): Record<string, unknown> {
  const handover: Record<string, unknown> = { from: d.sessionId };
  if (d.choice !== null) handover.whileSourceRuns = d.choice;
  if (d.goal !== undefined && d.goal !== '') handover.goal = d.goal;
  const params: Record<string, unknown> = { source: d.target === 'codex' ? 'codex' : 'claude-spawned', idempotencyKey: d.key, projectId: d.projectId, prompt: d.note, handover };
  if (d.model !== '') params.model = d.model;
  if (d.target === 'codex' && d.effort !== undefined && d.effort !== '') params.effort = d.effort;
  if (d.worktree === true) params.worktree = true;
  return params;
}

/** The sentence for an engine refusal: the reason when there is one we know, otherwise the code. */
export function errorKey(code: string, reason: string | null = null): Key {
  switch (reason) {
    case 'handover.cannot_stop': return 'handover.err_cannot_stop';
    case 'handover.no_project': return 'handover.err_no_project';
    case 'handover.same_agent': return 'handover.err_same_agent';
    case 'handover.not_conversation': return 'handover.err_not_conversation';
    case 'handover.worktree_not_git': return 'handover.err_worktree_git';
    case 'handover.no_target': return 'handback.err_no_target';
    case 'gesture.repo_trust': return 'handover.err_trust';
    case 'cap.stop.not_yet': return 'handover.err_stop_not_yet';
    case 'handover.source_running': return 'handover.err_running';
    default: break;
  }
  switch (code) {
    case 'two_writers': return 'handover.err_running';
    case 'too_large': return 'handover.err_size';
    case 'not_found': return 'handover.err_gone';
    case 'capability_denied': return 'handover.err_denied';
    case 'adapter_unavailable': return 'handover.err_adapter';
    case 'rate_limited': return 'handover.err_rate';
    case 'bad_request': return 'handover.err_choice';
    default: return 'handover.err_generic';
  }
}

/** What the note was built from, when that is not the conversation Shelltown holds: said plainly in the dialog. */
export function contentNote(content: Prepared['content']): Key | null {
  return content === 'rollout' ? 'handover.content_rollout' : content === 'title_only' ? 'handover.content_title' : null;
}

/** The line a link shows on a conversation: "Handed over to Codex: Title" or "Continued from Claude: Title". */
export function linkLine(l: Pick<HandoverLink, 'direction' | 'agent' | 'title'>, t: (key: Key, params?: Record<string, string | number>) => string): string {
  return t(l.direction === 'to' ? 'handover.link_to' : 'handover.link_from', { agent: aiLabel(l.agent), title: l.title ?? t('card.untitled') });
}
