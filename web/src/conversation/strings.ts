// Words of the isolated frame (raw log, changes, deliverables, pull requests), in `locales/frame/`. The frame receives the language at initialisation.
import { lookupPlural, type Lang, type Params } from '../core/catalog.ts';
import { frameTables, type FrameKey } from '../locales/frame.ts';

export type ChatLang = Lang;
export type SKey = FrameKey;

/** The words of a language: `S.key` (falls back to English) and `S.n('base', 3)` for a plural. */
export type Strings = { readonly [K in SKey]: string } & { readonly n: (base: string, count: number, params?: Params) => string };

const cache = new Map<ChatLang, Strings>();
export const strings = (lang: ChatLang): Strings => {
  let s = cache.get(lang);
  if (s === undefined) {
    const n = (base: string, count: number, params?: Params): string => lookupPlural(frameTables, lang, base, count, params);
    s = { ...frameTables.en, ...frameTables[lang], n } as unknown as Strings;
    cache.set(lang, s);
  }
  return s;
};
