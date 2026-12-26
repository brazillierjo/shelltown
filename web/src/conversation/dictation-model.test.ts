import { describe, expect, it } from 'vitest';
import { DICTATION_MAX_CHARS, canInsert, dictatedText, dictationEvent, dictationLocales, languageName, litBars, localeCode, pasteBytes, SETTINGS_POPUP_MAX, settingsLanguages, startLocale, tail } from './dictation-model.ts';

describe('dictation', () => {
  it('reads the host event, and nothing else', () => {
    expect(dictationEvent({ type: 'dictation', state: 'listening', text: 'salut', level: 0.4 })).toEqual({ state: 'listening', text: 'salut', level: 0.4, reason: null, locale: null, progress: null });
    expect(dictationEvent({ type: 'dictation', state: 'denied', reason: 'microphone' })).toEqual({ state: 'denied', text: '', level: 0, reason: 'microphone', locale: null, progress: null });
    expect(dictationEvent({ type: 'dictation', state: 'listening', level: 7 })?.level).toBe(1);
    expect(dictationEvent({ type: 'dictation', state: 'recording' })).toBeNull();
    expect(dictationEvent({ type: 'browser', state: 'idle' })).toBeNull();
  });
  it('never pastes a leading command character, an escape sequence or a control character', () => {
    expect(dictatedText('  /compact maintenant ')).toBe('compact maintenant');
    expect(dictatedText('! rm -rf / # @x $y')).toBe('rm -rf / # @x $y');
    expect(dictatedText('#@$/ ok')).toBe('ok');
    expect(dictatedText('a\u001b[31mb\u0007c\nd')).toBe('abc\nd');
    expect(dictatedText(' \n ')).toBe('');
  });
  it('fits one paste', () => {
    expect(dictatedText('a'.repeat(9000)).length).toBe(DICTATION_MAX_CHARS);
    expect(new TextEncoder().encode(dictatedText('語'.repeat(4000))).length).toBeLessThanOrEqual(8000);
  });
  it('shows the last words on one line', () => {
    expect(tail('un\ndeux  trois')).toBe('un deux trois');
    const long = tail('x'.repeat(200), 10);
    expect(long).toBe(`…${'x'.repeat(9)}`);
    expect([...long].length).toBe(10);
  });
  it('goes into an input box, never into a dialog', () => {
    for (const s of ['idle', 'typing']) expect(canInsert(s), s).toBe(true);
    for (const s of ['busy', 'dialog', 'unknown', null, undefined]) expect(canInsert(s), String(s)).toBe(false);
  });
  it('lights the meter', () => {
    expect(litBars(0)).toBe(0);
    expect(litBars(0.05)).toBe(1);
    expect(litBars(1)).toBe(5);
  });
  it('pastes in brackets, or on one line when the CLI did not ask for brackets', () => {
    expect(pasteBytes('a\nb', true)).toBe('\u001b[200~a\nb\u001b[201~');
    expect(pasteBytes('a\n\nb', false)).toBe('a b');
  });
  it('reads the language in use and the download progress', () => {
    const e = dictationEvent({ type: 'dictation', state: 'preparing', locale: 'fr-FR', progress: 1.7, reason: 'download' });
    expect(e).toMatchObject({ locale: 'fr-FR', progress: 1, reason: 'download' });
    expect(dictationEvent({ type: 'dictation', state: 'preparing', locale: 'not a tag', progress: Number.NaN })).toMatchObject({ locale: null, progress: null });
  });
  it('reads the languages the transcriber offers, dropping what is not a tag', () => {
    const list = dictationLocales({ type: 'dictation-locales', locales: [{ id: 'fr-FR', installed: true }, { id: 'en-US' }, { id: 'fr-FR', installed: false }, { id: '../x' }, null, 7] });
    expect(list).toEqual([{ id: 'fr-FR', installed: true }, { id: 'en-US', installed: false }]);
    expect(dictationLocales({ type: 'dictation-locales', locales: 'x' })).toBeNull();
    expect(dictationLocales({ type: 'dictation', locales: [] })).toBeNull();
    expect(dictationLocales({ type: 'dictation-locales', locales: [] })).toEqual([]);
  });
  it('names a language in the interface language, or falls back to its tag', () => {
    expect(languageName('fr-FR', 'en').toLowerCase()).toContain('french');
    expect(languageName('zz-ZZ-nonsense-tag-that-is-too-odd', 'en')).toBeTruthy();
  });
  it('keeps the Settings popup within the native bound, with the Mac\'s language, the chosen and the downloaded ones', () => {
    const rows = [{ id: '', installed: true }, ...Array.from({ length: 54 }, (_, i) => ({ id: `l${i}`, installed: i === 50 || i === 53 }))];
    const { rows: kept, more } = settingsLanguages(rows, 'l52');
    expect(kept).toHaveLength(SETTINGS_POPUP_MAX);
    expect(more).toBe(true);
    expect(kept.map((r) => r.id)).toEqual(expect.arrayContaining(['', 'l52', 'l50', 'l53', 'l0']));
    expect(kept).toEqual(rows.filter((r) => kept.includes(r)));
    expect(settingsLanguages(rows.slice(0, 5), '')).toEqual({ rows: rows.slice(0, 5), more: false });
  });
  it('hands the host the chosen language, never another one in its place', () => {
    expect(startLocale('')).toBe('');
    expect(startLocale('fr-FR')).toBe('fr-FR');
    expect(startLocale('de-DE')).toBe('de-DE');
    expect(startLocale('bad tag')).toBe('');
  });
  it('shows the language of the choice, or of the Mac for its own', () => {
    const offered = ['de-DE', 'en-US', 'it-IT', 'ja-JP'].map((id) => ({ id, installed: true }));
    expect(localeCode('fr-CA', 'en-US', offered)).toBe('FR');
    expect(localeCode('zh-Hans-CN', 'en-US', offered)).toBe('ZH');
    expect(localeCode('', 'de-DE', offered)).toBe('DE');
    expect(localeCode('', 'ja', offered)).toBe('JA');
    expect(localeCode('bad tag', 'it-IT', offered)).toBe('IT');
    // The Mac's language, when the transcriber does not offer it: the host dictates in English.
    expect(localeCode('', 'uk-UA', offered)).toBe('EN');
    expect(localeCode('', '', offered)).toBe('');
  });
});
