// The lock screen over Manhattan (issue #135): zoomed out of the office, the city behind a veil and, in the stage's middle, a large
// pixel clock, the date, the weather when the person turned it on, and how many of their own agents work, rest and wait for them.
// Drawn on the HUD, over the world's canvas; it takes no click (a click anywhere goes back to the office, input.ts). The clock is
// drawn again once a minute; the counts follow the model; the weather comes from the native host only (`weather` host events), and
// the demo shows a fixed one without asking. While it shows, the host is told once a minute (`signalWeather`), which refreshes the
// weather when its own rule says it is due.
import type { Client } from '../../core/client.ts';
import { h } from '../../core/dom.ts';
import { signalWeather } from '../../core/host.ts';
import { getLang, t, type Key } from '../../core/i18n.ts';
import { token } from '../../core/tokens.ts';
import { TONE_LABEL, TONES, toneCounts, type Tone } from '../../ui/dashboard-model.ts';
import { cityMix } from '../city-link.ts';
import type { PixelWorld } from '../world.ts';
import { DIGIT_ROWS, PICTURES, clockText, clockTexels, dateText, h24Of, tempText, weatherPicture, weatherShown } from './lock-model.ts';
import { DEMO_READING, readingOf, type Condition } from './weather.ts';

/** CSS pixels per texel: the clock, and the little pictures. */
const CLOCK_PX = 10, SMALL_CLOCK_PX = 6, PICTURE_PX = 2;
/** The counters' words, but "waiting for you": the lock screen is the person's own. */
const LABEL: Record<Tone, Key> = { ...TONE_LABEL, wait: 'lock.waiting' };
const SKY: Record<Condition, Key> = {
  clear: 'weather.clear', partly: 'weather.partly', cloudy: 'weather.cloudy', fog: 'weather.fog', rain: 'weather.rain', sleet: 'weather.sleet', snow: 'weather.snow', thunder: 'weather.thunder',
};

/** Paints pixel art on a canvas at whole device pixels: `cells` lit texels in `colour`, or a picture's letters in their colours. */
function paint(cv: HTMLCanvasElement, w: number, hgt: number, px: number, draw: (put: (x: number, y: number, colour: string) => void) => void): void {
  const dpr = window.devicePixelRatio || 1, k = Math.max(1, Math.round(px * dpr));
  cv.width = w * k; cv.height = hgt * k;
  cv.style.width = `${(w * k) / dpr}px`; cv.style.height = `${(hgt * k) / dpr}px`;
  const ctx = cv.getContext('2d');
  if (ctx === null) return;
  ctx.clearRect(0, 0, cv.width, cv.height);
  draw((x, y, colour) => { ctx.fillStyle = colour; ctx.fillRect(x * k, y * k, k, k); });
}

function picture(cv: HTMLCanvasElement, art: readonly string[]): void {
  const colours: Record<string, string> = { X: token('--bg'), W: token('--text-hi'), G: token('--work'), B: token('--rest'), V: token('--wait'), Y: token('--metal'), D: token('--rest') };
  paint(cv, art[0].length, art.length, PICTURE_PX, (put) => art.forEach((row, y) => { for (let x = 0; x < row.length; x++) { const c = colours[row[x]]; if (c !== undefined) put(x, y, c); } }));
}

export interface Lock {
  /** The counters (`toneCounts`, counted once for the sidebar and here); nothing while the lock screen is away. */
  update(counts: Record<Tone, number>): void;
  frame(): void;
}

export function mountLock(d: { root: HTMLElement; world: PixelWorld; client: Client }): Lock {
  const { world, client } = d;
  const clock = h('canvas', { class: 'lk-clock', aria: { hidden: 'true' } });
  const spoken = h('span', { class: 'sr-only' });
  const period = h('span', { class: 'lk-period' });
  const date = h('p', { class: 'lk-date' });
  const wxIcon = h('canvas', { class: 'lk-pic', aria: { hidden: 'true' } });
  const wxTemp = h('b', { class: 'lk-temp' }), wxCity = h('span', { class: 'lk-city' });
  const wxText = h('span', { class: 'sr-only' });
  // MET Norway's credit (CC BY 4.0) goes with its data; the demo's fixed weather is nobody's.
  const credit = h('span', { class: 'lk-credit', text: t('lock.credit') });
  const weather = h('p', { class: 'lk-wx' }, wxIcon, wxText, wxTemp, wxCity, credit);
  const nums = {} as Record<Tone, HTMLElement>;
  const items = TONES.map((k) => {
    const icon = h('canvas', { class: 'lk-pic', aria: { hidden: 'true' } });
    picture(icon, PICTURES[k]);
    nums[k] = h('b', { text: '0' });
    return h('li', { class: `lk-n ${k}` }, icon, nums[k], h('span', { text: t(LABEL[k]) }));
  });
  const el = h('section', { class: 'lock', aria: { label: t('lock.title') } },
    h('div', { class: 'lk-time' }, clock, spoken, period), date, weather,
    h('div', { class: 'lk-agents' }, h('p', { class: 'lk-head', text: t('lock.agents') }), h('ul', {}, ...items)));
  el.hidden = true;
  d.root.append(el);

  let shownMinute = -1, wxKey = '', visible = false, opacity = '', small: boolean | null = null;
  // A narrow stage (a small window, panels open) takes the smaller clock. Read when the lock screen is resized, after the layout,
  // never in the frame (which would force one).
  let narrow = false;
  new ResizeObserver(() => { narrow = el.clientWidth > 0 && el.clientWidth < 480; }).observe(el);
  const demo = (): boolean => client.model.demo?.active === true;
  const host = (type: string): { readonly [field: string]: unknown } | undefined => client.hostLast.get(type);

  /** The clock at `px` CSS pixels per texel. */
  function drawClock(now: Date, px: number): void {
    const c = host('clock'), lang = getLang();
    const h24 = typeof c?.h24 === 'boolean' ? c.h24 : h24Of(lang);
    const { time, period: p } = clockText(now, h24, lang);
    const art = clockTexels(time), white = token('--text-hi'), shade = token('--bg');
    // Each texel is two by two finer ones, with a shadow one finer texel below and to the right: the digits stand off the city,
    // whatever is behind them, without a heavy block of black.
    paint(clock, art.width * 2 + 1, DIGIT_ROWS * 2 + 1, px / 2, (put) => {
      const texel = (x: number, y: number, dx: number, colour: string): void => { for (let j = 0; j < 2; j++) for (let i = 0; i < 2; i++) put(2 * x + i + dx, 2 * y + j + dx, colour); };
      for (const [x, y] of art.cells) texel(x, y, 1, shade);
      for (const [x, y] of art.cells) texel(x, y, 0, white);
    });
    spoken.textContent = p === null ? time : `${time} ${p}`;
    period.textContent = p ?? '';
    period.hidden = p === null;
    date.textContent = dateText(now, lang);
  }

  function drawWeather(): void {
    // The demo never asks the host: its weather is fixed. Otherwise, what the host last said, if it is fresh.
    const r = demo() ? DEMO_READING : readingOf(host('weather') ?? {}), shown = weatherShown(r, Date.now()) ? r : null;
    world.weather.set(shown);
    const c = host('clock'), celsius = typeof c?.celsius === 'boolean' ? c.celsius : navigator.language !== 'en-US';
    const key = shown === null ? '' : `${shown.condition}|${shown.night}|${shown.tempC}|${shown.city}|${celsius}`;
    weather.hidden = shown === null;
    credit.hidden = demo();
    if (key === wxKey) return;
    wxKey = key;
    if (shown === null) return;
    picture(wxIcon, weatherPicture(shown.condition, shown.night));
    wxText.textContent = t(SKY[shown.condition]);
    wxTemp.textContent = tempText(shown.tempC, celsius);
    wxCity.textContent = shown.city;
  }

  function update(n: Record<Tone, number>): void {
    if (!visible) return;
    for (const k of TONES) { const v = String(n[k]); if (nums[k].textContent !== v) nums[k].textContent = v; }
  }

  client.bus.on('host', (e) => { if (e.type === 'weather' || e.type === 'clock') { drawWeather(); if (e.type === 'clock') shownMinute = -1; } });
  client.bus.on('demo', () => drawWeather());
  drawWeather();

  function frame(): void {
    const p = world.cityProgress(), on = p > 0;
    if (on !== visible) {
      visible = on; el.hidden = !on;
      if (on) { shownMinute = -1; update(toneCounts(client.model.sessions.values())); }
    }
    if (!on) return;
    const o = cityMix(p).lock.toFixed(2);
    if (o !== opacity) { opacity = o; el.style.opacity = o; }
    // A date is made once a minute, not every frame.
    const now = Date.now(), minute = Math.floor(now / 60000);
    if (minute !== shownMinute || narrow !== small) {
      shownMinute = minute; small = narrow;
      drawClock(new Date(now), narrow ? SMALL_CLOCK_PX : CLOCK_PX);
      drawWeather();
      // Once a minute while it shows: the host refreshes the weather only when its own rule says it is due. Never in the demo.
      if (!demo()) signalWeather();
    }
  }

  return { update, frame };
}
