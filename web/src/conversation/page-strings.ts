// Words of the conversation window (main page), in `locales/page/`. Action verbs, constant terms: "session" everywhere,
// "agent" for the character. Few words on screen: a state fits in a short chip, its explanatory sentence goes in the
// detail (hover, click, screen reader).
import { lookup, type Params } from '../core/catalog.ts';
import { getLang } from '../core/i18n.ts';
import { pageTables, type PageKey } from '../locales/page.ts';

export type PKey = PageKey;
export const P = (k: PKey, params?: Params): string => lookup(pageTables, getLang(), k, params);
