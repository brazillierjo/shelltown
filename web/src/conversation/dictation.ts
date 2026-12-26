// The microphone of a conversation's terminal, at the end of its status bar. A click and the native host listens (Dictation.swift:
// on a click it saw itself, transcribed on this Mac, nothing leaves it); the bar's line shows what it hears, live; a second click and
// the text goes into the CLI's input box as one paste, without Enter: the person reads it, edits it, sends it. Claude Code and Codex
// alike. Never into a dialog: the text then waits on the line, and goes in once the CLI shows its input box again.
import { h } from '../core/dom.ts';
import type { Client } from '../core/client.ts';
import { signalDictation } from '../core/host.ts';
import { getLang, t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { glyph } from '../ui/glyphs.ts';
import { bindMenu } from '../ui/menu.ts';
import { dictationLanguageRows, dictationLanguages, loadDictationLanguages, onDictationLanguages, setDictationLocale } from './dictation-languages.ts';
import { canInsert, dictatedText, dictationEvent, languageName, litBars, localeCode, startLocale, tail, type DictationEvent } from './dictation-model.ts';

export interface Dictation {
  /** The microphone button, for the end of the status bar. */
  button: HTMLButtonElement;
  /** The language button just before it ("FR"): it opens the language menu; hidden until the host lists languages. */
  locale: HTMLButtonElement;
  /** The line that replaces the bar's facts while it listens or has something to say. */
  line: HTMLElement;
  /** The language menu (the language button, or a right-click on the microphone), for the conversation window to hold. */
  menu: HTMLElement;
  /** `refocus` (the default): the focus goes back to the language button. */
  closeMenu(refocus?: boolean): void;
  menuOpen(): boolean;
  /** The conversation changed or its terminal went away: what is being heard is dropped. */
  cancel(): void;
  /** The session changed: the button follows its terminal, and a text that waited for the input box goes in once it is back. */
  sync(): void;
}

export function createDictation(d: {
  client: Client;
  /** The session whose terminal shows, when the person can type into it. */
  target(): string | null;
  /** What the engine reads on that CLI's screen. */
  screen(): string | null | undefined;
  /** Pastes into that session's input box; throws the engine's refusal. */
  paste(sessionId: string, text: string): Promise<void>;
  /** The line shows or goes: the bar hides its facts meanwhile. */
  changed(on: boolean): void;
}): Dictation {
  const button = h('button', { class: 'sb-mic', type: 'button' }, glyph('mic', 'gl'));
  button.setAttribute('aria-pressed', 'false');
  const dot = h('span', { class: 'sd-dot', aria: { hidden: 'true' } });
  const meter = h('span', { class: 'sd-meter', aria: { hidden: 'true' } }, ...Array.from({ length: 5 }, () => h('i')));
  const words = h('span', { class: 'sd-text', role: 'status' });
  const insert = h('button', { class: 'sd-act', type: 'button', text: t('dictation.insert'), on: { click: () => onInsert() } });
  const settings = h('button', { class: 'sd-act', type: 'button', text: t('dictation.settings'), on: { click: () => { if (pane !== null) signalDictation('settings', pane); } } });
  const dismiss = h('button', { class: 'sd-x', type: 'button', title: t('dictation.cancel'), aria: { label: t('dictation.cancel') }, on: { click: () => cancel() } }, glyph('close', 'gl'));
  const locale = h('button', { class: 'sb-tool sb-lang', type: 'button', aria: { haspopup: 'menu', expanded: 'false' } });
  const menu = h('div', { class: 'cw-openin cw-fontmenu cw-dictmenu', role: 'menu', aria: { label: t('dictation.language') } });
  const line = h('div', { class: 'sb-dict' }, dot, meter, words, insert, settings, dismiss);
  line.hidden = true;

  let state: DictationEvent['state'] = 'idle';
  /** The session the person dictates to. */
  let owner: string | null = null;
  /** What was heard and could not go into the input box yet. */
  let waiting: string | null = null;
  let pane: 'microphone' | 'speech' | null = null;
  let pasting = false;

  const isBusy = (): boolean => state === 'preparing' || state === 'listening' || state === 'finishing';

  function paint(e: DictationEvent | null): void {
    const listening = state === 'listening';
    const busy = isBusy();
    button.setAttribute('aria-pressed', String(busy));
    button.classList.toggle('on', busy);
    const label = listening ? t('dictation.stop') : t('dictation.start');
    button.title = label;
    button.setAttribute('aria-label', label);
    line.dataset.state = waiting !== null && !busy ? 'waiting' : state;
    dot.hidden = !listening;
    meter.hidden = !listening;
    [...meter.children].forEach((bar, i) => bar.classList.toggle('lit', i < litBars(e?.level ?? 0)));
    insert.hidden = !(listening || (waiting !== null && !busy));
    // A text that waits: the CLI shows a question, not its input box; it goes in once that is answered.
    const held = waiting !== null && !busy && !canInsert(d.screen());
    line.title = held ? t('dictation.waiting') : '';
    insert.title = held ? t('dictation.waiting') : '';
    settings.hidden = pane === null;
    let text: string;
    const language = e?.locale == null ? null : languageName(e.locale, getLang());
    if (waiting !== null && !busy) text = tail(waiting);
    else if (state === 'listening') text = e !== null && e.text.trim() !== '' ? tail(e.text) : language === null ? t('dictation.listening') : t('dictation.listening_in', { language });
    else if (state === 'preparing') text = e?.progress != null && language !== null ? t('dictation.downloading', { language, percent: Math.round(e.progress * 100) }) : language !== null ? t('dictation.preparing_in', { language }) : t('dictation.preparing');
    else if (state === 'finishing') text = t('dictation.finishing');
    else text = problem(e) ?? '';
    if (words.textContent !== text) words.textContent = text;
    words.classList.toggle('hint', (state === 'listening' && (e === null || e.text.trim() === '')) || busy && state !== 'listening');
    const on = busy || waiting !== null || pane !== null || text !== '';
    if (line.hidden === on) { line.hidden = !on; d.changed(on); }
    paintLocaleState();
  }

  /** What a refusal or a failure says, for the line. */
  function problem(e: DictationEvent | null): string | null {
    if (e === null) return null;
    if (state === 'denied') return e.reason === 'speech' ? t('dictation.denied_speech') : t('dictation.denied_microphone');
    const language = e.locale === null ? null : languageName(e.locale, getLang());
    if (state === 'unavailable') return e.reason === 'system' ? t('dictation.needs_macos') : e.reason === 'language' ? (language === null ? t('dictation.no_language') : t('dictation.no_language_named', { language })) : t('dictation.no_microphone');
    if (state === 'failed') return e.reason === 'model' ? (language === null ? t('dictation.no_model') : t('dictation.no_model_named', { language })) : t('dictation.failed');
    return null;
  }

  async function place(): Promise<void> {
    const text = waiting;
    if (text === null || owner === null || pasting || owner !== d.target() || !canInsert(d.screen())) return;
    pasting = true;
    try {
      await d.paste(owner, text);
      if (waiting === text) waiting = null;
    } catch {
      // Refused (a dialog opened meanwhile, a turn the engine would not interrupt): the text stays on the line, with Insert.
    } finally {
      pasting = false;
      paint(null);
    }
  }

  function onInsert(): void {
    if (state === 'listening') { signalDictation('stop'); return; }
    void place();
  }

  function cancel(): void {
    if (isBusy()) signalDictation('cancel');
    state = 'idle';
    waiting = null;
    pane = null;
    owner = null;
    paint(null);
  }

  button.addEventListener('click', () => {
    if (state === 'listening') { signalDictation('stop'); return; }
    if (state === 'preparing') { cancel(); return; }
    if (state === 'finishing') return;
    const target = d.target();
    if (target === null) return;
    owner = target;
    waiting = null;
    pane = null;
    if (!signalDictation('start', startLocale(prefs.dictationLocale()))) { state = 'unavailable'; paint({ state, text: '', level: 0, reason: 'system', locale: null, progress: null }); }
  });

  // The language: the button beside the microphone ("FR"), or a right-click (or the menu key) on the microphone, lists what the
  // transcriber offers; the choice is kept and shared by every conversation (Settings › Conversations shows the same). Not downloaded
  // yet: marked, and fetched the first time it is used. Not while the microphone is busy: the language in use stays until it is done.
  function paintLocale(): void {
    const chosen = prefs.dictationLocale();
    const code = localeCode(chosen, navigator.language, dictationLanguages());
    if (locale.textContent !== code) locale.textContent = code;
    const label = t('dictation.language_button', { language: chosen === '' ? t('dictation.language_system') : languageName(chosen, getLang()) });
    locale.title = label;
    locale.setAttribute('aria-label', label);
    locale.hidden = dictationLanguages().length === 0 || code === '';
    paintLocaleState();
  }
  /** The microphone's own state, painted at each of its events: the button rests while the microphone cannot be used or is busy. */
  function paintLocaleState(): void {
    locale.disabled = button.disabled || isBusy();
    if (locale.disabled) langMenu.close(false);
  }
  function paintMenu(): void {
    const chosen = prefs.dictationLocale();
    const rows = dictationLanguageRows(getLang());
    menu.replaceChildren(...rows.map((r) => h('button', {
      class: `cw-mi fm-font${r.id === chosen ? ' on' : ''}`, type: 'button', role: 'menuitemradio', aria: { checked: String(r.id === chosen) },
      on: { click: () => { langMenu.close(); setDictationLocale(r.id); } },
    }, h('span', { class: 'fm-name', text: r.name }), ...(!r.installed ? [h('span', { class: 'dl-mark', text: t('dictation.not_downloaded') })] : []))));
  }
  /** The menu opens on the chosen language rather than the first row. */
  const chosenRow = (): HTMLElement | null => menu.querySelector<HTMLElement>('.fm-font.on');
  const langMenu = bindMenu({ button: locale, menu, rows: () => [...menu.querySelectorAll<HTMLElement>('.cw-mi')], place: paintMenu, initial: chosenRow });
  button.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    if (locale.hidden || locale.disabled) return;
    if (langMenu.isOpen()) chosenRow()?.focus(); else langMenu.open();
  });
  onDictationLanguages(() => { paintLocale(); if (langMenu.isOpen()) { paintMenu(); chosenRow()?.focus(); } });
  loadDictationLanguages(d.client);

  d.client.bus.on('host', (raw) => {
    const e = dictationEvent(raw);
    if (e === null || owner === null) return;
    state = e.state;
    pane = state === 'denied' ? (e.reason === 'speech' ? 'speech' : 'microphone') : null;
    if (state === 'done') {
      const text = dictatedText(e.text);
      state = 'idle';
      waiting = text === '' ? null : text;
      paint(e);
      void place();
      return;
    }
    paint(e);
  });

  function sync(): void {
    const target = d.target();
    button.disabled = target === null;
    paintLocaleState();
    if (owner !== null && owner !== target) { cancel(); return; }
    if (waiting !== null) void place();
  }

  paint(null);
  paintLocale();
  return { button, locale, line, menu, closeMenu: langMenu.close, menuOpen: langMenu.isOpen, cancel, sync };
}
