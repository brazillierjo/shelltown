// Project knowledge (issue #43): what every session of a project shares. The corner's "More" menu and the conversation window's
// "More" menu open this panel; `knowledge.get` fills it.
//   1. The notes the person keeps in Shelltown (instructions and reference documents): added, changed, switched off, deleted here, and
//      given to every new session of the project (`knowledge.put`, `knowledge.delete`, `knowledge.context`).
//   2. Which conversations hold which version of them.
//   3. The instruction files the agents read on their own (CLAUDE.md, AGENTS.md…): listed and previewed, never edited here.
// Everything that comes from a file or a note is untrusted: set with `textContent`, or drawn by the inert Markdown tree of the
// conversation (no HTML, no link that opens anything).
import type { KnowledgeFile, KnowledgeItem, Requests } from '../../../shared/protocol/protocol.d.ts';
import { markdownToVNodes } from '../conversation/markdown.ts';
import { errorCode } from '../conversation/send.ts';
import { patch } from '../conversation/vdom.ts';
import { el } from '../conversation/vnode.ts';
import { aiIcon, aiLabel, aiOf, type Ai } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { h, redraw } from '../core/dom.ts';
import { t, type Key } from '../core/i18n.ts';
import { byteLength, when } from '../core/util.ts';
import {
  codexGets, codexProfileWarning, deliveryKey, draftOf, draftProblem, emptyDraft, fileHintKey, fileStateKey, groupFiles, needsAttention, putParams, reach, scopeKey, size, statusHintKey, statusKey,
  type Agent, type Draft, type KnowledgeGetResult,
} from './knowledge-model.ts';
import { helpBehind } from './help.ts';
import { closeInstructionEditors, confirmedGesture, instructionEditor, submit } from './managed.ts';
import { mountProjectPanel } from './project-panel.ts';
import { projectOfSession } from './project-panel-model.ts';
import type { SidePanel } from './side-panel.ts';

interface KnowledgeTarget { projectId?: string | null; sessionId?: string | null }
export interface KnowledgeUi { open(target: KnowledgeTarget, from: HTMLElement | null): void; close(): void; isOpen(): boolean; button: HTMLButtonElement }

type Preview = { state: 'loading' } | { state: 'error' } | { state: 'ready'; text: string; truncated: boolean; redactions: number };

/** Markdown drawn as an inert tree: no HTML, no remote image, links shown as text with their host and never opened. */
function markdownInto(host: HTMLElement, text: string): void {
  patch(host, markdownToVNodes(text, {
    code: (_lang, body) => el('pre', 'knpre', el('code', undefined, body)),
    words: { blockedImage: t('knowledge.md_image') },
  }));
}

export function mountKnowledge(d: { side: SidePanel; client: Client }): KnowledgeUi {
  const { side, client } = d;
  let data: KnowledgeGetResult | null = null;
  let failed = false;
  let draft: Draft | null = null;
  let draftError: Key | null = null;
  /** A note switched on or off, or deleted, and refused: said at the top of the notes, whether a draft is open or not. */
  let actionError: Key | null = null;
  let saving = false;
  let confirmDelete: string | null = null;
  let sessionOfTarget: string | null = null;
  let context: { agent: Agent; text: string; items: number; leftOut: number } | null = null;
  const openItems = new Set<string>();
  const openFiles = new Set<string>();
  const previews = new Map<string, Preview>();

  const P = mountProjectPanel({
    side, client, cls: 'knpop', icon: 'book',
    words: { open: 'knowledge.open', title: 'knowledge.title', close: 'knowledge.close', refresh: 'knowledge.refresh', scope: 'knowledge.project', reading: 'knowledge.reading' },
    reset: () => { data = null; failed = false; draft = null; draftError = null; actionError = null; confirmDelete = null; context = null; openItems.clear(); openFiles.clear(); previews.clear(); },
    load: () => void load(),
    onClose: () => { data = null; draft = null; closeInstructionEditors(); },
  });
  const body = P.body;

  const chip = (cls: string, text: string, title?: string): HTMLElement => h('span', { class: `capchip ${cls}`, text, title });
  const agentChip = (agent: Agent, delivery: KnowledgeItem['delivery']['claude']): HTMLElement => {
    const a: Ai = agent;
    return h('span', { class: `capchip kn-${delivery}`, title: `${aiLabel(a)}: ${t(deliveryKey(delivery))}` }, aiIcon(a), ` ${t(deliveryKey(delivery))}`);
  };

  // --- Notes.
  function formEl(): HTMLElement {
    const dr = draft as Draft;
    const max = data?.limits.maxItemBytes ?? 32768;
    const kind = h('select', { class: 'memtype', aria: { label: t('knowledge.kind') }, on: { change: () => { dr.kind = kind.value as Draft['kind']; } } });
    for (const k of ['instructions', 'reference'] as const) { const o = h('option', { text: t(`knowledge.kind.${k}` as Key) }); o.value = k; kind.append(o); }
    kind.value = dr.kind;
    const agents = h('select', { class: 'memtype', aria: { label: t('knowledge.agents') }, on: { change: () => { dr.agents = agents.value as Draft['agents']; } } });
    for (const a of ['both', 'claude', 'codex'] as const) { const o = h('option', { text: t(`knowledge.agents.${a}` as Key) }); o.value = a; agents.append(o); }
    agents.value = dr.agents;
    const title = h('input', { class: 'memsearch', type: 'text', aria: { label: t('knowledge.item_title') }, attrs: { placeholder: t('knowledge.item_title'), maxlength: '120', autocomplete: 'off' }, on: { input: () => { dr.title = title.value; } } });
    title.value = dr.title;
    const text = h('textarea', { class: 'kntext', aria: { label: t('knowledge.item_text') }, attrs: { placeholder: t('knowledge.item_text_hint'), rows: '9', spellcheck: 'false' }, on: { input: () => { dr.text = text.value; counter.textContent = t('knowledge.bytes', { n: size(byteLength(dr.text)), max: size(max) }); counter.classList.toggle('over', byteLength(dr.text) > max); } } });
    text.value = dr.text;
    const counter = h('span', { class: 'kncount', text: t('knowledge.bytes', { n: size(byteLength(dr.text)), max: size(max) }) });
    const save = h('button', { class: 'btn primary', type: 'button', text: t('knowledge.save'), on: { click: () => void saveDraft() } });
    save.disabled = saving;
    const cancel = h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.cancel'), on: { click: () => { draft = null; draftError = null; renderBody(); } } });
    return h('div', { class: 'knform' },
      h('div', { class: 'memtools' }, kind, agents), title, text,
      h('div', { class: 'knformfoot' }, counter, h('span', { class: 'qspace' }), cancel, save),
      draftError === null ? null : h('p', { class: 'memnote warn', role: 'alert', text: t(draftError, { max: size(max) }) }));
  }

  function itemEl(i: KnowledgeItem): HTMLElement {
    const open = openItems.has(i.id);
    const head = h('button', { class: 'caprow', type: 'button', aria: { expanded: String(open) }, attrs: { 'data-key': `item:${i.id}` }, on: { click: () => { if (open) openItems.delete(i.id); else openItems.add(i.id); renderBody(); } } },
      h('span', { class: 'memtop' }, h('b', { class: 'memtitle', text: i.title }), h('span', { class: 'memdate', text: size(i.bytes) })),
      h('span', { class: 'knchips' }, chip('kn-kind', t(`knowledge.kind.${i.kind}` as Key)), agentChip('claude', i.delivery.claude), agentChip('codex', codexGets(data?.codexProfile.state) ? i.delivery.codex : 'off')));
    const el2 = h('div', { class: `cap${open ? ' open' : ''}` }, head);
    if (!open) return el2;
    const md = h('div', { class: 'knmd', attrs: { 'data-kn': 'item' } });
    markdownInto(md, i.text);
    const box = h('div', { class: 'capdetails' }, md);
    if (i.redactions > 0) box.append(h('p', { class: 'memnote warn', text: t('knowledge.masked', { n: i.redactions }) }));
    if (i.delivery.claude === 'too_large' || i.delivery.codex === 'too_large') box.append(h('p', { class: 'memnote warn', text: t('knowledge.hint.too_large_item') }));
    const toggle = h('button', { class: 'btn ghost', type: 'button', text: i.enabled ? t('knowledge.turn_off') : t('knowledge.turn_on'), on: { click: () => void change(i.id, { enabled: !i.enabled }) } });
    const edit = h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.edit'), on: { click: () => { draft = draftOf(i); draftError = null; renderBody(); } } });
    const del = confirmDelete === i.id
      ? h('button', { class: 'btn danger', type: 'button', text: t('knowledge.delete_confirm'), on: { click: () => void remove(i.id) } })
      : h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.delete'), on: { click: () => { confirmDelete = i.id; renderBody(); } } });
    box.append(h('div', { class: 'knactions' }, h('span', { class: 'memdate', text: t('knowledge.updated', { when: when(i.updatedAt) }) }), h('span', { class: 'qspace' }), toggle, edit, del));
    el2.append(box);
    return el2;
  }

  /** A section of the panel: its title, its count, and what it is about behind "?". */
  const section = (id: string, title: Key, count: number, help: Key): HTMLElement => {
    const hb = helpBehind(`knowledge.${id}`, [t(help)]);
    return h('section', { class: 'memprov', attrs: { 'data-section': id } },
      h('div', { class: 'qh' }, h('b', { text: t(title) }), h('span', { class: 'memcount', text: String(count) }), hb.button), hb.body);
  };

  function notesSection(r: KnowledgeGetResult): HTMLElement {
    const sec = section('notes', 'knowledge.notes', r.items.length, 'knowledge.notes_intro');
    if (actionError !== null) sec.append(h('p', { class: 'memnote warn', role: 'alert', text: t(actionError) }));
    if (r.items.length === 0 && draft === null) sec.append(h('p', { class: 'memnote', text: t('knowledge.notes_none') }));
    for (const i of r.items) sec.append(itemEl(i));
    if (draft !== null) sec.append(formEl());
    else {
      const add = h('button', { class: 'btn', type: 'button', text: t('knowledge.add'), on: { click: () => { draft = emptyDraft(); draftError = null; renderBody(); } } });
      if (r.items.length >= r.limits.maxItems) { add.disabled = true; sec.append(h('p', { class: 'memnote warn', text: t('knowledge.full', { n: r.limits.maxItems }) })); }
      const pick = h('button', { class: 'btn', type: 'button', text: t('knowledge.import'), on: { click: () => {
        void submit(client.request('knowledge.import', { projectId: P.projectId }), pick);
      } } });
      pick.disabled = r.items.length >= r.limits.maxItems;
      sec.append(h('div', { class: 'knactions' }, add, pick));
    }
    // What a new session receives, per agent, and the exact text on request.
    const lines = (['claude', 'codex'] as const).map((a) => h('div', { class: 'knsent' }, aiIcon(a), h('span', { text: ` ${t('knowledge.sent', { agent: aiLabel(a), n: r.sent[a].items, size: size(r.sent[a].bytes), max: size(r.limits.maxTotalBytes) })} ` }),
      h('button', { class: 'knlink', type: 'button', text: t('knowledge.show_text'), on: { click: () => void showContext(a) } })));
    sec.append(h('div', { class: 'knsentbox' }, ...lines, codexProfileEl(r.codexProfile)));
    if (context !== null) {
      sec.append(h('div', { class: 'knctx' }, h('p', { class: 'memnote', text: context.items === 0 ? t('knowledge.nothing_sent', { agent: aiLabel(context.agent) }) : t('knowledge.exact', { agent: aiLabel(context.agent) }) }),
        context.items === 0 ? null : h('pre', { class: 'memtext', text: context.text }),
        context.leftOut > 0 ? h('p', { class: 'memnote warn', text: t('knowledge.left_out', { n: context.leftOut }) }) : null));
    }
    return sec;
  }

  /** Codex receives the notes through a profile file in the person's Codex folder: the switch and Update only prepare its native
   *  confirmation (`knowledge.codexProfile`); the panel reads again once it went through. */
  function codexProfileEl(p: KnowledgeGetResult['codexProfile']): HTMLElement {
    const on = codexGets(p.state);
    const status = h('span', { class: 'memnote', role: 'status' });
    // Without a sheet to confirm (unchanged, or the demo), the panel reads again at once.
    const ask = (enabled: boolean, from: HTMLButtonElement): void => {
      if (P.projectId === null) return;
      from.disabled = true;
      const sent = client.request<Requests['knowledge.codexProfile']['result']>('knowledge.codexProfile', { projectId: P.projectId, enabled })
        .then((res) => { if (res.status !== 'needs_gesture') { context = null; void load(); } });
      void submit(sent, status).finally(() => { from.disabled = false; });
    };
    const sw = h('button', { class: `btn small sv-sw${on ? ' on' : ''}`, type: 'button', role: 'switch', text: on ? t('set.on') : t('set.off'), aria: { checked: String(on), label: t('knowledge.codex_profile') } });
    sw.addEventListener('click', () => ask(!on, sw));
    const warn = codexProfileWarning(p.state);
    const update = h('button', { class: 'btn ghost small', type: 'button', text: t('knowledge.codex_update') });
    update.addEventListener('click', () => ask(true, update));
    return h('div', { class: 'kncodexbox' },
      h('div', { class: 'knsent kncodex' }, h('span', { text: t('knowledge.codex_profile') }), h('span', { class: 'qspace' }), sw),
      warn === null ? null : h('div', { class: 'knsent' }, h('span', { class: 'memnote warn', text: t(warn) }), h('span', { class: 'qspace' }), update),
      status);
  }

  // --- Which conversations.
  function sessionsSection(r: KnowledgeGetResult): HTMLElement {
    const sec = section('sessions', 'knowledge.sessions', r.sessions.length, 'knowledge.applies');
    if (r.sessions.length === 0) sec.append(h('p', { class: 'memnote', text: t('knowledge.sessions_none') }));
    else {
      const c = reach(r.sessions);
      sec.append(h('p', { class: 'capcounts', text: t('knowledge.reach', { current: c.current, older: c.older, none: c.none }) }));
    }
    // The counts above sum them all up; listed by name are those that carry notes, and the conversation the panel was opened from.
    for (const s of r.sessions) {
      if (s.status !== 'current' && s.status !== 'older' && s.sessionId !== sessionOfTarget) continue;
      const sess = client.model.sessions.get(s.sessionId);
      const title = sess === undefined ? t('card.untitled') : (sess.title ?? t('card.untitled'));
      const row = h('div', { class: `knsession${s.sessionId === sessionOfTarget ? ' target' : ''}`, attrs: { 'data-status': s.status } },
        aiIcon(sess === undefined ? s.provider : aiOf(sess)), h('span', { class: 'knsess-title', text: title }),
        chip(`kn-s-${s.status}`, t(statusKey(s.status)), t(statusHintKey(s.status))));
      sec.append(row);
    }
    return sec;
  }

  // --- Files the agents read on their own.
  function previewEl(f: KnowledgeFile): HTMLElement | null {
    if (!f.previewable) return null;
    const p = previews.get(f.id);
    if (p === undefined) return h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.preview'), on: { click: () => void loadPreview(f.id) } });
    if (p.state === 'loading') return h('p', { class: 'memnote', text: t('knowledge.reading') });
    if (p.state === 'error') return h('p', { class: 'memnote warn', text: t('knowledge.preview_failed') });
    const md = h('div', { class: 'knmd', attrs: { 'data-kn': 'file' } });
    markdownInto(md, p.text);
    return h('div', { class: 'knpreview' }, md,
      p.truncated ? h('p', { class: 'memnote', text: t('knowledge.cut') }) : null,
      p.redactions > 0 ? h('p', { class: 'memnote warn', text: t('knowledge.masked', { n: p.redactions }) }) : null,
      h('p', { class: 'memnote', text: t('knowledge.inert') }));
  }

  function fileEl(f: KnowledgeFile): HTMLElement {
    const open = openFiles.has(f.id);
    const head = h('button', { class: 'caprow', type: 'button', aria: { expanded: String(open) }, attrs: { 'data-key': `file:${f.id}` }, on: { click: () => { if (open) openFiles.delete(f.id); else openFiles.add(f.id); renderBody(); } } },
      h('span', { class: 'memtop' }, h('b', { class: 'memtitle', text: f.from }), chip(`st-${f.state === 'read' || f.state === 'on_demand' ? 'loaded' : f.state === 'needs_approval' ? 'needs_approval' : 'disabled'}`, t(fileStateKey(f.state)), t(fileHintKey(f.state)))),
      h('span', { class: 'knchips' }, ...f.agents.map((a) => h('span', { class: 'knagent' }, aiIcon(a), ` ${aiLabel(a)}`)),
        f.importedBy === null ? null : h('span', { class: 'memfrom', text: t('knowledge.imported_by', { file: f.importedBy }) }),
        f.bytes === null ? null : h('span', { class: 'memdate', text: size(f.bytes) })));
    const el2 = h('div', { class: `cap${open ? ' open' : ''}${needsAttention(f) ? ' attention' : ''}` }, head);
    if (open) {
      const box = h('div', { class: 'capdetails' }, h('p', { class: 'capwhy', text: t(fileHintKey(f.state)) }));
      if (f.modifiedAt !== null) box.append(h('div', { class: 'capdetail' }, h('span', { class: 'k', text: t('knowledge.modified') }), h('span', { class: 'v', text: when(f.modifiedAt) })));
      const pv = previewEl(f);
      if (pv !== null) box.append(pv);
      el2.append(box);
    }
    return el2;
  }

  function filesSection(r: KnowledgeGetResult): HTMLElement {
    const sec = section('files', 'knowledge.files', r.files.length, 'knowledge.files_intro');
    if (r.repoState !== null && (r.repoState.state === 'unreviewed' || r.repoState.state === 'changed')) sec.append(h('p', { class: 'capnote caprepo', text: t('knowledge.repo_unapproved') }));
    if (r.files.length === 0) sec.append(h('p', { class: 'memnote', text: t('knowledge.files_none') }));
    for (const g of groupFiles(r.files)) {
      sec.append(h('div', { class: 'capkind', text: `${t(scopeKey(g.scope))} · ${g.files.length}` }));
      for (const f of g.files) sec.append(fileEl(f));
    }
    if (r.filesTruncated) sec.append(h('p', { class: 'memnote', text: t('knowledge.files_more') }));
    if (P.projectId !== null) {
      const approve = h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.approve_root'), on: { click: () => {
        void submit(client.request('project.requestTrust', { projectId: P.projectId, forFileWrites: true }), approve);
      } } });
      sec.append(approve, instructionEditor(client, P.projectId));
    }
    return sec;
  }

  function renderBody(): void {
    redraw(body, () => {
      if (failed) { body.append(h('p', { class: 'memnote warn', text: t('knowledge.unavailable') })); return; }
      if (P.projectId === null) { body.append(h('p', { class: 'memnote', text: t(P.sessionId === null ? 'knowledge.no_project' : 'knowledge.no_project_session') })); return; }
      if (data === null) return;
      body.append(notesSection(data), sessionsSection(data), filesSection(data));
    });
  }

  // --- Talking to the engine.
  async function load(): Promise<void> {
    const mine = P.begin();
    if (P.projectId === null) { data = null; failed = false; renderBody(); return; }
    try {
      const r = await client.request<KnowledgeGetResult>('knowledge.get', { projectId: P.projectId });
      if (!P.current(mine)) return;
      data = r; failed = false;
    } catch { if (!P.current(mine)) return; data = null; failed = true; }
    renderBody();
  }

  async function saveDraft(): Promise<void> {
    if (draft === null || P.projectId === null || saving) return;
    const problem = draftProblem(draft, data?.limits.maxItemBytes ?? 32768);
    if (problem !== null) { draftError = problem === 'title' ? 'knowledge.err_title' : problem === 'text' ? 'knowledge.err_text' : 'knowledge.err_size'; renderBody(); return; }
    saving = true;
    try {
      const r = await client.request<{ item: KnowledgeItem }>('knowledge.put', putParams(P.projectId, draft));
      draft = null; draftError = null; openItems.add(r.item.id);
    } catch (e) {
      const code = errorCode(e);
      draftError = code === 'too_large' ? 'knowledge.err_size' : code === 'bad_request' ? 'knowledge.err_text' : 'knowledge.err_save';
    }
    saving = false;
    context = null;
    await load();
  }

  async function change(itemId: string, fields: { enabled: boolean }): Promise<void> {
    if (P.projectId === null) return;
    actionError = null;
    try { await client.request('knowledge.put', { projectId: P.projectId, itemId, ...fields }); } catch { actionError = 'knowledge.err_change'; }
    context = null;
    await load();
  }

  async function remove(itemId: string): Promise<void> {
    if (P.projectId === null) return;
    confirmDelete = null;
    actionError = null;
    try { await client.request('knowledge.delete', { projectId: P.projectId, itemId }); openItems.delete(itemId); } catch { actionError = 'knowledge.err_delete'; }
    context = null;
    await load();
  }

  async function showContext(agent: Agent): Promise<void> {
    if (P.projectId === null) return;
    if (context?.agent === agent) { context = null; renderBody(); return; }
    try {
      const r = await client.request<{ text: string; items: number; leftOut: number }>('knowledge.context', { projectId: P.projectId, agent });
      context = { agent, text: r.text, items: r.items, leftOut: r.leftOut };
    } catch { context = null; }
    renderBody();
  }

  async function loadPreview(fileId: string): Promise<void> {
    if (P.projectId === null) return;
    previews.set(fileId, { state: 'loading' });
    renderBody();
    try {
      const r = await client.request<{ text: string; truncated: boolean; redactions: number }>('knowledge.file', { projectId: P.projectId, fileId });
      previews.set(fileId, { state: 'ready', text: r.text, truncated: r.truncated, redactions: r.redactions });
    } catch { previews.set(fileId, { state: 'error' }); }
    if (P.isOpen()) renderBody();
  }

  client.bus.on('event', ({ name, data: ev }) => {
    if (P.isOpen() && confirmedGesture(name, ev, ['managed_write', 'file_pick', 'repo_trust'])) { previews.clear(); context = null; void load(); }
  });

  function open(target: KnowledgeTarget, from: HTMLElement | null): void {
    sessionOfTarget = target.sessionId ?? null;
    // The session's project, otherwise the one chosen last time (the selector falls back to the first project).
    P.sessionId = sessionOfTarget;
    // A conversation without a project (a discussion) has no project notes: never another project's.
    P.projectId = target.projectId ?? projectOfSession(sessionOfTarget, P.projectId, sessionOfTarget === null ? null : client.model.sessions.get(sessionOfTarget)?.projectId);
    P.show(from);
  }

  return { open, close: () => P.close(), isOpen: () => P.isOpen(), button: P.button };
}
