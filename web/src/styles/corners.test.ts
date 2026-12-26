// Corner guard (issue #51, decision 0037): the page's chrome is angular, in pixels. A `border-radius` other than 0, a round clip-path,
// a blurred shadow or a rounded rectangle drawn from TypeScript fails here; the corner and border language lives in tokens.css
// ("Corners and borders"). The terminal's content is xterm.js's own style sheet (node_modules), which this guard does not read.
/// <reference types="node" />
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const SRC = join(import.meta.dirname, '..');
const walk = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
const read = (paths: string[]): { path: string; text: string }[] => paths.map((p) => ({ path: relative(SRC, p), text: readFileSync(p, 'utf8') }));
const all = walk(SRC);
const stylesheets = read(all.filter((p) => p.endsWith('.css')));
const scripts = read(all.filter((p) => p.endsWith('.ts') && !p.endsWith('.test.ts')));
/** Comments blanked (line numbers kept). */
const uncomment = (css: string): string => css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));
/** Each `property: value` of a style sheet, with the line it starts on; a value may span several lines. */
const declarations = (css: string, property: RegExp): { line: number; text: string; value: string }[] => {
  const text = uncomment(css);
  return [...text.matchAll(new RegExp(`(?<![\\w-])(?:${property.source})\\s*:\\s*([^;}]+)`, 'g'))]
    .map((m) => ({ line: text.slice(0, m.index).split('\n').length, text: m[0].trim().replace(/\s+/g, ' '), value: m[1].trim().replace(/\s+/g, ' ') }));
};
/** Every custom property of the page (tokens.css first): a shadow written as `var(--lift)` is checked through its value. */
const tokens = new Map<string, string>();
const TOKENS = join('styles', 'tokens.css');
for (const f of [...stylesheets.filter((s) => s.path === TOKENS), ...stylesheets.filter((s) => s.path !== TOKENS)]) {
  for (const d of declarations(f.text, /--[a-z0-9-]+/)) { const name = /^--[a-z0-9-]+/.exec(d.text)![0]; if (!tokens.has(name)) tokens.set(name, d.value); }
}

/** The layers of a shadow, a token (`var(--lift)`) replaced by its own layers. */
const layers = (value: string): string[] => {
  const out: string[] = [];
  let depth = 0, cur = '';
  for (const ch of `${value},`) {
    if (ch === ',' && depth === 0) { out.push(cur.trim()); cur = ''; continue; }
    depth += ch === '(' ? 1 : ch === ')' ? -1 : 0;
    cur += ch;
  }
  return out.flatMap((l) => { const t = /^var\((--[a-z0-9-]+)\)$/.exec(l); return t !== null && tokens.has(t[1]) ? layers(tokens.get(t[1])!) : [l]; });
};
/** A layer's blur: its third length (colours and `inset` set aside), 0 when absent. */
const blurOf = (layer: string): string => {
  const lengths = layer.replace(/\b(?:rgba?|hsla?|color-mix)\((?:[^()]|\([^()]*\))*\)|#[0-9a-f]{3,8}\b|var\(--(?!px\))[a-z0-9-]+\)/gi, '')
    .match(/calc\((?:[^()]|\([^()]*\))*\)|var\(--px\)|-?\d*\.?\d+(?:px|r?em|ch|v[wh])?(?![\w%.-])/g) ?? [];
  return lengths[2] ?? '0';
};
const blurred = (value: string): boolean => layers(value).some((l) => !/^0(?:px)?$/.test(blurOf(l)));
/** The arguments of each `drop-shadow()` of a filter. */
const dropShadows = (value: string): string[] => [...value.matchAll(/drop-shadow\(((?:[^()]|\([^()]*\))*)\)/g)].map((m) => m[1]);

/** What breaks the language in a style sheet, as `path:line declaration`. */
const offences = (path: string, css: string): string[] => [
  ...declarations(css, /border(?:-[a-z]+)*-radius/).filter((d) => !/^(?:0(?:px)?\s*)+$/.test(d.value)),
  ...declarations(css, /clip-path|shape-outside/).filter((d) => /\b(?:circle|ellipse)\(|\binset\([^)]*\bround\b/.test(d.value)),
  ...declarations(css, /box-shadow|text-shadow/).filter((d) => blurred(d.value)),
  ...declarations(css, /(?:-webkit-)?filter/).filter((d) => dropShadows(d.value).some(blurred)),
].sort((a, b) => a.line - b.line).map((d) => `${path}:${d.line} ${d.text}`);

describe('angular chrome: no smooth corner in the page', () => {
  it('finds the style sheets and the scripts', () => {
    expect(stylesheets.map((f) => f.path)).toEqual(expect.arrayContaining([TOKENS, join('styles', 'ui.css'), join('conversation', 'conversation.css'), join('conversation', 'frame.css')]));
    expect(scripts.length).toBeGreaterThan(40);
    expect(tokens.get('--px')).toBe('2px');
  });

  it('the guard catches a radius, a round clip, a blur, and lets 0, a spread and the hard tokens through', () => {
    const sample = '.a { border-radius: 8px; }\n@media (hover: hover) { .b:hover { border-top-left-radius: 50%; } }\n.c { clip-path: circle(50%); }\n'
      + '.d { clip-path: inset(0 round 4px); }\n.e { box-shadow: var(--ring), 0 6px 14px color-mix(in srgb, var(--wait) 60%, transparent); }\n'
      + '.f { border-radius: 0; box-shadow: var(--ring-strong), var(--float), inset 0 0 0 1px var(--edge), 0 0 0 7px rgb(1 2 3 / 50%); }\n'
      + '/* border-radius: 9px */\n.g { border-radius: 0 0 0 0; }\n.h { box-shadow: var(--ring),\n  0 8px 24px #000; }\n.i { filter: drop-shadow(0 4px 8px var(--shade-3)); text-shadow: 0 1px 0 #000, 1px 0 2px red; }\n'
      + '.j { box-shadow: 0 2px #000, 0 2px 0.5em rgb(0 0 0); }\n';
    expect(offences('s.css', sample)).toEqual([
      's.css:1 border-radius: 8px',
      's.css:2 border-top-left-radius: 50%',
      's.css:3 clip-path: circle(50%)',
      's.css:4 clip-path: inset(0 round 4px)',
      's.css:5 box-shadow: var(--ring), 0 6px 14px color-mix(in srgb, var(--wait) 60%, transparent)',
      's.css:9 box-shadow: var(--ring), 0 8px 24px #000',
      's.css:11 text-shadow: 0 1px 0 #000, 1px 0 2px red',
      's.css:11 filter: drop-shadow(0 4px 8px var(--shade-3))',
      's.css:12 box-shadow: 0 2px #000, 0 2px 0.5em rgb(0 0 0)',
    ]);
  });

  it('no border-radius other than 0, no round clip-path, no blurred shadow, in any style sheet of web/src (tokens included)', () => {
    expect(stylesheets.flatMap((f) => offences(f.path, f.text))).toEqual([]);
  });

  it('no rounded corner drawn from TypeScript (inline style, canvas, SVG)', () => {
    const rounded = /border-?radius|borderRadius|\.roundRect\(|['"]r[xy]['"]\s*,|\br[xy]="/;
    const found: string[] = [];
    for (const f of scripts) f.text.split('\n').forEach((line, i) => { if (rounded.test(line)) found.push(`${f.path}:${i + 1}`); });
    expect(found).toEqual([]);
  });
});
