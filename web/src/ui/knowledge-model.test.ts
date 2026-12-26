import fs from 'node:fs';
import { describe, expect, it } from 'vitest';
import type { KnowledgeFile, KnowledgeItem, KnowledgeSession } from '../../../shared/protocol/protocol.d.ts';
import { markdownToVNodes } from '../conversation/markdown.ts';
import { textOf, type VEl, type VNode } from '../conversation/vnode.ts';
import en from '../locales/ui/en.json';
import { byteLength } from '../core/util.ts';
import { codexGets, codexProfileWarning, deliveryKey, draftOf, draftProblem, emptyDraft, fileHintKey, fileStateKey, groupFiles, needsAttention, putParams, reach, scopeKey, size, statusHintKey, statusKey } from './knowledge-model.ts';

const file = (over: Partial<KnowledgeFile>): KnowledgeFile => ({
  id: 'kfl_1', name: 'CLAUDE.md', kind: 'instructions', agents: ['claude'], scope: 'project', from: 'CLAUDE.md', importedBy: null, state: 'read', bytes: 10, modifiedAt: 1, previewable: true, ...over,
});
const item = (over: Partial<KnowledgeItem>): KnowledgeItem => ({
  id: 'knw_1', kind: 'reference', title: 'Doc', text: 'text', bytes: 4, enabled: true, agents: 'both', redactions: 0, createdAt: 1, updatedAt: 1, delivery: { claude: 'sent', codex: 'sent' }, ...over,
});
const session = (status: KnowledgeSession['status']): KnowledgeSession => ({ sessionId: `ses_${status}`, provider: 'claude', status, rev: status === 'none' || status === 'not_driven' ? null : 1 });

describe('files', () => {
  it('are grouped by where they come from, in a fixed order, without empty groups', () => {
    const files = [file({ id: 'a', scope: 'import' }), file({ id: 'b', scope: 'user' }), file({ id: 'c', scope: 'nested' }), file({ id: 'd', scope: 'project' }), file({ id: 'e', scope: 'user' })];
    expect(groupFiles(files).map((g) => g.scope)).toEqual(['user', 'project', 'nested', 'import']);
    expect(groupFiles(files)[0]?.files.map((f) => f.id)).toEqual(['b', 'e']);
    expect(groupFiles([file({ scope: 'nested' })]).map((g) => g.scope)).toEqual(['nested']);
    expect(groupFiles([])).toEqual([]);
  });
  it('flag what the person can act on', () => {
    expect(needsAttention(file({ state: 'needs_approval' }))).toBe(true);
    expect(needsAttention(file({ state: 'missing' }))).toBe(true);
    expect(needsAttention(file({ state: 'too_large' }))).toBe(true);
    expect(needsAttention(file({ state: 'read' }))).toBe(false);
    expect(needsAttention(file({ state: 'outside' }))).toBe(false);
  });
});

describe('drafts', () => {
  const max = 100;
  it('are refused before the round trip when the engine would refuse them', () => {
    const d = { ...emptyDraft(), title: 'T', text: 'x' };
    expect(draftProblem(d, max)).toBeNull();
    expect(draftProblem({ ...d, title: '   ' }, max)).toBe('title');
    expect(draftProblem({ ...d, text: '\n  ' }, max)).toBe('text');
    expect(draftProblem({ ...d, text: 'x'.repeat(max + 1) }, max)).toBe('size');
    expect(draftProblem({ ...d, text: 'é'.repeat(60) }, max), 'bytes, not characters').toBe('size');
  });
  it('count bytes the way the engine does', () => {
    expect(byteLength('é')).toBe(2);
    expect(byteLength('日本')).toBe(6);
    expect(size(512)).toBe('512 B');
    expect(size(2048)).toBe('2.0 KB');
    expect(size(32768)).toBe('32 KB');
  });
  it('make a creation or a change request without ever naming a path', () => {
    const created = putParams('prj_1', { ...emptyDraft(), title: ' Style ', text: 'Be brief.' });
    expect(created).toEqual({ projectId: 'prj_1', kind: 'instructions', title: 'Style', text: 'Be brief.', agents: 'both' });
    const changed = putParams('prj_1', draftOf(item({ id: 'knw_9', agents: 'codex' })));
    expect(changed).toMatchObject({ projectId: 'prj_1', itemId: 'knw_9', agents: 'codex' });
    expect(JSON.stringify([created, changed])).not.toMatch(/\/Users|path/);
  });
});

describe('what reaches which conversation', () => {
  it('counts conversations by what they hold', () => {
    expect(reach([session('current'), session('current'), session('older'), session('none'), session('not_driven')])).toEqual({ current: 2, older: 1, none: 1, notDriven: 1 });
    expect(reach([])).toEqual({ current: 0, older: 0, none: 0, notDriven: 0 });
  });
  it('says why Codex holds an older copy or nothing, and says nothing otherwise', () => {
    expect(codexProfileWarning('older')).toBe('knowledge.codex_older');
    expect(codexProfileWarning('changed')).toBe('knowledge.codex_changed');
    expect(codexProfileWarning('current')).toBeNull();
    expect(codexProfileWarning('off')).toBeNull();
    expect((['off', 'current', 'older', 'changed'] as const).filter(codexGets)).toEqual(['current', 'older']);
    for (const k of ['knowledge.codex_older', 'knowledge.codex_changed', 'knowledge.codex_profile', 'knowledge.codex_update']) expect(en).toHaveProperty([k]);
  });
});

describe('words', () => {
  const STATES: KnowledgeFile['state'][] = ['read', 'on_demand', 'needs_approval', 'missing', 'unreadable', 'too_large', 'outside', 'link_refused'];
  it('exist for every state, scope, delivery and status the protocol can send', () => {
    for (const s of STATES) { expect(en, s).toHaveProperty([fileStateKey(s)]); expect(en, s).toHaveProperty([fileHintKey(s)]); }
    for (const s of ['user', 'project', 'nested', 'import'] as const) expect(en).toHaveProperty([scopeKey(s)]);
    for (const d of ['sent', 'off', 'not_chosen', 'too_large'] as const) expect(en).toHaveProperty([deliveryKey(d)]);
    for (const s of ['current', 'older', 'none', 'not_driven'] as const) { expect(en).toHaveProperty([statusKey(s)]); expect(en).toHaveProperty([statusHintKey(s)]); }
  });
});

describe('the panel is inert', () => {
  it('never uses an HTML sink or builds a link: notes and files are text', () => {
    const src = fs.readFileSync(new URL('./knowledge.ts', import.meta.url), 'utf8');
    expect(src).not.toMatch(/innerHTML|outerHTML|insertAdjacentHTML|document\.write|DOMParser|createContextualFragment|\.srcdoc|href\s*[:=]|setAttribute\(\s*['"](href|src)['"]|h\('a'|eval\(/);
    // The only Markdown there is goes through the inert tree (markdown.ts), where a link is always text.
    expect(src).toContain('markdownToVNodes(');
  });
  it('draws hostile Markdown as text: no link, no image, no raw HTML, no script', () => {
    const hostile = '# Title\n\n[click](javascript:alert(1)) and ![x](https://evil.example/p.png) <script>alert(1)</script> <img src=x onerror=alert(1)>\n\n[a](https://example.com/very/long/path)\n\n```\n<b>code</b>\n```\n';
    const nodes = markdownToVNodes(hostile, { code: (_l, body) => ({ tag: 'pre', cls: 'knpre', kids: [{ tag: 'code', kids: [body] }] }), words: { blockedImage: 'Image not loaded' } });
    const tags = new Set<string>();
    const walk = (n: VNode): void => { if (typeof n === 'string') return; tags.add(n.tag); for (const a of Object.keys(n.attrs ?? {})) expect(a, `${n.tag} attribute`).not.toMatch(/^(href|src|on.*|style)$/); n.kids.forEach(walk); };
    nodes.forEach(walk);
    for (const bad of ['a', 'img', 'script', 'iframe', 'style']) expect(tags.has(bad), bad).toBe(false);
    const text = nodes.map(textOf).join('');
    expect(text).toContain('<script>');
    expect(text).toContain('<b>code</b>');
    expect((nodes[0] as VEl).tag).toMatch(/^h\d$/);
  });
});
