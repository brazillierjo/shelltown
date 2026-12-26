// Pull requests of a session, isolated-frame side (issue #38): the addresses the session printed, each with "Open in browser", and
// the state read with `gh` (state, review decision, checks, reviews and comments) once the person allowed it for the project.
// Everything that comes from GitHub is hostile text: it goes in through `textContent`, as plain text. No HTML, no link, no
// Markdown is interpreted, so an address in a comment is only words. The frame decides nothing: it shows what the page gives it and
// tells the page which pull request, which comment and which words to send.
import type { PullRequestCheck, PullRequestComment, PullRequestInfo, PullRequestLink } from '../../../shared/protocol/protocol.d.ts';
import { button, composeBox, node, when } from './frame-dom.ts';
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import { blankView, checkCounts, prKey, type PrView } from './pr-model.ts';
import { neutralize } from './safe.ts';
import type { SKey, Strings } from './strings.ts';

export interface PullRequestsView {
  render(): HTMLElement;
  reset(m: Extract<ToFrame, { type: 'pr-reset' }>): void;
  state(m: Extract<ToFrame, { type: 'pr-state' }>): void;
  opened(m: Extract<ToFrame, { type: 'pr-opened' }>): void;
  allowed(m: Extract<ToFrame, { type: 'pr-allowed' }>): void;
  sent(m: Extract<ToFrame, { type: 'pr-sent' }>): void;
  count(): number;
}

/** Each check class: its word, and the class of the pill that colours it (the checks of the changes use the same pills). */
const CHECK: Record<PullRequestCheck['status'], { word: SKey; pill: string }> = {
  passed: { word: 'prCheckPassed', pill: 'o-passed' }, failed: { word: 'prCheckFailed', pill: 'o-failed' },
  pending: { word: 'prCheckPending', pill: 'o-no_result' }, skipped: { word: 'prCheckSkipped', pill: 'o-no_result' },
};
const STATE = { open: 'prStateOpen', draft: 'prStateDraft', merged: 'prStateMerged', closed: 'prStateClosed' } as const;
const REVIEW = { approved: 'prRevApproved', changes_requested: 'prRevChanges', commented: 'prRevCommented', dismissed: 'prRevDismissed', pending: 'prRevPending' } as const;
const DECISION = { approved: 'prApproved', changes_requested: 'prChangesRequested', review_required: 'prReviewRequired' } as const;
const MERGEABLE = { mergeable: 'prMergeable', conflicting: 'prConflicting', unknown: 'prMergeUnknown' } as const;

export function mountPullRequests(S: Strings, send: (m: FromFrame) => void, redraw: () => void): PullRequestsView {
  let links: PullRequestLink[] = [];
  let loading = true;
  let error: string | null = null;
  const views = new Map<string, PrView>();
  const expanded = new Set<string>();
  let autoOpened = false;
  let note: { ok: boolean; text: string } | null = null;
  let asking: { key: string; id: string } | null = null;
  let draft = '', sending = false, askNote: { ok: boolean; text: string } | null = null;
  let allowNote: string | null = null;
  let sendAllowed = { allowed: false, reason: null as string | null };
  let canRevoke = false;

  const pulls = (): PullRequestLink[] => links.filter((l) => l.kind === 'pull' && l.number !== null);

  function requestStatus(l: PullRequestLink): void {
    if (l.number === null) return;
    // Optimistic: what is known stays on screen while the page asks again.
    views.set(prKey(l), { ...(views.get(prKey(l)) ?? blankView()), loading: true, pending: true, stalled: false });
    send({ type: 'pr-status', owner: l.owner, repo: l.repo, number: l.number });
  }

  function toggle(l: PullRequestLink): void {
    const key = prKey(l);
    if (expanded.has(key)) expanded.delete(key);
    else { expanded.add(key); if (!views.has(key)) requestStatus(l); }
    redraw();
  }

  function chip(text: string, cls: string): HTMLElement { return node('span', `pr-chip ${cls}`, text); }

  function head(l: PullRequestLink): HTMLElement {
    const row = node('div', 'pr-head');
    const title = node('span', 'pr-title');
    if (l.kind === 'pull') title.append(node('span', 'pr-kind', `${S.prPull} #${l.number}`));
    else title.append(node('span', 'pr-kind', S.prNew));
    title.append(node('span', 'pr-repo', `${neutralize(l.owner)}/${neutralize(l.repo)}`));
    if (l.kind === 'new' && l.branch !== null) title.append(node('span', 'pr-branch', neutralize(l.branch)));
    row.append(title);
    const actions = node('span', 'pr-actions');
    actions.append(button('rv-send pr-open', S.prOpen, () => {
      note = null;
      send({ type: 'pr-open', owner: l.owner, repo: l.repo, ...(l.kind === 'pull' ? { number: l.number ?? undefined } : { branch: l.branch ?? undefined }) });
    }));
    if (l.kind === 'pull') {
      const open = expanded.has(prKey(l));
      const b = button('rv-cancel pr-toggle', open ? S.prHideStatus : S.prShowStatus, () => toggle(l));
      b.setAttribute('aria-expanded', String(open));
      actions.append(b);
    }
    row.append(actions);
    return row;
  }

  function summary(info: PullRequestInfo): HTMLElement {
    const bar = node('div', 'pr-summary');
    const shown = info.isDraft && info.state === 'open' ? 'draft' : info.state;
    bar.append(chip(S[STATE[shown]], `s-${shown}`));
    if (info.reviewDecision !== null) bar.append(chip(S[DECISION[info.reviewDecision]], `d-${info.reviewDecision}`));
    if (info.mergeable !== null && info.state === 'open') bar.append(chip(S[MERGEABLE[info.mergeable]], `m-${info.mergeable}`));
    const t = node('div', 'pr-ptitle', neutralize(info.title));
    const wrap = node('div', 'pr-top');
    wrap.append(t, bar);
    return wrap;
  }

  function checkRow(c: PullRequestCheck): HTMLElement {
    const row = node('div', `pr-check c-${c.status}`);
    row.append(node('span', `rv-out ${CHECK[c.status].pill}`, S[CHECK[c.status].word]), node('span', 'rv-cmd', neutralize(c.name)));
    return row;
  }

  function checks(info: PullRequestInfo): HTMLElement {
    const wrap = node('div', 'pr-section');
    const t = checkCounts(info);
    wrap.append(node('div', 'pr-h', `${S.prChecks}${info.checks.length > 0 ? ` · ${S.n('rvCheckPassed', t.passed)} · ${S.n('rvCheckFailed', t.failed)}` : ''}`));
    if (info.checks.length === 0) wrap.append(node('div', 'rv-note', S.prNoChecks));
    for (const c of info.checks) wrap.append(checkRow(c));
    if (info.checksOmitted > 0) wrap.append(node('div', 'rv-note', S.n('prChecksOmitted', info.checksOmitted)));
    return wrap;
  }

  function askBox(key: string, c: PullRequestComment, l: PullRequestLink): HTMLElement {
    function submit(): void {
      if (sending || l.number === null) return;
      sending = true; askNote = null;
      send({ type: 'pr-ask', owner: l.owner, repo: l.repo, number: l.number, id: c.id, words: draft });
      redraw();
    }
    const box = composeBox({
      placeholder: S.prAskPlaceholder, send: S.prAskSend, sending: S.rvSending, value: draft, rows: 2, isSending: sending, allowed: sendAllowed.allowed,
      onInput: (v) => { draft = v; }, onSend: submit,
      cancel: { label: S.rvCancel, run: () => { asking = null; draft = ''; askNote = null; redraw(); } },
    });
    if (askNote !== null && asking?.key === key) box.append(node('div', `rv-note${askNote.ok ? '' : ' bad'}`, askNote.text));
    return box;
  }

  function commentRow(key: string, l: PullRequestLink, c: PullRequestComment): HTMLElement {
    const row = node('div', `pr-comment k-${c.kind}`);
    const who = node('div', 'pr-who');
    who.append(node('span', 'pr-author', c.author === '' ? '—' : neutralize(c.author)), node('span', 'pr-ckind', c.kind === 'review' ? S.prReview : S.prComment));
    if (c.reviewState !== null) who.append(chip(S[REVIEW[c.reviewState]], `r-${c.reviewState}`));
    if (c.at !== null) who.append(node('span', 'pr-when', when(c.at)));
    row.append(who);
    row.append(node('div', 'pr-body', c.body === '' ? S.prNoText : neutralize(c.body)));
    if (c.truncated) row.append(node('div', 'rv-note', S.prCut));
    if (asking !== null && asking.key === key && asking.id === c.id) row.append(askBox(key, c, l));
    else {
      const ask = button('rv-cancel pr-askbtn', S.prAsk, () => { asking = { key, id: c.id }; draft = ''; sending = false; askNote = null; redraw(); });
      ask.disabled = !sendAllowed.allowed;
      row.append(ask);
    }
    return row;
  }

  function comments(key: string, l: PullRequestLink, info: PullRequestInfo): HTMLElement {
    const wrap = node('div', 'pr-section');
    wrap.append(node('div', 'pr-h', S.prComments));
    if (info.comments.length === 0) wrap.append(node('div', 'rv-note', S.prNoComments));
    for (const c of info.comments) wrap.append(commentRow(key, l, c));
    if (info.commentsOmitted > 0) wrap.append(node('div', 'rv-note', S.n('prCommentsOmitted', info.commentsOmitted)));
    if (!sendAllowed.allowed && sendAllowed.reason !== null) wrap.append(node('div', 'rv-note bad', sendAllowed.reason));
    wrap.append(node('div', 'rv-note', S.prInlineCaveat));
    return wrap;
  }

  function body(l: PullRequestLink, v: PrView | undefined): HTMLElement {
    const key = prKey(l);
    const wrap = node('div', 'pr-body-wrap');
    if (v === undefined || (v.loading && v.info === null && v.access === null)) { wrap.append(node('div', 'rv-note', S.prReading)); return wrap; }
    if (v.access === 'unavailable') { wrap.append(node('div', 'rv-note', S.prUnavailable)); return wrap; }
    if (v.access === 'not_granted') {
      wrap.append(node('div', 'rv-note', S.prAllowNote));
      wrap.append(button('rv-send pr-allow', S.prAllow, () => { allowNote = null; send({ type: 'pr-allow' }); }));
      if (allowNote !== null) wrap.append(node('div', 'rv-note', allowNote));
      return wrap;
    }
    if (v.stalled) {
      wrap.append(node('div', 'rv-note bad', S.prStalled), button('rv-send pr-retry', S.prRetry, () => requestStatus(l)));
    }
    if (v.error !== null) wrap.append(node('div', 'rv-note bad', neutralize(v.error)));
    if (v.info !== null) {
      wrap.append(summary(v.info), checks(v.info), comments(key, l, v.info));
    } else if ((v.pending || v.loading) && !v.stalled) wrap.append(node('div', 'rv-note', S.prReading));
    const foot = node('div', 'pr-foot');
    if (v.fetchedAt !== null) foot.append(node('span', 'rv-note', `${S.prReadAt} ${when(v.fetchedAt)}`));
    foot.append(button('rv-cancel pr-refresh', S.prRefresh, () => requestStatus(l)));
    if (canRevoke) foot.append(button('rv-cancel pr-revoke', S.prRevoke, () => send({ type: 'pr-revoke' })));
    wrap.append(foot, node('div', 'rv-note', S.prSourceNote));
    return wrap;
  }

  function render(): HTMLElement {
    const wrap = node('div', 'rv-list pr-list');
    if (loading) { wrap.append(node('div', 'rv-empty', S.prLoading)); return wrap; }
    if (error !== null) { wrap.append(node('div', 'rv-empty bad', error)); return wrap; }
    if (links.length === 0) { wrap.append(node('div', 'rv-empty', S.prNone), node('div', 'rv-note', S.prCaveat)); return wrap; }
    if (note !== null) wrap.append(node('div', `rv-note${note.ok ? '' : ' bad'}`, note.text));
    for (const l of links) {
      const card = node('div', 'pr-card');
      card.append(head(l));
      if (l.kind === 'pull' && expanded.has(prKey(l))) card.append(body(l, views.get(prKey(l))));
      wrap.append(card);
    }
    wrap.append(node('div', 'rv-note', S.prCaveat));
    return wrap;
  }

  return {
    render,
    reset(m) {
      links = m.links; loading = m.loading; error = m.error; sendAllowed = m.send; canRevoke = m.canRevoke;
      const keep = new Set(pulls().map(prKey));
      for (const k of [...expanded]) if (!keep.has(k)) expanded.delete(k);
      for (const k of [...views.keys()]) if (!keep.has(k)) views.delete(k);
      // The most recent pull request opens by itself, once: that is the one the person came for.
      const first = pulls()[0];
      if (first !== undefined && !autoOpened && !loading) { autoOpened = true; expanded.add(prKey(first)); if (!views.has(prKey(first))) requestStatus(first); }
      if (links.length === 0) autoOpened = false;
      redraw();
    },
    state(m) { views.set(m.key, m.view); redraw(); },
    opened(m) { note = { ok: m.ok, text: m.note ?? (m.ok ? S.prOpened : S.prOpenFailed) }; redraw(); },
    allowed(m) { allowNote = m.note; redraw(); },
    sent(m) {
      sending = false;
      if (m.ok) { askNote = { ok: true, text: S.prAskSent }; draft = ''; const was = asking; asking = null; note = { ok: true, text: S.prAskSent }; void was; }
      else askNote = { ok: false, text: m.note ?? S.prAskFailed };
      redraw();
    },
    count: () => links.length,
  };
}
