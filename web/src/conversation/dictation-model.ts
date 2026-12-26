// The microphone of a conversation's terminal (dictation.ts): what the host says, and what the dictated text becomes before it goes into
// the CLI's input box. Pure, tested.
import { neutralize } from './safe.ts';

type DictationState = 'idle' | 'preparing' | 'listening' | 'finishing' | 'done' | 'denied' | 'unavailable' | 'failed';
const STATES = new Set<string>(['idle', 'preparing', 'listening', 'finishing', 'done', 'denied', 'unavailable', 'failed']);

export interface DictationEvent { state: DictationState; text: string; level: number; reason: string | null; locale: string | null; progress: number | null }

/** A BCP-47 tag as the host writes them ("fr-FR", "zh-Hans-CN"): the host checks the same shape before the system sees one. */
const isLocaleTag = (v: unknown): v is string =>
  typeof v === 'string' && v.length <= 35 && /^[A-Za-z]{2,3}(-[A-Za-z0-9]{1,8})*$/u.test(v);

/** The host's `{type: 'dictation', …}` event, checked; null for anything else. */
export function dictationEvent(e: { readonly type: string; readonly [field: string]: unknown }): DictationEvent | null {
  if (e.type !== 'dictation' || typeof e.state !== 'string' || !STATES.has(e.state)) return null;
  const level = typeof e.level === 'number' && Number.isFinite(e.level) ? Math.min(1, Math.max(0, e.level)) : 0;
  const progress = typeof e.progress === 'number' && Number.isFinite(e.progress) ? Math.min(1, Math.max(0, e.progress)) : null;
  return { state: e.state as DictationState, text: typeof e.text === 'string' ? e.text : '', level, reason: typeof e.reason === 'string' ? e.reason : null, locale: isLocaleTag(e.locale) ? e.locale : null, progress };
}

export interface DictationLanguage { id: string; installed: boolean }

/** The host's `{type: 'dictation-locales', locales: [{id, installed}]}` answer, checked (bad entries dropped); null for anything else. */
export function dictationLocales(e: { readonly type: string; readonly [field: string]: unknown }): DictationLanguage[] | null {
  if (e.type !== 'dictation-locales' || !Array.isArray(e.locales)) return null;
  const seen = new Set<string>();
  const list: DictationLanguage[] = [];
  for (const raw of e.locales.slice(0, 200) as unknown[]) {
    const r = raw as { id?: unknown; installed?: unknown } | null;
    if (r === null || typeof r !== 'object' || !isLocaleTag(r.id) || seen.has(r.id)) continue;
    seen.add(r.id);
    list.push({ id: r.id, installed: r.installed === true });
  }
  return list;
}

/** A language's name in the interface's own language ("français (France)"); the tag itself when the system does not know it. */
const displayNames = new Map<string, Intl.DisplayNames>();
export function languageName(tag: string, uiLang: string): string {
  try {
    let names = displayNames.get(uiLang);
    if (!names) displayNames.set(uiLang, names = new Intl.DisplayNames([uiLang], { type: 'language', languageDisplay: 'dialect' }));
    const name = names.of(tag);
    return name === undefined || name === tag ? tag : name;
  } catch { return tag; }
}

/** The most options a native Settings popup takes: native/Host/SettingsSchema.swift refuses the whole window past it. */
export const SETTINGS_POPUP_MAX = 24;
/** The languages the Settings popup offers, in the order of `rows` (the Mac's language first, id ''): that one, the chosen one and the
 *  downloaded ones before the others, up to `SETTINGS_POPUP_MAX`. `more`: some were left out, which the microphone's menu lists. */
export function settingsLanguages<R extends { readonly id: string; readonly installed: boolean }>(rows: readonly R[], chosen: string): { rows: R[]; more: boolean } {
  const keep = new Set<string>();
  const take = (r: R): void => { if (keep.size < SETTINGS_POPUP_MAX) keep.add(r.id); };
  rows.filter((r) => r.id === '' || r.id === chosen).forEach(take);
  rows.filter((r) => r.installed).forEach(take);
  rows.forEach(take);
  const kept = rows.filter((r) => keep.has(r.id));
  return { rows: kept, more: kept.length < rows.length };
}

/** The tag to hand the host: the chosen language when it is a tag, else '' (the Mac's language). An unsupported choice is not swapped
 *  for another: the host refuses it and the line says so. */
export const startLocale = (chosen: string): string => (isLocaleTag(chosen) ? chosen : '');

const primary = (tag: string): string => (tag.split('-')[0] ?? '').toUpperCase();
/** The language button's short code: the language of `chosen` in capitals ("FR" for fr-CA), or of `system` (the Mac's language, which
 *  '' stands for) when the transcriber `offered` it, English otherwise (the host's fallback); '' when neither is a language tag. */
export function localeCode(chosen: string, system: string, offered: readonly DictationLanguage[]): string {
  if (isLocaleTag(chosen)) return primary(chosen);
  if (!isLocaleTag(system)) return '';
  return offered.some((l) => primary(l.id) === primary(system)) ? primary(system) : 'EN';
}

/** At most this many characters, and this many bytes once encoded: the paste fits in one `terminal.input` with its markers. */
export const DICTATION_MAX_CHARS = 4000;
const MAX_BYTES = 8000;
const encoder = new TextEncoder();

/**
 * The dictated text as it goes into the CLI's input box: escape sequences and control characters removed (line breaks kept), spaces at
 * both ends trimmed, and never a leading `/`, `!`, `#`, `@` or `$` (a text Shelltown pastes never makes the CLI run a command, a shell
 * line, a memory note or a mention). Cut to fit one paste. Empty when nothing is left.
 */
export function dictatedText(raw: string): string {
  let text = neutralize(raw).replace(/^[\s/!#@$]+/u, '').trimEnd();
  if (text.length > DICTATION_MAX_CHARS) text = text.slice(0, DICTATION_MAX_CHARS);
  while (encoder.encode(text).length > MAX_BYTES) text = [...text].slice(0, -64).join('');
  return text.trimEnd();
}

/** The end of the text, for one line of the status bar: the last words heard, an ellipsis before them when cut. */
export function tail(text: string, max = 90): string {
  const flat = text.replace(/\s+/gu, ' ').trim();
  const chars = [...flat];
  return chars.length <= max ? flat : `…${chars.slice(chars.length - max + 1).join('')}`;
}

/** Whether the text may go into the input box now, from what the engine reads on the CLI's screen: an empty box or one holding text.
 *  Under a running turn it waits for the turn's end (the engine would want a key of the person's then); at a dialog, never. */
export const canInsert = (screen: string | null | undefined): boolean => screen === 'idle' || screen === 'typing';

/** How many of the meter's `bars` are lit for a level 0…1: one as soon as anything is heard. */
export const litBars = (level: number, bars = 5): number => (level <= 0.02 ? 0 : Math.max(1, Math.min(bars, Math.round(level * bars))));

/** The bracketed paste the terminal writes, or the plain text without line breaks when the CLI has not asked for bracketed pastes
 *  (a line break would then press Enter). */
export const pasteBytes = (text: string, bracketed: boolean): string => (bracketed ? `\u001b[200~${text}\u001b[201~` : text.replace(/\n+/gu, ' '));
