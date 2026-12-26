// The "ui" catalog: one JSON file per language, the same keys. The English is the reference and the fallback.
import type { Tables } from '../core/catalog.ts';
import de from './ui/de.json';
import en from './ui/en.json';
import es from './ui/es.json';
import fr from './ui/fr.json';
import it from './ui/it.json';
import ja from './ui/ja.json';
import ko from './ui/ko.json';
import zh from './ui/zh.json';

export const uiTables: Tables = { en, fr, it, es, de, ja, zh, ko };
export type UiKey = keyof typeof en;
