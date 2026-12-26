import { describe, expect, it } from 'vitest';
import { cliOpensAt, continues, findLinks } from './terminal-links-model.ts';

const texts = (line: string): string[] => findLinks(line).map((l) => l.text);

describe('addresses on a line', () => {
  it('finds http and https, without the punctuation that ends a sentence', () => {
    expect(texts('see https://example.com/a?b=1, then http://localhost:3000/.')).toEqual(['https://example.com/a?b=1', 'http://localhost:3000/']);
    expect(texts('(https://example.com/x)')).toEqual(['https://example.com/x']);
    expect(texts('https://en.wikipedia.org/wiki/Foo_(bar)')).toEqual(['https://en.wikipedia.org/wiki/Foo_(bar)']);
  });
  it('takes the address out of brackets, angle brackets and a markdown link', () => {
    expect(texts('[https://example.com/x] <https://example.com/y> [docs](https://example.com/z)')).toEqual(['https://example.com/x', 'https://example.com/y', 'https://example.com/z']);
  });
  it('reports where the address is', () => {
    const [l] = findLinks('go https://a.test/x now');
    expect(l).toMatchObject({ start: 3, end: 19, kind: 'url' });
  });
  it('refuses every other scheme, a user name and a missing host', () => {
    for (const t of ['javascript:alert(1)', 'file:///etc/passwd', 'ftp://x.test/a', 'https://user@host.test/', 'https://u:p@host.test/', 'https:///nohost', 'data:text/html,hi'])
      expect(findLinks(t).filter((l) => l.kind === 'url'), t).toEqual([]);
  });
});

describe('paths on a line', () => {
  it('finds anchored paths, folders and names with an extension', () => {
    expect(texts('edit src/main.rs:42:7 and ./a/b.txt, also ~/notes.md or /tmp/x/y')).toEqual(['src/main.rs:42:7', './a/b.txt', '~/notes.md', '/tmp/x/y']);
    expect(texts('Created "README.md" (docs/)')).toEqual(['README.md', 'docs/']);
  });
  it('leaves words, numbers, versions, slash commands and user@host alone', () => {
    for (const t of ['hello world', 'e.g. this', 'version 1.2.3', '3.14', '/clear', '/help', 'me@example.com', 'a:b', '//host/share/x.txt', 'and/or'])
      expect(findLinks(t).filter((l) => l.kind === 'path').map((l) => l.text), t).toEqual([]);
  });
  it('does not take the path out of an address', () => {
    expect(findLinks('https://example.com/docs/a.txt').map((l) => l.kind)).toEqual(['url']);
  });
});

describe('what the CLI would open on a plain click', () => {
  it('is an http, https or file address under the pointer, nothing around it', () => {
    const line = 'see (https://a.test/x) or file:///tmp/a.app, not src/a.ts';
    const at = (s: string): number => line.indexOf(s);
    expect(cliOpensAt(line, at('https'))).toBe(true);
    expect(cliOpensAt(line, at('/x'))).toBe(true);
    expect(cliOpensAt(line, at('file:'))).toBe(true);
    expect(cliOpensAt(line, at('see'))).toBe(false);
    expect(cliOpensAt(line, at('(https'))).toBe(false);
    expect(cliOpensAt(line, at('src/a.ts'))).toBe(false);
  });
});

describe('rows that carry on', () => {
  it('a wrapped row always does', () => {
    expect(continues(' ', 'a', true)).toBe(true);
  });
  it('an unwrapped row does only when the text fills the last column and starts in the first', () => {
    expect(continues('x', 'y', false)).toBe(true);
    expect(continues(' ', 'y', false)).toBe(false);
    expect(continues('x', ' ', false)).toBe(false);
    expect(continues('x', '', false)).toBe(false);
  });
});
