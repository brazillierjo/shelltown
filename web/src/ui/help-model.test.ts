import { describe, expect, it } from 'vitest';
import { LANGS } from '../core/catalog.ts';
import type { Key } from '../core/i18n.ts';
import { uiTables } from '../locales/ui.ts';
import { HELP_BASICS, HELP_CLIS, HELP_SECTIONS, tipsFor, versionOf, type Cli } from './help-model.ts';
import { LEGEND_KEYS, LEGEND_SECTIONS } from './legend-model.ts';

const cli = (id: Cli) => HELP_CLIS[id];
const CLIS = Object.entries(HELP_CLIS);
const found = (version: string | null) => ({ found: true, version });

describe('help', () => {
  it('six sections, in the order of the issue, each with its title', () => {
    expect(HELP_SECTIONS.map((s) => s.id)).toEqual(['basics', 'signs', 'claude', 'codex', 'keys', 'intro']);
    expect(Object.keys(HELP_CLIS).sort()).toEqual(['claude', 'codex']);
  });

  it('keeps the legend: every group but the keys, which have their own section', () => {
    expect(LEGEND_SECTIONS.map((s) => s.id)).not.toContain('keys');
    expect(LEGEND_SECTIONS.length).toBeGreaterThan(5);
    expect(LEGEND_KEYS.map((k) => k.id)).toEqual(expect.arrayContaining(['key.search', 'key.dashboard', 'key.agents', 'key.talk', 'key.help']));
  });

  it('every text it shows exists in the eight languages, one or two lines long (90 characters)', () => {
    const names: Key[] = [...HELP_SECTIONS.map((s) => s.title), 'help.title', 'help.open', 'help.close', 'help.show', 'help.intro.t', 'legend.replay', 'tour.replay'];
    const texts: Key[] = ['help.intro.t'];
    for (const b of HELP_BASICS) { names.push(b.name); texts.push(b.text); }
    for (const [, c] of CLIS) {
      names.push(c.more.text);
      for (const x of c.tips) { names.push(x.name); texts.push(x.text); for (const k of x.keys) if (k.startsWith('legend.')) names.push(k as Key); }
    }
    for (const lang of LANGS) {
      const table = uiTables[lang] ?? {};
      for (const k of [...names, ...texts]) expect(table[k], `${lang}:${k}`).toBeTruthy();
      for (const k of texts) expect([...(table[k] ?? '')].length, `${lang}:${k}`).toBeLessThanOrEqual(90);
    }
  });

  it('the "More" line names the command it shows', () => {
    for (const [, c] of CLIS) for (const lang of LANGS) expect(uiTables[lang]?.[c.more.text], `${lang}:${c.more.text}`).toContain('{cmd}');
  });

  it('each tip has a unique id in its CLI, something to press or type, and the version it was checked on', () => {
    for (const [id, c] of CLIS) {
      const ids = c.tips.map((x) => x.id);
      expect(new Set(ids).size, id).toBe(ids.length);
      for (const x of c.tips) {
        expect(x.keys.length, x.id).toBeGreaterThan(0);
        expect(versionOf(x.checked), `${id} ${x.id}`).not.toBeNull();
      }
    }
  });

  it('reads the versions the CLIs print', () => {
    expect(versionOf('2.1.292 (Claude Code)')).toBe('2.1.292');
    expect(versionOf('codex-cli 0.167.1')).toBe('0.167.1');
    expect(versionOf('codex-cli 1.2')).toBe('1.2');
    expect(versionOf('unknown')).toBeNull();
    expect(versionOf(null)).toBeNull();
  });

  it('shows a tip only on the version it was checked on or a newer one', () => {
    const claude = cli('claude');
    const all = claude.tips.length;
    expect(tipsFor(claude, found('2.1.292 (Claude Code)'))).toHaveLength(all);
    expect(tipsFor(claude, found('2.1.300 (Claude Code)'))).toHaveLength(all);
    expect(tipsFor(claude, found('2.2.0 (Claude Code)'))).toHaveLength(all);
    expect(tipsFor(claude, found('3.0.0 (Claude Code)'))).toHaveLength(all);
    expect(tipsFor(claude, found('2.1.291 (Claude Code)'))).toHaveLength(0);
    expect(tipsFor(claude, found('2.0.400 (Claude Code)'))).toHaveLength(0);
    expect(tipsFor(claude, found('1.9.999 (Claude Code)'))).toHaveLength(0);
    // A tip checked later than the others stays hidden until the CLI reaches its version.
    const later = { ...claude, tips: [...claude.tips, { ...claude.tips[0], id: 'later', checked: '2.2.0' }] };
    expect(tipsFor(later, found('2.1.292 (Claude Code)')).map((x) => x.id)).not.toContain('later');
    expect(tipsFor(later, found('2.2.0 (Claude Code)')).map((x) => x.id)).toContain('later');
  });

  it('no tips for a CLI that is absent, unanswered or whose version cannot be read: its section hides', () => {
    for (const [, c] of CLIS) {
      expect(tipsFor(c, { found: false, version: null })).toEqual([]);
      expect(tipsFor(c, { found: false, version: '9.9.9' })).toEqual([]);
      expect(tipsFor(c, found(null))).toEqual([]);
      expect(tipsFor(c, found('not a version'))).toEqual([]);
      expect(tipsFor(c, null)).toEqual([]);
      expect(tipsFor(c, undefined)).toEqual([]);
    }
    expect(tipsFor(cli('codex'), found('codex-cli 0.167.1'))).toHaveLength(cli('codex').tips.length);
    expect(tipsFor(cli('codex'), found('codex-cli 0.166.9'))).toHaveLength(0);
  });
});
