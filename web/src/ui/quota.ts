// Quotas: a gauge button in the top bar, beside the Terminal button, and a small panel anchored below. One section per
// provider (Claude, then Codex): a bar per window, the share used, the reset and the time of the last reading.
// The figures come from the engine (`quota.get`, `quota.updated`), which reads them in the sessions it drives; without reliable data,
// the panel says "unknown". Never a guessed figure.
import { consumePress } from '../core/press.ts';
import type { QuotaProvider, QuotaWindow } from '../../../shared/protocol/protocol.d.ts';
import { aiIcon, aiLabel } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { h, redraw } from '../core/dom.ts';
import { t, type Key } from '../core/i18n.ts';
import { glyph } from './glyphs.ts';
import { barPercent, untilParts, windowKey, worstBadge } from './quota-model.ts';
import { placeUnder } from './popup.ts';

const fill = (key: Key, vars: Record<string, string>): string => Object.entries(vars).reduce((s, [k, v]) => s.replace(`{${k}}`, v), t(key));

/** "2 h 14", "47 min", "3 d 4 h": a duration until (or since) a moment. */
function spell(ms: number): string {
  const p = untilParts(ms);
  if (p.days > 0) return t('duration.dh', { d: p.days, h: p.hours });
  if (p.hours > 0) return fill('quota.hm', { h: String(p.hours), m: String(p.minutes).padStart(2, '0') });
  return fill('quota.min', { m: String(Math.max(1, p.minutes)) });
}

export interface Quota { open(): void; close(): void; toggle(): void; isOpen(): boolean; button: HTMLButtonElement }

export function mountQuota(d: { root: HTMLElement; client: Client }): Quota {
  const { root, client } = d;
  let providers: QuotaProvider[] = [];
  let failed = false;
  let isOpen = false;
  let timer: number | undefined;

  const badgeEl = h('span', { class: 'qbadge', aria: { hidden: 'true' } });
  const button = h('button', { class: 'tb-btn quota', type: 'button', aria: { label: t('quota.open'), haspopup: 'dialog', expanded: 'false' }, title: t('quota.open'), on: { click: () => toggle() } }, glyph('gauge'), badgeEl);
  const panel = h('aside', { class: 'popup quotapop', role: 'dialog', aria: { label: t('quota.title') }, attrs: { tabindex: '-1' } });
  panel.hidden = true;
  const closeBtn = h('button', { class: 'btn icon ghost', type: 'button', aria: { label: t('quota.close') }, title: t('quota.close'), on: { click: () => close() } }, glyph('close'));
  const refreshBtn = h('button', { class: 'btn icon ghost', type: 'button', aria: { label: t('quota.refresh') }, title: t('quota.refresh'), on: { click: () => void load() } }, glyph('clock'));
  const body = h('div', { class: 'qbody', attrs: { 'aria-live': 'polite' } });
  panel.append(h('div', { class: 'ph' }, glyph('gauge'), h('b', { text: t('quota.title') }), h('span', { class: 'qspace' }), refreshBtn, closeBtn), body);
  root.append(panel);

  /** Il y a combien de temps, en mots. */
  const ago = (at: number): string => (Date.now() - at < 60000 ? t('quota.now') : fill('quota.ago', { d: spell(Date.now() - at) }));

  function windowEl(w: QuotaWindow): HTMLElement {
    const key = windowKey(w);
    const name = key !== null ? t(key) : t('quota.window.other');
    const percent = barPercent(w);
    // A normal window says nothing more than its bar: the state is written only when it asks for attention.
    const stateText = w.status === 'ok' ? '' : t(`quota.state.${w.status === 'warning' ? 'near_limit' : w.status}` as Key);
    const reset = w.resetsAt === null ? t('quota.resetUnknown') : fill('quota.resetsIn', { d: spell(w.resetsAt - Date.now()) });
    const bar = h('div', { class: `qbar s-${w.status}`, role: 'progressbar', aria: { label: name, valuemin: '0', valuemax: '100', ...(percent === null ? {} : { valuenow: String(Math.round(percent)), valuetext: `${Math.round(percent)} % ${t('quota.used')}` }) } }, h('i'));
    if (percent !== null) (bar.firstElementChild as HTMLElement).style.width = `${percent}%`;
    else bar.classList.add('na');
    return h('div', { class: 'qwin' },
      h('div', { class: 'qline' }, h('span', { class: 'qn', text: name }), h('span', { class: 'qp', text: percent === null ? t('quota.percentUnknown') : `${Math.round(percent)} %` })),
      bar,
      h('div', { class: 'qline qs' }, h('span', { class: `qst s-${w.status}`, text: stateText }), h('span', { text: reset })));
  }

  function providerEl(p: QuotaProvider): HTMLElement {
    const ai = p.provider === 'codex' ? 'codex' : 'claude';
    const sec = h('section', { class: 'qprov', attrs: { 'data-provider': p.provider } }, h('div', { class: 'qh' }, aiIcon(ai), h('b', { text: aiLabel(ai) })));
    if (p.availability === 'not_installed') sec.append(h('p', { class: 'qnote', text: fill('quota.absent', { name: ai === 'codex' ? 'Codex' : 'Claude Code' }) }));
    else if (p.availability === 'unknown') sec.append(h('p', { class: 'qnote', text: t(p.provider === 'codex' ? 'quota.unknown.codex' : 'quota.unknown.claude') }));
    else {
      for (const w of p.windows) sec.append(windowEl(w));
      if (p.source !== 'simulation' && p.updatedAt !== null) sec.append(h('div', { class: 'qfoot', text: fill('quota.updated', { when: ago(p.updatedAt) }) }));
    }
    return sec;
  }

  function render(): void {
    const badge = worstBadge(providers);
    button.dataset.badge = badge;
    badgeEl.textContent = badge === 'limit' ? '!' : '';
    const label = badge === 'none' ? t('quota.open') : t('ui.label_pair', { label: t('quota.open'), value: t(badge === 'limit' ? 'quota.state.limit_reached' : 'quota.state.near_limit') });
    button.setAttribute('aria-label', label);
    button.title = label;
    if (!isOpen) return;
    redraw(body, () => {
      if (failed && providers.length === 0) body.append(h('p', { class: 'qnote', text: t('quota.unavailable') }));
      for (const p of providers) body.append(providerEl(p));
      if (providers.some((p) => p.source === 'simulation')) body.append(h('div', { class: 'qfoot sim', text: t('quota.simulated') }));
    });
  }

  async function load(): Promise<void> {
    try { providers = (await client.request<{ providers: QuotaProvider[] }>('quota.get', {})).providers ?? []; failed = false; } catch { failed = true; }
    render();
  }

  // The engine pushes one provider on each change; a demo-mode change or a reconnection rereads everything.
  client.bus.on('event', (e) => {
    if (e.name !== 'quota.updated') return;
    const p = (e.data as { provider?: QuotaProvider }).provider;
    if (p === undefined) return;
    providers = ['claude', 'codex'].map((id) => (id === p.provider ? p : providers.find((x) => x.provider === id))).filter((x): x is QuotaProvider => x !== undefined);
    render();
  });
  client.bus.on('demo', () => void load());
  client.bus.on('snapshot', () => void load());

  function open(): void {
    if (isOpen) return;
    isOpen = true;
    placeUnder(panel, button);
    panel.hidden = false;
    button.setAttribute('aria-expanded', 'true');
    button.classList.add('on');
    render();
    void load();
    // The remaining durations advance by themselves while the panel is open.
    timer = window.setInterval(render, 30000);
    closeBtn.focus();
  }
  function close(refocus = true): void {
    if (!isOpen) return;
    isOpen = false;
    window.clearInterval(timer);
    panel.hidden = true;
    button.setAttribute('aria-expanded', 'false');
    button.classList.remove('on');
    if (refocus) button.focus();
  }
  const toggle = (): void => (isOpen ? close() : open());

  window.addEventListener('keydown', (e) => {
    if (!isOpen) return;
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); return; }
    if (e.key === 'Tab') {
      const items = [...panel.querySelectorAll<HTMLElement>('button:not(:disabled)')];
      if (items.length === 0) return;
      const first = items[0], last = items[items.length - 1], at = document.activeElement;
      if (!panel.contains(at)) { e.preventDefault(); first.focus(); }
      else if (e.shiftKey && at === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && at === last) { e.preventDefault(); first.focus(); }
    }
  }, true);
  window.addEventListener('pointerdown', (e) => { const el = e.target as Node; if (isOpen && !panel.contains(el) && !button.contains(el)) { consumePress(e); close(false); } }, true);

  void load();
  render();
  return { open, close: () => close(), toggle, isOpen: () => isOpen, button };
}
