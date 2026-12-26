// Memories (issue #31): a filing cabinet in every project room, and what it opens in the tools' panel (side-panel.ts). The cabinet
// is drawn in the floor (pixel/memory-board.ts); this module lays a button over it (mouse and keyboard) that names it when pointed
// at, a badge with its count above it, keeps the counters the engine pushes (`memory.summary`, `memory.updated`) and builds the list
// from `memory.list`.
// Memory text is untrusted: the panel only ever sets `textContent`. No HTML, no link, no Markdown rendering.
import type { MemoryEntry, MemoryProvider, MemorySummary } from '../../../shared/protocol/protocol.d.ts';
import { aiIcon, aiLabel, type Ai } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { clear, h, redraw } from '../core/dom.ts';
import { getLang, t, type Key } from '../core/i18n.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { filterEntries, MEMORY_TYPES, orderedProviders, shortWhen, type MemoryTypeFilter } from './memory-model.ts';
import { stageLeft, stageWidth } from '../core/stage.ts';
import { countLabel, isRecent } from '../pixel/memory-board.ts';
import type { SidePanel, SideTool } from './side-panel.ts';

export interface MemoryUi { close(): void; isOpen(): boolean; frame(): void }

const aiOf = (p: MemoryProvider): Ai => (p.provider === 'codex' ? 'codex' : 'claude');

function when(at: number): string {
  try { return new Date(at).toLocaleString(getLang(), { dateStyle: 'medium', timeStyle: 'short' }); } catch { return new Date(at).toISOString().slice(0, 16); }
}

export function mountMemory(d: { root: HTMLElement; side: SidePanel; client: Client; world: World }): MemoryUi {
  const { root, side, client, world } = d;
  const summaries = new Map<string, MemorySummary>();
  const nodes = new Map<string, { el: HTMLButtonElement; badge: HTMLElement; key: string }>();
  /** When the person last opened a project's memories in this run: its badge pulses for a newer one. */
  const seenAt = new Map<string, number>();
  let openProject: string | null = null;
  let data: MemoryProvider[] = [];
  let failed = false;
  let type: MemoryTypeFilter = 'all';
  let query = '';
  const expanded = new Set<string>();
  /** The index sections (`MEMORY.md`) the person opened: a list drawn again keeps them open, the entries under them stay in place. */
  const openIndexes = new Set<string>();

  const search = h('input', { class: 'memsearch', type: 'search', aria: { label: t('memory.search') }, attrs: { placeholder: t('memory.search'), maxlength: '120', autocomplete: 'off', spellcheck: 'false' }, on: { input: () => { query = search.value; renderList(); } } });
  const typeSel = h('select', { class: 'memtype', aria: { label: t('memory.type.all') }, on: { change: () => { type = typeSel.value as MemoryTypeFilter; renderList(); } } });
  for (const k of MEMORY_TYPES) { const o = h('option', { text: t(`memory.type.${k}` as Key) }); o.value = k; typeSel.append(o); }
  const body = h('div', { class: 'membody', attrs: { 'aria-live': 'polite' } });
  const tool: SideTool = {
    cls: 'mempop', top: [h('div', { class: 'memtools' }, search, typeSel)], body, closeLabel: t('memory.close'),
    onClose(): void { openProject = null; clear(body); data = []; },
  };

  // --- The panel.
  function entryEl(e: MemoryEntry): HTMLElement {
    const isOpen = expanded.has(e.id);
    // The title on its own line; under it, what kind of memory it is and when; then two lines of its summary.
    const date = h('time', { class: 'memdate', text: shortWhen(e.modifiedAt, Date.now(), getLang()) });
    date.title = when(e.modifiedAt);
    // Opening or closing an entry redraws that entry alone, in place: drawing the whole list again closed the index section opened
    // above it, and the list moved up under the reader.
    const toggle = (): void => {
      if (expanded.has(e.id)) expanded.delete(e.id); else expanded.add(e.id);
      const next = entryEl(e);
      el.replaceWith(next);
      next.querySelector<HTMLButtonElement>('.memrow')?.focus({ preventScroll: true });
    };
    const head = h('button', { class: 'memrow', type: 'button', aria: { expanded: String(isOpen) }, on: { click: toggle } },
      h('b', { class: 'memtitle', text: e.title }),
      h('span', { class: 'memmeta' },
        e.type === null ? null : h('span', { class: `memchip ty-${e.type}`, text: t(`memory.type.${e.type}` as Key) }),
        date,
        e.origin.label !== '.' ? h('span', { class: 'memfrom', text: t('memory.from', { where: e.origin.label }) }) : null),
      h('span', { class: 'memsum', text: e.summary }));
    const el = h('div', { class: `mem${isOpen ? ' open' : ''}` }, head);
    if (isOpen) {
      el.append(h('div', { class: 'memtext', text: e.text }));
      if (e.truncated) el.append(h('div', { class: 'memnote', text: t('memory.truncated') }));
    }
    return el;
  }

  function providerEl(p: MemoryProvider): HTMLElement {
    const ai = aiOf(p), name = aiLabel(ai);
    const entries = filterEntries(p.entries, type, query);
    const sec = h('section', { class: 'memprov', attrs: { 'data-provider': p.provider } },
      h('div', { class: 'qh' }, aiIcon(ai), h('b', { text: name }), p.status === 'ok' ? h('span', { class: 'memcount', text: String(p.entries.length) }) : null));
    if (p.status === 'not_installed') sec.append(h('p', { class: 'memnote', text: t('memory.not_installed', { name }) }));
    else if (p.status === 'unsupported_format') sec.append(h('p', { class: 'memnote warn', text: t('memory.unsupported', { name }) }));
    else if (p.status === 'unreadable') sec.append(h('p', { class: 'memnote warn', text: t('memory.unreadable', { name }) }));
    else {
      for (const ix of p.indexes) {
        const key = `${p.provider}:${ix.label}`;
        const box = h('details', { class: 'memidx' },
          h('summary', { text: ix.label === '.' ? t('memory.index') : `${t('memory.index')} · ${ix.label}` }),
          h('div', { class: 'memtext', text: ix.text }),
          ix.truncated ? h('div', { class: 'memnote', text: t('memory.truncated') }) : null);
        box.open = openIndexes.has(key);
        box.addEventListener('toggle', () => { if (box.open) openIndexes.add(key); else openIndexes.delete(key); });
        sec.append(box);
      }
      if (p.entries.length === 0) sec.append(h('p', { class: 'memnote', text: t('memory.none') }));
      else if (entries.length === 0) sec.append(h('p', { class: 'memnote', text: t('memory.no_match') }));
      for (const e of entries) sec.append(entryEl(e));
      if (p.truncated) sec.append(h('p', { class: 'memnote', text: t('memory.more') }));
      if (p.skipped > 0) sec.append(h('p', { class: 'memnote warn', text: t('memory.skipped', { n: p.skipped }) }));
    }
    return sec;
  }

  function renderList(): void {
    redraw(body, () => {
      if (failed) { body.append(h('p', { class: 'memnote warn', text: t('memory.unavailable') })); return; }
      for (const p of orderedProviders(data)) body.append(providerEl(p));
      if (data.length > 0) body.append(h('p', { class: 'memnote memglobal', text: t('memory.codex_global') }));
    });
  }

  async function load(): Promise<void> {
    const id = openProject;
    if (id === null) return;
    try {
      const r = await client.request<{ projectId: string; providers: MemoryProvider[] }>('memory.list', { projectId: id });
      if (openProject !== id) return;
      data = r.providers ?? []; failed = false;
    } catch { if (openProject !== id) return; data = []; failed = true; }
    renderList();
  }

  const projectName = (id: string): string => client.model.projects.get(id)?.name ?? '';

  function open(projectId: string, from: HTMLElement | null): void {
    side.show(tool, `${t('memory.title')} · ${projectName(projectId)}`, 'archive', from);
    openProject = projectId;
    seenAt.set(projectId, Date.now());
    data = []; failed = false; query = ''; type = 'all'; search.value = ''; typeSel.value = 'all'; expanded.clear(); openIndexes.clear();
    renderList();
    void load();
  }
  function close(refocus = true): void {
    if (openProject !== null) side.close(refocus);
  }

  // --- Counters: one request, then pushed changes.
  function syncLooks(): void {
    for (const p of client.model.projects.values()) {
      if (p.roomId === null) continue;
      const s = summaries.get(p.id);
      world.setMemoryLook(p.roomId, { count: s?.count ?? 0, latestAt: s?.latestAt ?? null });
    }
  }
  async function loadSummaries(): Promise<void> {
    try {
      const r = await client.request<{ projects: MemorySummary[] }>('memory.summary', {});
      summaries.clear();
      for (const s of r.projects ?? []) summaries.set(s.projectId, s);
    } catch { /* Counters stay as they were; the panel says it when asked. */ }
    syncLooks();
  }
  client.bus.on('event', (e) => {
    if (e.name !== 'memory.updated') return;
    const s = (e.data as { summary?: MemorySummary }).summary;
    if (s === undefined) return;
    if (s.count === 0) summaries.delete(s.projectId); else summaries.set(s.projectId, s);
    syncLooks();
    if (openProject === s.projectId) void load();
  });
  client.bus.on('snapshot', () => void loadSummaries());
  client.bus.on('demo', () => void loadSummaries());
  client.bus.on('room:changed', () => syncLooks());

  // --- The buttons over the cabinets, placed every frame like the room signs.
  function frame(): void {
    const show = world.floorChromeVisible();
    const seen = new Set<string>();
    const now = Date.now();
    if (show) {
      for (const sc of world.memoryScreens()) {
        if (sc.x + sc.w < stageLeft() || sc.y + sc.h < 0 || sc.x > stageWidth() || sc.y > window.innerHeight) continue;
        const room = client.model.rooms.get(sc.roomId);
        const pid = room?.projectId ?? null;
        if (pid === null) continue;
        seen.add(sc.roomId);
        let n = nodes.get(sc.roomId);
        if (n === undefined) {
          // The badge above the cabinet: its count, always there; it pulses for a memory written since the person last looked.
          const badge = h('span', { class: 'membadge', aria: { hidden: 'true' } });
          const el = h('button', { class: 'memnode hotspot', type: 'button', on: { click: () => { const id = client.model.rooms.get(sc.roomId)?.projectId; if (id != null) open(id, el); } } }, badge);
          root.append(el);
          n = { el, badge, key: '' };
          nodes.set(sc.roomId, n);
        }
        const s = summaries.get(pid), count = s?.count ?? 0, latest = s?.latestAt ?? null;
        const fresh = latest !== null && isRecent(latest, now) && latest > (seenAt.get(pid) ?? 0);
        const label = count === 0 ? t('memory.open_none', { project: projectName(pid) }) : t('memory.open', { project: projectName(pid), count });
        const key = `${Math.round(sc.x)}|${Math.round(sc.y)}|${Math.round(sc.w)}|${Math.round(sc.h)}|${label}|${fresh ? 1 : 0}`;
        if (n.key !== key) {
          n.key = key;
          n.el.style.left = `${Math.round(sc.x)}px`; n.el.style.top = `${Math.round(sc.y)}px`;
          n.el.style.width = `${Math.max(14, Math.round(sc.w))}px`; n.el.style.height = `${Math.max(14, Math.round(sc.h))}px`;
          // The name shows above it when pointed at (and with Option held), not as a slow system tooltip.
          n.el.setAttribute('aria-label', label); n.el.dataset.label = label;
          n.badge.textContent = countLabel(count); n.badge.hidden = count === 0;
          n.badge.classList.toggle('fresh', fresh);
        }
      }
    }
    for (const [id, n] of nodes) if (!seen.has(id)) { if (document.activeElement !== n.el) { n.el.remove(); nodes.delete(id); } else n.el.hidden = true; }
    for (const id of seen) { const n = nodes.get(id); if (n !== undefined) n.el.hidden = false; }
  }

  return { close, isOpen: () => openProject !== null, frame };
}
