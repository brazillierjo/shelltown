// Search in the open conversation's transcript, from the header's button or ⌘F. Apart from index.ts because it has its own field and
// its own requests, kept in order: an answer older than the last query is dropped.
import type { SearchHit } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { getLang } from '../core/i18n.ts';
import { P } from './page-strings.ts';
import { neutralize } from './safe.ts';

/** A search lists this many hits of the open session at most. */
const HITS = 30;

export interface SearchPanelDeps {
  client: Client;
  /** The header's search button: pressed while the panel shows. */
  button: HTMLButtonElement;
  /** The open session, or null. */
  current(): string | null;
  /** The keyboard back to the panel's body, once the search closes. */
  focusBody(): void;
}

export interface SearchPanel {
  panel: HTMLElement;
  isOpen(): boolean;
  toggle(): void;
  open(): void;
  /** `refocus` (the default): the keyboard goes back to the body. */
  close(refocus?: boolean): void;
  /** The field takes the keyboard again (⌘F with the panel open). */
  focus(): void;
}

export function createSearchPanel(d: SearchPanelDeps): SearchPanel {
  const { client, button: btnSearch } = d;
  const searchInput = h('input', { class: 'sin', type: 'text', attrs: { placeholder: P('searchPlaceholder'), 'aria-label': P('searchPlaceholder'), autocomplete: 'off', spellcheck: 'false' } });
  const searchList = h('div', { class: 'sres', role: 'list' });
  const searchPanel = h('div', { class: 'cw-search', role: 'search' }, searchInput, searchList);
  searchPanel.hidden = true;

  // The hits of the open session's transcript: who said it, when, and the excerpt, as inert text. There is no chat to jump into.
  let searchSeq = 0;
  function toggleSearch(): void { if (searchPanel.hidden) openSearch(); else closeSearch(); }
  function openSearch(): void {
    searchPanel.hidden = false;
    btnSearch.classList.add('on');
    btnSearch.setAttribute('aria-pressed', 'true');
    searchInput.value = '';
    clear(searchList);
    searchInput.focus();
  }
  function closeSearch(refocus = true): void {
    if (searchPanel.hidden) return;
    searchSeq++;
    searchPanel.hidden = true;
    btnSearch.classList.remove('on');
    btnSearch.setAttribute('aria-pressed', 'false');
    if (refocus) d.focusBody();
  }
  function markText(parts: { text: string; match: boolean }[]): HTMLElement {
    const e = h('span', { class: 'snip' });
    for (const p of parts) e.append(p.match ? h('mark', { text: neutralize(p.text) }) : document.createTextNode(neutralize(p.text)));
    return e;
  }
  const ROLE: Record<NonNullable<SearchHit['role']>, 'mdYou' | 'mdAgent' | 'searchSystem'> = { human: 'mdYou', assistant: 'mdAgent', system: 'searchSystem' };
  async function runSearch(q: string): Promise<void> {
    const n = ++searchSeq;
    const id = d.current();
    clear(searchList);
    if (id === null || q.trim().length < 2) return;
    try {
      const r = await client.request<{ hits: Pick<SearchHit, 'snippet' | 'at' | 'role'>[]; indexing: boolean }>('search', { query: q.trim(), scope: { sessionId: id }, kinds: ['message'], limit: HITS });
      if (n !== searchSeq) return;
      if (r.hits.length === 0) searchList.append(h('div', { class: 'sh', text: P('noResults') }));
      if (r.indexing) searchList.append(h('div', { class: 'sh', text: P('indexing') }));
      for (const hit of r.hits) {
        // Who said it comes with the hit: no read of each message.
        const who = h('span', { class: 'sw', text: hit.role !== null ? P(ROLE[hit.role]) : '' });
        const when = hit.at !== null ? new Date(hit.at).toLocaleString(getLang(), { dateStyle: 'short', timeStyle: 'short' }) : '';
        searchList.append(h('div', { class: 'sit', role: 'listitem' }, h('span', { class: 'ss' }, who, h('span', { class: 'st', text: when })), markText(hit.snippet)));
      }
    } catch { if (n === searchSeq) searchList.append(h('div', { class: 'sh', text: P('searchFailed') })); }
  }
  let searchTimer = 0;
  searchInput.addEventListener('input', () => { window.clearTimeout(searchTimer); searchTimer = window.setTimeout(() => void runSearch(searchInput.value), 180); });
  searchInput.addEventListener('keydown', (e) => { if (e.key !== 'Escape') e.stopPropagation(); });

  return {
    panel: searchPanel,
    isOpen: () => !searchPanel.hidden,
    toggle: toggleSearch,
    open: openSearch,
    close: closeSearch,
    focus: () => searchInput.focus(),
  };
}
