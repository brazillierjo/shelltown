// Palette guardrails (decision 0012): a single token file drawn from the master palette, WCAG AA contrasts, states that colour-blind
// people can tell apart, and the same values on the native side.
// `VITE_TOKENS_TABLE=1 npx vitest run src/styles/tokens.test.ts --silent=false` prints the measured ratios.
/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { DIRECTIONS } from '../pixel/directions.ts';
import { PALETTE, RAMPS } from '../pixel/palette.ts';
import { BRANCH_COLORS } from '../sim/branches.ts';
import paletteSwift from '../../../native/Notch/Palette.swift?raw';
import productSwift from '../../../native/Host/Product.swift?raw';

// Vitest does not render the text of a `.css?raw`: the three stylesheets are read from disk.
const SRC = join(import.meta.dirname, '..');
const tokensCss = readFileSync(join(SRC, 'styles', 'tokens.css'), 'utf8');
const baseCss = readFileSync(join(SRC, 'styles', 'base.css'), 'utf8');
const designMd = readFileSync(join(SRC, '..', '..', 'DESIGN.md'), 'utf8');
const frameCss = readFileSync(join(SRC, 'conversation', 'frame.css'), 'utf8');
const TABLE = import.meta.env.VITE_TOKENS_TABLE === '1';
/** The interface sources outside tests, with their path relative to src/: the stylesheets (read from disk, see above) and the TypeScript. */
const STYLESHEETS = ['styles/base.css', 'styles/ui.css', 'conversation/conversation.css', 'conversation/frame.css'];
const sources: (readonly [string, string])[] = [
  ...STYLESHEETS.map((path) => [path, readFileSync(join(SRC, path), 'utf8')] as const),
  ...Object.entries(import.meta.glob<string>('../{styles,conversation,ui,core}/**/*.ts', { query: '?raw', import: 'default', eager: true }))
    .filter(([path]) => !/\.test\.ts$/.test(path))
    .map(([path, text]) => [path.replace('../', ''), text] as const),
];

const tokens = new Map<string, string>();
for (const m of tokensCss.matchAll(/^\s*(--[a-z0-9-]+):\s*([^;]+?);/gm)) tokens.set(m[1], m[2]);
const hexOf = (name: string): string => {
  const v = tokens.get(name);
  if (v === undefined || !/^#[0-9a-f]{6}$/i.test(v)) throw new Error(`token ${name} missing or not in #rrggbb: ${String(v)}`);
  return v.toLowerCase();
};
const rgbHex = (r: string, g: string, b: string): string => '#' + [r, g, b].map((n) => Number(n).toString(16).padStart(2, '0')).join('');

// Colorimetry: WCAG luminance, colour-blindness simulation (Machado 2009, severity 1), ΔE gap (CIE76 in Lab).
const channels = (hex: string): number[] => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
const linear = (c: number): number => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const luminance = (hex: string): number => { const [r, g, b] = channels(hex).map(linear); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
const contrast = (a: string, b: string): number => { const x = luminance(a), y = luminance(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
type Matrix = readonly (readonly number[])[];
const DEFICIENCIES: Record<string, Matrix> = {
  protanopie: [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
  deutéranopie: [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.01182, 0.04294, 0.968881]],
  tritanopie: [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.3039]],
};
const lab = (rgb: number[]): number[] => {
  const [r, g, b] = rgb;
  const f = (t: number): number => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
  const fx = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047), fy = f(0.2126 * r + 0.7152 * g + 0.0722 * b), fz = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
  return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
};
const seen = (hex: string, m: Matrix | null): number[] => {
  const lin = channels(hex).map(linear);
  return m === null ? lin : m.map((row) => Math.min(1, Math.max(0, row[0] * lin[0] + row[1] * lin[1] + row[2] * lin[2])));
};
const deltaE = (a: string, b: string, m: Matrix | null): number => {
  const x = lab(seen(a, m)), y = lab(seen(b, m));
  return Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2]);
};

const SURFACES = ['--bg', '--well', '--surface', '--surface-2', '--surface-3'];
const TEXTS = ['--text', '--text-2', '--text-3', '--text-hi'];
const STATES = ['--work', '--rest', '--wait', '--alert'];
/** [foreground, background, threshold, role]: 4.5 for text, 3 for interface elements (WCAG 1.4.3 and 1.4.11). */
const PAIRS: [string, string, number, string][] = [
  ...TEXTS.flatMap((t) => SURFACES.map((s): [string, string, number, string] => [t, s, 4.5, 'texte'])),
  ...['--accent', ...STATES].flatMap((t) => SURFACES.map((s): [string, string, number, string] => [t, s, 4.5, 'accent and states (text)'])),
  ...['--add', '--del', '--tint-sky', '--tint-lilac', '--tint-peach'].flatMap((t) => ['--well', '--surface'].map((s): [string, string, number, string] => [t, s, 4.5, 'code and diffs'])),
  ...['--accent', '--text-hi', '--wait', '--alert', '--work'].map((s): [string, string, number, string] => ['--on-fill', s, 4.5, 'text on light fill']),
  ...['--solid-ok', '--solid-info', '--solid-caution', '--solid-danger'].map((s): [string, string, number, string] => ['--on-solid', s, 4.5, 'text on solid fill']),
  ...['--ai-claude', '--ai-codex', '--agent-1', '--agent-2', '--agent-3', '--agent-4', '--agent-5', '--agent-6', '--agent-7',
    '--tint-mint', '--tint-paper', '--tint-amber', '--tint-rose'].map((t): [string, string, number, string] => [t, '--surface', 3, 'pictogramme et pastille']),
];

describe('contrastes (WCAG AA)', () => {
  const rows = PAIRS.map(([fg, bg, min, role]) => ({ fg, bg, min, role, ratio: contrast(hexOf(fg), hexOf(bg)) }));
  it.each(rows)('$fg on $bg ($role) ≥ $min', ({ ratio, min }) => { expect(ratio).toBeGreaterThanOrEqual(min); });
  it('branch colours ≥ 3:1 on the surface (sim/branches.ts)', () => {
    expect(BRANCH_COLORS.length).toBe(8);
    for (const c of BRANCH_COLORS) expect(contrast(c, hexOf('--surface'))).toBeGreaterThanOrEqual(3);
  });
  if (TABLE) {
    it('prints the report', () => {
      const worst = new Map<string, number>();
      for (const r of rows) worst.set(`${r.fg} (${r.role}, seuil ${r.min})`, Math.min(worst.get(`${r.fg} (${r.role}, seuil ${r.min})`) ?? 99, r.ratio));
      console.log([...worst].map(([k, v]) => `${k.padEnd(52)} pire ratio ${v.toFixed(2)}`).join('\n'));
    });
  }
});

describe('hosted terminal colours (xterm.js)', () => {
  const TEXT_COLOURS = ['red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white', 'bright-black', 'bright-red', 'bright-green', 'bright-yellow', 'bright-blue', 'bright-magenta', 'bright-cyan', 'bright-white'];
  it.each(TEXT_COLOURS)('--term-%s ≥ 4.5:1 on the well', (c) => {
    expect(contrast(hexOf(`--term-${c}`), hexOf('--well'))).toBeGreaterThanOrEqual(4.5);
  });
  it('the 16 colours and the selection exist', () => {
    for (const c of ['black', ...TEXT_COLOURS]) expect(tokens.has(`--term-${c}`), c).toBe(true);
    expect(tokens.has('--term-selection')).toBe(true);
  });
});

describe('states distinct for colour-blind people', () => {
  const pairs = STATES.flatMap((a, i) => STATES.slice(i + 1).map((b): [string, string] => [a, b]));
  for (const [name, m] of [['vision normale', null], ...Object.entries(DEFICIENCIES)] as [string, Matrix | null][]) {
    it(`${name}: ΔE gap ≥ 25 between two states`, () => {
      for (const [a, b] of pairs) {
        const d = deltaE(hexOf(a), hexOf(b), m);
        if (TABLE) console.log(`${name.padEnd(14)} ${a}/${b} ΔE ${d.toFixed(1)}`);
        expect(d).toBeGreaterThanOrEqual(25);
      }
    });
  }
});

describe('a single set of tokens', () => {
  const raw = /#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})(?![\w-])|\b(?:rgba?|hsla?|oklch|oklab)\(/i;
  it('no hard-coded colour in styles, chat, ui and core, outside tokens.css', () => {
    expect(sources.length).toBeGreaterThan(40);
    for (const [path, text] of sources) expect(text.length, path).toBeGreaterThan(0);
    const offenders: string[] = [];
    for (const [path, text] of sources) text.split('\n').forEach((line, i) => { if (raw.test(line)) offenders.push(`${path}:${i + 1}`); });
    expect(offenders).toEqual([]);
  });
  it('every colour is a step of the master palette (the same ramps as the world), apart from the notch black and the white on solid fills', () => {
    const outside: string[] = [];
    let seen = 0;
    for (const [name, value] of tokens) {
      if (name === '--notch' || name === '--on-solid') continue;
      const colours = [...value.matchAll(/#([0-9a-f]{6})(?:[0-9a-f]{2})?\b/gi)].map((m) => `#${m[1].toLowerCase()}`)
        .concat([...value.matchAll(/rgb\((\d+) (\d+) (\d+)/g)].map((m) => rgbHex(m[1], m[2], m[3])));
      seen += colours.length;
      for (const c of colours) if (!PALETTE.includes(c)) outside.push(`${name}: ${c}`);
    }
    expect(seen).toBeGreaterThan(60);
    expect(outside).toEqual([]);
  });
  it('a value commented with its ramp step ("brass 3") is that step', () => {
    const ramps: Record<string, readonly string[]> = RAMPS;
    const named = [...tokensCss.matchAll(/^\s*(--[a-z0-9-]+):\s*(#[0-9a-f]{6})[0-9a-f]{0,2};\s*\/\*\s*([a-z]+) (\d)\b/gm)];
    expect(named.length).toBeGreaterThan(50);
    for (const [, name, value, ramp, step] of named) expect(ramps[ramp]?.[Number(step)], name).toBe(value.toLowerCase());
  });
  it('the agent colours are the characters\' shirts, in every ambience', () => {
    for (const T of Object.values(DIRECTIONS)) expect(T.shirts).toEqual([1, 2, 3, 4, 5, 6, 7].map((n) => hexOf(`--agent-${n}`)));
  });
  it('the ramps table of DESIGN.md is the master palette', () => {
    for (const [ramp, steps] of Object.entries(RAMPS)) {
      const row = new RegExp(`^\\| ${ramp[0].toUpperCase()}${ramp.slice(1)} \\| ([^|]+)\\|`, 'm').exec(designMd);
      expect(row?.[1].match(/#[0-9a-f]{6}/g), ramp).toEqual([...steps]);
    }
  });
  it('both documents import tokens.css', () => {
    expect(baseCss).toContain("@import './tokens.css'");
    expect(frameCss).toContain("@import '../styles/tokens.css'");
  });
  it('every token used exists', () => {
    const used = new Set<string>();
    for (const [, text] of sources) for (const m of text.matchAll(/var\((--[a-z0-9-]+)/g)) used.add(m[1]);
    const local = new Set(['--tint', '--b', '--ease-out', '--font', '--mono', '--sans']);
    expect([...used].filter((n) => !n.endsWith('-') && !tokens.has(n) && !local.has(n))).toEqual([]);
  });
});

describe('native: same values as the tokens', () => {
  const palette = (name: string): string => {
    const m = new RegExp(`static let ${name} = hex\\(0x([0-9a-f]{6})`, 'i').exec(paletteSwift);
    if (m === null) throw new Error(`Palette.${name} introuvable`);
    return `#${m[1].toLowerCase()}`;
  };
  const MAP: [string, string][] = [['ink', '--text'], ['dim', '--text-2'], ['warn', '--alert'], ['path', '--tint-sky'], ['accent', '--accent'], ['accept', '--solid-ok'],
    ['deny', '--solid-danger'], ['caution', '--solid-caution'], ['info', '--solid-info']];
  it.each(MAP)('Palette.%s = %s', (name, token) => { expect(palette(name)).toBe(hexOf(token)); });
  it('Palette.neutral = --neutral-fill (the ivory at 16 %)', () => {
    expect(paletteSwift).toContain('static let neutral = ink.withAlphaComponent(0.16)');
    const m = /^rgb\((\d+) (\d+) (\d+) \/ 16%\)$/.exec(tokens.get('--neutral-fill') ?? '');
    expect(m === null ? null : rgbHex(m[1], m[2], m[3])).toBe(hexOf('--text'));
  });
  it('window background (SceneColor) = --bg', () => {
    const m = /srgbRed: (\d+)\.0 \/ 255, green: (\d+)\.0 \/ 255, blue: (\d+)\.0 \/ 255/.exec(productSwift);
    if (m === null) throw new Error('SceneColor introuvable');
    expect(rgbHex(m[1], m[2], m[3])).toBe(hexOf('--bg'));
  });
});
