// Settings › Office › Seasonal decorations: the master switch on top, then each event of the calendar with its dates, a vignette
// of what the office wears for it and its own switch; the list greys out while the master switch is off. The vignettes are drawn by
// code with the world's own drawing functions (pixel/seasonal.ts), once per page, and kept: no image is shipped, nothing runs per
// frame. A vignette opens larger, crisp (a whole number of device pixels per pixel), over the panel; a click or Escape closes it and
// the focus returns to its thumbnail.
import { h } from '../core/dom.ts';
import { getLang, t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import type { SettingsApi } from './settings-native.ts';
import { switchButton } from './settings-view.ts';
import { activeEvents, DEFAULT_ENABLED_EVENTS, EVENTS, eventsToday, nextWindow, type EventId } from '../sim/events.ts';
import { paintVignette, VIGNETTE } from '../pixel/seasonal.ts';

const pictures = new Map<EventId, HTMLCanvasElement>();
/** The event's vignette at one pixel per pixel, drawn the first time it is asked for. */
function vignette(id: EventId): HTMLCanvasElement {
  let cv = pictures.get(id);
  if (cv === undefined) {
    cv = document.createElement('canvas');
    cv.width = VIGNETTE.w; cv.height = VIGNETTE.h;
    const c = cv.getContext('2d');
    if (c !== null) { c.imageSmoothingEnabled = false; paintVignette(c, id); }
    pictures.set(id, cv);
  }
  return cv;
}
/** A copy of the vignette shown `scale` device pixels per pixel (pixelated, so it stays crisp). */
function shown(id: EventId, scale: number, cls: string): HTMLCanvasElement {
  const cv = h('canvas', { class: cls, aria: { hidden: 'true' } });
  cv.width = VIGNETTE.w; cv.height = VIGNETTE.h;
  cv.getContext('2d')?.drawImage(vignette(id), 0, 0);
  const dpr = window.devicePixelRatio || 1;
  cv.style.width = `${(VIGNETTE.w * scale) / dpr}px`; cv.style.height = `${(VIGNETTE.h * scale) / dpr}px`;
  return cv;
}
/** "1 – 26 December", in the interface's language: the window holding today, or the next one. */
function datesOf(id: EventId): string {
  const w = nextWindow(id, eventsToday());
  if (w === null) return '';
  try { return new Intl.DateTimeFormat(getLang(), { month: 'long', day: 'numeric' }).formatRange(w[0], w[1]); } catch { return ''; }
}

export interface SeasonsPanel {
  readonly el: HTMLElement;
  /** Closes the large view if one is open (Escape closes it before the panel). */
  back: () => boolean;
}

/** Every choice goes through the settings (`seasonal`, `seasonal.<id>`), which the world follows. */
export function buildSeasons(api: SettingsApi): SeasonsPanel {
  const sw = (on: boolean, label: string, key: string, then?: (on: boolean) => void): HTMLButtonElement =>
    switchButton(on, { label }, async (v) => { const { ok } = await api.set(key, v); if (ok) then?.(v); return ok; });
  const list = h('ul', { class: 'ssn-list', aria: { label: t('seasonal.events') } });
  const switches: HTMLButtonElement[] = [];
  const grey = (on: boolean): void => {
    list.classList.toggle('off', !on);
    list.setAttribute('aria-disabled', String(!on));
    for (const b of switches) b.disabled = !on;
  };
  const master = h('div', { class: 'sv-row' },
    h('div', { class: 'sv-line' }, h('span', { class: 'fl', text: t('seasonal.all') }),
      sw(prefs.seasonal(), t('seasonal.all'), 'seasonal', grey)),
    h('p', { class: 'fh', text: t('set.seasonal.help') }));

  // The large view, over the panel: a click anywhere or Escape closes it.
  let view: { el: HTMLElement; from: HTMLElement } | null = null;
  const closeView = (): boolean => {
    if (view === null) return false;
    const { el, from } = view;
    view = null; el.remove(); from.focus();
    return true;
  };
  const openView = (id: EventId, name: string, from: HTMLElement): void => {
    closeView();
    const dpr = window.devicePixelRatio || 1;
    const scale = Math.max(1, Math.floor(Math.min((window.innerWidth * 0.86 * dpr) / VIGNETTE.w, (window.innerHeight * 0.7 * dpr) / VIGNETTE.h)));
    const el = h('div', { class: 'ssn-view', role: 'dialog', aria: { label: name, modal: 'true' }, attrs: { tabindex: '-1' } },
      h('figure', {}, shown(id, scale, 'ssn-big'), h('figcaption', {}, h('span', { class: 'ssn-name', text: name }), h('span', { class: 'fh', text: t('seasonal.close_hint') }))));
    el.addEventListener('click', () => closeView());
    (list.closest('.mdl') ?? document.body).append(el);
    view = { el, from };
    el.focus();
  };

  const off = new Set(prefs.seasonalOff()), now = new Set(activeEvents(eventsToday(), new Set(DEFAULT_ENABLED_EVENTS)));
  for (const e of EVENTS) {
    const name = t(e.nameKey), dates = datesOf(e.id);
    const thumb = h('button', { class: 'ssn-thumb', type: 'button', title: t('seasonal.preview', { name }), aria: { label: t('seasonal.preview', { name }) } }, shown(e.id, 1, 'ssn-small'));
    thumb.addEventListener('click', () => openView(e.id, name, thumb));
    const toggle = sw(!off.has(e.id), name, `seasonal.${e.id}`);
    switches.push(toggle);
    list.append(h('li', { class: 'ssn-row' }, thumb,
      h('div', { class: 'ssn-text' },
        h('span', { class: 'fl' }, name, now.has(e.id) ? h('span', { class: 'ssn-now', text: t('seasonal.now') }) : null),
        dates === '' ? null : h('span', { class: 'fh', text: dates })),
      toggle));
  }
  grey(prefs.seasonal());
  return { el: h('div', { class: 'mdl-body ssn' }, master, list), back: closeView };
}
