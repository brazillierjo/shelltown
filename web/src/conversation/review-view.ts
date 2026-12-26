// Review of a session, isolated-frame side: the files the session changed (list, then one file at a time), its checks, and the
// comment box that asks the agent for a fix. All text goes in through `textContent`: nothing from a transcript is interpreted.
// The frame decides nothing: it shows what the page gives it and tells the page which lines and which comment to send.
import type { ChangedFile, CheckRun } from '../../../shared/protocol/protocol.d.ts';
import { mountDeliverables } from './deliverables-view.ts';
import { mountPullRequests } from './pr-view.ts';
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import { changeTotals, checkTotals, clampSelection, cleanComment, excerptOf, fileRows, nextLine, type LineSelection } from './review-model.ts';
import { neutralize } from './safe.ts';
import type { Strings } from './strings.ts';
import { button, composeBox, node } from './frame-dom.ts';
import { reviewEscape } from './escape-model.ts';

export interface ReviewView {
  reset(m: Extract<ToFrame, { type: 'review-reset' }>): void;
  sent(m: Extract<ToFrame, { type: 'review-sent' }>): void;
  /** The panel opens on a tab (the header has one button for the changes and one for the deliverables). */
  tab(m: Extract<ToFrame, { type: 'review-tab' }>): void;
  deliverables(m: Extract<ToFrame, { type: 'dv-reset' }>): void;
  deliverableSent(m: Extract<ToFrame, { type: 'dv-sent' }>): void;
  deliverableOpened(m: Extract<ToFrame, { type: 'dv-opened' }>): void;
  deliverableImage(m: Extract<ToFrame, { type: 'dv-image' }>): void;
  pullRequests(m: Extract<ToFrame, { type: 'pr-reset' }>): void;
  pullRequestState(m: Extract<ToFrame, { type: 'pr-state' }>): void;
  pullRequestOpened(m: Extract<ToFrame, { type: 'pr-opened' }>): void;
  pullRequestAllowed(m: Extract<ToFrame, { type: 'pr-allowed' }>): void;
  pullRequestSent(m: Extract<ToFrame, { type: 'pr-sent' }>): void;
}

type Tab = 'files' | 'checks' | 'pulls' | 'deliverables';

const clock = (ms: number): string => {
  const s = Math.round(ms / 100) / 10;
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
};

export function mountReview(parent: HTMLElement, S: Strings, send: (m: FromFrame) => void): ReviewView {
  let files: ChangedFile[] = [], checks: CheckRun[] = [], filesOmitted = 0, checksOmitted = 0, partial = false;
  let loading = true, error: string | null = null, canSend = { allowed: false, reason: null as string | null };
  let tab: Tab = 'files';
  let open: string | null = null; // path of the file shown, null = the list
  let sel: LineSelection | null = null;
  let anchor: { hunk: number; index: number } | null = null;
  /** The line the keyboard is on (the last one picked). */
  let cursor: { hunk: number; index: number } | null = null;
  let dragging = false;
  let sentNote: { ok: boolean; text: string } | null = null;
  let sendError: string | null = null;
  let sending = false;
  let draft = '';
  let expanded = new Set<number>();

  const root = node('div', '');
  root.id = 'rv';
  parent.append(root);
  const dv = mountDeliverables(S, send, () => draw());
  const pr = mountPullRequests(S, send, () => draw());

  const fileIndex = (): number => (open === null ? -1 : files.findIndex((f) => f.path.display === open));

  function top(): HTMLElement {
    const bar = node('div', 'rv-top');
    bar.append(button('rv-back', `‹ ${S.rvConversation}`, () => send({ type: 'review-back' })));
    const t = changeTotals(files);
    const title = node('span', 'rv-title', tab === 'deliverables' ? S.dvTitle : S.rvTitle);
    // The counts are on the tabs; next to the title, only what the tabs do not say: the lines added and removed.
    const sum = node('span', 'rv-sum');
    if (tab !== 'deliverables') sum.append(node('span', 'plus', `+${t.added}`), ' ', node('span', 'minus', `−${t.removed}`));
    const tabs = node('div', 'rv-tabs');
    tabs.setAttribute('role', 'tablist');
    const mk = (id: Tab, label: string): HTMLButtonElement => {
      const b = button('rv-tab', label, () => { tab = id; send({ type: 'review-tabbed', tab }); draw(); });
      b.setAttribute('role', 'tab');
      b.setAttribute('aria-selected', String(tab === id));
      return b;
    };
    const totals = checkTotals(checks);
    const checksLabel = `${S.rvChecks} (${checks.length})`;
    const cb = mk('checks', checksLabel);
    if (totals.failed > 0) cb.classList.add('bad');
    tabs.append(mk('files', `${S.rvFilesTab} (${files.length + filesOmitted})`), cb, mk('pulls', `${S.prTab} (${pr.count()})`), mk('deliverables', `${S.dvTab} (${dv.count()})`));
    bar.append(title, sum, tabs);
    return bar;
  }

  function fileList(): HTMLElement {
    const wrap = node('div', 'rv-list');
    if (loading) { wrap.append(node('div', 'rv-empty', S.rvLoading)); return wrap; }
    if (error !== null) { wrap.append(node('div', 'rv-empty bad', error)); return wrap; }
    if (files.length === 0) { wrap.append(node('div', 'rv-empty', S.rvNoFiles)); return wrap; }
    files.forEach((f) => {
      const row = button('rv-file', '', () => { open = f.path.display; sel = null; anchor = null; cursor = null; sentNote = null; draft = ''; draw(); });
      const tag = f.change === 'modify' ? '' : f.change === 'create' ? S.diffNew : f.change === 'delete' ? S.diffDeleted : S.diffRenamed;
      row.append(node('span', 'rv-fname', neutralize(f.path.display)));
      if (tag !== '') row.append(node('span', 'tag', tag));
      const stat = node('span', 'stat');
      stat.append(node('span', 'plus', `+${f.added}`), ' ', node('span', 'minus', `−${f.removed}`));
      row.append(stat);
      wrap.append(row);
    });
    if (filesOmitted > 0) wrap.append(node('div', 'rv-note', S.n('rvOmitted', filesOmitted)));
    if (partial) wrap.append(node('div', 'rv-note', S.rvPartial));
    return wrap;
  }

  function diffView(f: ChangedFile): HTMLElement {
    const body = node('div', 'rv-diff');
    // A list of lines the keyboard walks: arrows move, Shift extends, Enter goes to the comment (see `onLineKey`).
    body.setAttribute('role', 'listbox');
    body.setAttribute('aria-multiselectable', 'true');
    body.setAttribute('aria-label', S.rvSelectHint);
    body.tabIndex = 0;
    body.addEventListener('keydown', (e) => onLineKey(f, e));
    if (f.hunks.length === 0) {
      body.append(node('div', 'rv-note', f.truncated ? S.rvTooLarge : S.rvNoLines));
      return body;
    }
    const rows = fileRows(f);
    for (const r of rows) {
      if (r.kind === 'edit') {
        const h = f.hunks[r.hunk];
        const head = node('div', 'rv-edit');
        head.append(node('span', '', `${S.rvEdit} ${h.edit}`));
        if (!h.positioned) head.append(node('span', 'rv-warn', S.rvNoPositions));
        body.append(head);
        continue;
      }
      const row = node('div', `dl rv-l ${r.kind}`);
      const selected = sel !== null && sel.hunk === r.hunk && r.index >= sel.from && r.index <= sel.to;
      if (selected) row.classList.add('picked');
      row.id = `rv-l-${r.hunk}-${r.index}`;
      row.setAttribute('role', 'option');
      row.setAttribute('aria-selected', String(selected));
      const h = f.hunks[r.hunk];
      row.append(node('span', 'ln', h.positioned && r.oldNo !== null ? String(r.oldNo) : ''), node('span', 'ln', h.positioned && r.newNo !== null ? String(r.newNo) : ''),
        node('span', 'sg', r.kind === 'add' ? '+' : r.kind === 'del' ? '−' : ''), node('span', 'lt', r.text === '' ? ' ' : r.text));
      row.dataset.hunk = String(r.hunk);
      row.dataset.index = String(r.index);
      body.append(row);
    }
    if (f.truncated) body.append(node('div', 'rv-note', S.rvTruncated));
    return body;
  }

  /** Keyboard on the lines: Up/Down (Home/End) move and select one line, with Shift they extend the selection inside its piece;
   *  Enter goes to the comment box. */
  function onLineKey(f: ChangedFile, e: KeyboardEvent): void {
    if (e.key === 'Enter' && sel !== null) {
      e.preventDefault();
      root.querySelector<HTMLTextAreaElement>('.rv-text')?.focus();
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') return;
    e.preventDefault();
    const target = nextLine(f, cursor, e.key, e.shiftKey, anchor);
    if (target !== null) pick(target.hunk, target.index, e.shiftKey);
  }

  function pick(hunk: number, index: number, extend: boolean): void {
    const f = files[fileIndex()];
    if (f === undefined) return;
    cursor = { hunk, index };
    if (extend && anchor !== null && anchor.hunk === hunk) sel = clampSelection(f, { hunk, from: anchor.index, to: index });
    else { anchor = { hunk, index }; sel = clampSelection(f, { hunk, from: index, to: index }); }
    sentNote = null;
    paintSelection();
  }

  /** Redraws only the selection and the comment box: the text being typed and the scroll stay where they are. */
  function paintSelection(): void {
    root.querySelectorAll('.rv-l').forEach((el) => {
      const e = el as HTMLElement;
      const on = sel !== null && Number(e.dataset.hunk) === sel.hunk && Number(e.dataset.index) >= sel.from && Number(e.dataset.index) <= sel.to;
      e.classList.toggle('picked', on);
      e.setAttribute('aria-selected', String(on));
    });
    const body = root.querySelector<HTMLElement>('.rv-diff');
    const line = cursor === null ? null : root.querySelector<HTMLElement>(`#rv-l-${cursor.hunk}-${cursor.index}`);
    body?.toggleAttribute('aria-activedescendant', line !== null);
    if (body !== null && line !== null) { body.setAttribute('aria-activedescendant', line.id); line.scrollIntoView({ block: 'nearest' }); }
    const slot = root.querySelector('.rv-compose-slot');
    if (slot !== null) slot.replaceChildren(...compose());
  }

  function compose(): HTMLElement[] {
    const f = files[fileIndex()];
    if (f === undefined) return [];
    if (sentNote !== null) {
      const box = node('div', 'rv-compose rv-done');
      box.append(node('span', 'rv-sentmsg', sentNote.text));
      box.append(button('rv-send', S.rvBackToChat, () => send({ type: 'review-back' })));
      return [box];
    }
    if (sel === null) return [node('div', 'rv-hint', canSend.allowed || canSend.reason === null ? S.rvSelectHint : `${S.rvSelectHint} ${canSend.reason}`)];
    const ex = excerptOf(f, sel);
    if (ex === null) return [];
    const box = node('div', 'rv-compose');
    const where = ex.range !== null
      ? `${neutralize(f.path.display)} · ${S.rvLines} ${ex.range.from}${ex.range.to !== ex.range.from ? `–${ex.range.to}` : ''}`
      : `${neutralize(f.path.display)} · ${S.rvEdit} ${f.hunks[sel.hunk]?.edit ?? ''}`;
    box.append(node('div', 'rv-where', where));
    box.append(...composeBox({
      placeholder: S.rvPlaceholder, send: S.rvSend, sending: S.rvSending, value: draft, rows: 3, isSending: sending, allowed: canSend.allowed,
      onInput: (v) => { draft = v; }, onSend: submit,
      cancel: { label: S.rvCancel, run: () => { sel = null; anchor = null; cursor = null; draft = ''; paintSelection(); } },
    }).children);
    if (!canSend.allowed) box.append(node('div', 'rv-note bad', canSend.reason ?? S.rvCannotSend));
    else if (sendError !== null) box.append(node('div', 'rv-note bad', sendError));
    return [box];
  }

  function submit(): void {
    const f = files[fileIndex()];
    if (f === undefined || sel === null || !canSend.allowed || sending) return;
    if (cleanComment(draft) === null) return;
    sending = true;
    sendError = null;
    send({ type: 'review-send', path: f.path.display, hunk: sel.hunk, from: sel.from, to: sel.to, comment: draft });
    paintSelection();
  }

  function fileView(f: ChangedFile, at: number): HTMLElement {
    const wrap = node('div', 'rv-file-view');
    const head = node('div', 'rv-fhead');
    head.append(button('rv-up', `‹ ${S.rvAllFiles}`, () => { open = null; sel = null; anchor = null; cursor = null; sentNote = null; draw(); }));
    const name = node('span', 'rv-fname', neutralize(f.path.display));
    const stat = node('span', 'stat');
    stat.append(node('span', 'plus', `+${f.added}`), ' ', node('span', 'minus', `−${f.removed}`));
    const nav = node('span', 'rv-nav');
    const go = (d: number): void => { const n = files[at + d]; if (n !== undefined) { open = n.path.display; sel = null; anchor = null; cursor = null; sentNote = null; draft = ''; draw(); } };
    const prev = button('rv-step', '‹', () => go(-1)), next = button('rv-step', '›', () => go(1));
    prev.title = prev.ariaLabel = S.rvPrev;
    next.title = next.ariaLabel = S.rvNext;
    prev.disabled = at <= 0; next.disabled = at >= files.length - 1;
    nav.append(prev, node('span', 'rv-pos', `${at + 1} / ${files.length}`), next);
    head.append(name, stat, nav);
    const scroll = node('div', 'rv-scroll');
    scroll.append(diffView(f));
    const slot = node('div', 'rv-compose-slot');
    slot.replaceChildren(...compose());
    wrap.append(head, scroll, slot);
    return wrap;
  }

  const OUTCOME: Record<CheckRun['outcome'], 'rvPassed' | 'rvFailed' | 'rvInterrupted' | 'rvDenied' | 'rvNoResult'> = {
    passed: 'rvPassed', failed: 'rvFailed', interrupted: 'rvInterrupted', denied: 'rvDenied', no_result: 'rvNoResult',
  };
  const KIND: Record<CheckRun['kind'], 'rvKindTest' | 'rvKindLint' | 'rvKindTypes' | 'rvKindBuild' | 'rvKindFormat'> = {
    test: 'rvKindTest', lint: 'rvKindLint', types: 'rvKindTypes', build: 'rvKindBuild', format: 'rvKindFormat',
  };

  function checkList(): HTMLElement {
    const wrap = node('div', 'rv-list');
    if (loading) { wrap.append(node('div', 'rv-empty', S.rvLoading)); return wrap; }
    if (error !== null) { wrap.append(node('div', 'rv-empty bad', error)); return wrap; }
    if (checks.length === 0) { wrap.append(node('div', 'rv-empty', S.rvNoChecks)); return wrap; }
    const t = checkTotals(checks);
    wrap.append(node('div', 'rv-note', `${S.n('rvCheckPassed', t.passed)} · ${S.n('rvCheckFailed', t.failed)} · ${S.n('rvCheckOther', t.other)}`));
    checks.forEach((c, i) => {
      const row = node('div', `rv-check o-${c.outcome}`);
      const head = button('rv-chead', '', () => { if (expanded.has(i)) expanded.delete(i); else expanded.add(i); draw(); });
      head.setAttribute('aria-expanded', String(expanded.has(i)));
      head.append(node('span', `rv-out o-${c.outcome}`, S[OUTCOME[c.outcome]]), node('span', 'rv-kind', S[KIND[c.kind]]), node('span', 'rv-cmd', neutralize(c.command)));
      if (c.durationMs !== null) head.append(node('span', 'rv-dur', clock(c.durationMs)));
      row.append(head);
      if (expanded.has(i)) {
        const detail = node('div', 'rv-cdetail');
        const meta = [c.exitCode !== null ? `${S.rvExit} ${c.exitCode}` : null, c.summary !== null ? neutralize(c.summary) : null].filter((x): x is string => x !== null);
        if (meta.length > 0) detail.append(node('div', 'rv-note', meta.join(' · ')));
        detail.append(node('pre', 'rv-tail', c.tail !== null ? neutralize(c.tail) : S.rvNoOutput));
        row.append(detail);
      }
      wrap.append(row);
    });
    if (checksOmitted > 0) wrap.append(node('div', 'rv-note', S.n('rvOmittedChecks', checksOmitted)));
    if (partial) wrap.append(node('div', 'rv-note', S.rvPartial));
    wrap.append(node('div', 'rv-note', S.rvChecksCaveat));
    return wrap;
  }

  function draw(): void {
    const keepScroll = root.querySelector('.rv-scroll,.rv-list')?.scrollTop ?? 0;
    const at = fileIndex();
    if (open !== null && at < 0) open = null;
    const parts: HTMLElement[] = [top()];
    if (tab === 'deliverables') parts.push(dv.render());
    else if (tab === 'checks') parts.push(checkList());
    else if (tab === 'pulls') parts.push(pr.render());
    else if (open !== null && files[at] !== undefined) parts.push(fileView(files[at], at));
    else parts.push(fileList());
    root.replaceChildren(...parts);
    const sc = root.querySelector('.rv-scroll,.rv-list');
    if (sc !== null) sc.scrollTop = keepScroll;
  }

  root.addEventListener('pointerdown', (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('.rv-l');
    if (row === null || e.button !== 0) return;
    dragging = true;
    // The keyboard continues from the clicked line.
    row.closest<HTMLElement>('.rv-diff')?.focus({ preventScroll: true });
    pick(Number(row.dataset.hunk), Number(row.dataset.index), e.shiftKey);
  });
  root.addEventListener('pointerover', (e) => {
    if (!dragging || anchor === null) return;
    const row = (e.target as HTMLElement).closest<HTMLElement>('.rv-l');
    if (row !== null && Number(row.dataset.hunk) === anchor.hunk) pick(anchor.hunk, Number(row.dataset.index), true);
  });
  window.addEventListener('pointerup', () => { dragging = false; });
  window.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    // One level up at a time: the selection, the file, the list (the page then closes the panel).
    const step = reviewEscape({ tab, selected: sel !== null, fileOpen: open !== null, deliverableBack: () => dv.back() });
    if (step === 'selection') { sel = null; anchor = null; cursor = null; paintSelection(); }
    else if (step === 'file') { open = null; sentNote = null; draw(); }
    else if (step === 'close') send({ type: 'escape' });
  });

  draw();
  return {
    reset(m) {
      files = m.files; checks = m.checks; filesOmitted = m.filesOmitted; checksOmitted = m.checksOmitted; partial = m.partial;
      loading = m.loading; error = m.error; canSend = m.send;
      expanded = new Set([...expanded].filter((i) => i < checks.length));
      // A refresh keeps the file and the selection when they still exist (the agent edited again): the change is updated in place.
      const f = files[fileIndex()];
      if (f === undefined) { open = null; sel = null; anchor = null; cursor = null; }
      else if (sel !== null) sel = clampSelection(f, sel);
      draw();
    },
    tab(m) { tab = m.tab; draw(); },
    deliverables(m) { dv.reset(m); },
    deliverableSent(m) { dv.sent(m); },
    deliverableOpened(m) { dv.opened(m); },
    deliverableImage(m) { dv.image(m); },
    pullRequests(m) { pr.reset(m); },
    pullRequestState(m) { pr.state(m); },
    pullRequestOpened(m) { pr.opened(m); },
    pullRequestAllowed(m) { pr.allowed(m); },
    pullRequestSent(m) { pr.sent(m); },
    sent(m) {
      sending = false;
      if (m.ok) { sentNote = { ok: true, text: S.rvSent }; sendError = null; sel = null; anchor = null; cursor = null; draft = ''; }
      else sendError = m.note ?? S.rvSendFailed;
      paintSelection();
    },
  };
}
