import { describe, expect, it } from 'vitest';
import { diffRows } from './diff.ts';
import { conversationToMarkdown } from './export.ts';
import { markdownToVNodes } from './markdown.ts';
import { classifyUrl, neutralize } from './safe.ts';
import { textOf, type VEl, type VNode, ALLOWED_TAGS } from './vnode.ts';

const code = (lang: string, text: string): VNode => ({ tag: 'pre', kids: [`[${lang}]${text}`] });
const words = { blockedImage: 'IMG' };
const md = (s: string): VNode[] => markdownToVNodes(s, { code, words });
const walk = (n: VNode, f: (e: VEl) => void): void => { if (typeof n !== 'string') { f(n); n.kids.forEach((k) => walk(k, f)); } };
const tags = (ns: VNode[]): string[] => { const out: string[] = []; ns.forEach((n) => walk(n, (e) => out.push(e.tag))); return out; };

describe('sanitising', () => {
  it('removes escape sequences (CSI, OSC 8, OSC 52, title)', () => {
    expect(neutralize('a\u001b[31mrouge\u001b[0m b')).toBe('arouge b');
    expect(neutralize('x\u001b]8;;https://evil.test\u0007lien\u001b]8;;\u0007y')).toBe('xlieny');
    expect(neutralize('\u001b]52;c;QUJD\u0007ok')).toBe('ok');
    expect(neutralize('\u001b]0;titre\u001b\\ok')).toBe('ok');
    expect(neutralize('\u009b31mx\u009d0;t\u0007y')).toBe('xy');
  });
  it('removes control characters and bidirectional overrides, keeps \\n and \\t', () => {
    expect(neutralize('a\u0000b\u0007c\td\ne\u202ef\u2066g')).toBe('abc\td\nefg');
    expect(neutralize('a\r\nb\rc')).toBe('a\nb\nc');
  });
  it('accepts http and https, shows the real host, refuses the rest', () => {
    expect(classifyUrl('https://Example.com/a?b=1')).toMatchObject({ ok: true, host: 'example.com' });
    expect(classifyUrl('http://xn--pple-43d.com/')).toMatchObject({ ok: true, idn: true });
    expect(classifyUrl('http://аpple.com/')).toMatchObject({ ok: true, host: 'xn--pple-43d.com', idn: true });
    for (const bad of ['javascript:alert(1)', 'data:text/html,<b>', 'file:///etc/passwd', 'mailto:a@b.c', 'ftp://x.test/', '/Users/me/secret', 'https://user:' + 'pw@evil.test/', 'https://exa mple.com', '']) {
      expect(classifyUrl(bad).ok, bad).toBe(false);
    }
  });
});

describe('Markdown to tree', () => {
  it('never produces raw HTML: tags stay text', () => {
    const tree = md('<script>alert(1)</script> <img src=x onerror=alert(1)>\n\n<div onclick="x">a</div>');
    const all = tree.map(textOf).join('');
    expect(all).toContain('<script>');
    expect(tags(tree).every((t) => ALLOWED_TAGS.has(t))).toBe(true);
    expect(tags(tree)).not.toContain('script');
    expect(tags(tree)).not.toContain('img');
  });
  it('headings, lists, tables, code, quotes', () => {
    const t = tags(md('# T\n\n- a\n- b\n\n1. x\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> q\n\n```ts\nconst a = 1\n```\n\n`inl` **gras** *ital* ~~bar~~'));
    for (const x of ['h3', 'ul', 'li', 'ol', 'table', 'thead', 'tbody', 'th', 'td', 'blockquote', 'pre', 'code', 'strong', 'em', 's']) expect(t, x).toContain(x);
  });
  it('a link is text: its words, then its address; never an element that opens', () => {
    for (const href of ['https://example.com/x', 'javascript:alert(1)', 'file:///etc/passwd', 'data:text/html;base64,AAAA', '/Users/me/a.txt']) {
      const tree = md(`[doc](${href})`);
      expect(tags(tree), href).not.toContain('a');
      expect(textOf(tree[0] as VEl), href).toContain('doc');
    }
    expect(textOf(md('[doc](https://example.com/x)')[0] as VEl)).toBe('doc (https://example.com/x)');
  });
  it('a Markdown image is never loaded', () => {
    const tree = md('![chat](https://tracker.example.net/p.png)');
    expect(tags(tree)).not.toContain('img');
    expect(textOf(tree[0])).toContain('IMG (tracker.example.net)');
  });
  it('an unclosed code block (stream) stays a block', () => {
    expect(textOf(md('```py\nprint(1)')[0])).toContain('[py]print(1)');
  });
  it('neutralises sequences in the text', () => {
    expect(textOf(md('a\u001b]52;c;eA==\u0007b')[0])).toBe('ab');
  });
});

describe('diff', () => {
  it('numbers the lines from the headers', () => {
    const rows = diffRows({ hunks: [{ oldStart: 10, oldLines: 2, newStart: 10, newLines: 3, lines: [' a', '-b', '+c', '+d'] }] });
    expect(rows.map((r) => [r.kind, r.oldNo, r.newNo])).toEqual([['hunk', null, null], ['ctx', 10, 10], ['del', 11, null], ['add', null, 11], ['add', null, 12]]);
  });
});

import { DOCK_MIN, STAGE_MIN, dockFor } from './geometry.ts';
describe('panel geometry', () => {
  it('docks within what the window allows, the stage keeping its share', () => {
    for (const W of [800, 1000, 1280, 1440, 1728, 2560]) for (const chosen of [null, 100, 600, 5000]) {
      const d = dockFor(chosen, W);
      expect(d.cover, `${W} ${chosen}`).toBe(false);
      expect(d.width).toBeGreaterThanOrEqual(DOCK_MIN);
      expect(W - d.width).toBeGreaterThanOrEqual(STAGE_MIN);
    }
  });
  it('keeps the width the person chose, and gives a default until then', () => {
    expect(dockFor(640, 1440)).toEqual({ width: 640, cover: false });
    expect(dockFor(null, 1440).width).toBe(648);
    expect(dockFor(null, 2560).width).toBe(760);
    // A room the tools' dock narrowed: the CLI keeps some 520 px while the stage keeps its share, then gives way to it.
    expect(dockFor(null, 938).width).toBe(520);
    expect(dockFor(null, 840).width).toBe(480);
  });
  it('covers a window too narrow to share', () => {
    expect(dockFor(null, 700)).toEqual({ width: 700, cover: true });
    expect(dockFor(500, 640).cover).toBe(true);
  });
});

describe('Markdown export', () => {
  const base = { sessionId: 's', rev: 1, createdAt: 0, completedAt: 0, status: 'complete', model: null, usage: null, redactions: 0, subagentId: null, delivery: null, origin: 'model' } as const;
  it('orders messages by rank, fences the code and summarises the tools', () => {
    const md = conversationToMarkdown('Titre', [
      { ...base, id: 'b', ordinal: 1, role: 'assistant', author: { kind: 'agent', principalId: null, label: null }, blocks: [{ kind: 'text', format: 'markdown', text: 'Voici :', truncated: false, fullMedia: null }, { kind: 'code', language: 'ts', text: 'const a = "```";', path: null, truncated: false, fullMedia: null }] },
      { ...base, id: 'a', ordinal: 0, role: 'human', author: { kind: 'human', principalId: null, label: null }, blocks: [{ kind: 'text', format: 'plain', text: 'Salut', truncated: false, fullMedia: null }] },
    ] as never, { you: 'Vous', agent: 'Agent', tool: 'Outil', result: 'Résultat', failed: 'échec', ok: 'ok', image: 'image', file: 'fichier : {name}', unnamed: 'sans nom', permission: 'autorisation : {tool}', simulated: 'simulée', pair: '{label} : {value}' });
    expect(md.indexOf('## Vous')).toBeLessThan(md.indexOf('## Agent'));
    expect(md).toContain('````ts\nconst a = "```";\n````');
    expect(md.startsWith('# Titre\n')).toBe(true);
  });
  it("writes a file or tool name as it is, even with `$&`, `$'` or a backquote pattern in it", () => {
    const md = conversationToMarkdown('T', [
      { ...base, id: 'a', ordinal: 0, role: 'assistant', author: { kind: 'agent', principalId: null, label: null }, blocks: [
        { kind: 'file', name: "a$&b$'c$`d.txt", mime: null, bytes: null, media: null } as never,
      ] },
    ] as never, { you: 'Vous', agent: 'Agent', tool: 'Outil', result: 'Résultat', failed: 'échec', ok: 'ok', image: 'image', file: 'fichier : {name}', unnamed: 'sans nom', permission: 'autorisation : {tool}', simulated: 'simulée', pair: '{label} : {value}' });
    expect(md).toContain("_[fichier : a$&b$'c$`d.txt]_");
  });
});
