import { describe, expect, it } from 'vitest';
import type { Deliverable } from '../../../../shared/protocol/protocol.d.ts';
import { artifactLink, artifactRows } from './artifacts-model.ts';

const art = (id: string, url: string, lastAt: number, o: Partial<Deliverable> = {}): Deliverable =>
  ({ id, path: null, kind: 'artifact', format: '', preview: 'none', artifact: { url, title: `t-${id}` }, versions: [], versionsOmitted: 0, lastAt, openable: true, ...o });
const doc = (id: string): Deliverable => ({ id, path: null, kind: 'document', format: 'md', preview: 'markdown', artifact: null, versions: [], versionsOmitted: 0, lastAt: 9, openable: true } as unknown as Deliverable);

describe('artifactLink', () => {
  it('opens only claude.ai artifact pages that the engine says can be opened', () => {
    expect(artifactLink(art('a', 'https://claude.ai/artifact/abcdefgh12', 1))).toBe('https://claude.ai/artifact/abcdefgh12');
    expect(artifactLink(art('a', 'https://claude.ai/code/artifact/abc-def_GH', 1))).toBe('https://claude.ai/code/artifact/abc-def_GH');
    for (const url of ['https://claude.ai.evil.com/artifact/abcdefgh12', 'http://claude.ai/artifact/abcdefgh12', 'https://claude.ai/artifact/short', 'https://claude.ai/artifact/abcdefgh12?x=1', 'https://claude.ai/chat/abcdefgh12']) {
      expect(artifactLink(art('a', url, 1))).toBeNull();
    }
    expect(artifactLink(art('a', 'https://claude.ai/artifact/abcdefgh12', 1, { openable: false }))).toBeNull();
    expect(artifactLink(doc('d'))).toBeNull();
  });
});

describe('artifactRows', () => {
  it('lists the artifacts newest first, each once, without the other deliverables', () => {
    const rows = artifactRows([
      { sessionId: 's1', sessionTitle: 'One', deliverable: art('a', 'https://claude.ai/artifact/aaaaaaaa', 10) },
      { sessionId: 's1', sessionTitle: 'One', deliverable: doc('d') },
      { sessionId: 's2', sessionTitle: null, deliverable: art('b', 'https://claude.ai/artifact/bbbbbbbb', 30, { openable: false }) },
      { sessionId: 's1', sessionTitle: 'One', deliverable: art('a', 'https://claude.ai/artifact/aaaaaaaa', 10) },
    ]);
    expect(rows.map((r) => [r.id, r.sessionTitle, r.url !== null])).toEqual([['b', null, false], ['a', 'One', true]]);
    expect(rows[1]).toMatchObject({ title: 't-a', sessionId: 's1', url: 'https://claude.ai/artifact/aaaaaaaa' });
  });
});
