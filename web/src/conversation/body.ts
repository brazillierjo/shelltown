// The panel's body: the live terminal when a process runs here, otherwise the placard and its one action. Apart from index.ts because
// choosing between the two, handing the keyboard over and acting on the placard follow rules of their own.
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { isTextField } from '../core/dom.ts';
import { putImages } from './attach.ts';
import type { Dictation } from './dictation.ts';
import { P } from './page-strings.ts';
import type { Placard } from './placard.ts';
import { continuesWhenFree, hasTerminal, placardFor, type PlacardAction, type PlacardKind } from './placard-model.ts';
import { CODEX_QUIET_RETRY_MS, CODEX_RETRIES, codexBusy, resumeError, resumeSession } from './send.ts';
import type { StatusBar } from './statusbar.ts';
import type { Strip } from './strip.ts';
import type { TerminalView } from './terminal-view.ts';

export interface BodyDeps {
  client: Client;
  termView: TerminalView;
  placard: Placard;
  bar: StatusBar;
  dictation: Dictation;
  strip: Strip;
  /** The window: it takes the keyboard when nothing in the body can. */
  win: HTMLElement;
  /** The open session, or null; the open session's record. */
  current(): string | null;
  session(): Session | undefined;
}

export interface Body {
  /** The keyboard to the body: the terminal when it shows, else the placard's button, else the window itself. */
  focus(): void;
  /** The session changed: the terminal or the placard, the status bar, the microphone. */
  apply(s: Session): void;
  /** Shift+Escape: the keyboard goes back to the window; the next Escape then closes layers one at a time. */
  leaveTerminal(): void;
  /** A placard's gesture. Each one says plainly how it went, in the strip. */
  act(action: PlacardAction, s: Session): Promise<void>;
  /** Images dropped or pasted on the terminal go into its input box (attach.ts); the status bar then stops hinting at it. */
  attachImages(files: File[]): Promise<void>;
  /** Another conversation: what the placard said goes with the old one. */
  forget(): void;
}

export function createBody(d: BodyDeps): Body {
  const { client, termView, placard, bar, dictation, strip, win } = d;
  /** Nothing in the window holds the keyboard for typing: the terminal may take it. */
  const keyboardFree = (): boolean => termView.hasFocus() || !isTextField(document.activeElement);
  function focusBody(): void {
    if (!termView.el.hidden) termView.focus();
    else if (!placard.focus()) win.focus({ preventScroll: true });
  }
  /** What the placard said last for the conversation shown: "open elsewhere" turning free means it continues here by itself. */
  let shownPlacard: { id: string; kind: PlacardKind } | null = null;
  /** The session changed: the terminal when a process runs here, the placard otherwise. A process that appears takes the keyboard by
   *  itself, unless a field has it; the placard's button gets it back when the process ends. */
  function applyBody(s: Session): void {
    const id = s.id;
    if (hasTerminal(s)) {
      if (!placard.el.hidden) placard.hide();
      // A new process (the session resumed) needs a new subscription: the old one ended with the old process.
      const first = termView.el.hidden || termView.session() !== id;
      termView.el.hidden = false;
      if (first) {
        const take = keyboardFree();
        void termView.open(id).then(() => { if (d.current() === id && take && keyboardFree()) termView.focus(); });
      }
    } else {
      const had = termView.hasFocus();
      if (termView.session() !== null) termView.close();
      termView.el.hidden = true;
      placard.show(s);
      if (had) focusBody();
      // Open in another application while the person looks at it here: as soon as that application lets it go, it continues here.
      const m = placardFor(s, client.model.rooms.get(s.roomId)?.kind === 'meeting');
      const before = shownPlacard?.id === id ? shownPlacard.kind : null;
      shownPlacard = { id, kind: m.kind };
      if (continuesWhenFree(before, m)) void act(m.kind === 'takeover' ? 'continue' : 'resume', s);
    }
    bar.update(s);
    dictation.sync();
  }
  async function act(action: PlacardAction, s: Session): Promise<void> {
    if (action === 'takeHere') {
      // The engine ends the other application's Claude Code (only a real one of this person); the conversation then continues here
      // by itself, like any conversation that application lets go while the person looks at it.
      shownPlacard = { id: s.id, kind: 'elsewhere' };
      try {
        await client.request('session.stop', { sessionId: s.id, mode: 'terminate', cancelQueued: false });
        strip.flash(P('takeHereAsked'));
      } catch { strip.flash(P('takeHereRefused'), 'bad'); }
      return;
    }
    // Resume and "Continue in Shelltown" are the same verb: the engine resumes the conversation in its own terminal.
    try { await resumeSession(client, s); } catch (e) {
      strip.flash(resumeError(e, action === 'continue'), 'bad');
      // A Codex thread written to in the last moments (by the Codex app, a terminal, or Shelltown's own Codex that just stopped):
      // the engine takes it once it has been quiet (issue 123). The click is not lost: it is tried again then, while the person
      // still looks at this conversation and it still has no terminal here.
      if (codexBusy(e) && retries < CODEX_RETRIES) {
        retries++;
        window.clearTimeout(retryTimer);
        retryTimer = window.setTimeout(() => {
          const now = client.model.sessions.get(s.id);
          if (d.current() === s.id && now !== undefined && !hasTerminal(now)) void act(action, now);
        }, CODEX_QUIET_RETRY_MS);
      }
    }
  }
  let retries = 0, retryTimer = 0;

  return {
    focus: focusBody,
    apply: applyBody,
    leaveTerminal() { bar.used('leave'); win.focus({ preventScroll: true }); },
    act,
    async attachImages(files) { if (await putImages(client, d.session(), files, termView, (text, tone) => strip.flash(text, tone))) bar.used('drop'); },
    forget() { shownPlacard = null; },
  };
}
