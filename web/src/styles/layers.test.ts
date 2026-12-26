// The page's layers (issue 151): one z-index scale, the `--z-*` tokens of tokens.css. The terminals' wall is a layer of the office,
// under everything the frame opens over it (the top bar's and the sidebar's sheets, the windows, the help, the dialogs), which comes
// in front of it as it is. Vitest lays nothing out: the order is read from the style sheets (each layer's rule, the token its
// z-index reads, the token's value) and from the sources (the class each panel's element carries).
/// <reference types="node" />
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';
import stackTs from '../ui/stack.ts?raw';

const SRC = join(import.meta.dirname, '..');
const walk = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
const files = walk(SRC);
/** Comments blanked (line numbers kept). */
const uncomment = (css: string): string => css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));
const sheets = files.filter((p) => p.endsWith('.css')).map((p) => ({ path: relative(SRC, p), text: uncomment(readFileSync(p, 'utf8')) }));
const source = (path: string): string => readFileSync(join(SRC, path), 'utf8');

const scale = new Map<string, number>();
for (const m of source('styles/tokens.css').matchAll(/^\s*(--z-[a-z]+):\s*(\d+);/gm)) scale.set(m[1], Number(m[2]));
const z = (token: string): number => {
  const v = scale.get(token);
  if (v === undefined) throw new Error(`no layer ${token} in tokens.css`);
  return v;
};
/** Every rule of the style sheets (those inside an at-rule included): its selectors and its declarations. */
const rules = sheets.flatMap((f) => [...f.text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ path: f.path, selectors: m[1].split(',').map((s) => s.trim()), body: m[2] })));
/** The layer the one rule of `selector` that sets a z-index puts it on: the token it reads. */
function layerOf(selector: string): string {
  const found = rules.filter((r) => r.selectors.includes(selector) && /\bz-index\s*:/.test(r.body));
  expect(found.map((r) => r.path), selector).toHaveLength(1);
  const m = /\bz-index\s*:\s*var\((--z-[a-z]+)\)/.exec(found[0].body);
  if (m === null) throw new Error(`${selector}: its z-index is not a layer of the scale`);
  return m[1];
}

/** What the top bar and the sidebar open over the wall: the element's class in its source, the rule that puts it on its layer. */
const OVER_THE_WALL: { what: string; path: string; cls: string; selector: string }[] = [
  { what: 'the quotas', path: 'ui/quota.ts', cls: 'popup quotapop', selector: '.popup' },
  { what: 'the archive', path: 'ui/archive.ts', cls: 'popup archive', selector: '.popup' },
  { what: 'the archive\'s Undo', path: 'ui/archive.ts', cls: 'undo', selector: '.undo' },
  { what: 'More', path: 'ui/corner-menu.ts', cls: 'popup cornermenu', selector: '.popup' },
  { what: 'the meeting', path: 'ui/meeting.ts', cls: 'popup meetpop', selector: '.popup' },
  { what: 'an agent\'s notice', path: 'ui/agent-notice.ts', cls: 'undo agentnote', selector: '.undo' },
  { what: 'the help', path: 'ui/help-panel.ts', cls: 'legend', selector: '.legend' },
  { what: 'the quick message', path: 'ui/quick.ts', cls: 'qm', selector: '.hud .qm' },
  { what: 'the tools\' panel (the dashboard, memories, capabilities, knowledge)', path: 'ui/side-panel.ts', cls: 'sp-layer', selector: '.sp-layer' },
  { what: 'the tools\' dock (the floating terminal, the browser)', path: 'ui/tooldock.ts', cls: 'td-layer', selector: '.td-layer' },
  { what: 'the conversation', path: 'conversation/index.ts', cls: 'cw-layer', selector: '.cw-layer' },
  { what: 'the sidebar', path: 'ui/sidebar.ts', cls: 'sb', selector: '.sb' },
  { what: 'a context menu', path: 'ui/context-menu.ts', cls: 'popup cornermenu ctxmenu', selector: '.ctxmenu' },
  { what: 'the dialogs (settings, a new session)', path: 'ui/panels.ts', cls: 'mdl', selector: '.hud .mdl' },
  { what: 'the search', path: 'ui/search.ts', cls: 'scrim', selector: '.scrim' },
  { what: 'the guided tour', path: 'ui/tour.ts', cls: 'tour', selector: '.tour' },
];

describe('the layers of the page', () => {
  it('finds the style sheets and the scale', () => {
    expect(sheets.length).toBeGreaterThan(8);
    expect(scale.size).toBeGreaterThan(10);
  });

  it('every z-index is a layer of the scale, or one of a plate\'s own small numbers (1 to 4)', () => {
    const off: string[] = [];
    for (const f of sheets) {
      for (const m of f.text.matchAll(/\bz-index\s*:\s*([^;}]+)/g)) {
        const v = m[1].trim(), token = /^var\((--z-[a-z]+)\)$/.exec(v)?.[1];
        if (token !== undefined ? !scale.has(token) : !/^[1-4]$/.test(v)) off.push(`${f.path}: ${v}`);
      }
    }
    expect(off).toEqual([]);
    // From TypeScript, only the windows' stacking sets a level, from the scale's own.
    const scripts = files.filter((p) => p.endsWith('.ts') && !p.endsWith('.test.ts')).map((p) => ({ path: relative(SRC, p), text: readFileSync(p, 'utf8') }));
    expect(scripts.filter((f) => /\.zIndex\b|z-index/.test(f.text)).map((f) => f.path)).toEqual(['ui/stack.ts']);
  });

  it('the terminals\' wall lies over the office\'s cards and under everything the top bar and the sidebar open (issue 151)', () => {
    const wall = z(layerOf('.tw'));
    expect(layerOf('.tw')).toBe('--z-wall');
    for (const s of ['.hotspot', '.card', '.speak']) expect(z(layerOf(s)), s).toBeLessThan(wall);
    for (const o of OVER_THE_WALL) {
      expect(source(o.path), `${o.what}: ${o.path}`).toContain(`class: '${o.cls}'`);
      expect(z(layerOf(o.selector)), o.what).toBeGreaterThan(wall);
    }
  });

  it('keeps the frame\'s order: sheets, panels, the windows that stack, the sidebar, the top bar, the tour, dialogs, the search', () => {
    const order = ['.popup', '.legend', '.sp-layer', '.sb', '.tb', '.sb.peek', '.tour', '.hud .mdl', '.scrim'].map((s) => z(layerOf(s)));
    expect([...order].sort((a, b) => a - b)).toEqual(order);
    expect(new Set(order).size).toBe(order.length);
    // The windows start at `--z-window` (ui/stack.ts) and each one stacked takes the next level: all of them stay under the sidebar.
    const base = Number(/const BASE = (\d+);/.exec(stackTs)?.[1]);
    expect(base).toBe(z('--z-window'));
    for (const s of ['.sp-layer', '.td-layer', '.cw-layer']) expect(layerOf(s), s).toBe('--z-window');
    const windows = files.filter((p) => p.endsWith('.ts') && !p.endsWith('.test.ts') && !p.endsWith('stack.ts')).filter((p) => /\bstacked\(/.test(readFileSync(p, 'utf8'))).length;
    expect(windows).toBe(3);
    expect(base + windows - 1).toBeLessThan(z('--z-sidebar'));
    // The tooltips, on the page, over the HUD.
    expect(z(layerOf('.tip'))).toBeGreaterThan(z(layerOf('.hud')));
  });
});
