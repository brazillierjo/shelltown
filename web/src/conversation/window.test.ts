import fs from 'node:fs';
import { describe, expect, it } from 'vitest';
import type { PermissionSummary, Session } from '../../../shared/protocol/protocol.d.ts';
import { MAX_IMAGES, MAX_IMAGES_BYTES, imageVerdict } from './attach.ts';
import { continuesWhenFree, hasTerminal, notchRequestOf, placardFor } from './placard-model.ts';
import { heldFact, hintsFor, modeCycles, modeFact, modelFact, screenOf } from './statusbar.ts';
import { outboxLines } from './outbox.ts';

const cap = (allowed: boolean, modes: string[] = [], code: string | null = null) => ({ allowed, modes, reason: code === null ? null : { code, text: code } });
const session = (over: Record<string, unknown> = {}, caps: Record<string, unknown> = {}): Session => ({
  id: 's1', source: 'claude-spawned', title: 'T', state: 'idle', roomId: 'rom_a', archived: false,
  provider: { kind: 'claude', sessionId: null, version: null, entry: 'interactive', app: null },
  terminal: { available: true, level: 'none', reason: null, commandActive: false, external: { mode: 'none', reason: null } },
  capabilities: { canReply: cap(true, ['direct']), canResume: cap(false, [], 'cap.resume.alive'), ...caps },
  model: null, context: null, cost: null,
  ...over,
}) as unknown as Session;
const hosted = (screen?: string, extra: Record<string, unknown> = {}): Record<string, unknown> => ({ terminal: { available: true, level: 'live_screen', reason: null, commandActive: false, external: { mode: 'none', reason: null }, hosted: true, ...(screen === undefined ? {} : { screen }), ...extra } });

describe('the window body', () => {
  it('finds the request the notch shows among the open permissions (the engine sends no permissionId with a terminal dialog)', () => {
    const p = (id: string, sessionId: string, state: string) => ({ id, sessionId, state }) as unknown as PermissionSummary;
    expect(notchRequestOf('s1', [p('prm_a', 's2', 'pending'), p('prm_b', 's1', 'resolved'), p('prm_c', 's1', 'pending')])).toBe('prm_c');
    expect(notchRequestOf('s1', [p('prm_b', 's1', 'resolved')])).toBeNull();
  });
  it('shows the terminal only while a hosted process has a screen', () => {
    expect(hasTerminal(session(hosted('idle')))).toBe(true);
    expect(hasTerminal(session(hosted()))).toBe(false);
    expect(hasTerminal(session())).toBe(false);
  });
  it('a hosted session without a process offers Resume when the engine allows it', () => {
    expect(placardFor(session(hosted(), { canResume: cap(true, ['in_place']) }))).toMatchObject({ kind: 'stopped', action: 'resume' });
    expect(placardFor(session(hosted(), { canResume: cap(false, [], 'x') }))).toMatchObject({ kind: 'stopped', action: null });
  });
  it('a session started elsewhere and closed there is continued in Shelltown', () => {
    expect(placardFor(session({ source: 'claude-local' }, { canReply: cap(true, ['takeover']), canResume: cap(true, ['takeover']) }))).toMatchObject({ kind: 'takeover', action: 'continue' });
  });
  it('a session still open elsewhere keeps the button, which reports two writers', () => {
    expect(placardFor(session({ source: 'claude-local' }, { canReply: cap(false, [], 'cap.reply.elsewhere'), canResume: cap(false, [], 'cap.resume.elsewhere') }))).toMatchObject({ kind: 'elsewhere', action: 'takeHere', reason: 'cap.resume.elsewhere' });
    // Open elsewhere while it is looked at here: it continues here by itself once free, never from a placard seen for the first time.
    const free = placardFor(session({ source: 'claude-local' }, { canReply: cap(true, ['takeover']), canResume: cap(true, ['takeover']) }));
    expect(continuesWhenFree('elsewhere', free)).toBe(true);
    expect(continuesWhenFree(null, free)).toBe(false);
    expect(continuesWhenFree('takeover', free)).toBe(false);
    // A conversation Shelltown stepped aside for comes back the same way (its own terminal, resumed).
    expect(continuesWhenFree('elsewhere', placardFor(session(hosted(), { canResume: cap(true, ['in_place']) })))).toBe(true);
    expect(continuesWhenFree('elsewhere', placardFor(session(hosted(), { canResume: cap(false, [], 'x') })))).toBe(false);
  });
  it('an archived session is brought back by resuming it', () => {
    expect(placardFor(session({ archived: true }, { canResume: cap(true, ['in_place'], 'cap.resume.unarchive') }))).toMatchObject({ kind: 'archived', action: 'resume' });
  });
  it('a meeting participant resumes on its own', () => {
    expect(placardFor(session({}, { canResume: cap(true, ['in_place']) }), true)).toMatchObject({ kind: 'meeting', action: 'resume' });
  });
});

describe('images on a terminal', () => {
  const png = { type: 'image/png', size: 1000 };
  it('go to a hosted Claude Code only, four image types, 10 MB each, 8 images and 20 MB at most', () => {
    expect(imageVerdict(session(hosted('idle')), [png])).toBe('ok');
    expect(imageVerdict(session({ source: 'codex', ...hosted('idle') }), [png])).toBe('codex');
    // Codex known by its provider, and the demo's simulated Codex.
    const byProvider = session({ source: 'discussion', provider: { kind: 'codex', sessionId: null, version: null, entry: 'interactive', app: 'terminal' }, ...hosted('idle') });
    expect(imageVerdict(byProvider, [png])).toBe('codex');
    expect(imageVerdict(session({ source: 'demo', experimental: true, ...hosted('idle') }), [png])).toBe('codex');
    expect(imageVerdict(session(), [png])).toBe('notHosted');
    expect(imageVerdict(session(hosted('idle')), [png, { type: 'application/pdf', size: 10 }])).toBe('notImage');
    expect(imageVerdict(session(hosted('idle')), [{ type: 'image/gif', size: 11 * 1024 * 1024 }])).toBe('tooBig');
    const nine = { type: 'image/jpeg', size: 9 * 1024 * 1024 };
    expect(imageVerdict(session(hosted('idle')), [nine, nine])).toBe('ok');
    expect(imageVerdict(session(hosted('idle')), [nine, nine, nine])).toBe('tooBig');
    expect(imageVerdict(session(hosted('idle')), Array.from({ length: 8 }, () => png))).toBe('ok');
    expect(imageVerdict(session(hosted('idle')), Array.from({ length: 9 }, () => png))).toBe('tooMany');
  });
  it('are bounded as the engine bounds one paste (issue 156)', () => {
    const rust = fs.readFileSync(new URL('../../../engine/shelltown-engine/src/sessions.rs', import.meta.url), 'utf8');
    const value = (name: string): number => {
      const m = new RegExp(`pub const ${name}: usize = ([^;]+);`).exec(rust);
      if (m === null) throw new Error(`${name} not found`);
      return m[1].split('*').reduce((n, f) => n * Number(f.trim()), 1);
    };
    expect(MAX_IMAGES).toBe(value('MAX_ATTACHMENTS'));
    expect(MAX_IMAGES_BYTES).toBe(value('MAX_ATTACHMENT_BYTES'));
  });
});

describe('the status bar', () => {
  it('says working while a turn runs, even when the screen shows no "esc to interrupt" (Claude Code 2.1.292 with a status line)', () => {
    expect(screenOf(session({ state: 'working', ...hosted('idle') }))).toBe('busy');
    expect(screenOf(session({ state: 'tool', ...hosted('unknown') }))).toBe('busy');
    expect(screenOf(session({ state: 'idle', ...hosted('idle') }))).toBe('idle');
    expect(screenOf(session({ state: 'waiting_permission', ...hosted('dialog') }))).toBe('dialog');
    expect(screenOf(session({ state: 'working', ...hosted('typing') }))).toBe('typing');
  });
  it('offers the image hint only where an image can go', () => {
    expect(hintsFor(session(hosted('idle')))).toEqual(['leave', 'drop']);
    expect(hintsFor(session({ source: 'codex', ...hosted('idle') }))).toEqual(['leave']);
  });
  it('names the mode in one word, the CLI\'s own, Bypass and Full access apart (issue #73)', () => {
    expect(modeFact(session({ permissionMode: 'manual', codexMode: null }))).toEqual({ text: 'Ask', risky: false });
    expect(modeFact(session({ permissionMode: 'bypassPermissions', codexMode: null }))).toEqual({ text: 'Bypass', risky: true });
    expect(modeFact(session({ source: 'codex', permissionMode: 'unknown', codexMode: 'full-access' }))).toEqual({ text: 'Full access', risky: true });
    expect(modeFact(session({ source: 'codex', permissionMode: null, codexMode: 'workspace' }))).toEqual({ text: 'Default', risky: false });
    expect(modeFact(session({ permissionMode: 'unknown', codexMode: null }))).toBeNull();
    expect(modeFact(session({ permissionMode: null, codexMode: null }))).toBeNull();
    // A click on the mode asks Claude Code for the next one (issue 122); Codex has no such key.
    expect(modeCycles(session({ permissionMode: 'manual', codexMode: null }))).toBe(true);
    expect(modeCycles(session({ source: 'codex', permissionMode: null, codexMode: 'workspace' }))).toBe(false);
    expect(modeCycles(session({ permissionMode: null, codexMode: null }))).toBe(false);
  });
  it('says why the mode is the cautious one rather than the default, the approval as the way out (issue 152)', () => {
    const held = (over: Record<string, unknown> = {}): Session => session({ projectId: 'prj_1', permissionMode: 'manual', codexMode: null, modeHeld: 'repo', ...over });
    expect(heldFact(held(), 'unreviewed')).toEqual({ text: 'Repository not approved', approve: true });
    expect(heldFact(held({ permissionMode: 'plan' }), 'changed')).toEqual({ text: 'Repository not approved', approve: true });
    expect(heldFact(held(), 'approved')).toEqual({ text: 'Approved: for new conversations', approve: false });
    expect(heldFact(held({ modeHeld: 'discussion', projectId: null }), null)).toEqual({ text: "Discussions don't use the default mode", approve: false });
    expect(heldFact(held({ modeHeld: 'elsewhere' }), 'approved')).toEqual({ text: 'Outside the approved folder', approve: false });
    // Codex: the same line beside its Default.
    expect(heldFact(held({ source: 'codex', permissionMode: null, codexMode: 'workspace' }), 'unreviewed')?.approve).toBe(true);
    expect(heldFact(held({ source: 'codex', permissionMode: null, codexMode: 'read-only' }), 'unreviewed')?.approve).toBe(true);
    // Nothing once the default applied, or once the person left the cautious mode in the terminal.
    expect(heldFact(held({ modeHeld: null }), 'unreviewed')).toBeNull();
    expect(heldFact(held({ permissionMode: 'acceptEdits' }), 'unreviewed')).toBeNull();
    expect(heldFact(held({ source: 'codex', permissionMode: null, codexMode: 'full-access' }), 'unreviewed')).toBeNull();
    expect(heldFact(held({ permissionMode: 'bypassPermissions' }), 'unreviewed')).toBeNull();
  });
  it('says nothing about the model while it is unknown', () => {
    expect(modelFact(session())).toBeNull();
  });
  it('gives the model and the context in a few characters, the cost only in the tooltip', () => {
    const f = modelFact(session({ model: { id: 'm', label: 'Sonnet' }, context: { usedTokens: 1, maxTokens: null, percent: 41.6, exact: true, source: 'statusline' }, cost: { usd: 1.5, estimated: true, source: 'statusline', asOf: 0 } }));
    expect(f?.text).toBe('Sonnet · 42 %');
    expect(f?.title).toContain('1.50');
    expect(f?.text).not.toContain('1.50');
  });
});

describe('the outbox in the strip', () => {
  const item = (messageId: string, state: 'queued' | 'unconfirmed' | 'failed', over: Record<string, unknown> = {}) => ({ messageId, text: `text ${messageId}`, truncated: false, attachments: 0, at: 0, state, maybeDelivered: false, ...over });
  const calls: string[] = [];
  const g = { retry: (id: string, force: boolean) => { calls.push(`retry ${id} ${force}`); }, discard: (id: string) => { calls.push(`discard ${id}`); }, toggle: () => { calls.push('toggle'); } };
  it('is empty when nothing is held', () => {
    expect(outboxLines([], false, g)).toEqual([]);
  });
  it('one queued message says its words, several are a count that opens the list', () => {
    expect(outboxLines([item('a', 'queued')], false, g)).toHaveLength(1);
    expect(outboxLines([item('a', 'queued'), item('b', 'queued')], false, g)).toHaveLength(1);
    expect(outboxLines([item('a', 'queued'), item('b', 'queued')], true, g)).toHaveLength(3);
  });
  it('a failed message offers Send again; one that may already be delivered asks before sending it again', () => {
    calls.length = 0;
    const [plain] = outboxLines([item('f', 'failed')], false, g);
    const [maybe] = outboxLines([item('m', 'failed', { maybeDelivered: true })], false, g);
    plain.actions?.[0].run();
    maybe.actions?.[0].run();
    maybe.actions?.[1].run();
    expect(calls).toEqual(['retry f false', 'retry m true', 'discard m']);
    expect(maybe.tone).toBe('bad');
  });
  it('keeps the text plain and on one line', () => {
    const [l] = outboxLines([item('x', 'unconfirmed', { text: 'a\u001b[31m\nb  <b>c</b>' })], false, g);
    expect(l.text).toContain('a b <b>c</b>');
    expect(l.text).not.toContain('\u001b');
  });
});
