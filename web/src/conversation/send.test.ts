import { describe, expect, it } from 'vitest';
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { t } from '../core/i18n.ts';
import { feedback, replyNote, whyNotReply } from '../ui/quick.ts';
import { codexBusy, resumeError, resumeSession, errorCode, replyKind, restoreAfterFailure, sendMessage, startedIn } from './send.ts';
import { P } from './page-strings.ts';

const cap = (allowed: boolean, modes: string[] = [], reason: string | null = null) => ({ allowed, modes, reason: reason === null ? null : { code: 'x', text: reason } });
const session = (reply: ReturnType<typeof cap>, permissionMode: string | null = null): Session => ({ id: 's1', title: 'T', permissionMode, capabilities: { canReply: reply } }) as unknown as Session;
const fake = (result: object): { client: Client; calls: { method: string; params: unknown }[] } => {
  const calls: { method: string; params: unknown }[] = [];
  return { calls, client: { request: async (method: string, params: unknown) => { calls.push({ method, params }); return result; } } as unknown as Client };
};

describe('quick message', () => {
  it('goes through session.send with the idempotency key', async () => {
    const { client, calls } = fake({ messageId: 'm', delivery: 'queued', warnings: [] });
    const r = await sendMessage(client, session(cap(true, ['direct'])), 'salut', []);
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({ method: 'session.send', params: { sessionId: 's1', text: 'salut', attachments: [] } });
    expect((calls[0].params as { clientMessageId: string }).clientMessageId.length).toBeGreaterThanOrEqual(8);
    expect(r).toEqual({ delivery: 'queued', notes: [] });
  });
  it('keeps the warnings the engine sends, neutralised', async () => {
    const r = await sendMessage(fake({ delivery: 'started', warnings: [{ code: 'autre', text: 'b\u001b[31m' }] }).client, session(cap(true)), 'a', []);
    expect(r.notes).toEqual(['b']);
  });
  it('lets the failure bubble up', async () => {
    const client = { request: async () => { throw new Error('non'); } } as unknown as Client;
    await expect(sendMessage(client, session(cap(true)), 'a', [])).rejects.toThrow();
  });
  it('explains why writing is not possible', () => {
    expect(whyNotReply(session(cap(true)))).toBeNull();
    expect(whyNotReply(session(cap(false, [], 'Lecture seule')))).toBe('Lecture seule');
    expect(replyNote(session(cap(false)))).toBeNull();
    expect(replyNote(session(cap(true, ['direct']), 'bypassPermissions'))).toBeNull();
  });
  it('discreet feedback: sent, waiting for the agent, submitted', () => {
    expect(feedback('started').label).toBe(t('quick.sent'));
    expect(feedback('queued').label).toBe(t('quick.queued'));
    expect(feedback('unconfirmed').detail).toBe(t('quick.submitted_no_evidence'));
    expect(feedback('failed').tone).toBe('bad');
  });
});

describe('a send that fails keeps the message and its key', () => {
  const keysSent: string[] = [];
  const flaky = (fail: () => boolean): Client => ({ request: async (_m: string, p: { clientMessageId: string }) => { keysSent.push(p.clientMessageId); if (fail()) throw new Error('link cut'); return { delivery: 'started', warnings: [] }; } }) as unknown as Client;
  const s = session(cap(true, ['direct']));
  const other = { ...s, id: 's2' };

  it('retries the same message with the same key, from any surface, until the engine accepts it', async () => {
    keysSent.length = 0;
    let down = true;
    const client = flaky(() => down);
    await expect(sendMessage(client, s, 'retry me', ['m1'])).rejects.toThrow(); // a review request
    down = false;
    await sendMessage(client, s, 'retry me', ['m1']); // the quick plate, same words
    expect(keysSent).toHaveLength(2);
    expect(keysSent[1]).toBe(keysSent[0]);
    await sendMessage(client, s, 'retry me', ['m1']); // delivered: the same words again are a new message
    expect(keysSent[2]).not.toBe(keysSent[0]);
  });
  it('takes a new key as soon as the message is not the same', async () => {
    keysSent.length = 0;
    const client = flaky(() => true);
    for (const [sess, text, att] of [[s, 'a', ['m1']], [s, 'a!', ['m1']], [s, 'a!', ['m1', 'm2']], [other, 'a!', ['m1', 'm2']]] as [Session, string, string[]][]) {
      await expect(sendMessage(client, sess, text, att)).rejects.toThrow();
    }
    expect(new Set(keysSent).size).toBe(4);
  });
  it('the same words sent while the first are still on their way are a second message', async () => {
    keysSent.length = 0;
    let release: () => void = () => undefined;
    const gate = new Promise<void>((r) => { release = r; });
    const client = { request: async (_m: string, p: { clientMessageId: string }) => { keysSent.push(p.clientMessageId); await gate; return { delivery: 'started', warnings: [] }; } } as unknown as Client;
    const first = sendMessage(client, s, 'twice', []);
    const second = sendMessage(client, s, 'twice', []);
    release();
    await Promise.all([first, second]);
    expect(keysSent[1]).not.toBe(keysSent[0]);
  });
  it('gives the text back in front of what was typed in the meantime', () => {
    expect(restoreAfterFailure('', 'lost')).toBe('lost');
    expect(restoreAfterFailure('  ', 'lost')).toBe('lost');
    expect(restoreAfterFailure('next', 'lost')).toBe('lost\nnext');
    expect(restoreAfterFailure('lost and more', 'lost')).toBe('lost and more');
  });
});

describe('Continue in Shelltown (decision 0025)', () => {
  const started = (reply: ReturnType<typeof cap>, resume: ReturnType<typeof cap>, app: string | null = 'claude_desktop'): Session =>
    ({ id: 's1', title: 'T', permissionMode: 'manual', provider: { app }, capabilities: { canReply: reply, canResume: resume } }) as unknown as Session;
  const idle = started(cap(true, ['takeover'], 'x'), cap(true, ['takeover']));
  // No mailbox (decision 0030): while another application has a process, nothing can be sent.
  const open = started(cap(false, [], 'cap.reply.elsewhere'), cap(false, [], 'Encore ouverte ailleurs'));

  it('tells how a message reaches the session from the modes the engine declares', () => {
    expect(replyKind(session(cap(true, ['direct'])))).toBe('direct');
    expect(replyKind(session(cap(true, ['simulated'])))).toBe('direct');
    expect(replyKind(session(cap(true, ['resume'])))).toBe('direct');
    expect(replyKind(idle)).toBe('takeover');
    expect(replyKind(open)).toBe('none');
    expect(replyKind(session(cap(false, [], 'Lecture seule')))).toBe('none');
  });
  it('a session still open elsewhere has no quick message and says why; one that can be continued says so', () => {
    expect(whyNotReply(open)).toBe('cap.reply.elsewhere');
    expect(replyNote(open)).toBeNull();
    expect(whyNotReply(idle)).toBeNull();
    expect(replyNote(idle)?.label).toBe(P('continueSend'));
  });
  it('a send never carries a `via`: there is no mailbox', async () => {
    const plain = fake({ delivery: 'started', warnings: [] });
    await sendMessage(plain.client, idle, 'salut', []);
    expect(plain.calls[0].params).not.toHaveProperty('via');
  });
  it('continuing asks session.resume with a key, and nothing else', async () => {
    const { client, calls } = fake({ sessionId: 's1', createdCopy: false, copiedFrom: null });
    await resumeSession(client, idle);
    expect(calls).toHaveLength(1);
    expect(calls[0].method).toBe('session.resume');
    expect(calls[0].params).toMatchObject({ sessionId: 's1' });
    expect(Object.keys(calls[0].params as object).sort()).toEqual(['idempotencyKey', 'sessionId']);
    expect(((calls[0].params as { idempotencyKey: string }).idempotencyKey).length).toBeGreaterThanOrEqual(8);
  });
  it('a second click after the takeover is a success, a refusal while Desktop holds it is not', async () => {
    const refuse = (source: string): Client => ({ model: { sessions: new Map([['s1', { source }]]) }, request: async () => { throw new Error(JSON.stringify({ code: 'two_writers' })); } }) as unknown as Client;
    await expect(resumeSession(refuse('claude-spawned'), idle)).resolves.toBeUndefined();
    await expect(resumeSession(refuse('claude-local'), idle)).rejects.toThrow();
  });
  it('says in plain words why it did not continue', () => {
    const err = (code: string): Error => new Error(JSON.stringify({ code }));
    expect(errorCode(err('two_writers'))).toBe('two_writers');
    expect(errorCode(new Error('plain'))).toBe('error');
    expect(resumeError(err('two_writers'))).toBe(P('continueTwoWriters'));
    expect(resumeError(new Error(JSON.stringify({ code: 'two_writers', reason: { code: 'cap.resume.codex_elsewhere' } })))).toBe(P('continueTwoWritersCodex'));
    // Only that refusal is tried again once the thread is quiet (issue 123).
    expect(codexBusy(new Error(JSON.stringify({ code: 'two_writers', reason: { code: 'cap.resume.codex_elsewhere' } })))).toBe(true);
    expect(codexBusy(new Error(JSON.stringify({ code: 'two_writers', reason: { code: 'cap.resume.elsewhere' } })))).toBe(false);
    expect(resumeError(err('adapter_unavailable'))).toBe(P('continueUnchecked'));
    expect(resumeError(err('provider_error'))).toBe(P('continueFailed'));
    expect(resumeError(new Error('cut'))).toBe(P('continueFailed'));
    expect(resumeError(err('provider_error'), false)).toBe(P('resumeFailed'));
    // The engine's own reason wins over a generic sentence: a folder gone, a CLI that cannot be used.
    const because = (code: string, text: string): Error => new Error(JSON.stringify({ code, reason: { code: 'x', text } }));
    expect(resumeError(because('not_found', 'The folder is gone'), false)).toBe('The folder is gone');
    expect(resumeError(because('adapter_unavailable', 'Not the signed program'))).toBe('Not the signed program');
  });
  it('names where the conversation began', () => {
    expect(startedIn(idle)).toBe(P('startedDesktop'));
    expect(startedIn(started(cap(true, ['takeover']), cap(true, ['takeover']), 'terminal'))).toBe(P('startedTerminal'));
    expect(startedIn(started(cap(true, ['takeover']), cap(true, ['takeover']), null))).toBe(P('startedElsewhere'));
  });
});
