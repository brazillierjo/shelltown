// The "page" catalog: one JSON file per language, the same keys. The English is the reference and the fallback.
import type { Tables } from '../core/catalog.ts';
import de from './page/de.json';
import en from './page/en.json';
import es from './page/es.json';
import fr from './page/fr.json';
import it from './page/it.json';
import ja from './page/ja.json';
import ko from './page/ko.json';
import zh from './page/zh.json';

export const pageTables: Tables = { en, fr, it, es, de, ja, zh, ko };
export type PageKey = keyof typeof en;
