import type { Ai } from '../core/ai.ts';
import { describe, expect, it } from 'vitest';
import { errorCode } from '../conversation/send.ts';
import { afterFailure, awaitGesture, canCreate, cliMissing, failureOf, folderAfter, gestureOutcome, isAwaited, missedAnswer, pickedFolder, remembered, startFlow, worktreeOffer } from './new-session-model.ts';

const fresh = (): string => 'k2';
const gesture = (id: string, state: string, sessionId: string | null = null) => ({ name: 'gesture.updated', data: { gesture: { id, state, sessionId } } });

describe('folders joining the New session dialog', () => {
  it('keeps the folder chosen when another one appears', () => {
    expect(folderAfter(['a', 'b', 'c'], 'b')).toBe('b');
  });
  it('falls back to the first folder when the chosen one is gone, none without folders', () => {
    expect(folderAfter(['a'], 'x')).toBe('a');
    expect(folderAfter([], 'x')).toBe('');
  });
  it('shows the folder picked on the notch, new or already listed: the one the engine just marked chosen', () => {
    expect(pickedFolder([{ id: 'a', lastActiveAt: 100 }, { id: 'b', lastActiveAt: 900 }, { id: 'c', lastActiveAt: null }])).toBe('b');
    expect(pickedFolder([{ id: 'c', lastActiveAt: null }])).toBeNull();
  });
});

describe('the Create button and its idempotency key', () => {
  it('waits for the notch: Create stays off and the key is kept', () => {
    const f = awaitGesture({ ...startFlow('k1'), sending: true }, { id: 'ges_1' });
    expect(canCreate(f)).toBe(false);
    expect(f.key).toBe('k1');
  });
  it('tells a refusal on the notch from an approval that could not be carried out, and a confirmation', () => {
    const f = awaitGesture(startFlow('k1'), { id: 'ges_1' });
    expect(gestureOutcome(f.gesture, gesture('ges_1', 'cancelled'))).toEqual({ kind: 'refused' });
    expect(gestureOutcome(f.gesture, gesture('ges_1', 'expired'))).toEqual({ kind: 'refused' });
    expect(gestureOutcome(f.gesture, gesture('ges_1', 'failed'))).toEqual({ kind: 'failed', reason: null });
    // Confirmed, then it could not be done: the engine says why.
    const failed = { name: 'gesture.updated', data: { gesture: { id: 'ges_1', state: 'failed', reason: { code: 'folder.gone', text: 'The folder is gone' } } } };
    expect(gestureOutcome(f.gesture, failed)).toEqual({ kind: 'failed', reason: 'The folder is gone' });
    expect(gestureOutcome(f.gesture, gesture('ges_1', 'confirmed'))).toEqual({ kind: 'confirmed', sessionId: null });
    expect(gestureOutcome(f.gesture, gesture('ges_1', 'confirmed', 'ses_9'))).toEqual({ kind: 'confirmed', sessionId: 'ses_9' });
    expect(gestureOutcome(f.gesture, gesture('ges_1', 'pending'))).toBeNull();
    expect(gestureOutcome(f.gesture, gesture('ges_2', 'cancelled'))).toBeNull();
    expect(gestureOutcome(startFlow('k1').gesture, gesture('ges_1', 'cancelled'))).toBeNull();
  });
  it('closes on the very session the approval created, never on another one that appears meanwhile', () => {
    const f = { ...awaitGesture(startFlow('k1'), { id: 'ges_1' }), created: 'ses_9' };
    expect(isAwaited(f, { id: 'ses_9' })).toBe(true);
    expect(isAwaited(f, { id: 'ses_other' })).toBe(false);
    expect(isAwaited(awaitGesture(startFlow('k1'), { id: 'ges_1' }), { id: 'ses_other' })).toBe(false);
  });
  it('frees Create with the same key when the notch answer was missed: reconnected, or past its expiry', () => {
    const f = awaitGesture(startFlow('k1'), { id: 'ges_1', expiresAt: 1000 });
    expect(missedAnswer(f, true, 500)).toBeNull();
    const gone = missedAnswer(f, false, 500);
    expect(gone?.key).toBe('k1');
    expect(gone !== null && canCreate(gone)).toBe(true);
    expect(missedAnswer(f, true, 1000)?.key).toBe('k1');
    expect(missedAnswer(awaitGesture(startFlow('k1'), { id: 'ges_1' }), true, 1e15)).toBeNull();
    expect(missedAnswer(startFlow('k1'), false, 0)).toBeNull();
    expect(missedAnswer({ ...f, created: 'ses_9' }, false, 500)).toBeNull();
  });
  it('keeps the key after no answer (it may have been created), a new one after a refusal', () => {
    expect(afterFailure(startFlow('k1'), 'timeout', fresh).key).toBe('k1');
    expect(afterFailure(startFlow('k1'), 'link_cut', fresh).key).toBe('k1');
    expect(afterFailure(startFlow('k1'), 'adapter_unavailable', fresh).key).toBe('k2');
    expect(canCreate(afterFailure({ ...startFlow('k1'), sending: true }, 'timeout', fresh))).toBe(true);
  });
});

describe('words of a failure', () => {
  it('tells a timeout and a cut link from a refusal', () => {
    expect(errorCode(new Error('timed out'))).toBe('timeout');
    expect(errorCode(new Error('link cut'))).toBe('link_cut');
    // The link went down while the request waited (core/client.ts): no answer, never a refusal, so the key is kept.
    expect(errorCode(new Error('link lost'))).toBe('link_cut');
    expect(afterFailure(startFlow('k1'), errorCode(new Error('link lost')), fresh).key).toBe('k1');
    // Only the client's own messages: never a name inherited from Object.prototype.
    expect(errorCode(new Error('toString'))).toBe('error');
    expect(failureOf(errorCode(new Error('timed out')), null, 'session.create', 'claude')).toEqual({ key: 'panel.engine_no_answer' });
    expect(failureOf('link_cut', null, 'meeting.create', 'claude')).toEqual({ key: 'panel.engine_no_answer' });
  });
  it('names the CLI that cannot start', () => {
    expect(failureOf('adapter_unavailable', null, 'session.create', 'codex')).toEqual({ key: 'panel.cli_unavailable', params: { cli: 'Codex' } });
    expect(failureOf('adapter_unavailable', null, 'meeting.create', 'claude')).toEqual({ key: 'panel.cli_unavailable', params: { cli: 'Claude Code' } });
    expect(failureOf('adapter_unavailable', null, 'project.add', null)).toEqual({ key: 'panel.this_engine_cannot_add_a' });
  });
  it('shows the reason the engine sent rather than a generic sentence', () => {
    const text = 'This folder is no longer there. Choose another one.';
    expect(failureOf('forbidden', text, 'session.create', 'claude')).toEqual({ text });
  });
  it('says a meeting subject is too long in words, not with the engine code', () => {
    expect(failureOf('too_large', null, 'meeting.create', 'claude')).toEqual({ key: 'meeting.err_subject_long' });
  });
});

describe('what each agent can do here', () => {
  const state = { claude: { found: true }, codex: { found: false }, codexOn: true };
  it('says an agent is missing before Create, never in the demo or before anything is known', () => {
    expect(cliMissing('codex', state, false)).toBe(true);
    expect(cliMissing('claude', state, false)).toBe(false);
    expect(cliMissing('codex', { ...state, codex: { found: true }, codexOn: false }, false)).toBe(true);
    expect(cliMissing('codex', state, true)).toBe(false);
    expect(cliMissing('codex', null, false)).toBe(false);
  });
  it('gives the worktree box its own reason with Codex', () => {
    expect(worktreeOffer('codex', 'git', 'approved')).toEqual({ ok: false, note: 'panel.worktree_codex' });
    expect(worktreeOffer('claude', 'git', 'approved')).toEqual({ ok: true, note: 'panel.a_working_copy_dedicated_to' });
    expect(worktreeOffer('claude', 'plain', 'not_applicable')).toEqual({ ok: false, note: 'panel.only_for_approved_git_repositories' });
  });
});

describe('the last choices of the New session dialog', () => {
  const last = { agent: 'codex', project: 'p2', claudeModel: 'opus', claudeEffort: 'high', codexModel: 'gpt-x', codexEffort: 'low' };
  const ok: { missing: (a: Ai) => boolean } = { missing: () => false };
  const run = (l = last, folders = ['p1', 'p2'], explicit: string | null = null, cli = ok) => remembered(l, ['claude', 'codex'], folders, explicit, cli, ['opus', 'sonnet'], ['low', 'high']);
  it('opens on the CLI, the folder and each CLI own model and effort', () => {
    expect(run()).toEqual({ agent: 'codex', folder: 'p2', claude: { model: 'opus', effort: 'high' }, codex: { model: 'gpt-x', effort: 'low' } });
  });
  it('starts from the Settings defaults when nothing was remembered', () => {
    expect(run({ agent: '', project: '', claudeModel: '', claudeEffort: '', codexModel: '', codexEffort: '' })).toEqual({ agent: 'claude', folder: null, claude: { model: null, effort: null }, codex: { model: null, effort: null } });
  });
  it('remembers "no folder", and falls back when the folder or the model is gone, or Codex is missing', () => {
    expect(run({ ...last, project: 'none' }).folder).toBe('');
    expect(run(last, ['p1']).folder).toBeNull();
    expect(run({ ...last, claudeModel: 'old', claudeEffort: 'max' }).claude).toEqual({ model: null, effort: null });
    expect(run(last, ['p2'], null, { missing: (a) => a === 'codex' }).agent).toBe('claude');
  });
  it('lets the project the dialog was opened from win', () => {
    expect(run(last, ['p1', 'p2'], 'p1').folder).toBe('p1');
  });
});
