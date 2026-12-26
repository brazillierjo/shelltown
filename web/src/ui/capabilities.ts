// Capabilities (issue #41): the skills, commands, connectors (MCP servers) and plugins an agent can use, where each comes from, and
// whether the session really loaded it. The corner's "More" menu and the conversation window's "More" menu open this panel; `capabilities.get` fills it. Read-only: nothing here turns anything on or off.
// Names, descriptions and origins come from files (possibly of a repository that is not approved): the panel only ever sets
// `textContent`. No HTML, no link, no Markdown rendering. Secrets never reach it: the engine sends names of variables, not values.
import type { CapabilityItem, CapabilityProvider, ManagedTarget } from '../../../shared/protocol/protocol.d.ts';
import { aiIcon, aiLabel, type Ai } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { clear, h, redraw } from '../core/dom.ts';
import { t, tn, type Key } from '../core/i18n.ts';
import { openExternal } from '../core/host.ts';
import { confirmedGesture, historyControls, submit } from './managed.ts';
import { mountProjectPanel } from './project-panel.ts';
import type { SidePanel } from './side-panel.ts';
import {
  type CapabilitiesGetResult, countByState, filterItems, groupByKind, kindKey, liveKey, needsAttention, orderedProviders, repoHeldBack, scopeKey,
  STATE_FILTERS, stateHintKey, stateKey, statusText, statusTone, type StateFilter,
} from './capabilities-model.ts';

interface CapabilitiesTarget { projectId?: string | null; sessionId?: string | null }
export interface CapabilitiesUi { open(target: CapabilitiesTarget, from: HTMLElement | null): void; close(): void; isOpen(): boolean; button: HTMLButtonElement }

const aiOf = (p: CapabilityProvider): Ai => (p.provider === 'codex' ? 'codex' : 'claude');

export function mountCapabilities(d: { side: SidePanel; client: Client }): CapabilitiesUi {
  const { side, client } = d;
  let data: CapabilitiesGetResult | null = null;
  let failed = false;
  let state: StateFilter = 'all';
  let query = '';
  const expanded = new Set<string>();

  const search = h('input', { class: 'memsearch capsearch', type: 'search', aria: { label: t('capabilities.search') }, attrs: { placeholder: t('capabilities.search'), maxlength: '120', autocomplete: 'off', spellcheck: 'false' }, on: { input: () => { query = search.value; renderBody(); } } });
  const stateSel = h('select', { class: 'memtype capstate', aria: { label: t('capabilities.state.all') }, on: { change: () => { state = stateSel.value as StateFilter; renderBody(); } } });
  for (const k of STATE_FILTERS) { const o = h('option', { text: k === 'all' ? t('capabilities.state.all') : t(stateKey(k)) }); o.value = k; stateSel.append(o); }
  const note = h('div', { class: 'capnote', attrs: { 'aria-live': 'polite' } });
  const P = mountProjectPanel({
    side, client, cls: 'cappop', icon: 'toolbox', ownOption: 'capabilities.scope_user', between: [note, h('div', { class: 'memtools' }, search, stateSel)],
    words: { open: 'capabilities.open', title: 'capabilities.title', close: 'capabilities.close', refresh: 'capabilities.refresh', scope: 'capabilities.scope', reading: 'capabilities.reading' },
    reset: () => { data = null; failed = false; query = ''; state = 'all'; search.value = ''; stateSel.value = 'all'; expanded.clear(); clear(note); },
    load: () => void load(),
    onProject: () => { if (P.sessionId !== null && client.model.sessions.get(P.sessionId)?.projectId !== P.projectId) P.sessionId = null; void load(); },
    onClose: () => { data = null; clear(note); },
  });
  const body = P.body;

  const chip = (cls: string, text: string, title?: string): HTMLElement => h('span', { class: `capchip ${cls}`, text, title });
  const list = (label: Key, names: readonly string[]): HTMLElement => h('div', { class: 'capdetail' }, h('span', { class: 'k', text: t(label) }), h('span', { class: 'v', text: names.join(', ') }));

  function itemEl(i: CapabilityItem): HTMLElement {
    const open = expanded.has(i.id);
    const where = i.scope === 'session' ? t(scopeKey(i.scope)) : `${t(scopeKey(i.scope))} · ${i.from}`;
    const head = h('button', { class: 'caprow', type: 'button', aria: { expanded: String(open) }, attrs: { 'data-key': `cap:${i.id}` }, on: { click: () => { if (expanded.has(i.id)) expanded.delete(i.id); else expanded.add(i.id); renderBody(); } } },
      h('span', { class: 'memtop' },
        h('b', { class: 'memtitle', text: i.name }),
        i.status === null ? null : chip(`tone-${statusTone(i.status)}`, statusText(i.status, t)),
        chip(`st-${i.state}`, t(stateKey(i.state)), t(stateHintKey(i.state)))),
      i.description === null ? null : h('span', { class: 'memsum', text: i.description }),
      h('span', { class: 'memfrom', text: where }));
    const el = h('div', { class: `cap${open ? ' open' : ''}${needsAttention(i) ? ' attention' : ''}` }, head);
    if (open) {
      const box = h('div', { class: 'capdetails' });
      box.append(h('p', { class: 'capwhy', text: t(stateHintKey(i.state)) }));
      if (i.from !== '') box.append(h('div', { class: 'capdetail' }, h('span', { class: 'k', text: t('capabilities.declared') }), h('span', { class: 'v', text: i.from })));
      if (i.kind === 'mcp_server') {
        if (i.transport !== null) box.append(h('div', { class: 'capdetail' }, h('span', { class: 'k', text: t('capabilities.transport') }), h('span', { class: 'v', text: t(`capabilities.transport.${i.transport}` as Key) })));
        if (i.target !== null) box.append(h('div', { class: 'capdetail' }, h('span', { class: 'k', text: t('capabilities.target') }), h('span', { class: 'v', text: i.target })));
        if (i.envNames.length > 0) box.append(list('capabilities.env', i.envNames));
        if (i.headerNames.length > 0) box.append(list('capabilities.headers', i.headerNames));
        if (i.envNames.length > 0 || i.headerNames.length > 0) box.append(h('p', { class: 'memnote', text: t('capabilities.values_hidden') }));
      }
      if (i.kind === 'mcp_server') box.append(h('p', { class: 'memnote', text: t(i.provider === 'claude' ? 'capabilities.connect_claude' : 'capabilities.connect_codex') }));
      if (i.kind === 'mcp_server' && i.provider === 'claude' && i.scope === 'session') box.append(h('button', { class: 'btn ghost', type: 'button', text: 'claude.ai', on: { click: () => openExternal('https://claude.ai/settings/connectors') } }));
      if (i.scope !== 'session' && i.scope !== 'plugin' && i.kind !== 'command') {
        const scope = h('select', { class: 'memtype', aria: { label: t('capabilities.scope') } });
        const localMcp = i.provider === 'claude' && i.kind === 'mcp_server' && i.from.startsWith('.claude.json');
        const scopes = localMcp ? ['local'] : i.provider === 'codex' ? [i.scope === 'project' ? 'project' : 'user'] : ['user', ...(P.projectId === null ? [] : ['project', 'local'])];
        for (const sc of scopes) { const o = h('option', { text: t(`managed.${sc}` as Key) }); o.value = sc; scope.append(o); }
        scope.value = scopes.includes(i.scope) ? i.scope : scopes[0];
        const status = h('p', { class: 'memnote', role: 'status' });
        const versions = h('div');
        const target = (): ManagedTarget => localMcp ? 'claude_user_state' : i.provider === 'codex' ? (scope.value === 'user' ? 'codex_user_config' : 'codex_project_config') : scope.value === 'user' ? 'claude_user_settings' : scope.value === 'project' ? 'claude_project_settings' : 'claude_local_settings';
        const showVersions = (): void => { clear(versions); versions.append(historyControls(client, target(), scope.value === 'user' ? undefined : P.projectId ?? undefined)); };
        scope.addEventListener('change', showVersions); showVersions();
        const toggle = h('button', { class: 'btn', type: 'button', text: t(i.state === 'disabled' ? 'managed.on' : 'managed.off'), on: { click: () => {
          toggle.disabled = true;
          void submit(client.request('capabilities.set', { ...(P.projectId === null ? {} : { projectId: P.projectId }), capabilityId: i.id, scope: scope.value, enabled: i.state === 'disabled' }), status).finally(() => { toggle.disabled = false; });
        } } });
        // How a change goes is said where a change can be made, not under the whole list.
        box.append(h('p', { class: 'memnote', text: t('capabilities.manage') }), h('div', { class: 'knactions' }, scope, toggle), status, versions);
      }
      el.append(box);
    }
    return el;
  }

  function providerEl(p: CapabilityProvider, items: CapabilityItem[]): HTMLElement {
    const ai = aiOf(p), name = aiLabel(ai);
    const mine = items.filter((i) => i.provider === p.provider);
    const shown = filterItems(mine, state, query);
    const sec = h('section', { class: 'memprov', attrs: { 'data-provider': p.provider } },
      h('div', { class: 'qh' }, aiIcon(ai), h('b', { text: name }), p.status === 'not_installed' ? null : h('span', { class: 'memcount', text: String(mine.length) })));
    if (p.status === 'not_installed') { sec.append(h('p', { class: 'memnote', text: t('capabilities.not_installed', { name }) })); return sec; }
    if (p.status === 'unreadable') sec.append(h('p', { class: 'memnote warn', text: t('capabilities.unreadable', { name }) }));
    if (mine.length === 0) sec.append(h('p', { class: 'memnote', text: t('capabilities.none') }));
    else if (shown.length === 0) sec.append(h('p', { class: 'memnote', text: t('capabilities.no_match') }));
    for (const g of groupByKind(shown)) {
      sec.append(h('div', { class: 'capkind', text: `${t(kindKey(g.kind))} · ${g.items.length}` }));
      for (const i of g.items) sec.append(itemEl(i));
    }
    if (p.skipped > 0) sec.append(h('p', { class: 'memnote warn', text: t('capabilities.skipped', { n: p.skipped }) }));
    return sec;
  }

  function renderNote(): void {
    clear(note);
    if (data === null) return;
    const who = P.sessionId !== null ? (client.model.sessions.get(P.sessionId)?.title ?? t('card.untitled')) : null;
    if (who !== null) note.append(h('p', { class: 'capsession', text: t('capabilities.session_of', { title: who }) }));
    note.append(h('p', { class: `caplive${data.live.known ? ' known' : ''}`, text: t(liveKey(data.live)) }));
    if (repoHeldBack(data)) note.append(h('p', { class: 'caprepo', text: t('capabilities.repo_unapproved') }));
    if (P.projectId !== null) note.append(h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.approve_root'), on: { click: () => {
      void client.request('project.requestTrust', { projectId: P.projectId, forFileWrites: true }).catch(() => { note.append(h('p', { class: 'memnote', text: t('managed.failed') })); });
    } } }));
    const c = countByState(data.items);
    const parts = (['loaded', 'available', 'not_loaded', 'needs_approval', 'disabled'] as const).filter((s) => c[s] > 0).map((s) => tn(`capabilities.count.${s}`, c[s]));
    if (parts.length > 0) note.append(h('p', { class: 'capcounts', text: parts.join(' · ') }));
  }

  function renderBody(): void {
    redraw(body, () => {
      if (failed) { body.append(h('p', { class: 'memnote warn', text: t('capabilities.unavailable') })); return; }
      if (data === null) return;
      for (const p of orderedProviders(data.providers)) body.append(providerEl(p, data.items));
      if (data.truncated) body.append(h('p', { class: 'memnote', text: t('capabilities.more') }));
      if (data.otherCommands > 0) body.append(h('p', { class: 'memnote', text: tn('capabilities.other_commands', data.otherCommands) }));
    });
  }

  async function load(): Promise<void> {
    const mine = P.begin();
    const params: Record<string, string> = {};
    if (P.projectId !== null) params.projectId = P.projectId;
    if (P.sessionId !== null) params.sessionId = P.sessionId;
    try {
      const r = await client.request<CapabilitiesGetResult>('capabilities.get', params);
      if (!P.current(mine)) return;
      data = r; failed = false;
      // The engine may have used the session's project: the selector follows.
      if (P.projectId === null && r.projectId !== null) { P.projectId = r.projectId; P.fillProjects(); }
    } catch { if (!P.current(mine)) return; data = null; failed = true; }
    renderNote(); renderBody();
  }

  client.bus.on('event', ({ name, data: ev }) => {
    if (P.isOpen() && confirmedGesture(name, ev, ['managed_write', 'repo_trust'])) void load();
  });

  function open(target: CapabilitiesTarget, from: HTMLElement | null): void {
    // With a session only, the engine names its project (a session with no folder has none).
    P.projectId = target.projectId ?? null;
    P.sessionId = target.sessionId ?? null;
    P.show(from);
  }

  return { open, close: () => P.close(), isOpen: () => P.isOpen(), button: P.button };
}
