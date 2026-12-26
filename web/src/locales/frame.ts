// The "frame" catalog: one JSON file per language, the same keys. The English is the reference and the fallback.
import type { Tables } from '../core/catalog.ts';
import de from './frame/de.json';
import en from './frame/en.json';
import es from './frame/es.json';
import fr from './frame/fr.json';
import it from './frame/it.json';
import ja from './frame/ja.json';
import ko from './frame/ko.json';
import zh from './frame/zh.json';

export const frameTables: Tables = { en, fr, it, es, de, ja, zh, ko };
export type FrameKey = keyof typeof en;
