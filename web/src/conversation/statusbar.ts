// The slim bar under a live terminal: a few short facts. What the CLI's screen says (a shape and a word, never colour alone), the
// mode it runs in (one word, Bypass and Full access in a colour of their own), the model and the context when the session carries
// them (nothing while unknown), and one hint that goes away once used, or in its place why the mode is the cautious one rather than
// the default of Settings, with its way out.
import { aiOf, asksNothing } from '../core/ai.ts';
import type { RepoConfig, Session } from '../../../shared/protocol/protocol.d.ts';
import { h } from '../core/dom.ts';
import { getLang } from '../core/i18n.ts';
import { isWorking } from '../ui/dashboard-model.ts';
import { isPermissive } from '../ui/modes-model.ts';
import { imageVerdict } from './attach.ts';
import { P, type PKey } from './page-strings.ts';
import { hasTerminal } from './placard-model.ts';
import { neutralize } from './safe.ts';

type Screen = NonNullable<Session['terminal']['screen']>;
const SCREEN: Record<Screen, { key: PKey; shape: 'disc' | 'ring' | 'diamond' | 'unknown' }> = {
  busy: { key: 'barWorking', shape: 'disc' },
  idle: { key: 'barReady', shape: 'ring' },
  typing: { key: 'barTyping', shape: 'ring' },
  dialog: { key: 'barDialog', shape: 'diamond' },
  unknown: { key: 'barUnknown', shape: 'unknown' },
};

/**
 * What the bar says of the screen. Claude Code 2.1.292, hosted with Shelltown's status line, printed no "esc to interrupt" while it
 * worked (seen in a real trial), and Codex prints none while it streams: the screen then reads idle while the hooks or the
 * rollout say a turn runs. The bar believes the turn.
 */
export function screenOf(s: Session): Screen {
  const screen = s.terminal.screen ?? 'unknown';
  return (screen === 'idle' || screen === 'unknown') && isWorking(s.state) ? 'busy' : screen;
}

/** The hints, in the order they are offered; each one is gone once the person has done what it says. */
type Hint = 'leave' | 'drop';
const HINT_KEY: Record<Hint, PKey> = { leave: 'termLeaveHint', drop: 'hintDrop' };
/** The hints this session may offer: leaving the terminal, and dropping an image where one can go. */
export const hintsFor = (s: Session): Hint[] => (imageVerdict(s, []) === 'ok' ? ['leave', 'drop'] : ['leave']);
const storeKey = (h0: Hint): string => `shelltown.hint.${h0}`;
// The app's web view keeps no storage between launches (prefs.ts): a used hint stays away for this launch, and for good in a tab.
const usedHints = new Set<Hint>((['leave', 'drop'] as Hint[]).filter((h0) => { try { return localStorage.getItem(storeKey(h0)) === '1'; } catch { return false; } }));

type Mode = NonNullable<Session['permissionMode']> | NonNullable<Session['codexMode']>;
/** Each CLI's mode in one word, in its own terms (issue #73), risky when it asks nothing. Codex's preset when it has one. */
const MODE_WORD: Partial<Record<Mode, PKey>> = {
  manual: 'modeManual', acceptEdits: 'modeAcceptEdits', plan: 'modePlan', auto: 'modeAuto', dontAsk: 'modeDontAsk', bypassPermissions: 'modeBypass',
  'read-only': 'codexReadOnly', workspace: 'codexWorkspace', 'full-access': 'codexFull', custom: 'codexCustom',
};
export function modeFact(s: Session): { text: string; risky: boolean } | null {
  const mode: Mode | null = s.codexMode ?? s.permissionMode;
  const word = mode === null ? undefined : MODE_WORD[mode];
  return word === undefined ? null : { text: P(word), risky: asksNothing(s) };
}

type Held = NonNullable<Session['modeHeld']>;
/** Why the CLI runs in its cautious mode rather than the default of Settings (issue 152), in a few words beside the mode. */
const HELD_WORD: Record<Held, PKey> = {
  repo: 'heldRepo', elsewhere: 'heldElsewhere', discussion: 'heldDiscussion', handover: 'heldHandover', meeting: 'heldMeeting',
};
/**
 * Why the CLI runs in its cautious mode although the default of Settings is a permissive one (`modeHeld`), while it still does: a
 * few words, and for a repository not approved yet the way out, its approval (`approve`: a gesture on the notch). Approved since,
 * it says new conversations take the default. Null when the default applied, or once the person left the cautious mode in the terminal.
 */
export function heldFact(s: Session, repo: RepoConfig['state'] | null): { text: string; approve: boolean } | null {
  // The mode is the CLI's whose field carries it: each CLI's cautious modes are the ones that are not permissive.
  const mode: Mode | null = s.codexMode ?? s.permissionMode;
  if (s.modeHeld === null || mode === null || isPermissive(s.codexMode !== null ? 'codex' : 'claude', mode)) return null;
  if (s.modeHeld === 'repo' && (repo === 'approved' || repo === 'not_applicable')) return { text: P('heldApproved'), approve: false };
  return { text: P(HELD_WORD[s.modeHeld]), approve: s.modeHeld === 'repo' && s.projectId !== null };
}

/** Model and context in a few characters: "Sonnet 4.5 · 42 %". Null when neither is known. Cost goes in the tooltip only. */
export function modelFact(s: Session): { text: string; title: string } | null {
  const model = s.model !== null ? neutralize(s.model.label ?? s.model.id) : null;
  const c = s.context;
  const pct = c === null ? null : c.percent ?? (c.maxTokens !== null && c.maxTokens > 0 ? (c.usedTokens / c.maxTokens) * 100 : null);
  const ctx = pct === null ? null : `${c !== null && !c.exact ? '~' : ''}${Math.round(pct)} %`;
  if (model === null && ctx === null) return null;
  const cost = s.cost !== null ? s.cost.usd.toLocaleString(getLang(), { style: 'currency', currency: 'USD' }) : null;
  const title = [model !== null ? `${P('model')}: ${model}` : null, ctx !== null ? `${P('context')}: ${ctx}` : null, cost !== null ? `${P('cost')}: ${cost}` : null].filter(Boolean).join('\n');
  return { text: [model, ctx].filter(Boolean).join(' · '), title };
}

export interface StatusBar {
  el: HTMLElement;
  /** Takes no room unless the session's terminal shows. */
  update(s: Session): void;
  /** Something the bar reads besides the session changed (a repository's approval): the last session again. */
  refresh(): void;
  /** The person did what a hint says: it does not show again. */
  used(h0: Hint): void;
}

export interface StatusBarDeps {
  /** The person clicked Claude Code's mode, asking for the next one. */
  nextMode(e: MouseEvent): void;
  /** Where a project's repository configuration stands, null when unknown. */
  repo(projectId: string): RepoConfig['state'] | null;
  /** The person asked to approve that repository's configuration: the engine shows it on the notch. */
  approve(projectId: string): void;
}

/** Claude Code's own key for its next permission mode (Shift+Tab): what a click on the mode sends. Codex has none (its modes change
 *  with `/approvals`, a text Shelltown never composes): its mode is not a button. */
export const NEXT_MODE_KEY = '\x1b[Z';
export const modeCycles = (s: Session): boolean => s.codexMode === null && s.permissionMode !== null && aiOf(s) === 'claude';

export function createStatusBar(d: StatusBarDeps = { nextMode: () => undefined, repo: () => null, approve: () => undefined }): StatusBar {
  const state = h('span', { class: 'sb-state' });
  const mode = h('button', { class: 'sb-mode', type: 'button', on: { click: (e: MouseEvent) => { if (last !== null && modeCycles(last)) d.nextMode(e); } } });
  const model = h('span', { class: 'sb-model' });
  const whyText = h('span', { class: 'sb-why-t' });
  const approve = h('button', { class: 'sb-act', type: 'button', text: P('heldApprove'), on: { click: () => { const pid = last?.projectId ?? null; if (pid !== null) d.approve(pid); } } });
  const why = h('span', { class: 'sb-why' }, whyText, approve);
  const hint = h('span', { class: 'sb-hint' });
  const el = h('div', { class: 'cw-bar' }, state, mode, model, why, hint);
  el.hidden = true;
  let last: Session | null = null;
  let shown = '';

  function update(s: Session): void {
    last = s;
    const live = hasTerminal(s);
    const scr = SCREEN[screenOf(s)];
    const md = live ? modeFact(s) : null;
    const m = live ? modelFact(s) : null;
    const held = live ? heldFact(s, s.projectId === null ? null : d.repo(s.projectId)) : null;
    const next = live && held === null ? hintsFor(s).find((x) => !usedHints.has(x)) : undefined;
    // Session updates are frequent: the bar is written only when what it says changes.
    const sig = JSON.stringify([live, scr.key, md, modeCycles(s), m, held, next, getLang()]);
    if (sig === shown) return;
    shown = sig;
    el.hidden = !live;
    if (!live) return;
    state.dataset.shape = scr.shape;
    state.textContent = P(scr.key);
    mode.hidden = md === null;
    mode.textContent = md?.text ?? '';
    const cycles = modeCycles(s);
    mode.disabled = !cycles;
    mode.title = md === null ? '' : P(cycles ? 'modeNext' : 'modeTitle');
    mode.toggleAttribute('data-risky', md?.risky === true);
    model.hidden = m === null;
    model.textContent = m?.text ?? '';
    model.title = m?.title ?? '';
    why.hidden = held === null;
    whyText.textContent = held?.text ?? '';
    why.title = held?.text ?? '';
    approve.hidden = held?.approve !== true;
    hint.hidden = next === undefined;
    hint.textContent = next === undefined ? '' : P(HINT_KEY[next]);
  }

  return {
    el,
    update,
    refresh() { if (last !== null) update(last); },
    used(h0) {
      if (usedHints.has(h0)) return;
      usedHints.add(h0);
      try { localStorage.setItem(storeKey(h0), '1'); } catch { /* no storage: the hint stays away for this launch */ }
      if (last !== null) update(last);
    },
  };
}
