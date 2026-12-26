// The isolated frame. Opaque origin (sandbox allow-scripts), CSP with no network, Trusted Types: no string is ever interpreted.
// It is the only place where untrusted content is drawn: the raw log, and the changes, deliverables and pull requests of a
// session. It receives data by postMessage, renders DOM by reconciliation, and has no access to the bridge or to the terminal.
// Its only outputs are the `FromFrame` messages.
import { isLang } from '../core/catalog.ts';
import { frameSendsEscape } from './escape-model.ts';
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import type { JournalView } from './journal-view.ts';
import type { ReviewView } from './review-view.ts';
import { strings, type ChatLang, type Strings } from './strings.ts';

const send = (m: FromFrame): void => window.parent.postMessage(m, '*');

let lang: ChatLang = 'en';
let S: Strings = strings(lang);
let journalView: JournalView | null = null;
let reviewView: ReviewView | null = null;
let mode: 'journal' | 'review' | null = null;

// The review steps up one level at a time and tells the page itself only at the top (review-view.ts): sent from here too, the first
// Escape would close the whole panel.
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && frameSendsEscape(mode)) { e.preventDefault(); send({ type: 'escape' }); } });
// No drag-and-drop or navigation possible from the content; the context menu only where there is text to copy.
document.addEventListener('dragstart', (e) => e.preventDefault());
// A file dragged over the frame is never taken and never opened (only the terminal, in the main page, takes images).
document.addEventListener('dragover', (e) => { e.preventDefault(); if (e.dataTransfer !== null) e.dataTransfer.dropEffect = 'none'; });
document.addEventListener('drop', (e) => e.preventDefault());
document.addEventListener('contextmenu', (e) => { if (!(e.target instanceof Element) || e.target.closest('.md') === null) e.preventDefault(); });

// Each frame shows one panel (its mode): only that panel's code is loaded, when `init` says which. The messages wait for it,
// in order, so a reset sent right after `init` is never lost.
let queue: Promise<void> = Promise.resolve();

async function handle(m: ToFrame): Promise<void> {
  switch (m.type) {
    case 'init':
      lang = isLang(m.lang) ? m.lang : 'en'; S = strings(lang);
      mode = m.mode === 'journal' || m.mode === 'review' ? m.mode : null;
      document.documentElement.lang = lang;
      document.body.classList.toggle('journal', m.mode === 'journal');
      document.body.classList.toggle('review', m.mode === 'review');
      try {
        if (m.mode === 'journal') journalView ??= (await import('./journal-view.ts')).mountJournal(document.body, S, send);
        if (m.mode === 'review') reviewView ??= (await import('./review-view.ts')).mountReview(document.body, S, send);
      } catch {
        // The panel's code did not load: say so in its place rather than stay empty.
        const note = document.createElement('p');
        note.className = 'rv-empty bad';
        note.textContent = S.frameFailed;
        document.body.replaceChildren(note);
      }
      break;
    case 'journal-reset': journalView?.reset(m.entries, m.dropped, m.fresh === true); break;
    case 'journal-entry': journalView?.put(m.entry); break;
    case 'review-reset': reviewView?.reset(m); break;
    case 'review-sent': reviewView?.sent(m); break;
    case 'review-tab': reviewView?.tab(m); break;
    case 'dv-reset': reviewView?.deliverables(m); break;
    case 'dv-sent': reviewView?.deliverableSent(m); break;
    case 'dv-opened': reviewView?.deliverableOpened(m); break;
    case 'dv-image': reviewView?.deliverableImage(m); break;
    case 'pr-reset': reviewView?.pullRequests(m); break;
    case 'pr-state': reviewView?.pullRequestState(m); break;
    case 'pr-opened': reviewView?.pullRequestOpened(m); break;
    case 'pr-allowed': reviewView?.pullRequestAllowed(m); break;
    case 'pr-sent': reviewView?.pullRequestSent(m); break;
    default: break;
  }
}

window.addEventListener('message', (event: MessageEvent<unknown>) => {
  if (event.source !== window.parent) return;
  const m = event.data as ToFrame | null;
  if (m === null || typeof m !== 'object' || typeof (m as { type?: unknown }).type !== 'string') return;
  queue = queue.then(() => handle(m)).catch(() => undefined);
});

if (__SHELLTOWN_TEST__) {
  void import('../test/frame-probe.ts').then(({ installFrameProbe }) => installFrameProbe());
}

send({ type: 'panel-frame-ready' });
