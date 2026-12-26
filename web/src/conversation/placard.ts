// The placard: what the window shows when the session has no terminal here. A title (the state in words), one sentence, one
// button; where it runs and the engine's own reason behind "Details". Never the transcript as a chat.
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { h } from '../core/dom.ts';
import { getLang, t } from '../core/i18n.ts';
import { STATE_KEY } from '../ui/legend-model.ts';
import { P, type PKey } from './page-strings.ts';
import { placardFor, type PlacardAction, type PlacardKind } from './placard-model.ts';
import { neutralize } from './safe.ts';
import { startedIn } from './send.ts';

const TITLE: Record<Exclude<PlacardKind, 'takeover' | 'other'>, PKey> = {
  stopped: 'plStopped', elsewhere: 'plElsewhere', archived: 'plArchived', meeting: 'plMeeting',
};
// With no terminal here and no gesture to offer ('other'), the state is the title and the strip says what waits: the engine's own
// words ("already running"…) go behind Details rather than under a title they do not explain.
const LINE: Record<PlacardKind, PKey> = {
  stopped: 'plStoppedLine', takeover: 'plTakeoverLine', elsewhere: 'plElsewhereLine', archived: 'plArchivedLine', meeting: 'plMeetingLine', other: 'plNoTerminal',
};
const BUTTON: Record<PlacardAction, PKey> = { resume: 'plResume', continue: 'continueBtn', takeHere: 'takeHereBtn' };

/** A state label is written to follow a name ("waits for a permission"); as a title, its first letter is a capital. */
const sentenceCase = (text: string): string => text.charAt(0).toLocaleUpperCase(getLang()) + text.slice(1);

export interface PlacardDeps {
  client: Client;
  /** Runs a gesture; the window says how it went. */
  act(action: PlacardAction, s: Session): Promise<void>;
}

export interface Placard {
  el: HTMLElement;
  show(s: Session): void;
  hide(): void;
  /** The card takes the keyboard (its button is the next Tab). False when no placard shows. */
  focus(): boolean;
}

export function createPlacard(d: PlacardDeps): Placard {
  const title = h('h2', { class: 'pl-title' });
  const line = h('p', { class: 'pl-line' });
  const go = h('button', { class: 'btn primary pl-go', type: 'button' });
  const more = h('button', { class: 'cw-link pl-more', type: 'button', text: P('details'), aria: { expanded: 'false' } });
  const details = h('div', { class: 'pl-details' });
  details.hidden = true;
  // The card takes the keyboard, not its button: a stray Enter never resumes or takes over a session; Tab reaches the button.
  title.id = 'cw-pl-title';
  const card = h('div', { class: 'pl-card', tabindex: -1, role: 'group', aria: { labelledby: title.id } }, title, line, h('div', { class: 'pl-acts' }, go, more), details);
  const el = h('section', { class: 'cw-placard', aria: { live: 'polite' } }, card);
  el.hidden = true;
  let current: Session | null = null;
  let shownKey = '';
  /** "Continue here now" closes the conversation in the other application: a first click says so, a second within six seconds does it. */
  let armed = 0;
  function disarm(): void {
    if (armed === 0) return;
    window.clearTimeout(armed);
    armed = 0;
    go.textContent = P('takeHereBtn');
    line.textContent = P('plElsewhereLine');
  }
  function takeHere(): void {
    if (armed === 0) {
      go.textContent = P('takeHereConfirm');
      line.textContent = P('takeHereWarn');
      armed = window.setTimeout(disarm, 6000);
      return;
    }
    disarm();
    void run('takeHere');
  }

  const expand = (open: boolean): void => { details.hidden = !open; more.setAttribute('aria-expanded', String(open)); };
  more.addEventListener('click', () => expand(details.hidden === true));

  /** The sessions whose gesture the engine has not answered yet. */
  const busy = new Set<string>();
  /** One gesture at a time per session: its button stays disabled until the engine has answered. Another conversation's
   *  placard shown meanwhile has its own button, enabled. */
  async function run(action: PlacardAction): Promise<void> {
    const s = current;
    if (s === null || busy.has(s.id)) return;
    busy.add(s.id);
    go.disabled = true;
    try { await d.act(action, s); } finally {
      busy.delete(s.id);
      if (current?.id === s.id) go.disabled = false;
    }
  }

  function show(s: Session): void {
    current = s;
    const m = placardFor(s, d.client.model.rooms.get(s.roomId)?.kind === 'meeting');
    const reason = m.reason !== null ? neutralize(m.reason) : null;
    const key = JSON.stringify([s.id, m, s.state, s.provider.app, getLang()]);
    el.hidden = false;
    el.dataset.kind = m.kind;
    go.disabled = busy.has(s.id);
    if (key === shownKey) return;
    shownKey = key;
    window.clearTimeout(armed);
    armed = 0;
    title.textContent = m.kind === 'takeover' ? startedIn(s) : m.kind === 'other' ? sentenceCase(t(STATE_KEY[s.state] ?? 'state.unknown')) : P(TITLE[m.kind]);
    line.textContent = P(LINE[m.kind]);
    go.hidden = m.action === null;
    if (m.action !== null) {
      const action = m.action;
      go.textContent = m.kind === 'archived' ? t('archive.recall') : P(BUTTON[action]);
      go.onclick = action === 'takeHere' ? takeHere : () => void run(action);
    }
    // Details: where it was started, and the engine's own words when the sentence above does not already say them.
    details.replaceChildren();
    const facts: string[] = [];
    if (s.provider.app !== null && m.kind !== 'takeover') facts.push(startedIn(s));
    if (reason !== null) facts.push(reason);
    if (m.kind === 'takeover' || m.kind === 'elsewhere') facts.push(P('continueHint'));
    for (const f of facts) details.append(h('p', { text: f }));
    more.hidden = details.childElementCount === 0;
    if (more.hidden) expand(false);
  }

  return {
    el,
    show,
    hide() { el.hidden = true; current = null; shownKey = ''; window.clearTimeout(armed); armed = 0; expand(false); },
    focus() { if (el.hidden) return false; card.focus({ preventScroll: true }); return true; },
  };
}
