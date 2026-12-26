// The isolated frames (panel-frame.html, sandboxed) where the raw log and the review draw untrusted content. Apart from index.ts
// because a frame has a protocol of its own: what is posted before it says it is ready waits, and only its panel's verbs come back.
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import type { ChatLang } from './strings.ts';

export interface Frame { iframe: HTMLIFrameElement; post(m: ToFrame): void; ready(): boolean; onReady(): void }

/** A sandboxed frame for the journal or the review, told the page's language once it is ready. */
export function makeFrame(mode: 'journal' | 'review', title: string, lang: ChatLang): Frame {
  const iframe = document.createElement('iframe');
  iframe.setAttribute('sandbox', 'allow-scripts');
  iframe.setAttribute('referrerpolicy', 'no-referrer');
  iframe.setAttribute('title', title);
  iframe.className = 'cw-frame';
  let ok = false;
  const queue: ToFrame[] = [];
  const post = (m: ToFrame): void => { if (ok) iframe.contentWindow?.postMessage(m, '*'); else queue.push(m); };
  const onReady = (): void => {
    ok = true;
    iframe.contentWindow?.postMessage({ type: 'init', mode, lang } satisfies ToFrame, '*');
    for (const m of queue.splice(0)) iframe.contentWindow?.postMessage(m, '*');
  };
  iframe.src = new URL('panel-frame.html', document.baseURI).href;
  return { iframe, post, ready: () => ok, onReady };
}

/** A panel drawn in a frame: its frame, and what the panel does with the frame's messages. */
interface Framed { frame: { iframe: HTMLIFrameElement; onReady(): void }; fromFrame(m: FromFrame): void }

/** Routes the frames' messages to their panels: the frame's "ready", then the verbs its panel knows. */
export function listenToFrames(journal: Framed, review: Framed): void {
  window.addEventListener('message', (event: MessageEvent<unknown>) => {
    const from = event.source;
    const isJournal = from === journal.frame.iframe.contentWindow, isReview = from === review.frame.iframe.contentWindow;
    if (!isJournal && !isReview) return;
    const m = event.data as FromFrame | null;
    if (m === null || typeof m !== 'object' || typeof m.type !== 'string') return;
    if (m.type === 'panel-frame-ready') { (isJournal ? journal.frame : review.frame).onReady(); return; }
    // Each frame keeps the few verbs its panel knows (journal.ts, review.ts): nothing more for a frame that shows untrusted content.
    if (isJournal) journal.fromFrame(m); else review.fromFrame(m);
  });
}
