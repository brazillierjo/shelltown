// The languages the dictation's transcriber offers (the host's `locales` op, macOS 26): one list for the microphone's menu and for
// Settings. Empty where the host cannot say (a browser tab, macOS 14 or 15): the language controls are then hidden. Asking touches no
// microphone. The chosen language goes through here too, so that the status bar's language button and Settings follow each other.
import type { Client } from '../core/client.ts';
import { signalDictation } from '../core/host.ts';
import { t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { dictationLocales, languageName, type DictationLanguage } from './dictation-model.ts';

let list: readonly DictationLanguage[] = [];
let asked: Client | null = null;
const listeners = new Set<() => void>();

export const dictationLanguages = (): readonly DictationLanguage[] => list;
/** The rows for the microphone's menu and for Settings: the Mac's language first (id ''), then the languages by name in `uiLang`. */
export function dictationLanguageRows(uiLang: string): { id: string; name: string; installed: boolean }[] {
  const rows = list.map((l) => ({ id: l.id, name: languageName(l.id, uiLang), installed: l.installed })).sort((a, b) => a.name.localeCompare(b.name, uiLang));
  return [{ id: '', name: t('dictation.language_system'), installed: true }, ...rows];
}
/** `fn` runs when the list or the chosen language changes. */
export const onDictationLanguages = (fn: () => void): (() => void) => { listeners.add(fn); return () => listeners.delete(fn); };
const changed = (except?: () => void): void => listeners.forEach((fn) => { if (fn !== except) fn(); });

/** The person chose a language (the microphone's menu, Settings): kept for every conversation, and every view of it follows.
 *  `except`: the listener of the view the choice came from, when that view shows it already. */
export function setDictationLocale(tag: string, except?: () => void): void {
  prefs.setDictationLocale(tag);
  changed(except);
}
/** The preferences read back from the engine (`prefs.load`) hold another language: the views follow it. */
export const dictationLocaleLoaded = (): void => changed();

/** Asks the host for the list, once per client; the answer comes back as a host event. */
export function loadDictationLanguages(client: Client): void {
  if (asked === client) return;
  asked = client;
  client.bus.on('host', (raw) => {
    const next = dictationLocales(raw);
    if (next === null) return;
    list = next;
    changed();
  });
  signalDictation('locales');
}
