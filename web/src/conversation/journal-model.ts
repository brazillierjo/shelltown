// Raw journal of a session: the model, no DOM. The lines come from the engine (already neutralised, secrets masked);
// here we store them, filter them, search them and compute the window to show. Tested in journal.test.ts.
import type { JournalEntry } from '../../../shared/protocol/protocol.d.ts';

export type JournalKind = JournalEntry['kind'];
export const JOURNAL_KINDS: readonly JournalKind[] = ['hook', 'state', 'message', 'tool', 'notice'];
/** Lines kept by the view: the engine keeps 500, the view retains no more than that. */
export const KEEP = 600;
export const ROW_HEIGHT = 24;

export type Put = 'added' | 'updated' | 'same' | 'gap' | 'old';

/** The session's lines, by ascending number. A number seen again replaces its line. */
export class JournalStore {
  private list: JournalEntry[] = [];

  get entries(): readonly JournalEntry[] { return this.list; }
  get length(): number { return this.list.length; }
  get last(): number { return this.list.length === 0 ? 0 : this.list[this.list.length - 1].id; }

  reset(entries: readonly JournalEntry[]): void {
    this.list = entries.length > KEEP ? entries.slice(-KEEP) : entries.slice();
  }

  /** `gap`: a number is missing between the last line received and this one, the stream lost something (re-read everything). */
  put(e: JournalEntry): Put {
    const n = this.list.length;
    if (n === 0 || e.id > this.list[n - 1].id) {
      const gap = n > 0 && e.id !== this.list[n - 1].id + 1;
      this.list.push(e);
      if (this.list.length > KEEP) this.list.shift();
      return gap ? 'gap' : 'added';
    }
    const first = this.list[0].id;
    if (e.id < first) return 'old';
    const at = e.id - first;
    const have = this.list[at];
    if (have === undefined || have.id !== e.id) return 'old';
    if (same(have, e)) return 'same';
    this.list[at] = e;
    return 'updated';
  }
}

function same(a: JournalEntry, b: JournalEntry): boolean {
  return a.title === b.title && a.status === b.status && a.input === b.input && a.output === b.output && a.durationMs === b.durationMs;
}

/** Lines to show: the checked types, then the search (case-insensitive) across all text fields. */
export function filterEntries(entries: readonly JournalEntry[], kinds: ReadonlySet<JournalKind>, query: string): JournalEntry[] {
  const q = query.trim().toLowerCase();
  const out: JournalEntry[] = [];
  for (const e of entries) {
    if (!kinds.has(e.kind)) continue;
    if (q !== '' && !haystack(e).includes(q)) continue;
    out.push(e);
  }
  return out;
}

function haystack(e: JournalEntry): string {
  return `${e.kind} ${e.title} ${e.status ?? ''} ${e.input ?? ''} ${e.output ?? ''}`.toLowerCase();
}

export function formatClock(at: number): string {
  const d = new Date(at);
  const p = (n: number, w = 2): string => String(n).padStart(w, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`;
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  return ms < 60_000 ? `${(ms / 1000).toFixed(ms < 10_000 ? 2 : 1)} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`;
}

/** One-line summary: what is seen in the list. */
export function summary(e: JournalEntry): string {
  const text = e.kind === 'tool' ? e.input ?? '' : e.kind === 'state' ? e.input ?? '' : e.kind === 'hook' ? [e.status, e.input].filter(Boolean).join(' · ') : e.input ?? '';
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > 240 ? `${line.slice(0, 239)}…` : line;
}

/** Full text of a line, for the detail and for copying. */
export function entryText(e: JournalEntry): string {
  const head = [formatClock(e.at), e.kind, e.title, e.status, e.durationMs !== null ? formatDuration(e.durationMs) : null].filter((x): x is string => x !== null && x !== '').join('  ');
  const parts = [head];
  if (e.input !== null && e.input !== '') parts.push(`> ${e.input.replace(/\n/g, '\n  ')}`);
  if (e.output !== null && e.output !== '') parts.push(`< ${e.output.replace(/\n/g, '\n  ')}`);
  return parts.join('\n');
}

export function copyText(entries: readonly JournalEntry[]): string {
  return entries.map(entryText).join('\n\n');
}

/** Lines to mount for a given scroll position: `[first, last]`, widened by `overscan` lines. */
export function windowRange(scrollTop: number, viewport: number, count: number, overscan = 8, row = ROW_HEIGHT): { first: number; last: number } {
  if (count === 0) return { first: 0, last: -1 };
  const first = Math.max(0, Math.floor(scrollTop / row) - overscan);
  const last = Math.min(count - 1, Math.ceil((scrollTop + viewport) / row) + overscan);
  return { first, last };
}
