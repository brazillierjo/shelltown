// The terminals' wall: every conversation whose CLI runs in a terminal of the engine, working or at rest, side by side, as many per page
// as the person picks (1 to 8, kept across launches: side by side up to three, then two rows; one button per terminal there is), the
// pages one slide apart. Each pane's head says which CLI runs in it; each pane is the conversation panel's own terminal view
// (terminal-view.ts): what it draws, what it sends and when follow the same rules (F22b), so the wall adds no way into a CLI. Only the page shown holds subscriptions. A conversation is never in the wall and in the panel at once
// (its terminal has one size): opening the wall closes the panel, opening a conversation closes the wall.
import './wall.css';
import { aiIcon, aiLabel, aiOf } from '../core/ai.ts';
import type { Client, Session } from '../core/client.ts';
import { h, isTextField } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { oncePerFrame } from '../core/pace.ts';
import { prefs } from '../core/prefs.ts';
import { toneOf } from '../ui/dashboard-model.ts';
import { STATE_KEY } from '../ui/legend-model.ts';
import { pixelGlyph as glyph } from '../ui/pixel-glyphs.ts';
import { EASE } from '../ui/slide.ts';
import { putImages } from './attach.ts';
import { wallClosesOn } from './escape-model.ts';
import { P } from './page-strings.ts';
import { neutralize } from './safe.ts';
import { createTerminalView, type TerminalView } from './terminal-view.ts';
import { WALL_PER_PAGE, wallOrder, wallPage } from './wall-model.ts';

export interface WallDeps {
  client: Client;
  root: HTMLElement;
  /** While the wall shows, the scene never takes the keys. */
  setTyping(on: boolean): void;
  /** The panel shows a conversation: it closes before the wall opens. */
  closePanel(): void;
  /** Opens one conversation in the panel (the wall has closed). */
  openConversation(sessionId: string): void;
  /** The wall shows, or went away: it covers the stage, so nothing under it needs drawing meanwhile. */
  shown(open: boolean): void;
  /** The app's "Reduce animations": a page fades in place of sliding. */
  reduce(): boolean;
}

export interface Wall {
  toggle(): void;
  close(): void;
  /** A `terminal.frame` of the stream: each pane takes its own. */
  frame(payload: Record<string, unknown>): void;
}

interface Pane { id: string; el: HTMLElement; view: TerminalView; dot: HTMLElement; cli: HTMLElement; name: HTMLElement; where: HTMLElement; opened: boolean }

/** A notice of a pane stays this long in the bar. */
const NOTICE_MS = 6000;

/** Writes a text only when it changed: the wall follows every change of a session. */
const put = (el: HTMLElement, text: string): void => { if (el.textContent !== text) el.textContent = text; };

export function createWall(d: WallDeps): Wall {
  const { client } = d;
  const count = h('span', { class: 'tw-count' });
  const status = h('span', { class: 'tw-status', role: 'status' });
  const prev = h('button', { class: 'cw-ibtn tw-page', type: 'button', title: P('wallPrev'), aria: { label: P('wallPrev') }, on: { click: () => go(-1) } }, glyph('prev', 'gl'));
  const next = h('button', { class: 'cw-ibtn tw-page', type: 'button', title: P('wallNext'), aria: { label: P('wallNext') }, on: { click: () => go(1) } }, glyph('next', 'gl'));
  const pageOf = h('span', { class: 'tw-pageof', aria: { live: 'polite' } });
  const pager = h('div', { class: 'tw-pager' }, prev, pageOf, next);
  const seg = h('div', { class: 'tw-seg', role: 'radiogroup', aria: { label: P('wallPerPage') } });
  const counts = WALL_PER_PAGE.map((n) => {
    const label = P('wallPerPageN', { n });
    const b = h('button', { class: 'tw-col', type: 'button', role: 'radio', title: label, aria: { label }, text: String(n), on: { click: () => choose(n) } });
    seg.append(b);
    return b;
  });
  const closeBtn = h('button', { class: 'cw-ibtn tw-close', type: 'button', title: P('wallClose'), aria: { label: P('wallClose') }, on: { click: () => close(true) } }, glyph('close', 'gl'));
  // How many side by side: its name, then one button per terminal there is (eight at most); hidden while there is only one.
  const per = h('div', { class: 'tw-per' }, h('span', { class: 'tw-per-l', aria: { hidden: 'true' }, text: P('wallPerPage') }), seg);
  const bar = h('div', { class: 'tw-bar' }, h('h2', { class: 'tw-title', text: P('wallTitle') }), count, status, h('span', { class: 'tw-fill' }), pager, per, closeBtn);
  const grid = h('div', { class: 'tw-grid' });
  const empty = h('p', { class: 'tw-empty', text: P('wallEmpty') });
  const el = h('div', { class: 'tw', role: 'dialog', tabindex: -1, aria: { label: P('wallTitle'), modal: 'true' } }, bar, grid, empty);
  el.hidden = true;
  d.root.append(el);

  /** The panes of the page shown; the others hold no subscription. */
  const panes = new Map<string, Pane>();
  let order: string[] = [];
  let perPage = prefs.wallPerPage();
  let page = 0;
  let open = false, noticeTimer = 0;
  /** What had the focus when the wall opened (the sidebar's place, the top bar's button): it gets it back when the wall closes. */
  let opener: HTMLElement | null = null;

  function say(text: string): void {
    status.textContent = neutralize(text);
    window.clearTimeout(noticeTimer);
    noticeTimer = window.setTimeout(() => { status.textContent = ''; }, NOTICE_MS);
  }

  function paneFor(id: string): Pane {
    const dot = h('span', { class: 'tw-dot lg-dot mute' });
    const cli = h('span', { class: 'tw-cli' });
    const name = h('span', { class: 'tw-name' });
    const where = h('span', { class: 'tw-where' });
    // What a pane says goes to the wall's bar, after its name.
    const notice = (text: string): void => say(`${name.textContent}: ${text}`);
    const view: TerminalView = createTerminalView({
      // Eight panes at most: each may take a WebGL context (a browser keeps about sixteen).
      client, webgl: true, setTyping: () => d.setTyping(true), leave: () => el.focus({ preventScroll: true }), notice,
      files: (list) => void putImages(client, client.model.sessions.get(id), list, view, notice),
    });
    view.el.hidden = false;
    const openBtn = h('button', { class: 'cw-ibtn tw-open', type: 'button', title: P('wallOpen'), aria: { label: P('wallOpen') }, on: { click: () => { close(); d.openConversation(id); } } }, glyph('expand', 'gl'));
    return { id, view, dot, cli, name, where, opened: false,
      el: h('section', { class: 'tw-pane', attrs: { 'data-session': id } }, h('div', { class: 'tw-head' }, dot, cli, name, where, openBtn), h('div', { class: 'tw-body' }, view.el)) };
  }

  /** A pane's header: its state as the legend's dot, its CLI, its name, its project and branch. Written only where it changed. */
  function paint(p: Pane, s: Session): void {
    const ai = aiOf(s);
    if (p.cli.dataset.ai !== ai) { p.cli.dataset.ai = ai; p.cli.replaceChildren(aiIcon(ai), h('span', { text: aiLabel(ai) })); }
    put(p.name, neutralize(s.title ?? t('card.untitled')));
    const project = s.projectId === null ? undefined : client.model.projects.get(s.projectId)?.name;
    put(p.where, neutralize([project, s.branch].filter((x): x is string => typeof x === 'string' && x !== '').join(' · ')));
    const tone = `tw-dot lg-dot ${toneOf(s) ?? 'mute'}`, state = t(STATE_KEY[s.state] ?? 'state.unknown');
    if (p.dot.className !== tone) p.dot.className = tone;
    if (p.dot.title !== state) p.dot.title = state;
  }

  /** The page shown follows the conversations and the count chosen: a new terminal goes at the end, a terminal gone takes its pane
   *  with it, a page out of reach comes back to the last one. Runs at every change of a session: the grid is touched only when the
   *  panes of the page changed (`first`: the wall just opened). Returns whether they did. */
  function sync(first = false): boolean {
    if (!open) return false;
    const nextOrder = wallOrder(order, client.model.sessions.values());
    const changed = first || nextOrder.length !== order.length || nextOrder.some((id, i) => id !== order[i]);
    order = nextOrder;
    const at = wallPage(order.length, perPage, page);
    page = at.page;
    const shown = order.slice(at.from, at.to);
    const same = !changed && shown.length === panes.size && shown.every((id) => panes.has(id)) && grid.childElementCount === shown.length;
    // Off the page: no subscription.
    for (const [id, p] of panes) if (!shown.includes(id)) { p.view.dispose(); p.el.remove(); panes.delete(id); }
    let created = false;
    for (const id of shown) {
      const s = client.model.sessions.get(id);
      if (s === undefined) continue;
      let p = panes.get(id);
      if (p === undefined) { p = paneFor(id); panes.set(id, p); created = true; }
      paint(p, s);
    }
    if (same) return false;
    // Moved only when the page changed: a pane taken out and put back would lose the keyboard.
    grid.replaceChildren(...shown.map((id) => (panes.get(id) as Pane).el));
    grid.style.setProperty('--tw-cols', String(at.grid.cols));
    grid.style.setProperty('--tw-rows', String(at.grid.rows));
    count.textContent = order.length === 0 ? '' : String(order.length);
    empty.hidden = order.length > 0;
    pager.hidden = at.pages <= 1;
    pageOf.textContent = `${at.page + 1} / ${at.pages}`;
    pageOf.setAttribute('aria-label', P('wallPageOf', { p: at.page + 1, n: at.pages }));
    prev.disabled = at.page === 0;
    next.disabled = at.page >= at.pages - 1;
    const most = Math.max(1, Math.min(WALL_PER_PAGE.length, order.length));
    per.hidden = most <= 1;
    counts.forEach((b, i) => { b.hidden = WALL_PER_PAGE[i] > most; b.setAttribute('aria-checked', String(WALL_PER_PAGE[i] === Math.min(perPage, most))); });
    // A terminal is measured when it opens: once the grid is laid out.
    if (created) requestAnimationFrame(() => { for (const p of panes.values()) if (!p.opened && open) { p.opened = true; void p.view.open(p.id); } });
    return true;
  }
  // What a pane shows comes from its session and its project: the other events of the engine change nothing here.
  const later = oncePerFrame(() => { sync(); });
  const follow = (): void => { if (open) later(); };
  client.bus.on('session:added', follow);
  client.bus.on('session:updated', follow);
  client.bus.on('session:removed', follow);
  client.bus.on('event', ({ name }) => { if (name.startsWith('project.')) follow(); });
  // Connected again: every subscription is new.
  client.bus.on('snapshot', () => { if (!open) return; for (const p of panes.values()) void p.view.open(p.id); later(); });

  /** Another page, one slide away: the panes come in from the side they go to (reduced motion: they fade in). */
  function go(step: number): void {
    const was = page;
    page = wallPage(order.length, perPage, page + step).page;
    if (page === was || !sync(true)) return;
    const from = d.reduce() ? 'none' : `translateX(${step > 0 ? 56 : -56}px)`;
    grid.animate([{ transform: from, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: d.reduce() ? 140 : 260, easing: EASE });
  }

  function choose(n: number): void {
    // The first terminal of the page shown stays in view with the new count.
    const first = page * perPage;
    perPage = n;
    prefs.setWallPerPage(n);
    page = Math.floor(first / n);
    sync(true);
  }

  function show(): void {
    if (open) return;
    const was = document.activeElement;
    opener = was instanceof HTMLElement && was !== document.body ? was : null;
    d.closePanel();
    open = true;
    el.hidden = false;
    d.setTyping(true);
    d.shown(true);
    sync(true);
    el.focus({ preventScroll: true });
  }

  /** `refocus`: the person closed the wall (Escape, its button, the shortcut): the focus goes back to what opened it. Not when a
   *  conversation opens in its place: that one takes the keyboard. */
  function close(refocus = false): void {
    if (!open) return;
    open = false;
    const hadFocus = el.contains(document.activeElement) || document.activeElement === document.body || document.activeElement === null;
    for (const p of panes.values()) p.view.dispose();
    panes.clear();
    order = [];
    grid.replaceChildren();
    el.hidden = true;
    d.setTyping(false);
    d.shown(false);
    const back = opener;
    opener = null;
    if (refocus && hadFocus && back !== null && back.isConnected && back.offsetParent !== null) back.focus({ preventScroll: true });
  }

  // The wall's own keys, while no terminal has them: Escape closes it (in a terminal, Shift+Escape first leaves it for the wall), the
  // arrows and Page Up/Down turn the pages. Nothing reaches the scene's shortcuts but a ⌘ combination.
  el.addEventListener('keydown', (e) => {
    const inTerminal = (e.target as HTMLElement | null)?.closest('.tw-body') !== null;
    if (!inTerminal && !e.metaKey && !e.altKey && !e.ctrlKey) {
      if (e.key === 'Escape' && !e.shiftKey) { e.preventDefault(); close(true); }
      else if (e.key === 'ArrowRight' || e.key === 'PageDown') { e.preventDefault(); go(1); }
      else if (e.key === 'ArrowLeft' || e.key === 'PageUp') { e.preventDefault(); go(-1); }
    }
    if (!e.metaKey) e.stopPropagation();
  });
  // Escape with the focus outside the wall (the page, the button that opened it, a click that left it nowhere): the wall closes too.
  // Read last, on the way up: a layer above it (a dialog, the search) that used the key has said so.
  window.addEventListener('keydown', (e) => {
    if (!open || e.key !== 'Escape' || e.metaKey || e.altKey || e.ctrlKey) return;
    if (!wallClosesOn(e, { textField: isTextField(e.target instanceof Element ? e.target : null) })) return;
    e.preventDefault();
    close(true);
  });

  return {
    toggle: () => { if (open) close(true); else show(); },
    close: () => close(),
    frame(payload) { for (const p of panes.values()) p.view.frame(payload); },
  };
}
