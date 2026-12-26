// Handover (issue #42, decision 0028): the dialog where the person passes a conversation's work to the other agent.
// 1. Shelltown prepares a note from its own data (`handover.prepare`); quotes from the conversation are fenced and bounded by the engine.
// 2. The person chooses which parts go in it, reads the exact text, edits it freely, and chooses the model (and effort, for Codex)
//    and whether the new conversation gets a git worktree of its own.
// 3. If the source is still working in the same folder, they say what to do: stop it first, or keep both and accept the risk.
// 4. Handing over creates a new session of the other agent with the note as the person's own first message (`session.create`).
// The note and everything in it are set with `textContent` / a textarea value: nothing here is HTML.
import { claudeModelLabel } from '../core/claude-models.ts';
import type { Client, Session } from '../core/client.ts';
import { aiIcon, aiLabel, type Ai } from '../core/ai.ts';
import { errorCode } from '../conversation/send.ts';
import { clear, fillSelect, h } from '../core/dom.ts';
import { t, tn, type Key } from '../core/i18n.ts';
import { byteLength, reasonCode, uid } from '../core/util.ts';
import {
  CLAUDE_MODELS, MAX_NOTE_BYTES, NO_CODEX_MODELS, SECTIONS, choices, codexEffortOptions, codexEffortValue, codexModelOptions, codexModelValue, contentNote, createParams, errorKey, goalOf, needsChoice, noteProblem, otherAgent, prepareParams,
  sectionAvailable, selectedSections, type CodexModels, type Prepared, type SectionId, type WhileSourceRuns,
} from './handover-model.ts';
import { helpBehind } from './help.ts';

export interface HandoverDeps {
  client: Client;
  session: Session;
  /** Text put after the note, built by the engine (the feedback of a reviewer handed back as a new conversation). It is part of the note the person reads. */
  append?: string;
  /** The new session exists (or is waiting for a native gesture: `id` is null). */
  done(id: string | null): void;
  close(): void;
}

const SECTION_LABEL: Record<SectionId, Key> = {
  files: 'handover.sec.files', checks: 'handover.sec.checks', request: 'handover.sec.request', reply: 'handover.sec.reply', open: 'handover.sec.open', notes: 'handover.sec.notes',
};

const modelLabel = (m: string): string => (m === '' ? t('handover.model_default') : claudeModelLabel(m));

function select(options: readonly [string, string][], value: string, label: string): HTMLSelectElement {
  const s = h('select', { aria: { label } });
  fillSelect(s, options, value);
  return s;
}

export function buildHandover(d: HandoverDeps): HTMLElement {
  const { client, session } = d;
  const target: Ai = otherAgent(session);
  const body = h('div', { class: 'mdl-body hand' });
  let prepared: Prepared | null = null;
  let models: CodexModels | null = null;
  let choice: WhileSourceRuns | null = null;
  let sending = false;
  let sections: Set<SectionId> | null = null;
  let worktree = false;
  let chosenModel = '';
  let chosenEffort = '';
  // What the person typed in the note survives a redraw (a refusal that brings the question back must not lose their edits).
  let edited: string | null = null;
  let includeNotes = true;
  let seq = 0;
  let poll = 0;
  let timer = 0;
  // One key for this dialog: pressing the button again after a cut link does not create a second session.
  const key = uid();

  // Persistent parts: built once, so typing and ticking never lose focus.
  // One line says what happens; how the note is made and that it is sent as written is behind its "?".
  const help = helpBehind('handover', [t('handover.how')]);
  const intro = h('p', { class: 'hand-intro' }, aiIcon(target), h('span', { text: t('handover.intro', { agent: aiLabel(target) }) }), help.button);
  const notes = h('input', { type: 'checkbox', on: { change: () => { includeNotes = notes.checked; } } }); notes.checked = includeNotes;
  const notesRow = h('label', { class: 'chk' }, notes, h('span', { text: t('knowledge.include') }));
  const contentEl = h('p', { class: 'memnote warn' });
  const objective = h('textarea', { class: 'hand-obj', aria: { label: t('handover.objective') }, attrs: { rows: '2', maxlength: '2000', spellcheck: 'false', placeholder: t('handover.objective_hint', { agent: aiLabel(target) }) } });
  const boxes = new Map<SectionId, HTMLInputElement>();
  const hints = new Map<SectionId, HTMLElement>();
  const sectionsBox = h('fieldset', { class: 'hand-sections' }, h('legend', { text: t('handover.sections') }));
  for (const id of SECTIONS) {
    const box = h('input', { type: 'checkbox' });
    const hint = h('span', { class: 'hand-hint' });
    boxes.set(id, box); hints.set(id, hint);
    box.addEventListener('change', () => {
      sections = new Set(SECTIONS.filter((s) => boxes.get(s)?.checked === true));
      reprepare(0);
    });
    sectionsBox.append(h('label', { class: 'hand-sec' }, box, h('span', { text: t(SECTION_LABEL[id]) }), hint));
  }
  const note = h('textarea', { class: 'hand-note', aria: { label: t('handover.note') }, attrs: { rows: '16', spellcheck: 'false' } });
  const count = h('span', { class: 'kncount' });
  const editedEl = h('div', { class: 'hand-edited' });
  const rebuild = h('button', { class: 'btn small', type: 'button', text: t('handover.rebuild'), on: { click: () => { edited = null; reprepare(0); } } });
  editedEl.append(h('span', { class: 'memnote warn', text: t('handover.edited') }), rebuild);
  editedEl.hidden = true;
  const options = h('div', { class: 'hand-options' });
  const extra = h('div', { class: 'hand-extra' });
  const submit = h('button', { class: 'btn primary', type: 'button', text: t('handover.send', { agent: aiLabel(target) }) });
  const status = h('p', { class: 'status', role: 'status' });
  const cancel = h('button', { class: 'btn ghost', type: 'button', text: t('panel.close'), on: { click: () => d.close() } });

  const refresh = (): void => {
    const problem = noteProblem(note.value);
    count.textContent = t('knowledge.bytes', { n: byteLength(note.value).toLocaleString(), max: MAX_NOTE_BYTES.toLocaleString() });
    count.classList.toggle('over', problem === 'too_large');
    submit.disabled = sending || prepared === null || problem !== null || (prepared !== null && needsChoice(prepared) && choice === null);
    // The choices that rebuild the note are paused while the person's own edits are in it.
    const locked = edited !== null;
    editedEl.hidden = !locked;
    objective.disabled = locked;
    for (const box of boxes.values()) box.disabled = locked || prepared === null;
    if (!locked && prepared !== null) for (const id of SECTIONS) hints.get(id)!.textContent = sectionAvailable(prepared, id) ? '' : ` ${t('handover.sec_none')}`;
  };

  /** The note prepared again for the current choices (after a pause, when the person is typing the next step). */
  function reprepare(delay: number): void {
    window.clearTimeout(timer);
    const run = (): void => {
      const mine = ++seq;
      client.request<Prepared>('handover.prepare', prepareParams({ sessionId: session.id, target, objective: objective.value, sections, worktree }))
        .then((r) => {
          if (mine !== seq || !body.isConnected) return;
          const first = prepared === null;
          prepared = r;
          sections = selectedSections(r);
          for (const id of SECTIONS) boxes.get(id)!.checked = sections.has(id);
          if (first && d.append !== undefined) { edited = `${r.note}\n${d.append}`; note.value = edited; }
          else if (edited === null) note.value = r.note;
          if (!needsChoice(r)) choice = null;
          // The first answer decides what is shown below the note; later ones only change what moved.
          drawExtra();
          if (first) { drawOptions(); queueMicrotask(() => note.focus()); }
          refresh();
        })
        .catch((e: unknown) => {
          if (mine !== seq || !body.isConnected) return;
          const code = errorCode(e);
          if (prepared === null) { fail(code === 'capability_denied' || code === 'not_found' ? errorKey(code, reasonCode(e)) : 'handover.err_prepare'); return; }
          status.className = 'status warn'; status.textContent = t('handover.err_prepare');
        });
    };
    if (delay > 0) timer = window.setTimeout(run, delay); else run();
  }

  /** The dialog cannot go on (nothing could be prepared): only the reason and the way out remain. */
  function fail(k: Key): void {
    clear(body);
    body.append(h('p', { class: 'memnote warn', text: t(k) }), h('div', { class: 'hand-actions' }, cancel));
  }

  /** Model, effort, worktree: what the new conversation starts with. */
  function drawOptions(): void {
    clear(options);
    if (prepared === null) return;
    const p = prepared;
    if (target === 'claude') {
      const model = select(CLAUDE_MODELS.map((m) => [m, modelLabel(m)] as [string, string]), chosenModel, t('handover.model'));
      model.addEventListener('change', () => { chosenModel = model.value; });
      options.append(h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('handover.model') }), model));
    } else if (models !== null && models.available) {
      const list = models;
      const model = select(codexModelOptions(list, t('handover.model_codex_default')), codexModelValue(list, chosenModel), t('handover.model'));
      chosenModel = model.value;
      const effort = h('select', { aria: { label: t('handover.effort') } });
      const fillEfforts = (): void => {
        fillSelect(effort, codexEffortOptions(list, model.value, (e) => e, t('handover.effort_default')), codexEffortValue(list, model.value, chosenEffort));
        chosenEffort = effort.value;
      };
      model.addEventListener('change', () => { chosenModel = model.value; fillEfforts(); });
      effort.addEventListener('change', () => { chosenEffort = effort.value; });
      fillEfforts();
      options.append(
        h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('handover.model') }), model),
        h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('handover.effort') }), effort),
      );
    } else if (models !== null) {
      options.append(h('p', { class: 'memnote', text: t('handover.models_missing') }));
    }
    // A worktree of its own: the two agents never write in the same folder. Said plainly: it starts from the last commit.
    const wt = h('input', { type: 'checkbox' });
    wt.checked = worktree;
    wt.disabled = !p.worktreeAvailable || p.worktreeNeedsApproval;
    wt.addEventListener('change', () => { worktree = wt.checked; reprepare(0); });
    const why = !p.worktreeAvailable ? t('handover.worktree_not_git') : p.worktreeNeedsApproval ? t('handover.worktree_trust') : t('handover.worktree_why');
    options.append(h('div', { class: 'hand-wt' }, h('label', { class: 'hand-sec' }, wt, h('span', { text: t('handover.worktree_opt') })), h('p', { class: 'memnote', text: why })));
  }

  /** What changes with each answer: the question about a working source, and the warnings. */
  function drawExtra(): void {
    clear(extra);
    const p = prepared;
    if (p === null) return;
    const note2 = contentNote(p.content);
    contentEl.textContent = note2 === null ? '' : t(note2);
    contentEl.hidden = note2 === null;
    // Two agents on one folder: the person decides, in plain words. Not asked when the new conversation has a folder of its own.
    if (needsChoice(p)) {
      const box = h('fieldset', { class: 'hand-choice' }, h('legend', { text: t('handover.running') }), h('p', { class: 'memnote warn', text: t('handover.running_risk') }));
      for (const c of choices(p)) {
        const radio = h('input', { type: 'radio', attrs: { name: 'hand-choice' } });
        radio.checked = choice === c;
        radio.addEventListener('change', () => { choice = c; refresh(); });
        box.append(h('label', { class: 'hand-radio' }, radio, h('span', { text: t(c === 'stop' ? 'handover.choice_stop' : 'handover.choice_keep') })));
      }
      if (!p.sourceCanStop) box.append(h('p', { class: 'memnote', text: t('handover.cannot_stop') }));
      extra.append(box);
    } else if (worktree && ['working', 'tool', 'waiting_permission', 'waiting_answer'].includes(session.state)) {
      extra.append(h('p', { class: 'memnote', text: t('handover.worktree_running') }));
    }
    if (target === 'codex' && session.permissionMode === 'plan') extra.append(h('p', { class: 'memnote warn', text: t('handover.codex_policy') }));
    if (p.startsInProjectFolder) extra.append(h('p', { class: 'memnote warn', text: t('handover.worktree') }));
    if (p.partial) extra.append(h('p', { class: 'memnote warn', text: t('handover.partial') }));
    extra.append(h('p', { class: 'memnote', text: t('handover.facts', { files: tn('handover.files_changed', p.files), checks: tn('handover.checks_count', p.checks) }) }), h('p', { class: 'memnote', text: t('handover.safe') }));
  }

  /** The conversations the source has handed work to, by id. */
  const linksOf = async (id: string): Promise<string[]> => {
    try { return (await client.request<{ links: { direction: string; sessionId: string }[] }>('handover.links', { sessionId: id })).links.filter((l) => l.direction === 'to').map((l) => l.sessionId); } catch { return []; }
  };

  objective.addEventListener('input', () => { if (edited === null) reprepare(350); });
  note.addEventListener('input', () => { edited = note.value; refresh(); });
  submit.addEventListener('click', () => {
    const projectId = session.projectId;
    if (projectId === null || sending || prepared === null) return;
    const p = prepared;
    sending = true; refresh();
    status.className = 'status'; status.textContent = t('handover.sending');
    void (async () => {
      // The links the source has now, to recognise the new one if a native gesture makes the session appear later.
      const known = new Set(await linksOf(session.id));
      try {
        const r = await client.request<{ status?: string; session?: { id: string } }>('session.create', { includeProjectNotes: includeNotes, ...createParams({
          projectId, sessionId: session.id, target, note: note.value, model: chosenModel, effort: chosenEffort, worktree, goal: goalOf(objective.value),
          choice: needsChoice(p) ? choice : null, key,
        }) }, 30000);
        if (r.status === 'needs_gesture') {
          // Stay open: the person confirms on the notch / native window, and the new conversation is found when it exists.
          status.className = 'status warn'; status.textContent = t('handover.needs_gesture');
          window.clearInterval(poll);
          poll = window.setInterval(() => {
            if (!body.isConnected) { window.clearInterval(poll); return; }
            void linksOf(session.id).then((now) => { const fresh = now.find((x) => !known.has(x)); if (fresh !== undefined) { window.clearInterval(poll); d.done(fresh); } });
          }, 2000);
          return;
        }
        d.done(r.session?.id ?? null);
      } catch (e: unknown) {
        const code = errorCode(e);
        status.className = 'status warn'; status.textContent = t(errorKey(code, reasonCode(e)));
        // Two agents on one folder since the person looked: ask again, with their edits kept.
        if (code === 'two_writers') { choice = null; reprepare(0); }
      } finally { sending = false; if (body.isConnected) refresh(); }
    })();
  });

  body.append(
    intro, help.body, contentEl,
    h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('handover.objective') }), objective),
    sectionsBox,
    h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('handover.note') }), note),
    h('div', { class: 'hand-foot' }, count), editedEl, notesRow, options, extra, status, h('div', { class: 'hand-actions' }, cancel, submit),
  );
  contentEl.hidden = true;
  note.placeholder = t('handover.preparing');
  refresh();
  reprepare(0);
  // What Codex really offers (a Codex target only): its own list, never a guess.
  if (target === 'codex') {
    void client.request<CodexModels>('codex.models', {}).catch(() => NO_CODEX_MODELS).then((m) => { models = m; if (prepared !== null) drawOptions(); });
  }
  return body;
}
