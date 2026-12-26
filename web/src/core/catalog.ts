// Shared catalogue mechanics: several languages, fallback to English, {name} parameters and plurals (Intl.PluralRules).
export const LANGS = ['en', 'fr', 'it', 'es', 'de', 'ja', 'zh', 'ko'] as const;
export type Lang = (typeof LANGS)[number];

/** Name of each language, written in its own language (Settings picker). */
export const LANG_NAMES: Record<Lang, string> = { en: 'English', fr: 'Français', it: 'Italiano', es: 'Español', de: 'Deutsch', ja: '日本語', zh: '简体中文', ko: '한국어' };

export const isLang = (v: unknown): v is Lang => typeof v === 'string' && (LANGS as readonly string[]).includes(v);

/** System language: the first preferred language the app can write, otherwise English. `zh-TW` or `zh-Hant`: Simplified Chinese (Traditional is not provided). */
export const detectLang = (preferred: readonly string[] = navigator.languages ?? [navigator.language]): Lang => {
  for (const tag of preferred) {
    const base = tag.toLowerCase().split('-')[0] ?? '';
    if (isLang(base)) return base;
  }
  return 'en';
};

type Table = Readonly<Record<string, string>>;
export type Tables = Readonly<Record<'en', Table>> & Readonly<Partial<Record<Lang, Table>>>;
export type Params = Readonly<Record<string, string | number>>;

const fill = (text: string, params?: Params): string => (params === undefined ? text : text.replace(/\{(\w+)\}/g, (m, k: string) => (k in params ? String(params[k]) : m)));

/** Text of a key: the requested language, otherwise English, otherwise the key itself (visible, never empty). */
export const lookup = (tables: Tables, lang: Lang, key: string, params?: Params): string => fill(tables[lang]?.[key] ?? tables.en[key] ?? key, params);

const rules = new Map<Lang, Intl.PluralRules>();
/** Plural category of `n` in this language. */
export const pluralCategory = (lang: Lang, n: number): Intl.LDMLPluralRule => { let r = rules.get(lang); if (r === undefined) { r = new Intl.PluralRules(lang); rules.set(lang, r); } return r.select(n); };

/** Plural text: `key.one`, `key.few`… depending on the language, otherwise `key.other`. `{n}` receives the number. */
export const lookupPlural = (tables: Tables, lang: Lang, base: string, n: number, params?: Params): string => {
  const cat = pluralCategory(lang, n);
  const own = tables[lang];
  const text = own?.[`${base}.${cat}`] ?? own?.[`${base}.other`] ?? tables.en[`${base}.${pluralCategory('en', n)}`] ?? tables.en[`${base}.other`] ?? base;
  return fill(text, { n, ...params });
};
