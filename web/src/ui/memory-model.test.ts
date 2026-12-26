import fs from 'node:fs';
import { describe, expect, it } from 'vitest';
import type { MemoryEntry } from '../../../shared/protocol/protocol.d.ts';
import { countLabel, hasMemoryCabinet, isRecent, RECENT_MS } from '../pixel/memory-board.ts';
import { filterEntries, orderedProviders, shortWhen } from './memory-model.ts';

const entry = (over: Partial<MemoryEntry>): MemoryEntry => ({
  id: 'mem_1', provider: 'claude', title: 'Tests first', summary: 'Run the suite', type: 'feedback', text: 'Run the full suite before every push.', truncated: false,
  modifiedAt: 1, origin: { kind: 'claude_file', label: '.', path: null, threadId: null }, ...over,
});

describe('cabinet', () => {
  it('only in project rooms with a folder, or in the demo', () => {
    const r = { kind: 'project' as const, projectId: 'prj_a' };
    expect(hasMemoryCabinet(r, { kind: 'git' }, false)).toBe(true);
    expect(hasMemoryCabinet(r, { kind: 'folder' }, false)).toBe(true);
    expect(hasMemoryCabinet(r, { kind: 'virtual' }, false)).toBe(false);
    expect(hasMemoryCabinet(r, { kind: 'virtual' }, true)).toBe(true);
    expect(hasMemoryCabinet(r, undefined, false)).toBe(false);
    for (const kind of ['hotdesks', 'break', 'meeting'] as const) expect(hasMemoryCabinet({ kind, projectId: 'prj_a' }, { kind: 'git' }, true)).toBe(false);
    expect(hasMemoryCabinet({ kind: 'project', projectId: null }, { kind: 'git' }, false)).toBe(false);
  });
  it('recent means within a day; the count stays short', () => {
    expect(isRecent(1000, 1000 + RECENT_MS - 1)).toBe(true);
    expect(isRecent(1000, 1000 + RECENT_MS)).toBe(false);
    expect(isRecent(null, 5)).toBe(false);
    expect([0, 7, 99, 100, 5000].map(countLabel)).toEqual(['0', '7', '99', '99+', '99+']);
  });
});

describe('filter and search', () => {
  const list = [
    entry({ id: 'a' }),
    entry({ id: 'b', title: 'Release freeze', summary: 'Starts on the 20th', type: 'project', text: 'Only fixes land after that date.' }),
    entry({ id: 'c', provider: 'codex', title: 'cache', summary: 'Emptied on schema change', type: null, text: 'Add the schema version to the key.', origin: { kind: 'codex_thread', label: 'Fix the cache', path: null, threadId: 't' } }),
  ];
  it('by type: Codex memories have none, so any type filter hides them', () => {
    expect(filterEntries(list, 'all', '').map((e) => e.id)).toEqual(['a', 'b', 'c']);
    expect(filterEntries(list, 'project', '').map((e) => e.id)).toEqual(['b']);
    expect(filterEntries(list, 'user', '')).toEqual([]);
  });
  it('by words, in title, summary, text and origin, case-insensitively', () => {
    expect(filterEntries(list, 'all', 'FREEZE').map((e) => e.id)).toEqual(['b']);
    expect(filterEntries(list, 'all', 'schema key').map((e) => e.id)).toEqual(['c']);
    expect(filterEntries(list, 'all', 'fix the cache').map((e) => e.id)).toEqual(['c']);
    expect(filterEntries(list, 'all', 'nothing like this')).toEqual([]);
  });
  it('orders providers Claude then Codex', () => {
    const p = (provider: 'claude' | 'codex') => ({ provider, status: 'ok' as const, indexes: [], entries: [], truncated: false, skipped: 0 });
    expect(orderedProviders([p('codex'), p('claude')]).map((x) => x.provider)).toEqual(['claude', 'codex']);
  });
});

describe('untrusted text', () => {
  it('the panel never uses an HTML sink or builds a link: memory text is set with textContent only', () => {
    const src = fs.readFileSync(new URL('./memory.ts', import.meta.url), 'utf8');
    for (const sink of ['innerHTML', 'outerHTML', 'insertAdjacentHTML', 'createContextualFragment', 'document.write', 'DOMParser', "h('a'", 'href', 'markdown', 'eval(']) expect(src.includes(sink), sink).toBe(false);
  });
});

describe('memory dates', () => {
  const now = new Date(2026, 10, 11, 20, 30).getTime();
  it('say the time today, the day this year, the full date before', () => {
    expect(shortWhen(new Date(2026, 10, 11, 9, 5).getTime(), now, 'en-GB')).toBe('09:05');
    expect(shortWhen(new Date(2026, 2, 4, 9, 5).getTime(), now, 'en-GB')).toBe('4 Mar');
    expect(shortWhen(new Date(2025, 2, 4, 9, 5).getTime(), now, 'en-GB')).toBe('4 Mar 2025');
  });
});
