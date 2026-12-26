import { describe, expect, it } from 'vitest';
import type { JournalEntry } from '../../../shared/protocol/protocol.d.ts';
import { copyText, entryText, filterEntries, JOURNAL_KINDS, JournalStore, KEEP, summary, windowRange, type JournalKind } from './journal-model.ts';

const e = (id: number, o: Partial<JournalEntry> = {}): JournalEntry => ({ id, at: 1_700_000_000_000 + id, kind: 'tool', title: 'Bash', status: 'done', input: 'npm test', output: null, durationMs: null, ...o });
const all = new Set<JournalKind>(JOURNAL_KINDS);

describe('JournalStore', () => {
  it('adds, updates by number, recognises a duplicate', () => {
    const s = new JournalStore();
    s.reset([e(1), e(2)]);
    expect(s.put(e(3))).toBe('added');
    expect(s.put(e(3))).toBe('same');
    expect(s.put(e(2, { status: 'failed' }))).toBe('updated');
    expect(s.entries[1].status).toBe('failed');
    expect(s.entries.map((x) => x.id)).toEqual([1, 2, 3]);
  });
  it('reports a gap in the numbers', () => {
    const s = new JournalStore();
    s.reset([e(1)]);
    expect(s.put(e(5))).toBe('gap');
  });
  it('ignores a line older than the first one kept', () => {
    const s = new JournalStore();
    s.reset([e(10), e(11)]);
    expect(s.put(e(3))).toBe('old');
  });
  it('keeps only the latest lines', () => {
    const s = new JournalStore();
    s.reset([]);
    for (let i = 1; i <= KEEP + 50; i++) s.put(e(i));
    expect(s.length).toBe(KEEP);
    expect(s.entries[0].id).toBe(51);
    expect(s.put(e(60, { status: 'x' }))).toBe('updated');
  });
});

describe('filters and search', () => {
  const list = [e(1, { kind: 'hook', title: 'PreToolUse', input: null }), e(2, { kind: 'state', title: 'idle', input: 'tool → idle' }), e(3, { input: 'git status' }), e(4, { kind: 'message', title: 'assistant', input: 'Voici le Résultat' })];
  it('filters by type', () => {
    expect(filterEntries(list, new Set<JournalKind>(['tool', 'state']), '').map((x) => x.id)).toEqual([2, 3]);
    expect(filterEntries(list, new Set<JournalKind>(), '')).toEqual([]);
  });
  it('searches case-insensitively, across all fields', () => {
    expect(filterEntries(list, all, 'résultat').map((x) => x.id)).toEqual([4]);
    expect(filterEntries(list, all, 'pretool').map((x) => x.id)).toEqual([1]);
    expect(filterEntries(list, all, '  GIT ').map((x) => x.id)).toEqual([3]);
  });
});

describe('text', () => {
  it('summarises on one line and copies in full', () => {
    const t = e(1, { input: 'a\n\n b', output: 'ok\nfin', durationMs: 1500 });
    expect(summary(t)).toBe('a b');
    expect(entryText(t)).toContain('1.50 s');
    expect(entryText(t)).toContain('> a');
    expect(entryText(t)).toContain('< ok');
    expect(copyText([t, e(2)]).split('\n\n').length).toBe(2);
  });
});

describe('window', () => {
  it('mounts the visible lines plus a margin, clamped', () => {
    expect(windowRange(0, 240, 0)).toEqual({ first: 0, last: -1 });
    expect(windowRange(0, 240, 10_000)).toEqual({ first: 0, last: 18 });
    const r = windowRange(24_000, 240, 10_000);
    expect(r.first).toBe(992);
    expect(r.last).toBe(1018);
    expect(windowRange(1e9, 240, 50).last).toBe(49);
  });
});
