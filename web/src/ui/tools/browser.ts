// The browser of the tools' dock: back, forward, reload, an address field, and the page itself, which the native host draws in a web view
// of its own over the dock's body (native/Host/BrowserPane.swift): a project's local server, a documentation page, a Claude artifact.
// This page only keeps the room for it and says where it is; it hides it while something of the page covers it (a dialog, the search,
// the tour) or while the dock slides. What the host says of the page shown (its address, its title) is untrusted
// text, shown as text only. In a browser tab (development) there is no native view: the body says so.
import type { Client } from '../../core/client.ts';
import { h } from '../../core/dom.ts';
import { t } from '../../core/i18n.ts';
import { inNativeHost, signalBrowser } from '../../core/host.ts';
import { glyph } from '../glyphs.ts';
import { tbButton } from '../tb-button.ts';
import type { DockTool, ToolDock } from '../tooldock.ts';
import { browserView, toAddress, type BrowserView } from './browser-model.ts';
import { trackNativePane } from './native-pane.ts';

export interface Browser {
  tool: DockTool;
  /** Shows an address in the dock's browser. */
  open(url: string): void;
  /** The view shows an artifact the host loads: the dock comes to the browser. */
  reveal(): void;
}

export function createBrowser(d: { client: Client; root: HTMLElement; dock: () => ToolDock }): Browser {
  const native = inNativeHost();
  let view: BrowserView = { url: '', title: '', canGoBack: false, canGoForward: false, loading: false, failure: null };
  const back = tbButton(t('browser.back'), 'chevron-left', () => signalBrowser('back'));
  const forward = tbButton(t('browser.forward'), 'chevron-right', () => signalBrowser('forward'));
  const reload = tbButton(t('browser.reload'), 'reload', () => signalBrowser(view.loading ? 'stop' : 'reload'));
  const field = h('input', { class: 'br-address', type: 'text', attrs: { placeholder: t('browser.address'), 'aria-label': t('browser.address'), autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off' } });
  field.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { field.value = view.url; field.blur(); e.stopPropagation(); return; }
    if (e.key !== 'Enter') return;
    e.preventDefault();
    const url = toAddress(field.value);
    if (url === null) { field.setAttribute('aria-invalid', 'true'); return; }
    field.removeAttribute('aria-invalid');
    open(url);
    field.blur();
  });
  field.addEventListener('input', () => field.removeAttribute('aria-invalid'));
  const empty = h('p', { class: 'br-empty', text: native ? t('browser.empty') : t('browser.tab_only') });
  // A load that failed (or a page that stopped): one line that says why, and Reload. The native view hides meanwhile.
  const failed = h('span', { attrs: { role: 'status' } });
  const retry = h('button', { class: 'btn small', type: 'button', text: t('browser.reload'), on: { click: () => signalBrowser('reload') } });
  const failure = h('p', { class: 'br-empty' }, failed, h('br'), retry);
  const surface = h('div', { class: 'br-view' }, empty, failure);
  const body = h('div', { class: 'br' }, surface);

  function paint(): void {
    back.disabled = !view.canGoBack;
    forward.disabled = !view.canGoForward;
    if (reload.dataset.loading !== String(view.loading)) { reload.dataset.loading = String(view.loading); reload.replaceChildren(glyph(view.loading ? 'close' : 'reload')); }
    const label = view.loading ? t('browser.stop') : t('browser.reload');
    reload.title = label; reload.setAttribute('aria-label', label);
    if (document.activeElement !== field) field.value = view.url;
    field.title = view.title;
    empty.hidden = view.url !== '' || view.failure !== null;
    failure.hidden = view.failure === null;
    if (view.failure !== null) failed.textContent = t(`browser.failed.${view.failure}`);
    body.classList.toggle('loading', view.loading);
    report();
  }
  // Where the native view lies: the surface's box while the browser shows, no failure is said, and nothing covers it.
  let shown = false;
  const { report } = trackNativePane({ kind: 'browser', surface, root: d.root, dock: d.dock, wanted: () => shown && view.failure === null });

  paint();
  d.client.bus.on('host', (e) => {
    const next = browserView(e);
    if (next === null) return;
    view = next;
    paint();
  });

  function open(url: string): void {
    view = { ...view, url, loading: true };
    paint();
    signalBrowser('open', url);
    reveal();
  }
  function reveal(): void { if (d.dock().current() !== 'browser') d.dock().open('browser'); }

  const tool: DockTool = {
    id: 'browser', name: t('browser.name'), tip: t('dock.tip.browser'), glyph: 'globe',
    head: [back, forward, reload, field],
    body,
    shown: (on) => { shown = on; report(); if (on && view.url === '') field.focus(); },
  };
  return { tool, open, reveal };
}
