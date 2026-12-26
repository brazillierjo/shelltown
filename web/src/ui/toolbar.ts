// The inventory-style toolbar at the bottom of the office, and its sheet: the live view of the tools in use, with the agents using
// them, and "All tools", the history since the start. Apart from index.ts because it keeps a state of its own (the slots, their order
// of arrival, the sheet and what it shows) that nothing else reads.
import { consumePress } from '../core/press.ts';
import type { Client, Session } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { duration, getLang, t, tn } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { clampX, stageLeft, stageWidth } from '../core/stage.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { glyph, setGlyph, toolGlyph, toolTint } from './glyphs.ts';
import { MINIMAP } from './minimap.ts';
import { focusBack, placeUnder } from './popup.ts';
import { rise } from './slide.ts';
import { agentColor, compact, GRACE_MS, liveTools, prettyTool, visibleTools } from './toolbar-model.ts';

export interface ToolbarDeps {
  root: HTMLElement;
  world: World;
  client: Client;
  /** "All tools" in the corner's "More": the bar shows or hides it with its own, and its sheet opens under it. */
  allButton: HTMLButtonElement;
  /** Goes to an agent (a slot used by one agent, a row of the sheet). */
  goTo: (s: Session) => void;
}

export interface Toolbar {
  /** The bar: the HUD's bottom band is measured on it. */
  el: HTMLElement;
  /** Follows the tools in use; `force`: the slots are laid again even if nothing seems to have changed (a snapshot). */
  update(force?: boolean): void;
  /** "All tools": the full list, above the bar's button or under the corner's. */
  showAllTools(anchor: HTMLElement): void;
  /** Lets go of what the bar holds: its sheet closes and no agent stays put forward. */
  release(): void;
  sheetOpen(): boolean;
  /** Escape on the sheet: it closes, and the focus goes back to what opened it. */
  dismissSheet(): void;
  /** Folds or unfolds the bar as the preference says (it is kept across launches). */
  applyFold(): void;
}

export function mountToolbar(d: ToolbarDeps): Toolbar {
  const { root, world, client, allButton: allBtn, goTo } = d;
  // Inventory-style toolbar: the live view. One slot per tool in use, with the agents using it.
  //   A tool that just finished stays a few seconds while fading (no flicker); at rest, it is gone.
  //   Each slot keeps its place (order of arrival) and is only updated if its agents change.
  //   The history (cumulative counters, failures, refusals, last use) lives in "All tools".
  //   With no slot left the bar goes away, "All tools" with it (still under the corner's "More"), and comes back with the next tool.
  //   Away, it keeps its box (hidden, not removed): the studio in full screen keeps clear of it, and nothing reframes as tools come and go.
  const bar = h('div', { class: 'toolbar away', role: 'toolbar', aria: { label: t('toolbar.label') }, attrs: { lang: getLang() } });
  const barFx = rise(bar, () => world.rig.reduce);
  let barOn = false;
  interface Slot { el: HTMLButtonElement; g: HTMLElement; label: HTMLElement; badge: HTMLElement; dots: HTMLElement; sig: string }
  const slots = new Map<string, Slot>();
  const order: string[] = [];
  const lastLive = new Map<string, number>();
  let liveNow = new Map<string, Session[]>();
  const toolPop = h('div', { class: 'popup toolpop', role: 'dialog', aria: { label: t('toolbar.label') } });
  toolPop.hidden = true;
  let toolSel: string | null = null;
  let popAnchor: HTMLElement | null = null;
  let popSig = '';
  let hoverTool: string | null = null;
  const lane = h('div', { class: 'toollane' });
  const moreN = h('span', { class: 'tg more-n' });
  const more = h('button', { class: 'slot more', type: 'button', aria: { haspopup: 'dialog', expanded: 'false' }, on: { click: () => showAllTools(more) } }, moreN, h('span', { class: 'tl', text: t('ui.all_tools') }));
  // Folding: the bar shrinks to a tab (the toolbox, how many tools are in use, a chevron) and stays so across launches. The
  // spotlight and the sheet still work from the corner's "More"; unfolding brings the slots back as they are. Its new shape settles
  // in place with the bar's own fade and rise (its size changes at once: no layout is animated).
  const foldN = h('span', { class: 'fold-n' });
  const fold = h('button', { class: 'slot fold', type: 'button', on: { click: () => { prefs.setToolbarFolded(!bar.classList.contains('folded')); applyFold(); if (barOn) barFx.in(); } } });
  function applyFold(): void {
    const on = prefs.toolbarFolded(), label = t(on ? 'toolbar.unfold' : 'toolbar.fold');
    bar.classList.toggle('folded', on);
    fold.replaceChildren(...(on ? [glyph('toolbox'), foldN, glyph('chevron-up')] : [glyph('chevron-down')]));
    fold.title = label; fold.setAttribute('aria-label', label); fold.setAttribute('aria-expanded', String(!on));
    if (on && !toolPop.hidden) closeToolPop();
  }
  bar.append(lane, more, fold);
  root.append(bar, toolPop);
  applyFold();

  const spot = (ids: Iterable<string> | null): void => { world.spotlight = ids === null ? null : new Set(ids); };
  /** The agents highlighted: the one in a row of the sheet, otherwise the users of the hovered tool. */
  const spotTool = (id: string | null): void => { hoverTool = id; spot(id === null ? null : (liveNow.get(id) ?? []).map((s) => s.id)); };
  const dot = (s: Session): HTMLElement => { const d = h('span', { class: 'adot' }); d.style.background = agentColor(s.appearanceSeed); return d; };
  const since = (s: Session): string => (s.currentTool !== null ? duration(Date.now() - s.currentTool.startedAt) : '');
  const sinceOf = (s: Session): number => s.currentTool?.startedAt ?? 0;

  /** Opens the sheet above the slot that requested it, without leaving the window; opened from the corner's "More" ("All tools",
   *  while the bar may be away), under it. */
  function placePop(anchor: HTMLElement): void {
    popAnchor?.setAttribute('aria-expanded', 'false');
    anchor.setAttribute('aria-expanded', 'true');
    popAnchor = anchor;
    const atCorner = !bar.contains(anchor);
    toolPop.classList.toggle('atcorner', atCorner);
    Object.assign(toolPop.style, { top: '', right: '', left: '', bottom: '' });
    if (atCorner) { placeUnder(toolPop, anchor); return; }
    const r = anchor.getBoundingClientRect(), br = bar.getBoundingClientRect();
    const half = Math.max(120, toolPop.offsetWidth / 2);
    toolPop.style.left = `${Math.round(clampX(r.left + r.width / 2 - half, 2 * half, 12) + half)}px`;
    toolPop.style.bottom = `${Math.round(window.innerHeight - br.top + 8)}px`;
  }
  function closeToolPop(): void {
    toolPop.hidden = true; toolSel = null; popSig = '';
    popAnchor?.setAttribute('aria-expanded', 'false'); popAnchor = null;
    spot(null); if (hoverTool !== null) spotTool(hoverTool);
  }
  /** The content of a tool's sheet: cumulative total, then the agents using it now. */
  function fillToolPop(id: string): void {
    const tool = client.model.tools.get(id);
    if (tool === undefined) return;
    clear(toolPop);
    const users = liveNow.get(id) ?? [];
    popSig = users.map((s) => s.id).join(',');
    const p = prettyTool(tool);
    const tile = h('span', { class: 'ptile' }, glyph(toolGlyph(tool.icon)));
    tile.dataset.tint = toolTint(tool.icon, tool.mcpServer);
    const facts = [tn('toolbar.uses', tool.count)];
    if (tool.failureCount > 0) facts.push(tn('ui.failures', tool.failureCount));
    if (tool.deniedCount > 0) facts.push(`${tool.deniedCount} ${t('ui.denied')}`);
    toolPop.append(h('div', { class: 'ph' }, tile, h('span', { class: 'pt', title: p.full }, h('b', { text: p.server === null ? p.action : `${p.server} · ${p.action}` }),
      h('span', { class: 'meta', text: facts.join(' · ') }))));
    if (tool.outage !== null) {
      // The reason alone when it already says "connection down".
      const why = tool.outage.reason.text, head = t('toolbar.outage');
      const lead = head.charAt(0).toUpperCase() + head.slice(1);
      const text = why.trim().toLowerCase() === head.toLowerCase() ? lead : t('ui.label_pair', { label: lead, value: why });
      toolPop.append(h('div', { class: 'warn' }, glyph('warning'), h('span', { text })));
    }
    toolPop.append(h('div', { class: 'sub', text: t('toolbar.agents') }));
    for (const s of users) {
      const d = h('span', { class: 'pd', text: since(s) });
      d.dataset.since = String(sinceOf(s));
      const row = h('button', { class: 'row link', type: 'button', on: { click: () => goTo(s) } }, dot(s), h('span', { class: 'rt', text: s.title ?? t('card.untitled') }), d, glyph('chevron-right', 'gl go'));
      row.addEventListener('pointerenter', () => spot([s.id]));
      row.addEventListener('focus', () => spot([s.id]));
      row.addEventListener('pointerleave', () => spot(hoverTool === null ? null : (liveNow.get(hoverTool) ?? []).map((x) => x.id)));
      row.addEventListener('blur', () => spot(null));
      toolPop.append(row);
    }
    if (users.length === 0) toolPop.append(h('div', { class: 'empty', text: t('ui.nobody_right_now') }));
  }
  function showToolPop(id: string, anchor: HTMLElement): void {
    if (client.model.tools.get(id) === undefined) return;
    if (toolSel === id && popAnchor === anchor) { closeToolPop(); return; }
    toolSel = id;
    fillToolPop(id);
    toolPop.hidden = false;
    placePop(anchor);
  }
  /** The full list: the history, with cumulative counters, failures, refusals and last use. Above the bar's "All tools", or under
   *  the corner when it comes from "More"; a tool picked in it opens its sheet in the same place. */
  function showAllTools(anchor: HTMLElement): void {
    if (toolSel === '*' && popAnchor === anchor) { closeToolPop(); return; }
    toolSel = '*'; popSig = '';
    clear(toolPop);
    toolPop.append(h('div', { class: 'ph' }, h('span', { class: 'pt' }, h('b', { text: t('ui.all_tools') }))));
    const list = h('div', { class: 'plist' });
    const all = [...client.model.tools.values()].filter((x) => x.count > 0 || x.activeCount > 0 || liveNow.has(x.id) || x.outage !== null)
      .sort((a, b) => Number(liveNow.has(b.id)) - Number(liveNow.has(a.id)) || b.count - a.count || a.name.localeCompare(b.name));
    for (const tool of all) {
      const id = tool.id;
      const g = h('span', { class: 'ptile sm' }, glyph(toolGlyph(tool.icon)));
      g.dataset.tint = toolTint(tool.icon, tool.mcpServer);
      const p = prettyTool(tool);
      const extra: string[] = [];
      if (tool.failureCount > 0) extra.push(tn('ui.failures', tool.failureCount));
      if (tool.deniedCount > 0) extra.push(`${tool.deniedCount} ${t('ui.denied')}`);
      if (tool.outage !== null) extra.push(t('toolbar.outage'));
      if (tool.lastUsedAt !== null) extra.push(t('quota.ago', { d: duration(Date.now() - tool.lastUsedAt) }));
      const row = h('button', { class: `row link${liveNow.has(id) ? ' lit' : ''}`, type: 'button', title: p.full, on: { click: () => { toolSel = null; showToolPop(id, anchor); } } },
        g, h('span', { class: 'rtt' }, h('span', { class: 'rt', text: p.server === null ? p.action : `${p.server} · ${p.action}` }), h('span', { class: 'rm', text: extra.join(' · ') })), h('span', { class: 'rc', text: compact(tool.count) }));
      list.append(row);
    }
    toolPop.append(list);
    toolPop.hidden = false;
    placePop(anchor);
  }

  /** Number of slots by width: the bar never goes under the minimap nor under the zoom. */
  const capacity = (): number => { const w = stageWidth() - stageLeft(); return Math.max(3, Math.min(13, Math.floor((w - (w > 900 ? 2 * (MINIMAP.w + 28) : 2 * 60) - 90) / 76))); };
  const newSlot = (id: string): Slot => {
    const g = h('span', { class: 'tg' });
    const label = h('span', { class: 'tl' });
    const badge = h('span', { class: 'count', aria: { hidden: 'true' } });
    const dots = h('span', { class: 'dots', aria: { hidden: 'true' } });
    const el = h('button', { class: 'slot', type: 'button', aria: { haspopup: 'dialog', expanded: 'false' } }, g, label, badge, dots);
    // One agent: go there. Several: choose from a small list.
    el.addEventListener('click', () => { const u = liveNow.get(id) ?? []; if (u.length === 1) goTo(u[0]); else showToolPop(id, el); });
    el.addEventListener('pointerenter', () => spotTool(id));
    el.addEventListener('focus', () => spotTool(id));
    const leave = (): void => { if (hoverTool === id) { hoverTool = null; if (toolSel === null || toolSel === '*') spot(null); } };
    el.addEventListener('pointerleave', leave);
    el.addEventListener('blur', leave);
    return { el, g, label, badge, dots, sig: '' };
  };
  let lastBar = '';
  function updateBar(): void {
    const now = performance.now();
    liveNow = liveTools(client.model.sessions.values());
    foldN.textContent = String(liveNow.size);
    // Arrival: new tools take the end of the queue, the most shared first. Departure: after the grace delay.
    const fresh: string[] = [];
    for (const id of liveNow.keys()) { lastLive.set(id, now); if (!order.includes(id) && client.model.tools.has(id)) fresh.push(id); }
    fresh.sort((a, b) => (liveNow.get(b)?.length ?? 0) - (liveNow.get(a)?.length ?? 0));
    order.push(...fresh);
    for (let i = order.length - 1; i >= 0; i--) if (!liveNow.has(order[i]) && now - (lastLive.get(order[i]) ?? 0) >= GRACE_MS) { lastLive.delete(order[i]); order.splice(i, 1); }
    const { shown, hidden } = visibleTools(order, liveNow, lastLive, now, capacity());
    let used = 0, outages = 0;
    for (const x of client.model.tools.values()) { if (x.count > 0 || x.activeCount > 0 || x.outage !== null) used++; if (x.outage !== null) outages++; }
    const sig = (id: string): string => { const u = liveNow.get(id), x = client.model.tools.get(id); return `${u?.length ?? 0}:${(u ?? []).slice(0, 3).map((s) => s.id).join(',')}:${x?.label}:${x?.outage ? 1 : 0}:${getLang()}`; };
    const key = `${hidden}|${used}|${outages}|${getLang()}|` + shown.map((id) => `${id}:${sig(id)}:${liveNow.has(id) ? 1 : 0}`).join('|');
    // Even if the bar did not change, the open sheet keeps its durations up to date and follows the list of agents.
    if (!toolPop.hidden && toolSel !== null && toolSel !== '*') {
      if ((liveNow.get(toolSel) ?? []).map((s) => s.id).join(',') !== popSig) fillToolPop(toolSel);
      else for (const d of toolPop.querySelectorAll<HTMLElement>('.pd')) d.textContent = duration(Date.now() - Number(d.dataset.since));
    }
    if (hoverTool !== null && (toolSel === null || toolSel === '*')) spot((liveNow.get(hoverTool) ?? []).map((s) => s.id));
    // Nothing goes away under the person's hand: the bar stays while its sheet is open, or the pointer or the focus is on it.
    showBar(shown.length > 0 || (popAnchor !== null && bar.contains(popAnchor)) || bar.matches(':hover') || bar.contains(document.activeElement));
    if (key === lastBar) return;
    lastBar = key;
    const seen = new Set(shown);
    // Going away, the bar fades out as it was: its last slots leave when the next tool comes.
    if (shown.length > 0) for (const [id, s] of slots) if (!seen.has(id)) { s.el.remove(); slots.delete(id); }
    let cursor: Element | null = lane.firstElementChild;
    for (const id of shown) {
      const tool = client.model.tools.get(id);
      if (tool === undefined) continue;
      let s = slots.get(id);
      if (s === undefined) { s = newSlot(id); slots.set(id, s); }
      const users = liveNow.get(id) ?? [];
      const on = users.length > 0, wasLit = s.el.classList.contains('lit'), isNew = s.sig === '';
      const sg = sig(id) + (on ? 1 : 0);
      if (s.sig !== sg) {
        s.sig = sg;
        const p = prettyTool(tool);
        setGlyph(s.g, toolGlyph(tool.icon));
        s.el.dataset.tint = toolTint(tool.icon, tool.mcpServer);
        // "server · tool" on two lines; the full name in a tooltip.
        const text = p.server === null ? p.action : `${p.server}\n${p.action}`;
        if (s.label.textContent !== text) s.label.textContent = text;
        s.el.title = p.full === p.action ? p.action : `${p.server === null ? p.action : `${p.server} · ${p.action}`}\n${p.full}`;
        s.badge.textContent = users.length > 1 ? `×${users.length}` : '';
        clear(s.dots);
        for (const u of users.slice(0, 3)) s.dots.append(dot(u));
        s.el.classList.toggle('out', tool.outage !== null);
        s.el.setAttribute('aria-label', `${p.server === null ? p.action : `${p.server}, ${p.action}`}, ${tn('toolbar.users', users.length)}${tool.outage ? `, ${t('toolbar.outage')}` : ''}`);
      }
      s.el.classList.toggle('lit', on);
      s.el.classList.toggle('fading', !on);
      if (on && (!wasLit || isNew)) { s.el.classList.remove('pulse'); void s.el.offsetWidth; s.el.classList.add('pulse'); }
      if (cursor === s.el) cursor = cursor.nextElementSibling; else lane.insertBefore(s.el, cursor);
    }
    allBtn.hidden = more.hidden = used === 0;
    more.classList.toggle('out', outages > 0);
    moreN.textContent = String(used);
    more.title = [outages > 0 ? tn('toolbar.outages', outages) : '', hidden > 0 ? tn('ui.more_tools_in_use', hidden) : ''].filter(Boolean).join(' · ');
    more.setAttribute('aria-label', t('ui.all_tools_2', { used }) + (more.title ? `, ${more.title}` : ''));
  }
  /** The bar comes back with its first slot (a fade, with a small rise unless motion is reduced) and leaves once the last one has
   *  faded. */
  function showBar(on: boolean): void {
    if (on === barOn) return;
    barOn = on;
    if (on) { bar.classList.remove('away'); barFx.in(); } else barFx.out(() => bar.classList.add('away'));
  }
  /** Escape on the sheet: it closes, and the focus goes back to what opened it ("More" for "All tools" from the corner). */
  function dismissToolPop(): void { const back = popAnchor; closeToolPop(); focusBack(back); }
  window.addEventListener('resize', () => { lastBar = ''; });
  // A click outside the sheet closes it, like a menu.
  window.addEventListener('pointerdown', (e) => {
    const el = e.target as Node;
    if (!toolPop.hidden && !toolPop.contains(el) && !bar.contains(el)) { consumePress(e); closeToolPop(); }
  }, true);

  return {
    el: bar,
    update(force = false) { if (force) lastBar = ''; updateBar(); },
    showAllTools,
    release() { closeToolPop(); spot(null); hoverTool = null; },
    sheetOpen: () => !toolPop.hidden,
    dismissSheet: dismissToolPop,
    applyFold,
  };
}
