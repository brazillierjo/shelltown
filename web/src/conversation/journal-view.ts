// Raw journal, isolated-frame side: the virtualised list (one line = one fixed height, only the visible lines exist in the DOM),
// the type filters, the search, pause and copy. All text goes in through `textContent`: nothing is ever interpreted.
import type { JournalEntry } from '../../../shared/protocol/protocol.d.ts';
import type { FromFrame } from './frame-protocol.ts';
import { copyText, entryText, filterEntries, formatClock, formatDuration, JOURNAL_KINDS, JournalStore, ROW_HEIGHT, summary, windowRange, type JournalKind } from './journal-model.ts';
import type { Strings } from './strings.ts';
import { node } from './frame-dom.ts';
import { oncePerFrame } from '../core/pace.ts';

export interface JournalView {
  /** `fresh`: a log opened anew, perhaps of another session; the selected line, an id within a session, is let go. */
  reset(entries: readonly JournalEntry[], dropped: number, fresh?: boolean): void;
  put(entry: JournalEntry): void;
}

const KIND_LABEL: Record<JournalKind, 'jrHook' | 'jrState' | 'jrMessage' | 'jrTool' | 'jrNotice'> = { hook: 'jrHook', state: 'jrState', message: 'jrMessage', tool: 'jrTool', notice: 'jrNotice' };

export function mountJournal(parent: HTMLElement, S: Strings, send: (m: FromFrame) => void): JournalView {
  const store = new JournalStore();
  const kinds = new Set<JournalKind>(JOURNAL_KINDS);
  let query = '', paused = false, frozen: readonly JournalEntry[] | null = null, selected: number | null = null, dropped = 0, stick = true, copiedTimer = 0;
  let shown: JournalEntry[] = [];

  const root = node('div', '');
  root.id = 'jr';
  const bar = node('div', 'jr-bar');
  const chips = new Map<JournalKind, HTMLButtonElement>();
  for (const k of JOURNAL_KINDS) {
    const b = node('button', `jr-chip k-${k}`, S[KIND_LABEL[k]]);
    b.type = 'button';
    b.setAttribute('aria-pressed', 'true');
    b.addEventListener('click', () => { if (kinds.has(k)) kinds.delete(k); else kinds.add(k); b.setAttribute('aria-pressed', String(kinds.has(k))); stick = true; schedule(); });
    chips.set(k, b);
    bar.append(b);
  }
  const search = node('input', 'jr-search');
  search.type = 'text';
  search.placeholder = S.jrSearch;
  search.setAttribute('aria-label', S.jrSearch);
  search.autocomplete = 'off';
  search.spellcheck = false;
  search.addEventListener('input', () => { query = search.value; schedule(); });
  const count = node('span', 'jr-count');
  const pauseBtn = node('button', 'jr-btn', S.jrPause);
  pauseBtn.type = 'button';
  pauseBtn.setAttribute('aria-pressed', 'false');
  const copyBtn = node('button', 'jr-btn', S.jrCopy);
  copyBtn.type = 'button';
  bar.append(search, count, pauseBtn, copyBtn);

  const list = node('div', 'jr-list');
  list.tabIndex = 0;
  list.setAttribute('role', 'log');
  list.setAttribute('aria-live', 'off');
  const spacer = node('div', 'jr-spacer');
  list.append(spacer);
  const empty = node('div', 'jr-empty');
  const detail = node('pre', 'jr-detail');
  root.append(bar, list, empty, detail);
  parent.append(root);

  const rows = new Map<number, { el: HTMLElement; sig: string }>();

  function rowSig(e: JournalEntry, index: number): string {
    return `${index}|${e.title}|${e.status ?? ''}|${e.input ?? ''}|${e.durationMs ?? ''}|${e.id === selected ? 1 : 0}`;
  }

  function makeRow(e: JournalEntry): HTMLElement {
    const r = node('div', `jr-row k-${e.kind}`);
    r.setAttribute('role', 'row');
    r.dataset.id = String(e.id);
    r.append(node('span', 'jr-t'), node('span', 'jr-k'), node('span', 'jr-n'), node('span', 'jr-s'), node('span', 'jr-x'), node('span', 'jr-d'));
    return r;
  }

  function fillRow(r: HTMLElement, e: JournalEntry, index: number): void {
    const c = r.children;
    c[0].textContent = formatClock(e.at);
    c[1].textContent = e.kind;
    c[2].textContent = e.title;
    c[3].textContent = e.status ?? '';
    c[3].className = `jr-s st-${(e.status ?? '').replace(/[^a-z_]/g, '')}`;
    c[4].textContent = summary(e);
    c[5].textContent = e.durationMs !== null ? formatDuration(e.durationMs) : '';
    r.style.transform = `translateY(${index * ROW_HEIGHT}px)`;
    r.classList.toggle('sel', e.id === selected);
  }

  function render(): void {
    const base = paused && frozen !== null ? frozen : store.entries;
    shown = filterEntries(base, kinds, query);
    spacer.style.height = `${shown.length * ROW_HEIGHT}px`;
    if (stick && !paused) list.scrollTop = list.scrollHeight;
    const { first, last } = windowRange(list.scrollTop, list.clientHeight || 400, shown.length);
    const live = new Set<number>();
    for (let i = first; i <= last; i++) {
      const e = shown[i];
      live.add(e.id);
      const sig = rowSig(e, i);
      let row = rows.get(e.id);
      if (row === undefined) { row = { el: makeRow(e), sig: '' }; rows.set(e.id, row); list.append(row.el); }
      if (row.sig !== sig) { fillRow(row.el, e, i); row.sig = sig; }
    }
    for (const [id, row] of rows) if (!live.has(id)) { row.el.remove(); rows.delete(id); }

    const total = base.length;
    count.textContent = S.jrCount.replace('{n}', String(shown.length)).replace('{total}', String(total));
    const fresh = paused && frozen !== null ? store.last - (frozen[frozen.length - 1]?.id ?? 0) : 0;
    if (fresh > 0) count.textContent += ` · ${S.n('jrNew', fresh)}`;
    empty.hidden = shown.length > 0;
    empty.textContent = store.length === 0 ? S.jrEmpty : S.jrNoMatch;
    const pick = selected === null ? undefined : (paused && frozen !== null ? frozen : store.entries).find((e) => e.id === selected);
    const note = dropped > 0 ? `\n${S.jrDropped.replace('{n}', String(dropped))}` : '';
    detail.textContent = pick !== undefined ? entryText(pick) : `${S.jrPick}${note}`;
    detail.classList.toggle('dim', pick === undefined);
  }
  const schedule = oncePerFrame(render);

  list.addEventListener('scroll', () => {
    stick = list.scrollHeight - list.clientHeight - list.scrollTop < ROW_HEIGHT * 2;
    schedule();
  });
  list.addEventListener('click', (ev) => {
    const row = ev.target instanceof Element ? ev.target.closest<HTMLElement>('.jr-row') : null;
    if (row === null) return;
    const id = Number(row.dataset.id);
    selected = selected === id ? null : id;
    for (const r of rows.values()) r.sig = '';
    schedule();
  });
  list.addEventListener('keydown', (ev) => {
    if (ev.key !== 'ArrowDown' && ev.key !== 'ArrowUp') return;
    ev.preventDefault();
    if (shown.length === 0) return;
    const at = selected === null ? -1 : shown.findIndex((e) => e.id === selected);
    const next = Math.max(0, Math.min(shown.length - 1, at < 0 ? shown.length - 1 : at + (ev.key === 'ArrowDown' ? 1 : -1)));
    selected = shown[next].id;
    const top = next * ROW_HEIGHT;
    if (top < list.scrollTop) list.scrollTop = top; else if (top + ROW_HEIGHT > list.scrollTop + list.clientHeight) list.scrollTop = top + ROW_HEIGHT - list.clientHeight;
    for (const r of rows.values()) r.sig = '';
    schedule();
  });
  pauseBtn.addEventListener('click', () => {
    paused = !paused;
    frozen = paused ? store.entries.slice() : null;
    pauseBtn.textContent = paused ? S.jrResume : S.jrPause;
    pauseBtn.setAttribute('aria-pressed', String(paused));
    pauseBtn.classList.toggle('on', paused);
    if (!paused) stick = true;
    schedule();
  });
  copyBtn.addEventListener('click', () => {
    const text = copyText(shown);
    if (text === '') return;
    send({ type: 'copy', text });
    copyBtn.textContent = S.jrCopied;
    window.clearTimeout(copiedTimer);
    copiedTimer = window.setTimeout(() => { copyBtn.textContent = S.jrCopy; }, 1400);
  });
  new ResizeObserver(() => schedule()).observe(list);

  return {
    reset(entries, lost, fresh = false) {
      store.reset(entries);
      dropped = lost;
      if (fresh) selected = null;
      if (paused) frozen = store.entries.slice();
      rows.forEach((r) => r.el.remove());
      rows.clear();
      stick = true;
      schedule();
    },
    put(entry) {
      const r = store.put(entry);
      if (r === 'gap') send({ type: 'journal-gap' });
      if (r !== 'same' && r !== 'old') schedule();
    },
  };
}
