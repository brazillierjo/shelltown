// Projects dashboard: in the tools' panel on the left (side-panel.ts), one card per project room, then the conversations no card
// lists (the Hot desks, the meeting room…), a group per room under its name. Same data as the floor (the client model, no extra
// request). From it you open a room or an agent, and start a task in a project.
import '../styles/deliverables.css';
import type { ProjectDeliverable } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { h, redraw } from '../core/dom.ts';
import { getLang, t, tn } from '../core/i18n.ts';
import { throttle } from '../core/pace.ts';
import { ago } from '../core/util.ts';
import { glyph } from './glyphs.ts';
import { STATE_KEY } from './legend-model.ts';
import type { SidePanel, SideTool } from './side-panel.ts';
import { displayName } from '../conversation/deliverables-model.ts';
import { neutralize } from '../conversation/safe.ts';
import { TONE_LABEL, groupRows, projectRows, sessionsByRoom, shownSignature, type AgentRow, type GroupRow, type ProjectRow, type Tone } from './dashboard-model.ts';

export interface Dashboard {
  open(): void; close(): void; toggle(): void; isOpen(): boolean; button: HTMLButtonElement;
  /** One room's card, its agents listed (its plate was clicked); `from` gets the focus back. */
  showRoom(roomId: string, from: HTMLElement | null): void;
}

export interface DashboardDeps {
  side: SidePanel;
  client: Client;
  /** Frames the room (back from Manhattan first). */
  openRoom(roomId: string): void;
  /** Opens the agent's conversation. */
  openAgent(sessionId: string): void;
  /** Opens "New session", on this project if one is given. */
  newTask(projectId: string | null): void;
  /** Opens the conversation of a session on one of its deliverables. */
  openDeliverable(sessionId: string, deliverableId: string): void;
  /** Archives a project, as the sidebar's room menu does: its idle conversations are filed and its room closes (one Undo). */
  archiveProject(projectId: string): void;
  /** Called before opening: the popovers of the corner (help, quotas, meeting) close. */
  beforeOpen(): void;
}

/** What the project card knows of its deliverables: asked when the card's list is opened, not before. */
type Delivered = { state: 'loading' } | { state: 'error' } | { state: 'ok'; items: ProjectDeliverable[]; omitted: number };

/** While the engine's events keep coming, the panel is drawn again at most this often (ms). */
const REFRESH_MS = 250;

const money = (usd: number): string => `$${usd.toLocaleString(getLang(), { minimumFractionDigits: usd < 10 ? 2 : 0, maximumFractionDigits: usd < 10 ? 2 : 0 })}`;
/** How the panel writes a moment and a cost: what its change signature reads of them. */
const WORDS = { ago, money };

export function mountDashboard(d: DashboardDeps): Dashboard {
  const { side, client } = d;
  const title = t('dash.project_dashboard');
  const button = h('button', { class: 'btn icon', type: 'button', aria: { label: title, expanded: 'false', keyshortcuts: 'Meta+D' }, title: `${title} (⌘D)`, on: { click: () => toggle() } }, glyph('dashboard'));
  const body = h('div', { class: 'dash-body' });
  const tool: SideTool = { body, closeLabel: t('panel.close'), onClose: () => leave() };

  const expanded = new Set<string>();
  const delivOpen = new Set<string>();
  const delivered = new Map<string, Delivered>();
  /** Bumped whenever `delivered` changes: the change signature reads it instead of serializing the map at every tick. */
  let delivRev = 0;
  let sig = '';
  const shown = (): boolean => side.showing(tool);
  /** Live: the engine's events show at once, then at most every quarter of a second while they keep coming. */
  const refresh = throttle(() => { if (shown()) render(); }, REFRESH_MS);
  /** A pointer is pressed in the panel: nothing is rebuilt until its release, or the row under it would be another one at the
   *  release and lose its click. `late`: a render waits for that release. */
  let pressed = false, late = false;
  body.addEventListener('pointerdown', () => { pressed = true; }, true);
  const release = (): void => {
    if (!pressed) return;
    pressed = false;
    // After the click this release makes (it comes in the same task).
    if (late) { late = false; window.setTimeout(() => { if (shown()) render(); }, 0); }
  };
  // Every way a press ends: released, taken away (a drag, a menu of the system), or the window left behind.
  for (const type of ['pointerup', 'pointercancel', 'contextmenu']) window.addEventListener(type, release, true);
  window.addEventListener('blur', release);
  /** The room whose card alone shows (its plate was clicked), or null for every project. */
  let focus: string | null = null;
  const titleOf = (room: string | null): string => (room === null ? title : client.model.rooms.get(room)?.name ?? title);
  const setDelivered = (projectId: string, st: Delivered): void => { delivered.set(projectId, st); delivRev++; };

  async function loadDeliverables(projectId: string): Promise<void> {
    if (delivered.get(projectId)?.state !== 'ok') setDelivered(projectId, { state: 'loading' });
    render();
    try {
      const r = await client.request<{ items: ProjectDeliverable[]; omitted: number }>('project.deliverables', { projectId });
      setDelivered(projectId, { state: 'ok', items: r.items, omitted: r.omitted });
    } catch { setDelivered(projectId, { state: 'error' }); }
    render();
  }

  function deliverablesEl(r: ProjectRow): HTMLElement {
    const box = h('div', { class: 'dash-dlv', attrs: { id: `dash-dlv-${r.roomId}` } });
    const st = r.projectId === null ? undefined : delivered.get(r.projectId);
    if (st === undefined || st.state === 'loading') box.append(h('p', { class: 'dash-empty', text: t('dash.deliverables_loading') }));
    else if (st.state === 'error') box.append(h('p', { class: 'dash-empty', text: t('dash.deliverables_failed') }));
    else if (st.items.length === 0) box.append(h('p', { class: 'dash-empty', text: t('dash.deliverables_none') }));
    else {
      const ul = h('ul', { class: 'dash-agents' });
      for (const it of st.items) {
        const dl = it.deliverable;
        const total = dl.versions.length + dl.versionsOmitted;
        const meta = [it.sessionTitle === null ? t('card.untitled') : neutralize(it.sessionTitle), tn('dash.deliverables_v', total), ago(dl.lastAt)].join(' · ');
        // A file by its relative path, a Claude artifact by its title: text, never a link (it opens from the conversation).
        const name = neutralize(displayName(dl, t('dash.artifact')));
        ul.append(h('li', {}, h('button', { class: 'dash-agent dash-file', type: 'button', title: name, attrs: { 'data-key': `f:${it.sessionId}:${dl.id}` }, on: { click: () => { close(false); d.openDeliverable(it.sessionId, dl.id); } } },
          h('span', { class: 'dash-at', text: name }),
          h('span', { class: 'dash-am', text: meta }),
          glyph('chevron-right', 'gl go'))));
      }
      box.append(ul);
      if (st.omitted > 0) box.append(h('p', { class: 'dash-empty', text: tn('dash.deliverables_more', st.omitted) }));
    }
    return box;
  }

  const count = (n: number, tone: Tone, label: string): HTMLElement =>
    h('span', { class: `dash-n${n === 0 ? ' zero' : ''}` }, h('i', { class: `lg-dot ${tone}`, aria: { hidden: 'true' } }), h('b', { text: String(n) }), h('span', { text: label }));

  function agentEl(a: AgentRow): HTMLElement {
    const meta = [t(STATE_KEY[a.state] ?? 'state.unknown'), a.branch, ago(a.since), a.assistants > 0 ? tn('dash.assistants', a.assistants) : null].filter((x): x is string => x !== null).join(' · ');
    return h('li', {}, h('button', { class: 'dash-agent', type: 'button', attrs: { 'data-key': `a:${a.id}` }, on: { click: () => { close(false); d.openAgent(a.id); } } },
      h('span', { class: 'dash-at', text: a.title ?? t('card.untitled') }), a.role !== null && h('span', { class: 'role-badge', text: a.role }), h('span', { class: 'dash-am', text: meta }), glyph('chevron-right', 'gl go')));
  }

  function roomEl(r: ProjectRow): HTMLElement {
    const listId = `dash-agents-${r.roomId}`;
    const open = expanded.has(r.roomId);
    const total = r.agents.length;
    const toggleAgents = h('button', { class: 'btn small', type: 'button', text: `${t('set.agents')} (${total})`, attrs: { 'data-key': `t:${r.roomId}` }, aria: { expanded: String(open), controls: listId }, on: { click: () => { if (expanded.has(r.roomId)) expanded.delete(r.roomId); else expanded.add(r.roomId); render(); body.querySelector<HTMLElement>(`[data-key="t:${r.roomId}"]`)?.focus(); } } });
    toggleAgents.disabled = total === 0;
    const newTask = h('button', { class: 'btn small', type: 'button', text: t('panel.new_session'), attrs: { 'data-key': `n:${r.roomId}` }, aria: { label: t('dash.new_session_in', { name: r.name }) }, on: { click: () => { close(false); d.newTask(r.projectId); } } });
    if (!r.canLaunch) { newTask.disabled = true; newTask.title = t('dash.this_project_has_no_folder'); }
    const pid = r.projectId;
    const dlvOpen = pid !== null && delivOpen.has(r.roomId);
    const dlvBtn = h('button', { class: 'btn small', type: 'button', text: t('dash.deliverables'), attrs: { 'data-key': `d:${r.roomId}` }, aria: { expanded: String(dlvOpen), controls: `dash-dlv-${r.roomId}`, label: t('dash.deliverables_of', { name: r.name }) },
      on: { click: () => {
        if (pid === null) return;
        if (delivOpen.has(r.roomId)) { delivOpen.delete(r.roomId); render(); } else { delivOpen.add(r.roomId); void loadDeliverables(pid); }
        body.querySelector<HTMLElement>(`[data-key="d:${r.roomId}"]`)?.focus();
      } } });
    dlvBtn.disabled = pid === null;
    // The card a room sign opens can archive its project (issue 149): one with a folder of the person's, never a virtual one (the demo's).
    // At the title row's end, after the time: the card is named by the project, so the button says no more than its action.
    const archive = pid === null || !r.canLaunch ? null
      : h('button', { class: 'btn small icon dash-archive', type: 'button', title: t('archive.project'), attrs: { 'data-key': `x:${r.roomId}` }, aria: { label: t('archive.project') }, on: { click: () => d.archiveProject(pid) } }, glyph('archive'));
    // A cost no agent reports is left out rather than written "unknown" on every card.
    const cost = r.costUsd === null ? null
      : h('span', { class: 'dash-cost', title: tn('dash.estimated_cost_known_for_of', total, { costKnown: r.costKnown }), text: `${t('dash.est_cost')} ${money(r.costUsd)}${r.costKnown < total ? '+' : ''}` });
    const list = h('ul', { class: 'dash-agents', attrs: { id: listId } }, ...(open ? r.agents.map(agentEl) : []));
    list.hidden = !open;
    return h('section', { class: `dash-room${r.waiting > 0 ? ' wait' : ''}`, aria: { label: r.name } },
      h('div', { class: 'dash-top' },
        h('h3', { text: r.name }), r.hint === null ? null : h('span', { class: 'dash-hint', text: r.hint }),
        h('span', { class: 'dash-last', title: t('dash.last_activity'), text: ago(r.lastActiveAt) }), archive),
      h('div', { class: 'dash-stats' }, count(r.working, 'work', t(TONE_LABEL.work)), count(r.paused, 'rest', t(TONE_LABEL.rest)), count(r.waiting, 'wait', t(TONE_LABEL.wait)), cost),
      r.branches.length === 0 ? null : h('div', { class: 'dash-branches', aria: { label: t('dash.branches_in_progress') } }, glyph('branch'),
        ...r.branches.map((b) => h('span', { class: 'dash-branch', text: b.count > 1 ? `${b.name} · ${b.count}` : b.name }))),
      h('div', { class: 'dash-actions' },
        h('button', { class: 'btn small', type: 'button', text: t('dash.show_room'), attrs: { 'data-key': `o:${r.roomId}` }, aria: { label: t('dash.show_room_2', { name: r.name }) }, on: { click: () => { close(false); d.openRoom(r.roomId); } } }),
        newTask,
        dlvBtn,
        toggleAgents),
      dlvOpen ? deliverablesEl(r) : null,
      list);
  }

  /** The conversations of a room with no project card, under the room's name: the same rows as a card's agents, always listed. */
  function groupEl(g: GroupRow): HTMLElement {
    const headId = `dash-gh-${g.roomId}`;
    return h('section', { class: 'dash-group', attrs: { 'data-room': g.roomId }, aria: { labelledby: headId } },
      h('h3', { class: 'dash-gh', attrs: { id: headId } }, h('span', { class: 'dash-gt', text: g.name }), h('span', { class: 'dash-gn', text: String(g.agents.length) })),
      h('ul', { class: 'dash-agents' }, ...g.agents.map(agentEl)));
  }

  function render(): void {
    if (pressed) { late = true; return; }
    const byRoom = sessionsByRoom(client.model);
    const all = projectRows(client.model, byRoom);
    // The room shown alone went away (archived, moved): every project again.
    if (focus !== null && !all.some((r) => r.roomId === focus)) { focus = null; side.retitle(tool, title); }
    const inRoom = focus === null ? all : all.filter((r) => r.roomId === focus);
    const rows = inRoom;
    // The conversations no card lists come after the projects; not when one room is shown alone.
    const others = focus !== null ? [] : groupRows(client.model, byRoom);
    // Nothing is redrawn if nothing shown changed: focus and reading do not jump, a click finds its row. The rows are signed by
    // what they write (a duration as its words, which change once a minute), never by the times and costs every event moves. An
    // open list of deliverables writes durations of its own: it is read again every minute.
    const minute = delivOpen.size > 0 ? Math.floor(Date.now() / 60000) : 0;
    const next = `${minute}|${getLang()}|${focus}|${[...delivOpen].join(',')}|${delivRev}|${shownSignature(rows, others, expanded, WORDS)}`;
    if (next === sig) return;
    sig = next;
    // Drawn again whole, as often as a busy office changes: the place the person reads at is kept (redraw).
    redraw(body, () => {
      // One room shown alone: a way back to every project, first.
      if (focus !== null) body.append(h('button', { class: 'btn small dash-back', type: 'button', attrs: { 'data-key': 'back' }, on: { click: () => { focus = null; side.retitle(tool, title); render(); } } }, glyph('dashboard'), h('span', { text: t('dash.project_dashboard') })));
      // The rooms where someone waits come first.
      if (rows.length === 0) {
        body.append(h('p', { class: 'dash-empty', text: t('dash.no_project_yet_start_a') }),
          h('button', { class: 'btn primary small', type: 'button', text: t('dash.new_session'), on: { click: () => { close(false); d.newTask(null); } } }));
      } else for (const r of rows) body.append(roomEl(r));
      for (const g of others) body.append(groupEl(g));
    });
  }

  function open(): void {
    if (!shown()) present(button, null);
  }
  function showRoom(roomId: string, from: HTMLElement | null): void {
    expanded.add(roomId);
    present(from, roomId);
  }
  /** Into the tools' panel, live: the engine's events redraw it (`refresh`). Already there, it changes what it shows in place:
   *  every project or one room (`room`). */
  function present(from: HTMLElement | null, room: string | null): void {
    d.beforeOpen();
    const was = shown();
    side.show(tool, titleOf(room), 'dashboard', from);
    focus = room;
    sig = '';
    render();
    if (was) return;
    button.setAttribute('aria-expanded', 'true');
    button.classList.add('on');
    off = [client.bus.on('event', refresh), client.bus.on('snapshot', refresh)];
    tick = window.setInterval(() => { if (shown()) render(); }, 30000);
  }
  let off: (() => void)[] = [], tick: number | undefined;
  /** It left the tools' panel (closed, or another tool took its place): the live updates stop. */
  function leave(): void {
    for (const f of off) f();
    off = [];
    window.clearInterval(tick); refresh.cancel(); tick = undefined;
    pressed = false; late = false;
    button.setAttribute('aria-expanded', 'false');
    button.classList.remove('on');
  }
  /** `refocus`: gives focus back to the button (ordinary close); false when chaining into something else. */
  function close(refocus = true): void {
    if (shown()) side.close(refocus);
  }
  const toggle = (): void => (shown() ? close() : open());

  return { open, close: () => close(), toggle, isOpen: shown, button, showRoom };
}
