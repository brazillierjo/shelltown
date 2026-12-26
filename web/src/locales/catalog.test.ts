// Translation guard: every language has every key (and the same {parameters}), no key is orphaned, and each language is
// really translated (not a copy of the English).
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { LANGS, pluralCategory, detectLang, lookup, lookupPlural, type Lang } from '../core/catalog.ts';
import { frameTables } from './frame.ts';
import { pageTables } from './page.ts';
import { uiTables } from './ui.ts';

const DOMAINS = { ui: uiTables, page: pageTables, frame: frameTables } as const;
const SRC = path.resolve(import.meta.dirname, '..');
const sources = (dir: string): string[] => fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
  const p = path.join(dir, e.name);
  if (e.isDirectory()) return e.name === 'locales' ? [] : sources(p);
  return e.name.endsWith('.ts') && !e.name.endsWith('.test.ts') ? [fs.readFileSync(p, 'utf8')] : [];
});
const ALL = sources(SRC).join('\n');
const params = (s: string): string => [...new Set([...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort().join(',');
/** `key.one`, `key.other`: one key in the plural. */
const PLURAL = /^(.+)\.(zero|one|two|few|many|other)$/;

for (const [domain, tables] of Object.entries(DOMAINS)) {
  describe(`${domain} catalog`, () => {
    const en = tables.en;
    const enKeys = Object.keys(en);
    /** A key is plural only if the English has `base.one` and `base.other`. */
    const pluralBases = new Set(enKeys.filter((k) => k.endsWith('.one') && `${k.slice(0, -4)}.other` in en).map((k) => k.slice(0, -4)));
    const baseOf = (k: string): string => { const b = PLURAL.exec(k)?.[1]; return b !== undefined && pluralBases.has(b) ? b : k; };
    const isPlural = (k: string): boolean => baseOf(k) !== k;
    const enBases = new Set(enKeys.map(baseOf));

    it('each language of the product has its file', () => {
      for (const l of LANGS) expect(tables[l], `${domain}/${l}.json`).toBeDefined();
    });

    for (const l of LANGS) {
      it(`${l}: the same keys as the English, the same parameters`, () => {
        const table = tables[l];
        if (table === undefined) return;
        const keys = Object.keys(table);
        if (l === 'en') {
          for (const k of enKeys) expect(en[k], k).not.toBe('');
          return;
        }
        // Plurals: the English has `one` and `other`; a language has the categories of its rules, `other` always.
        const need = (k: string): boolean => {
          const m = PLURAL.exec(k);
          if (m === null || !isPlural(k)) return true;
          if (m[2] === 'other') return true;
          return new Intl.PluralRules(l).resolvedOptions().pluralCategories.includes(m[2] as Intl.LDMLPluralRule);
        };
        const missing = enKeys.filter((k) => need(k) && !(k in table));
        expect(missing, `keys missing in ${l}`).toEqual([]);
        const extra = keys.filter((k) => !enBases.has(baseOf(k)));
        expect(extra, `unknown keys in ${l}`).toEqual([]);
        for (const k of keys) {
          expect(table[k], `${l}:${k} empty`).not.toBe('');
          const ref = en[k] ?? en[`${baseOf(k)}.other`];
          if (ref !== undefined && !isPlural(k)) expect(params(table[k] ?? ''), `${l}:${k} parameters`).toBe(params(ref));
        }
      });
      if (l !== 'en' && l !== 'fr') {
        it(`${l}: translated, not copied from the English`, () => {
          const table = tables[l] ?? {};
          const same = enKeys.filter((k) => table[k] === en[k]).length;
          expect(same / enKeys.length, `share of texts identical to the English in ${l}`).toBeLessThan(0.35);
        });
      }
    }

    it('no orphan key: each one is quoted in the code', () => {
      // A key built at run time (`set.sound.${name}`) counts by its prefix, which must name a key family (it ends with a dot):
      // a short prefix such as `h${level}` would hide every key starting with that letter.
      const dynamic = [...ALL.matchAll(/[`'"]([\w.]+)\$\{/g)].map((m) => m[1] ?? '').filter((p) => p.endsWith('.'));
      const unused = [...enBases].filter((b) => {
        if (domain === 'frame') return !new RegExp(`\\b${b.replace(/\./g, '\\.')}\\b`).test(ALL) && !dynamic.some((p) => b.startsWith(p));
        return !(ALL.includes(`'${b}'`) || ALL.includes(`"${b}"`) || ALL.includes(`\`${b}\``) || dynamic.some((p) => b.startsWith(p)));
      });
      expect(unused, 'keys never used').toEqual([]);
    });
  });
}

describe('mechanics', () => {
  const tables = { en: { a: 'A {x}', b: 'B', 'n.one': '{n} item', 'n.other': '{n} items' }, fr: { a: 'A fr {x}' } };
  it('falls back on the English, never on another language', () => {
    expect(lookup(tables, 'fr', 'a', { x: 1 })).toBe('A fr 1');
    expect(lookup(tables, 'fr', 'b')).toBe('B');
    expect(lookup(tables, 'fr', 'unknown')).toBe('unknown');
  });
  it('plurals follow the language', () => {
    expect(lookupPlural(tables, 'en', 'n', 1)).toBe('1 item');
    expect(lookupPlural(tables, 'en', 'n', 3)).toBe('3 items');
    expect(lookupPlural(tables, 'fr', 'n', 0)).toBe('0 items');
    expect(pluralCategory('en', 1)).toBe('one');
  });
  it('the system language', () => {
    expect(detectLang(['fr-FR', 'en'])).toBe('fr');
    expect(detectLang(['pt-BR', 'en-US'])).toBe('en');
    expect(detectLang(['xx'])).toBe('en');
    expect(detectLang([])).toBe('en');
  });
  it('the languages of the product are known', () => {
    expect(LANGS.every((l: Lang) => /^[a-z]{2}$/.test(l))).toBe(true);
  });
});
