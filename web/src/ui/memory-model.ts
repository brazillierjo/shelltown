// Memories: what the panel and the cabinet say about the protocol state, with no DOM so it can be tested. Memory text is
// untrusted: nothing here builds HTML, and the panel only ever sets `textContent`.
import type { MemoryEntry, MemoryProvider } from '../../../shared/protocol/protocol.d.ts';

export type MemoryTypeFilter = 'all' | 'user' | 'feedback' | 'project' | 'reference' | 'other';
export const MEMORY_TYPES: readonly MemoryTypeFilter[] = ['all', 'user', 'feedback', 'project', 'reference', 'other'];

/** Entries matching the type filter and the search words (every word, anywhere in title, summary, text or origin). */
export function filterEntries(entries: readonly MemoryEntry[], type: MemoryTypeFilter, query: string): MemoryEntry[] {
  const words = query.toLowerCase().split(/\s+/).filter((w) => w !== '');
  return entries.filter((e) => {
    if (type !== 'all' && e.type !== type) return false;
    if (words.length === 0) return true;
    const hay = `${e.title}\n${e.summary}\n${e.text}\n${e.origin.label}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

/** Providers always come Claude first, then Codex, whatever order they arrived in. */
export const orderedProviders = (providers: readonly MemoryProvider[]): MemoryProvider[] =>
  ['claude', 'codex'].flatMap((id) => providers.filter((p) => p.provider === id));

/** A memory's date, short: the time today, the day and month this year, the full date before. */
export function shortWhen(at: number, now: number, lang: string): string {
  const d = new Date(at), n = new Date(now);
  try {
    if (d.toDateString() === n.toDateString()) return d.toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
    return d.toLocaleDateString(lang, d.getFullYear() === n.getFullYear() ? { day: 'numeric', month: 'short' } : { day: 'numeric', month: 'short', year: 'numeric' });
  } catch { return d.toISOString().slice(0, 10); }
}
