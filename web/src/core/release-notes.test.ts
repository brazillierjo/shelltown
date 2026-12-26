import { describe, expect, it } from 'vitest';
import { compareVersions, parseNotes, releases, runsOf } from './release-notes.ts';

describe('release notes', () => {
  it('reads a title and its items, a continuation line joined to its item', () => {
    const r = parseNotes('1.2.0', '# Faster floors\n\n- **Speed.** The floor draws\n  twice as fast.\n- A second one.\n\nStray text.\n');
    expect(r).toEqual({ version: '1.2.0', title: 'Faster floors', items: ['**Speed.** The floor draws twice as fast.', 'A second one.'] });
  });
  it('cuts an item into plain, strong and code runs, and leaves an unclosed mark alone', () => {
    expect(runsOf('**The real CLI.** It is the `claude` terminal.')).toEqual([
      { text: 'The real CLI.', kind: 'strong' }, { text: ' It is the ', kind: 'plain' }, { text: 'claude', kind: 'code' }, { text: ' terminal.', kind: 'plain' },
    ]);
    expect(runsOf('2 ** 3 and a `tick')).toEqual([{ text: '2 ** 3 and a `tick', kind: 'plain' }]);
  });
  it('orders versions by number, not by text', () => {
    expect(compareVersions('1.10.0', '1.9.0')).toBe(1);
    expect(compareVersions('1.0.0', '1.0.1')).toBe(-1);
    expect(compareVersions('2.0.0', '2.0.0')).toBe(0);
  });
  it('bundles every notes file, the newest first, each with a title and at least one item', () => {
    const all = releases();
    expect(all.length).toBeGreaterThan(0);
    for (const r of all) { expect(r.version).toMatch(/^\d+\.\d+\.\d+$/); expect(r.title).not.toBe(''); expect(r.items.length).toBeGreaterThan(0); }
    expect([...all].sort((a, b) => compareVersions(b.version, a.version))).toEqual(all);
  });
});
