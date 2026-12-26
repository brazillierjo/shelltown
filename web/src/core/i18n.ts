// Main page texts: eight languages (en, fr, it, es, de, ja, zh, ko), fallback to English. The files are in
// `locales/ui/`; the shared mechanics (fallback, parameters, plurals) are in `catalog.ts`. The engine's texts (Label) arrive
// already in the language requested at hello.
import { lookup, lookupPlural, type Lang, type Params } from './catalog.ts';
import { uiTables, type UiKey } from '../locales/ui.ts';

export { detectLang, LANGS, LANG_NAMES, isLang, type Lang } from './catalog.ts';
export type Key = UiKey;

let lang: Lang = 'en';
export const setLang = (l: Lang): void => { lang = l; document.documentElement.lang = l; };
export const getLang = (): Lang => lang;
/** Text of a key, `{name}` replaced by the parameters. */
export const t = (key: Key, params?: Params): string => lookup(uiTables, lang, key, params);
/** Plural text: `base.one`, `base.other`…; `{n}` receives the number. */
export const tn = (base: string, n: number, params?: Params): string => lookupPlural(uiTables, lang, base, n, params);

/** "< 1 min", "47 min", "2 h 05", then days and hours from 48 h on ("7 d 18 h"), never "186 h 23". */
export const duration = (ms: number): string => {
  const m = Math.floor(ms / 60000);
  if (m < 1) return t('duration.lt1');
  if (m < 60) return t('duration.min', { m });
  if (m >= 48 * 60) return t('duration.dh', { d: Math.floor(m / 1440), h: Math.floor((m % 1440) / 60) });
  return t('duration.hm', { h: Math.floor(m / 60), m: String(m % 60).padStart(2, '0') });
};
