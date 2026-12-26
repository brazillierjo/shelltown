// The sidebar, on the left of the window under the top bar, as in a desktop app: New session and the search; the places (the
// dashboard, every terminal, the meeting, the archives); the counters, which filter the list; who waits for the person, pinned;
// every conversation, room by room; and at its foot the help and "More". The tools' buttons are the ones
// the corner held: moved here, their panels, states and shortcuts work as before. It folds away (the top bar's button, ⌘B), kept
// across launches, and the office takes the room. Folded away, it comes back over the office while the pointer rests on the top bar's
// button or on it, as in a desktop app (`peek`), without taking the office's room; a click on the button keeps it.
import '../styles/frame.css';
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { Client, Session } from '../core/client.ts';
import { aiIcon, aiLabel, aiOf } from '../core/ai.ts';
import { h, redraw } from '../core/dom.ts';
import { duration, t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { setSide } from '../core/stage.ts';
import { TONE_LABEL, TONES, toneCounts, type Tone } from './dashboard-model.ts';
import { Glance } from './glance-model.ts';
import { PressGate } from './press-gate-model.ts';
import { STATE_KEY } from './legend-model.ts';
import { sidebarList, type SideRow } from './sidebar-model.ts';
import { mountContextMenu, type ContextItem } from './context-menu.ts';
import { Selection, rowClick } from './selection-model.ts';
import { slide } from './slide.ts';
import { keyLabel } from './corner-menu.ts';
import { glyph } from './glyphs.ts';

/** The sidebar's width, in CSS px. */
const SIDE_W = 264;

/** A button's shortcut as the sidebar shows it (⌘D), or none. */
const keyOf = (b: HTMLElement): string | null => { const k = b.getAttribute('aria-keyshortcuts'); return k === null ? null : keyLabel(k); };

export interface SidebarDeps {
  root: HTMLElement;
  client: Client;
  events: Bus<AppEvents>;
  reduce: () => boolean;
  /** New session: the panels' own button (its dialog). */
  create: HTMLElement;
  /** The search (⌘K). */
  search: HTMLButtonElement;
  /** The places, in order: a tool's own button and its short name; the label is added to it. */
  places: { btn: HTMLButtonElement; name: string }[];
  /** At the foot: the help, "More" (icon buttons, as they are). */
  foot: HTMLButtonElement[];
  /** Goes to a conversation and opens it. */
  open(s: Session): void;
  /** Opens a conversation and turns its title into the rename field. */
  rename(s: Session): void;
  /** Archives conversations (one confirmation for the CLIs to stop, one Undo). */
  archive(ids: string[]): void;
  /** Archives a project: its idle conversations are filed and its room closes. */
  archiveProject(projectId: string): void;
  /** The camera frames a room. */
  frameRoom(roomId: string): void;
  /** The conversation shown now, if any. */
  shown(): string | null;
}

export interface Sidebar {
  el: HTMLElement;
  /** The counters (the guided tour points at them). */
  counters: HTMLElement;
  /** Read again with the counters' numbers (`toneCounts`): called by the HUD's clock and on the engine's events; drawn only when
   *  what it says changed. */
  update(counts: Record<Tone, number>): void;
  toggle(): void;
  /** Folds it away while the terminals' view shows, then brings back what was (issue 119); what is kept across launches is the
   *  person's own choice only. */
  hold(on: boolean): void;
  isOpen(): boolean;
  /** Folded away, shown over the office for as long as the pointer rests on the top bar's button or on the sidebar itself (on), or
   *  folded again a moment after it left both (off). Nothing while it is open or the terminals' view holds it. */
  peek(on: boolean): void;
  /** A shown/hidden change, for the top bar's button. */
  onToggle(fn: (open: boolean) => void): void;
  /** Leaves select mode (Escape, wherever the focus is); false when it was off. */
  endPick(): boolean;
}

export function mountSidebar(d: SidebarDeps): Sidebar {
  const { client, events } = d;
  const el = h('aside', { class: 'sb', role: 'navigation', aria: { label: t('sidebar.label') } });

  // --- Top: New session, then the search, full width.
  d.search.classList.add('sb-find');
  // New session shows its shortcut (⌘N) at its right, as the places and the search do.
  const createKeys = keyOf(d.create);
  if (createKeys !== null) d.create.append(h('kbd', { text: createKeys }));
  // The pencil, at the search's right: select mode (issue 150), a box to check on every row.
  const pencil = h('button', { class: 'btn icon sb-pick', type: 'button', title: t('sidebar.select'), aria: { label: t('sidebar.select'), pressed: 'false' }, on: { click: () => setPick(!picking) } }, glyph('pencil'));
  const top = h('div', { class: 'sb-top' }, d.create, h('div', { class: 'sb-findrow' }, d.search, pencil));

  // --- The places: one row each, a pictogram and a short name; the shortcut after it when there is one.
  const place = (btn: HTMLButtonElement, name: string, keys: string | null): HTMLButtonElement => {
    btn.classList.add('sb-place');
    btn.append(h('span', { class: 'sb-pl', text: name }));
    if (keys !== null) btn.append(h('kbd', { text: keys }));
    return btn;
  };
  const nav = h('div', { class: 'sb-nav' }, ...d.places.map((p) => place(p.btn, p.name, keyOf(p.btn))));

  // --- The counters: how many work, rest, wait; pressed, the list keeps that state only (the same one again shows everyone).
  let tone: Tone | null = null;
  const nums: Record<Tone, HTMLElement> = { work: h('span', { class: 'n', text: '0' }), rest: h('span', { class: 'n', text: '0' }), wait: h('span', { class: 'n', text: '0' }) };
  const pill = (k: Tone): HTMLButtonElement => h('button', { class: `pill ${k}`, type: 'button', title: t(TONE_LABEL[k]), aria: { pressed: 'false' },
    on: { click: () => { tone = tone === k ? null : k; paintPills(); draw(true); } } },
  h('span', { class: 'dot', aria: { hidden: 'true' } }), nums[k], h('span', { class: 'l', text: t(TONE_LABEL[k]) }));
  const pills: Record<Tone, HTMLButtonElement> = { work: pill('work'), rest: pill('rest'), wait: pill('wait') };
  const counters = h('div', { class: 'counters sb-counters', role: 'group', aria: { label: t('ui.counters') } }, pills.work, pills.rest, pills.wait);
  function paintPills(): void { for (const k of TONES) pills[k].setAttribute('aria-pressed', String(tone === k)); }

  // --- The list.
  const list = h('div', { class: 'sb-list', role: 'list', aria: { label: t('sidebar.conversations') } });
  // Under the list in select mode, once a box is checked: archive them all (the confirmation of issue 128). Below the rows, so none
  // moves when it comes.
  const pickLabel = h('span');
  const pickBar = h('div', { class: 'sb-pickbar' }, h('button', { class: 'btn small', type: 'button', on: { click: () => archivePicked() } }, glyph('archive'), pickLabel));
  pickBar.hidden = true;
  const foot = h('div', { class: 'sb-foot' }, ...d.foot);
  el.append(top, nav, counters, list, pickBar, foot);
  d.root.append(el);

  // Who finished a turn since the person last looked at it: a mark on its row, until the conversation is opened.
  const glance = new Glance();
  const learn = (s: Session): void => glance.learn(s, d.shown());
  client.bus.on('snapshot', () => { for (const s of client.model.sessions.values()) learn(s); });
  client.bus.on('session:added', learn);
  client.bus.on('session:updated', ({ session }) => learn(session));
  client.bus.on('session:removed', (s) => glance.forget(s.id));
  events.on('open-conversation', ({ sessionId }) => glance.seen(sessionId));
  for (const s of client.model.sessions.values()) learn(s);

  // --- Several conversations: ⌘-click toggles a row, ⇧-click extends from the last one clicked, Escape clears. The right-click menu acts
  //   on the whole selection when the row is in it. The selection is shown by the rows' highlight only.
  const sel = new Selection();
  let order: string[] = [];
  const menu = mountContextMenu(d.root, t('sidebar.menu'));
  /** Select mode: a click checks a row instead of opening it. The checked rows are the selection. */
  let picking = false;
  /** Turns select mode on or off; false when it already was. Leaving it clears the selection. */
  function setPick(on: boolean): boolean {
    if (on === picking) return false;
    picking = on;
    pencil.setAttribute('aria-pressed', String(on));
    pencil.classList.toggle('on', on);
    if (!on) sel.clear();
    draw(true);
    return true;
  }
  function archivePicked(): void {
    const ids = sel.ids(order);
    if (ids.length === 0) return;
    setPick(false);
    d.archive(ids);
  }
  const ago = (since: number): string => duration(Math.max(0, Date.now() - since));
  function row(r: SideRow, s: Session, waiting: boolean): HTMLElement {
    const title = r.title ?? t('card.untitled');
    const stateWord = t(STATE_KEY[r.state] ?? 'state.unknown');
    const meta = waiting && r.waitSince !== null ? ago(r.waitSince) : r.assistants > 0 ? `+${r.assistants}` : '';
    const label = [title, stateWord, waiting ? r.roomName : null, r.unread ? t('sidebar.unread') : null, aiLabel(aiOf(s))].filter(Boolean).join(' · ');
    const checked = sel.has(r.id);
    // In select mode the row is the box: checked or not, Space or a click changes it.
    const btn = h('button', { class: `sb-row${d.shown() === r.id ? ' on' : ''}${checked ? ' sel' : ''}`, type: 'button', title: label, role: picking ? 'checkbox' : undefined, aria: { label, current: d.shown() === r.id ? 'true' : 'false', ...(picking ? { checked: String(checked) } : {}) }, attrs: { 'data-key': `${waiting ? 'w' : 'r'}:${r.id}`, 'data-sid': r.id }, on: { click: (e: MouseEvent) => pick(e, s) } },
      picking ? h('span', { class: `px-check${checked ? ' on' : ''}`, aria: { hidden: 'true' } }) : null,
      h('span', { class: `sb-st ${r.tone ?? 'other'}`, aria: { hidden: 'true' } }), aiIcon(aiOf(s)), h('span', { class: 'sb-t', text: title }),
      r.unread ? h('span', { class: 'sb-unread', aria: { hidden: 'true' } }) : null, meta !== '' ? h('span', { class: 'sb-m', text: meta }) : null);
    return h('div', { role: 'listitem' }, btn);
  }

  /** A click on a row: ⌘ toggles it in the selection, ⇧ extends the selection to it, nothing else opens it (and ends the selection).
   *  In select mode a click checks it or not. */
  function pick(e: MouseEvent, s: Session): void {
    const act = rowClick(e, picking);
    if (act === 'toggle') { sel.toggle(s.id); draw(true); return; }
    if (act === 'extend') { sel.extend(s.id, order); draw(true); return; }
    if (sel.clear()) draw(true);
    d.open(s);
  }
  /** The menu of a row, or of a room's header, at (x, y). A right-click on a row outside the selection leaves it alone for that row. */
  function openMenu(target: HTMLElement, x: number, y: number): void {
    const sid = target.closest<HTMLElement>('[data-sid]')?.dataset.sid;
    const head = target.closest<HTMLElement>('.sb-room');
    if (sid !== undefined) {
      const s = client.model.sessions.get(sid);
      if (s === undefined) return;
      if (!sel.has(sid) && sel.clear()) draw(true);
      const ids = sel.has(sid) ? sel.ids(order) : [sid];
      const items: ContextItem[] = ids.length > 1
        ? [{ icon: 'archive', label: t('sidebar.archive_many', { n: ids.length }), run: () => { sel.clear(); draw(true); d.archive(ids); } }]
        : [{ icon: 'message', label: t('sidebar.open'), run: () => d.open(s) },
          { icon: 'pencil', label: t('sidebar.rename'), run: () => d.rename(s) },
          { icon: 'archive', label: t('archive.do'), run: () => d.archive(ids) }];
      menu.show(items, x, y, target.closest<HTMLElement>('.sb-row'));
    } else if (head !== null) {
      const items: ContextItem[] = [{ icon: 'office', label: head.title, run: () => head.click() }];
      const projectId = head.dataset.pid;
      if (projectId !== undefined) items.push({ icon: 'archive', label: t('archive.project'), run: () => d.archiveProject(projectId) });
      menu.show(items, x, y, head);
    }
  }
  list.addEventListener('contextmenu', (e) => {
    const t0 = e.target as HTMLElement;
    if (t0.closest('[data-sid], .sb-room') === null) return;
    e.preventDefault();
    openMenu(t0, e.clientX, e.clientY);
  });
  // The keyboard: the context-menu key, or ⇧F10, on the row that has the focus; Escape ends a selection.
  el.addEventListener('keydown', (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('[data-sid], .sb-room');
    if (row !== null && (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10'))) {
      e.preventDefault();
      const r = row.getBoundingClientRect();
      openMenu(row, r.left + 24, r.bottom);
    } else if (e.key === 'Escape' && !menu.isOpen()) {
      // Leaving select mode clears and draws; a ⌘-click selection is cleared here.
      const ended = setPick(false);
      if (!ended && !sel.clear()) return;
      e.preventDefault();
      e.stopPropagation();
      if (!ended) draw(true);
    }
  });

  let drawn = '';
  // A pointer pressed on the list: no redraw until its release, or the row under the release would be another element and the click
  // would be lost (as in the dashboard). The redraw held back runs after the click that release makes.
  const gate = new PressGate();
  list.addEventListener('pointerdown', () => gate.press(), true);
  const release = (): void => { if (gate.release()) window.setTimeout(() => draw(true), 0); };
  for (const type of ['pointerup', 'pointercancel', 'contextmenu']) window.addEventListener(type, release, true);
  window.addEventListener('blur', release);
  /** Draws the list again when what it says changed (a row, a title, a state, a minute); `force` after a counter was pressed. The row
   *  or room that had the keyboard has it again in the new list. */
  function draw(force = false): void {
    const sessions = client.model.sessions;
    const unread = new Set(glance.rows(sessions).filter((r) => r.kind === 'done').map((r) => r.id));
    const l = sidebarList(client.model, tone, unread);
    const shown = d.shown();
    order = [...l.waiting, ...l.groups.flatMap((g) => g.rows)].map((r) => r.id);
    sel.prune(order);
    const sig = (r: SideRow): string => `${r.id}:${r.title ?? ''}:${r.state}:${r.tone}:${r.assistants}:${r.unread ? 1 : 0}:${r.waitSince === null ? '' : ago(r.waitSince)}`;
    const key = `${tone}|${shown}|${picking}|${sel.key()}|${l.waiting.map(sig).join(',')}|${l.groups.map((g) => `${g.roomId}:${g.name}:${g.rows.map(sig).join(',')}`).join('|')}`;
    if (!force && key === drawn) return;
    if (!gate.allow()) return;
    drawn = key;
    pickBar.hidden = !picking || sel.size === 0;
    pickLabel.textContent = t('sidebar.archive_n', { n: sel.size });
    // Drawn again whole: the place the person reads at and the row that has the keyboard are kept (redraw).
    redraw(list, () => {
      if (l.waiting.length > 0) {
        list.append(h('div', { class: 'sb-head wait', role: 'presentation', text: t('sidebar.waiting') }));
        for (const r of l.waiting) { const s = sessions.get(r.id); if (s !== undefined) list.append(row(r, s, true)); }
      }
      for (const g of l.groups) {
        const room = client.model.rooms.get(g.roomId);
        const head = h('button', { class: 'sb-head sb-room', type: 'button', title: t('sidebar.show_room', { name: g.name }), aria: { label: t('sidebar.show_room', { name: g.name }) }, attrs: { 'data-key': `room:${g.roomId}`, ...(room?.kind === 'project' && room.projectId !== null && client.model.projects.get(room.projectId)?.kind !== 'virtual' ? { 'data-pid': room.projectId } : {}) },
          on: { click: () => { if (room !== undefined) d.frameRoom(room.id); } } },
        h('span', { class: 'sb-rn', text: g.name }), h('span', { class: 'sb-rc', text: String(g.rows.length) }));
        list.append(head);
        for (const r of g.rows) { const s = sessions.get(r.id); if (s !== undefined) list.append(row(r, s, false)); }
      }
      if (l.waiting.length === 0 && l.groups.length === 0) list.append(h('p', { class: 'sb-empty', text: tone === null ? t('sidebar.empty') : t('dash.filter_empty', { state: t(TONE_LABEL[tone]) }) }));
    });
  }
  function update(n: Record<Tone, number>): void {
    for (const k of TONES) {
      const v = String(n[k]);
      if (nums[k].textContent !== v) { nums[k].textContent = v; pills[k].setAttribute('aria-label', `${v} ${t(TONE_LABEL[k])}`); }
    }
    pills.wait.classList.toggle('on', n.wait > 0);
    draw();
  }

  // --- Folding: the sidebar slides out to the left and gives its room to the office; kept across launches.
  const motion = slide(el, 'left', d.reduce);
  let open = prefs.sidebar();
  const listeners: ((open: boolean) => void)[] = [];
  el.hidden = !open;
  setSide(open ? SIDE_W : 0);
  function toggle(): void {
    setOpen(!open);
    prefs.setSidebar(open);
  }
  /** Whether it was open when the terminals' view folded it, while that view shows. */
  let held: boolean | null = null;
  function hold(on: boolean): void {
    if (on === (held !== null)) return;
    if (on) { held = open; if (open) setOpen(false); setPeek(false); return; }
    const was = held;
    held = null;
    if (was === true && !open) setOpen(true);
  }
  // Over the office while pointed at: in at once, out a moment after the pointer left the button and the sidebar (the gap between
  // them is crossed without a flicker).
  let peeking = false;
  let peekTimer = 0;
  function peek(on: boolean): void {
    window.clearTimeout(peekTimer);
    if (on) peekTimer = window.setTimeout(() => setPeek(true), 80);
    else if (peeking) peekTimer = window.setTimeout(() => setPeek(false), 260);
  }
  function setPeek(on: boolean): void {
    // Never shown over the terminals' view; always allowed to leave.
    if (on === peeking || open || (on && held !== null)) return;
    peeking = on;
    if (on) { el.classList.add('peek'); el.hidden = false; motion.in(); return; }
    if (el.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    motion.out(() => { if (!open && !peeking) { el.hidden = true; el.classList.remove('peek'); setPick(false); } });
  }
  el.addEventListener('pointerenter', () => { if (peeking) window.clearTimeout(peekTimer); });
  el.addEventListener('pointerleave', () => peek(false));
  function setOpen(next: boolean): void {
    open = next;
    window.clearTimeout(peekTimer);
    // Shown over the office and now kept: it stays where it is and takes its room.
    if (open && peeking) { peeking = false; el.classList.remove('peek'); setSide(SIDE_W); for (const fn of listeners) fn(open); return; }
    if (open) { el.hidden = false; setSide(SIDE_W); motion.in(); }
    else {
      // The keys leave with it: nothing hidden keeps the focus, nor select mode (Escape would end it unseen).
      if (el.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
      setSide(0);
      motion.out(() => { if (!open) { el.hidden = true; setPick(false); } });
    }
    for (const fn of listeners) fn(open);
  }
  events.on('open-conversation', () => draw(true));
  events.on('close-conversation', () => draw(true));
  update(toneCounts(client.model.sessions.values()));
  return { el, counters, update, toggle, hold, isOpen: () => open, peek, onToggle: (fn) => { listeners.push(fn); }, endPick: () => setPick(false) };
}
