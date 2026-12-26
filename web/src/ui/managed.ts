// The page can prepare a change; only the native surface can confirm it. No configuration content comes back here.
import type { ManagedBackup, ManagedTarget, Requests } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { reasonText, when } from '../core/util.ts';
import { InstructionDrafts, draftKey } from './instruction-draft-model.ts';

/** Sends a request that prepares a native confirmation and tells, in `status`, that it waits there, or why it failed (the engine's own
 *  words when it gives them). */
export function submit(promise: Promise<unknown>, status: HTMLElement): Promise<void> {
  return promise.then(() => { status.textContent = t('managed.pending'); }, (e: unknown) => { status.textContent = reasonText(e) ?? t('managed.failed'); });
}

/** True for the event that says a native confirmation of one of these kinds went through: what the panel shows may have changed. */
export function confirmedGesture(name: string, ev: unknown, kinds: readonly string[]): boolean {
  if (name !== 'gesture.updated') return false;
  const g = (ev as { gesture: { kind: string; state: string } }).gesture;
  return g.state === 'confirmed' && kinds.includes(g.kind);
}

export function historyControls(client: Client, target: ManagedTarget, projectId?: string): HTMLElement {
  const box = h('div', { class: 'knactions' });
  const status = h('span', { class: 'memnote', role: 'status' });
  const params = { target, ...(projectId === undefined ? {} : { projectId }) };
  const read = h('button', { class: 'btn ghost', type: 'button', text: t('managed.history'), on: { click: () => {
    void client.request<{ versions: ManagedBackup[] }>('managed.history', params).then((r) => {
      clear(box); box.append(read, status);
      for (const b of r.versions) box.append(h('button', { class: 'btn ghost', type: 'button', text: `${t('managed.restore')} · ${when(b.at)}`, on: { click: () => {
        void submit(client.request('managed.restore', { ...params, backupId: b.id }), status);
      } } }));
    }).catch(() => { status.textContent = t('managed.failed'); });
  } } });
  box.append(read, status); return box;
}

/** Unsaved edits, kept across the knowledge panel's redraws (instruction-draft-model.ts). */
const drafts = new InstructionDrafts();
/** The knowledge panel closed: its instruction editors stay closed when it opens again. */
export const closeInstructionEditors = (): void => drafts.closeEditors();

export function instructionEditor(client: Client, projectId: string): HTMLElement {
  const box = h('div', { class: 'knform' });
  const select = h('select', { class: 'memtype', aria: { label: t('knowledge.edit_files') } });
  const choices: [ManagedTarget, string][] = [
    ['claude_user_instructions', `${t('managed.user')} · CLAUDE.md`], ['codex_user_instructions', `${t('managed.user')} · AGENTS.md`],
    ['claude_project_instructions', `${t('managed.project')} · CLAUDE.md`], ['codex_project_instructions', `${t('managed.project')} · AGENTS.md`],
  ];
  for (const [id, label] of choices) { const o = h('option', { text: label }); o.value = id; select.append(o); }
  const content = h('div');
  const load = (): void => {
    clear(content);
    const target = select.value as ManagedTarget;
    drafts.place(projectId, target, true);
    const key = draftKey(target, projectId);
    const params = { target, ...(target.includes('_project_') ? { projectId } : {}) };
    const status = h('p', { class: 'memnote', role: 'status' });
    content.append(status, historyControls(client, target, params.projectId));
    void client.request<Requests['managed.read']['result']>('managed.read', params).then((r) => {
      if (!content.isConnected || select.value !== target) return;
      // A draft typed before a redraw comes back, over the version it was typed on.
      const read = { text: r.text, digest: r.digest };
      const shown = drafts.shown(key, read);
      const text = h('textarea', { class: 'kntext', aria: { label: select.selectedOptions[0].text }, attrs: { rows: '10', spellcheck: 'false', maxlength: '131072' } });
      text.value = shown.text;
      text.addEventListener('input', () => drafts.edit(key, text.value, read));
      if (shown.draft) status.textContent = t('managed.draft_kept');
      const review = h('button', { class: 'btn', type: 'button', text: t('managed.review'), on: { click: () => {
        review.disabled = true;
        void submit(client.request('managed.propose', { ...params, text: text.value, digest: drafts.shown(key, read).digest }), status).finally(() => { review.disabled = false; });
      } } });
      content.prepend(text, review);
    }).catch(() => { status.textContent = t('managed.failed'); });
  };
  select.addEventListener('change', load);
  const open = h('button', { class: 'btn ghost', type: 'button', text: t('knowledge.edit_files'), on: { click: load } });
  box.append(select, open, content);
  // Drawn again (the panel redrew): the file that was open with a draft opens again, with it.
  const was = drafts.editor(projectId);
  if (was !== undefined) {
    select.value = was.target;
    if (was.open) queueMicrotask(() => { if (box.isConnected) load(); });
  }
  return box;
}
