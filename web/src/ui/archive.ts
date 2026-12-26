// The archive, both ways: its sheet of archived conversations to recall, and archiving one with a notice that offers Undo. Apart
// from index.ts because both talk to the engine and keep their own state (the sheet, the notice and its timer, the Undo at hand).
import { consumePress } from '../core/press.ts';
import type { Client, Session } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t, type Key } from '../core/i18n.ts';
import { errorCode, resumeError, resumeSession } from '../conversation/send.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { archivePlan, archiveRefusal } from './archive-model.ts';
import { glyph } from './glyphs.ts';
import type { Confirm } from './panels.ts';
import { placeUnder } from './popup.ts';
import { ticket } from './ticket-model.ts';

export interface ArchiveDeps {
  root: HTMLElement;
  world: World;
  client: Client;
  /** The archive's button (the sidebar's places): the sheet opens under it. */
  button: HTMLButtonElement;
  /** Asks before stopping a CLI that runs here (panels.ts). */
  confirm(q: Confirm): Promise<boolean>;
}

export interface Archive {
  /** Opens the sheet of archived conversations, or closes it. */
  toggle(): Promise<void>;
  isOpen(): boolean;
  /** Closes the sheet; `refocus`: its button takes the focus back (Escape). */
  close(refocus?: boolean): void;
  /** Archives a conversation: its agent leaves the floor, and a notice offers Undo. */
  archive(sessionId: string): Promise<void>;
  /** Archives several at once: one confirmation, one notice, one Undo. */
  archiveMany(sessionIds: string[]): Promise<void>;
  /** Archives a project: its idle conversations are filed and its room closes; one running stays. Undo restores the project. */
  archiveProject(projectId: string): Promise<void>;
  /** The notice offers Undo now (⌘Z does the same). */
  canUndo(): boolean;
  undo(): void;
}

export function mountArchive(d: ArchiveDeps): Archive {
  const { root, world, client, button: archBtn } = d;

  // --- Archives to recall.
  const archive = h('div', { class: 'popup archive', role: 'dialog', aria: { label: t('archive') } });
  archive.hidden = true;
  root.append(archive);
  // Two quick clicks ask twice: only the last answer fills the sheet, and none once it was closed meanwhile (ticket-model.ts).
  const reads = ticket();
  function close(refocus = false): void {
    reads.take();
    archive.hidden = true;
    archBtn.setAttribute('aria-expanded', 'false');
    if (refocus) archBtn.focus();
  }
  /** Recall: resuming an archived conversation brings it back (the engine does both), then its window opens once its agent is
   *  back in the office. A refusal stays in the archive's row, in words. */
  async function recall(s: Session, btn: HTMLButtonElement): Promise<void> {
    btn.disabled = true;
    try { await resumeSession(client, s); } catch (e) {
      btn.replaceWith(h('span', { class: 'err', text: resumeError(e, false) }));
      return;
    }
    close();
    const until = performance.now() + 4000;
    const open = (): void => {
      if (world.hasAgent(s.id)) { world.walkToAgent(s.id, true); return; }
      if (performance.now() < until) window.setTimeout(open, 100);
    };
    open();
  }
  async function toggleArchive(): Promise<void> {
    if (!archive.hidden) { close(); return; }
    const mine = reads.take();
    let list: Session[] | null;
    try { list = ((await client.request<{ sessions: Session[] }>('session.list', { archived: true, limit: 30 })).sessions) ?? []; } catch { list = null; }
    if (!reads.current(mine)) return;
    clear(archive);
    archive.append(h('div', { class: 'ph' }, glyph('archive'), h('span', { text: t('archive') })));
    // A failed read is not an empty archive: it says so.
    if (list === null) archive.append(h('div', { class: 'empty', text: t('archive.failed') }));
    else if (list.length === 0) archive.append(h('div', { class: 'empty', text: t('archive.empty') }));
    list ??= [];
    // The archived projects come first: bringing one back restores the conversations its archive filed.
    const projects = [...client.model.projects.values()].filter((p) => p.archived === true).sort((a, b) => a.name.localeCompare(b.name));
    if (projects.length > 0) {
      archive.append(h('div', { class: 'ph' }, h('span', { text: t('archive.projects') })));
      for (const p of projects) {
        archive.append(h('div', { class: 'row' }, h('span', { class: 'rt', text: p.name }),
          h('button', { class: 'btn small', type: 'button', text: t('archive.project_restore'), on: { click: (e: MouseEvent) => { (e.currentTarget as HTMLButtonElement).disabled = true; void restoreProject(p.id).then(() => close()); } } })));
      }
    }
    for (const s of list) {
      archive.append(h('div', { class: 'row' }, h('span', { class: 'rt', text: s.title ?? t('card.untitled') }),
        h('button', { class: 'btn small', type: 'button', text: t('archive.recall'), on: { click: (e: MouseEvent) => void recall(s, e.currentTarget as HTMLButtonElement) } })));
    }
    placeUnder(archive, archBtn);
    archive.hidden = false;
    archBtn.setAttribute('aria-expanded', 'true');
  }
  // A click outside the sheet closes it, like a menu.
  window.addEventListener('pointerdown', (e) => {
    const el = e.target as Node;
    if (!archive.hidden && !archive.contains(el) && !archBtn.contains(el)) { consumePress(e); close(); }
  }, true);

  // --- Archive a conversation (the card, the conversation window's "More"): the agent leaves the floor, and a short notice offers
  //   Undo (⌘Z too) for a few seconds. The engine refuses to archive a live process: a CLI that runs here is stopped first, once
  //   confirmed; the archive waits for its end (5 s at most) and says plainly when it still refuses.
  const undoBar = h('div', { class: 'undo', role: 'status' });
  undoBar.hidden = true;
  root.append(undoBar);
  let undoTimer = 0;
  let undoRun: (() => void) | null = null;
  let holdMs = 6000;
  const hideUndo = (): void => { undoBar.hidden = true; undoRun = null; };
  const armUndo = (): void => { window.clearTimeout(undoTimer); undoTimer = window.setTimeout(hideUndo, holdMs); };
  undoBar.addEventListener('pointerenter', () => window.clearTimeout(undoTimer));
  undoBar.addEventListener('pointerleave', armUndo);
  /** Shows a notice; `undo` offers Undo (⌘Z too), `action` another button that is not an Undo. */
  function tell(text: string, undo: (() => void) | null = null, action: { label: string; run: () => void } | null = null, ms = 6000): void {
    clear(undoBar);
    undoRun = undo;
    holdMs = ms;
    undoBar.append(h('span', { class: 'ut', text, title: text }));
    if (undo !== null) undoBar.append(h('button', { class: 'btn small', type: 'button', text: t('archive.undo'), on: { click: undo } }));
    if (action !== null) undoBar.append(h('button', { class: 'btn small', type: 'button', text: action.label, on: { click: action.run } }));
    undoBar.hidden = false;
    armUndo();
  }
  // A list Shelltown could not trust at this start was set aside, untouched (issue 142): said once, longer, with the way to the
  // archives, which fill again from the CLIs' transcripts.
  const saySetAside = (): boolean => {
    if (!client.model.storeSetAside) return false;
    tell(t('archive.set_aside'), null, { label: t('archive'), run: () => { hideUndo(); void toggleArchive(); } }, 20_000);
    return true;
  };
  if (!saySetAside()) { const off = client.bus.on('snapshot', () => { if (saySetAside()) off(); }); }
  /** Resolves once the session has no live process (or is gone), or after `ms`. */
  const processEnded = (id: string, ms: number): Promise<void> => new Promise((resolve) => {
    const check = (): void => { const s = client.model.sessions.get(id); if (s === undefined || s.processAlive !== true) done(); };
    const off = client.bus.on('session:updated', check);
    const timer = window.setTimeout(() => done(), ms);
    function done(): void { off(); window.clearTimeout(timer); resolve(); }
    check();
  });
  /** Archives several conversations at once: one confirmation listing the CLIs to stop, one notice, one Undo for the batch. A
   *  conversation the engine refuses stays where it is; the notice says how many were not archived (or why, for a single one). */
  async function archiveMany(ids: string[]): Promise<void> {
    const todo: { id: string; stop: boolean }[] = [];
    for (const id of ids) {
      const s = client.model.sessions.get(id);
      const plan = s === undefined ? null : archivePlan(s);
      if (plan !== null) todo.push({ id, stop: plan === 'stopFirst' });
    }
    if (todo.length === 0) return;
    const running = todo.filter((x) => x.stop);
    if (running.length > 0) {
      const names = running.map((x) => client.model.sessions.get(x.id)?.title ?? t('card.untitled'));
      const yes = await d.confirm(todo.length === 1
        ? { title: t('archive.confirm'), text: t('archive.running'), cancel: t('knowledge.cancel'), action: t('archive.stop_and_archive') }
        : { title: t('archive.confirm'), text: t('archive.running_many', { names: names.join(', ') }), cancel: t('knowledge.cancel'), action: t('archive.stop_and_archive') });
      if (!yes) return;
      await Promise.all(running.map(async ({ id }) => {
        try { await client.request('session.stop', { sessionId: id, mode: 'terminate' }); await processEnded(id, 5000); } catch { /* the archive says why */ }
      }));
    }
    const done: string[] = [];
    let refusal: Key | null = null;
    for (const { id } of todo) {
      try { await client.request('session.archive', { sessionId: id, archived: true }); done.push(id); } catch (e) {
        refusal ??= archiveRefusal(errorCode(e), client.model.sessions.get(id));
      }
    }
    if (done.length === 0) { tell(t(refusal ?? 'archive.err')); return; }
    const failed = todo.length - done.length;
    const text = failed > 0 ? t('archive.partial', { done: done.length, failed })
      : done.length === 1 ? t('archive.done') : t('archive.done_many', { n: done.length });
    tell(text, () => void unarchive(done));
  }
  /** Undo: brought back from the archive, the agents walk back to their desks. */
  async function unarchive(ids: string[]): Promise<void> {
    hideUndo();
    const back = await Promise.allSettled(ids.map((id) => client.request('session.archive', { sessionId: id, archived: false })));
    if (back.some((r) => r.status === 'rejected')) tell(t('archive.undo_failed'));
  }

  async function restoreProject(projectId: string): Promise<void> {
    hideUndo();
    try { await client.request('project.archive', { projectId, archived: false }); } catch { tell(t('archive.undo_failed')); }
  }
  /** Archives a project (the sidebar's room header): the engine files its idle conversations; the notice says how many stayed. */
  async function archiveProject(projectId: string): Promise<void> {
    const name = client.model.projects.get(projectId)?.name ?? '';
    let kept: number;
    try { kept = (await client.request<{ skipped: number }>('project.archive', { projectId, archived: true })).skipped; } catch { tell(t('archive.project_err')); return; }
    tell(kept > 0 ? t('archive.project_kept', { name, n: kept }) : t('archive.project_done', { name }), () => void restoreProject(projectId));
  }

  return {
    archiveProject,
    toggle: toggleArchive,
    isOpen: () => !archive.hidden,
    close,
    archive: (id) => archiveMany([id]),
    archiveMany,
    canUndo: () => undoRun !== null,
    undo: () => undoRun?.(),
  };
}
