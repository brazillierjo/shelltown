import { describe, expect, it } from 'vitest';
import {
  CLAUDE_MODELS, MAX_NOTE_BYTES, NO_CODEX_MODELS, SECTIONS, choices, codexEffortOptions, codexEffortValue, codexModelOptions, codexModelValue, contentNote, createParams, effortsFor, errorKey, goalOf, linkLine, needsChoice, noteProblem, otherAgent, prepareParams, sectionAvailable,
  selectedSections, type CodexModels, type Prepared,
} from './handover-model.ts';
import { reasonCode } from '../core/util.ts';

const sections = (selected: readonly string[], available: readonly string[] = SECTIONS): Prepared['sections'] =>
  SECTIONS.map((id) => ({ id, available: available.includes(id), selected: selected.includes(id) }));
const base: Prepared = {
  note: 'n', sourceAgent: 'claude', sourceRunning: false, sourceCanStop: true, startsInProjectFolder: false, files: 1, checks: 0, partial: false,
  sections: sections(['files', 'checks', 'request', 'reply']), content: 'conversation', worktreeAvailable: true, worktreeNeedsApproval: false,
};

describe('handover model', () => {
  it('hands over to the other agent', () => {
    expect(otherAgent({ source: 'claude-spawned', provider: { kind: 'claude' }, experimental: false } as never)).toBe('codex');
    expect(otherAgent({ source: 'codex', provider: { kind: 'codex' }, experimental: false } as never)).toBe('claude');
    // A simulated Codex of the demo.
    expect(otherAgent({ source: 'demo', provider: { kind: 'simulation' }, experimental: true } as never)).toBe('claude');
  });

  it('refuses an empty or oversized note before sending it', () => {
    expect(noteProblem('  \n')).toBe('empty');
    expect(noteProblem('x'.repeat(MAX_NOTE_BYTES))).toBeNull();
    expect(noteProblem('x'.repeat(MAX_NOTE_BYTES + 1))).toBe('too_large');
    // Bytes, not characters: an accent takes two.
    expect(noteProblem('é'.repeat(MAX_NOTE_BYTES / 2 + 1))).toBe('too_large');
  });

  it('asks for a choice only when the source is working, and only offers stopping when Shelltown can', () => {
    expect(needsChoice(base)).toBe(false);
    expect(needsChoice({ ...base, sourceRunning: true })).toBe(true);
    expect(choices(base)).toEqual(['stop', 'keep']);
    expect(choices({ ...base, sourceCanStop: false })).toEqual(['keep']);
  });

  it('prepares the note for the chosen sections, objective and worktree, and lets the engine choose before anything is', () => {
    expect(prepareParams({ sessionId: 's', target: 'codex', objective: '  ', sections: null, worktree: false })).toEqual({ sessionId: 's', target: 'codex' });
    const p = prepareParams({ sessionId: 's', target: 'claude', objective: ' Fix it. ', sections: new Set(['request', 'files']), worktree: true });
    // The parts go out in the order of the note, whatever the order they were ticked in.
    expect(p).toEqual({ sessionId: 's', target: 'claude', objective: 'Fix it.', sections: ['files', 'request'], worktree: true });
    expect(prepareParams({ sessionId: 's', target: 'claude', objective: '', sections: new Set(), worktree: false }).sections).toEqual([]);
  });

  it('reads back which parts the note holds and whether Shelltown had anything for each', () => {
    const p: Prepared = { ...base, sections: sections(['request'], ['request', 'open']) };
    expect([...selectedSections(p)]).toEqual(['request']);
    expect(sectionAvailable(p, 'open')).toBe(true);
    expect(sectionAvailable(p, 'notes')).toBe(false);
  });

  it('keeps the first line of the next step as the goal the notices show', () => {
    expect(goalOf('\n  Review the cache.  \nthen fix')).toBe('Review the cache.');
    expect(goalOf('  ')).toBeUndefined();
    expect(goalOf('x'.repeat(500))).toHaveLength(200);
  });

  it('offers the efforts of the chosen Codex model only', () => {
    const m: CodexModels = { available: true, models: [{ id: 'a', name: 'A', efforts: ['low', 'high'], defaultEffort: 'low' }, { id: 'b', name: 'B', efforts: ['medium'], defaultEffort: null }], defaultModel: 'a', defaultEffort: null };
    expect(effortsFor(m, 'b')).toEqual(['medium']);
    expect(effortsFor(m, '')).toEqual([]);
    expect(effortsFor(m, 'unknown')).toEqual([]);
    expect(effortsFor(NO_CODEX_MODELS, '')).toEqual([]);
  });

  it('shows the model and effort Codex really runs, never an empty default while it lists models (issue 104)', () => {
    const m: CodexModels = { available: true, models: [{ id: 'a', name: 'A', efforts: ['low', 'high'], defaultEffort: 'low' }, { id: 'b', name: 'B', efforts: ['medium', 'high'], defaultEffort: null }], defaultModel: 'b', defaultEffort: 'high' };
    expect(codexModelOptions(m, 'Default')).toEqual([['a', 'A'], ['b', 'B']]);
    expect(codexModelOptions(NO_CODEX_MODELS, 'Default')).toEqual([['', 'Default']]);
    expect(codexModelValue(m, '')).toBe('b');
    expect(codexModelValue(m, 'a')).toBe('a');
    expect(codexEffortOptions(m, 'a', (e) => e.toUpperCase(), 'Default')).toEqual([['low', 'LOW'], ['high', 'HIGH']]);
    expect(codexEffortOptions(NO_CODEX_MODELS, '', (e) => e, 'Default')).toEqual([['', 'Default']]);
    // The configured effort when the model supports it, else the model's own, else its first; a choice the model supports wins.
    expect(codexEffortValue(m, 'a', '')).toBe('high');
    expect(codexEffortValue({ ...m, defaultEffort: null }, 'a', '')).toBe('low');
    expect(codexEffortValue({ ...m, defaultEffort: null }, 'b', '')).toBe('medium');
    expect(codexEffortValue(m, 'b', 'medium')).toBe('medium');
    expect(codexEffortValue(m, 'b', 'ultra')).toBe('high');
    expect(codexEffortValue(NO_CODEX_MODELS, '', '')).toBe('');
  });

  it('sends the reviewed note as the prompt and never a permission mode', () => {
    const p = createParams({ projectId: 'prj_1', sessionId: 'ses_1', target: 'codex', note: 'the note', model: '', choice: null, key: 'k-1' });
    expect(p).toEqual({ source: 'codex', idempotencyKey: 'k-1', projectId: 'prj_1', prompt: 'the note', handover: { from: 'ses_1' } });
    expect('permissionMode' in p).toBe(false);
    const c = createParams({ projectId: 'prj_1', sessionId: 'ses_2', target: 'claude', note: 'n', model: 'sonnet', choice: 'stop', key: 'k-2' });
    expect(c).toMatchObject({ source: 'claude-spawned', model: 'sonnet', handover: { from: 'ses_2', whileSourceRuns: 'stop' } });
    expect(createParams({ projectId: 'p', sessionId: 's', target: 'claude', note: 'n', model: '', choice: 'keep', key: 'k' }).model).toBeUndefined();
    expect(CLAUDE_MODELS[0]).toBe('');
  });

  it('sends the Codex model and effort, the worktree and the goal only when they were chosen', () => {
    const p = createParams({ projectId: 'p', sessionId: 's', target: 'codex', note: 'n', model: 'gpt-x', effort: 'high', worktree: true, goal: 'Review it', choice: null, key: 'k' });
    expect(p).toMatchObject({ source: 'codex', model: 'gpt-x', effort: 'high', worktree: true, handover: { from: 's', goal: 'Review it' } });
    const plain = createParams({ projectId: 'p', sessionId: 's', target: 'codex', note: 'n', model: '', effort: '', worktree: false, goal: '', choice: null, key: 'k' });
    expect('model' in plain || 'effort' in plain || 'worktree' in plain).toBe(false);
    expect('goal' in (plain.handover as object)).toBe(false);
    // Claude Code has no effort in a handover: it is not sent.
    expect('effort' in createParams({ projectId: 'p', sessionId: 's', target: 'claude', note: 'n', model: '', effort: 'high', choice: null, key: 'k' })).toBe(false);
  });

  it('maps each refusal to a sentence', () => {
    expect(errorKey('two_writers')).toBe('handover.err_running');
    expect(errorKey('too_large')).toBe('handover.err_size');
    expect(errorKey('capability_denied')).toBe('handover.err_denied');
    expect(errorKey('whatever')).toBe('handover.err_generic');
    expect(errorKey('not_found')).toBe('handover.err_gone');
    expect(errorKey('bad_request')).toBe('handover.err_choice');
    // The reason wins over the code.
    expect(errorKey('capability_denied', 'handover.cannot_stop')).toBe('handover.err_cannot_stop');
    expect(errorKey('capability_denied', 'handover.no_project')).toBe('handover.err_no_project');
    expect(errorKey('capability_denied', 'handover.same_agent')).toBe('handover.err_same_agent');
    expect(errorKey('capability_denied', 'handover.worktree_not_git')).toBe('handover.err_worktree_git');
    expect(errorKey('capability_denied', 'handover.no_target')).toBe('handback.err_no_target');
    expect(errorKey('capability_denied', 'gesture.repo_trust')).toBe('handover.err_trust');
    expect(errorKey('capability_denied', 'cap.stop.not_yet')).toBe('handover.err_stop_not_yet');
    expect(errorKey('capability_denied', 'unknown.reason')).toBe('handover.err_denied');
    expect(reasonCode(new Error(JSON.stringify({ code: 'capability_denied', reason: { code: 'handover.same_agent', text: 'x' } })))).toBe('handover.same_agent');
    expect(reasonCode(new Error('not json'))).toBeNull();
    expect(reasonCode(new Error(JSON.stringify({ code: 'x', reason: null })))).toBeNull();
  });

  it('says plainly when the note was not built from the conversation Shelltown holds', () => {
    expect(contentNote('conversation')).toBeNull();
    expect(contentNote('rollout')).toBe('handover.content_rollout');
    expect(contentNote('title_only')).toBe('handover.content_title');
  });

  it('words the link on each side', () => {
    const t = (key: string, p?: Record<string, string | number>): string => (p === undefined ? key : `${key}|${p.agent}|${p.title}`);
    expect(linkLine({ direction: 'to', agent: 'codex', title: 'Cache' }, t as never)).toBe('handover.link_to|Codex|Cache');
    expect(linkLine({ direction: 'from', agent: 'claude', title: null }, t as never)).toBe('handover.link_from|Claude Code|card.untitled');
  });
});
