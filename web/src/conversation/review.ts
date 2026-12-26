// Review of a session, page side: the header button ("Changes (n)"), the panel over the conversation, the engine request.
// The content (files, lines, checks) lives in the isolated panel frame; the page relays, and it alone builds the message
// sent to the agent, from its own copy of the data (the frame only says which lines and which comment).
import type { ChangedFile, CheckRun, Deliverable, Project, PullRequestInfo, PullRequestLink, Session } from '../../../shared/protocol/protocol.d.ts';
import type { ConversationContext } from '../core/appcontext.ts';
import { h } from '../core/dom.ts';
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import { P } from './page-strings.ts';
import { errorReason, prepareAsk } from './deliverables-model.ts';
import { prepareFix } from './review-model.ts';
import { blankView, findLink, preparePrAsk, prKey, revokedView, type PrView } from './pr-model.ts';
import { readChunked, type Chunk } from './read-chunks.ts';
import { needsChoice, replyKind, sendMessage } from './send.ts';
import { neutralize } from './safe.ts';

interface ReviewFrame { iframe: HTMLIFrameElement; post(m: ToFrame): void; onReady(): void }

export interface ReviewDeps {
  client: ConversationContext['client'];
  makeFrame(mode: 'review', title: string): ReviewFrame;
  session(): Session | undefined;
  /** The project of the open session (its `ghRead` says whether `gh` is allowed). */
  project(): Project | undefined;
  notice(text: string): void;
  /** The panel opens, closes or changes tab, or a count is known: the page updates its two buttons. */
  changed(state: ReviewState): void;
}

type ReviewTab = 'files' | 'checks' | 'pulls' | 'deliverables';
interface ReviewState { open: boolean; tab: ReviewTab; files: number | null; deliverables: number | null }

export interface Review {
  panel: HTMLElement;
  frame: ReviewFrame;
  isOpen(): boolean;
  /** Opens the panel on a tab; the same button again closes it, the other button switches tab. */
  toggle(sessionId: string | null, tab?: ReviewTab): void;
  /** Opens the deliverables of a session on one of them (from the project list). */
  showDeliverable(sessionId: string, deliverableId: string): void;
  close(): void;
  /** Reads the changes of a session without opening the panel (the number on the button). */
  prefetch(sessionId: string | null): void;
  /** A message of the session changed: the overview refreshes if it is shown, and the number if not. */
  touched(sessionId: string): void;
  fromFrame(m: FromFrame): void;
}

interface Loaded { files: ChangedFile[]; checks: CheckRun[]; filesOmitted: number; checksOmitted: number; partial: boolean; pullRequests: PullRequestLink[] }
interface StatusResult {
  access: 'granted' | 'not_granted' | 'unavailable'; pending: boolean; fetchedAt: number | null; nextRefreshAt: number | null;
  error: { text?: string } | null; pullRequest: PullRequestInfo | null;
}

/** A pull request being read is asked about again with these waits (the last one repeats), until the engine says it is done or
 *  its `nextRefreshAt` has passed (a read lasts 20 seconds at most, so a read still pending after that is stuck). */
const PR_POLL_MS = [1000, 1000, 2000, 3000, 5000];
const PR_POLL_MAX = 30;
/** The token of each pull request read, for the whole module: it never starts again at 1 (after `resetData`, say), so an older
 *  read of a pull request can never pass for a newer one. */
let prSeq = 0;
interface LoadedDeliverables { items: Deliverable[]; omitted: number; partial: boolean; headRev: number }

/** The overview follows the session, but a long session is not read again at every tool call. */
const REFRESH_MS = 3000;

export function createReview(deps: ReviewDeps): Review {
  const frame = deps.makeFrame('review', P('review'));
  const panel = h('div', { class: 'cw-review', role: 'region', aria: { label: P('review') } }, frame.iframe);
  panel.hidden = true;
  let session: string | null = null; // open panel
  let watched: string | null = null; // session whose number is on the button
  let data: Loaded | null = null;
  let error: string | null = null;
  let token = 0, timer = 0;
  let tab: ReviewTab = 'files';
  let deliv: LoadedDeliverables | null = null;
  let delivError: string | null = null;
  let delivToken = 0;
  /** What the frame last received for the deliverables; null while it shows a loading state or stale data. */
  let postedDeliv: string | null = null;
  /** What the engine said of each pull request the person opened (by `prKey`), and the read in progress. */
  const pr = new Map<string, { view: PrView; token: number }>();
  const prViews = (): Map<string, PrView> => new Map([...pr].map(([k, e]) => [k, e.view]));

  const sendState = (): { allowed: boolean; reason: string | null } => {
    const s = deps.session();
    if (s === undefined) return { allowed: false, reason: P('reviewCannot') };
    const cap = s.capabilities.canReply;
    // A request to the agent is the person's message to a session Shelltown drives. A session started in Claude Desktop or a
    // terminal is continued from the composer first: "Continue in Shelltown" is a choice, not a side effect of this button.
    const kind = replyKind(s);
    if (needsChoice(kind)) return { allowed: false, reason: kind === 'takeover' ? P('needContinue') : neutralize(s.capabilities.canResume.reason?.text ?? P('elsewhereHint')) };
    return cap.allowed ? { allowed: true, reason: null } : { allowed: false, reason: neutralize(cap.reason?.text ?? P('reviewCannot')) };
  };

  function post(loading: boolean): void {
    frame.post({
      type: 'review-reset', files: data?.files ?? [], checks: data?.checks ?? [], filesOmitted: data?.filesOmitted ?? 0, checksOmitted: data?.checksOmitted ?? 0, partial: data?.partial ?? false,
      loading, error, send: sendState(),
    });
  }

  const files = (): number | null => (data === null ? null : data.files.length + data.filesOmitted);
  const delivs = (): number | null => (deliv === null ? null : deliv.items.length + deliv.omitted);
  const announce = (): void => deps.changed({ open: session !== null, tab, files: files(), deliverables: delivs() });

  /** Forgets what is known of the session's changes and deliverables (another session is watched). */
  function resetData(): void {
    data = null; error = null; deliv = null; delivError = null; postedDeliv = null;
    pr.clear();
  }

  /** Everything the frame shows besides the items' own content: a read that changes none of it needs no new post. */
  // The head revision alone is not enough: demo sessions keep it fixed while they write. Ids, version counts and times are cheap.
  const delivSig = (): string => `${deliv?.headRev}|${deliv?.omitted}|${deliv?.partial}|${delivError}|${JSON.stringify(sendState())}|${(deliv?.items ?? []).map((d) => `${d.id}:${d.versions.length}:${d.versionsOmitted}:${d.lastAt}:${d.openable ? 1 : 0}`).join(',')}`;

  /** `select`: the deliverable the frame must open on. */
  function postDeliverables(loading: boolean, select: string | null = null): void {
    frame.post({
      type: 'dv-reset', items: deliv?.items ?? [], omitted: deliv?.omitted ?? 0, partial: deliv?.partial ?? false,
      loading, error: delivError, select, send: sendState(),
    });
    postedDeliv = loading ? null : delivSig();
  }

  async function loadDeliverables(id: string): Promise<void> {
    const mine = ++delivToken;
    try {
      const r = await deps.client.request<{ deliverables: Deliverable[]; omitted: number; partial: boolean; headRev: number }>('session.deliverables', { sessionId: id });
      if (mine !== delivToken || (id !== session && id !== watched)) return;
      deliv = { items: r.deliverables, omitted: r.omitted, partial: r.partial === true, headRev: r.headRev };
      delivError = null;
      announce();
    } catch {
      if (mine !== delivToken) return;
      delivError = P('deliverablesFailed');
    }
    if (session === id && postedDeliv !== delivSig()) postDeliverables(false);
  }

  async function load(id: string): Promise<void> {
    void loadDeliverables(id);
    const mine = ++token;
    try {
      const r = await deps.client.request<Loaded>('session.changes', { sessionId: id });
      if (mine !== token || (id !== session && id !== watched)) return;
      data = { files: r.files, checks: r.checks, filesOmitted: r.filesOmitted, checksOmitted: r.checksOmitted, partial: r.partial === true, pullRequests: r.pullRequests ?? [] };
      error = null;
      announce();
    } catch {
      if (mine !== token) return;
      error = P('reviewFailed');
      if (session !== null) deps.notice(P('reviewFailed'));
    }
    if (session === id) { post(false); postPr(false); }
  }

  // ---- Pull requests (issue #38): the addresses come with `session.changes`; the state is read by the engine with `gh`, only
  // when the person allowed it for the project, and only for an address the session printed.
  const ghAllowed = (): boolean => deps.project()?.ghRead === true;

  function postPr(loading: boolean): void {
    frame.post({ type: 'pr-reset', links: data?.pullRequests ?? [], loading, error, canRevoke: ghAllowed(), send: sendState() });
    // The frame forgot its answers with the reset: it gets the ones the page holds.
    for (const [key, e] of pr) frame.post({ type: 'pr-state', key, view: e.view });
  }

  /** The answer is kept even while the panel is closed (it is posted again when it reopens); only the open panel gets it now. */
  const setView = (key: string, tok: number, view: PrView): void => {
    pr.set(key, { view, token: tok });
    if (session !== null) frame.post({ type: 'pr-state', key, view });
  };

  /** Asks the engine, and again with growing waits while it says a read is running. Another call for the same pull request
   *  cancels this one. Never an endless wait: past `nextRefreshAt`, or after `PR_POLL_MAX` questions, the panel says so and offers Retry. */
  async function loadStatus(l: PullRequestLink): Promise<void> {
    // The watched session, not the open panel: a permission given on the notch while the panel is closed reads too, and the
    // answer is kept and posted when it reopens.
    const id = watched;
    if (id === null || l.number === null) return;
    const key = prKey(l);
    const tok = ++prSeq;
    const last = (): PrView => pr.get(key)?.view ?? blankView();
    // Closing the panel does not stop the read (the answer would be lost and the reopened panel would read for ever); another
    // session watched does (its reset forgot this pull request), and so does another read of the same one.
    const mine = (): boolean => watched === id && pr.get(key)?.token === tok;
    pr.set(key, { view: last(), token: tok });
    let wait = 0;
    for (let i = 0; i < PR_POLL_MAX; i++) {
      let r: StatusResult;
      try {
        r = await deps.client.request<StatusResult>('pullRequest.status', { sessionId: id, owner: l.owner, repo: l.repo, number: l.number });
      } catch (e) {
        if (mine()) setView(key, tok, { ...last(), loading: false, pending: false, stalled: false, access: 'granted', error: errorReason(e) ?? P('prStatusFailed') });
        return;
      }
      if (!mine()) return;
      const stuck = r.pending && r.nextRefreshAt !== null && Date.now() > r.nextRefreshAt;
      setView(key, tok, {
        loading: false, access: r.access, pending: r.pending && !stuck, stalled: stuck, fetchedAt: r.fetchedAt,
        error: r.error?.text === undefined ? null : neutralize(r.error.text), info: r.pullRequest,
      });
      if (!r.pending || stuck) return;
      await new Promise((resolve) => window.setTimeout(resolve, PR_POLL_MS[Math.min(wait++, PR_POLL_MS.length - 1)]));
    }
    if (mine()) setView(key, tok, { ...last(), pending: false, stalled: true });
  }

  const sessionLinks = (): PullRequestLink[] => data?.pullRequests ?? [];

  async function openPr(m: Extract<FromFrame, { type: 'pr-open' }>): Promise<void> {
    const reply = (ok: boolean, note: string | null): void => frame.post({ type: 'pr-opened', ok, note });
    const id = session;
    const l = findLink(sessionLinks(), m);
    // Only an address the engine listed; the engine checks again and rebuilds the address itself.
    if (id === null || l === undefined) { reply(false, P('prOpenFailed')); return; }
    try {
      await deps.client.request('pullRequest.open', l.kind === 'pull' ? { sessionId: id, owner: l.owner, repo: l.repo, number: l.number } : { sessionId: id, owner: l.owner, repo: l.repo, branch: l.branch });
      reply(true, null);
    } catch (e) {
      reply(false, errorReason(e) ?? P('prOpenFailed'));
    }
  }

  async function allowGh(): Promise<void> {
    const project = deps.session()?.projectId;
    if (session === null || project === undefined || project === null) { frame.post({ type: 'pr-allowed', note: P('prAllowFailed') }); return; }
    try {
      const r = await deps.client.request<{ status: string }>('project.requestGhAccess', { projectId: project, enabled: true });
      if (r.status === 'needs_gesture') frame.post({ type: 'pr-allowed', note: P('prAllowAsked') });
      else refreshOpenPrs();
    } catch (e) {
      frame.post({ type: 'pr-allowed', note: errorReason(e) ?? P('prAllowFailed') });
    }
  }

  async function revokeGh(): Promise<void> {
    const project = deps.session()?.projectId;
    // Another conversation watched while the request runs: its pull requests are not this project's.
    const id = watched;
    if (project === undefined || project === null) return;
    try {
      await deps.client.request('project.requestGhAccess', { projectId: project, enabled: false });
      if (watched === id) markRevoked();
    } catch {
      deps.notice(P('prAllowFailed'));
    }
  }

  /** The permission was withdrawn: every pull request the person opened says so at once (with "Allow"), and a read still
   *  running is let go. */
  function markRevoked(): void {
    for (const key of pr.keys()) pr.set(key, { view: revokedView(), token: ++prSeq });
    postPr(false);
  }

  /** The pull requests the person had open are read again (after the permission was given). */
  function refreshOpenPrs(): void {
    for (const l of sessionLinks()) if (l.kind === 'pull' && pr.has(prKey(l))) void loadStatus(l);
  }

  // The permission is given on the native window: the project changes, and the pull requests are read without another click.
  deps.client.bus.on('event', (e) => {
    if (e.name !== 'project.updated' || watched === null) return;
    const mine = deps.session()?.projectId;
    const project = (e.data as { project?: { id?: string; ghRead?: boolean } } | undefined)?.project;
    if (mine === undefined || project?.id !== mine) return;
    if (project.ghRead === true) {
      for (const l of sessionLinks()) if (l.kind === 'pull') { const v = pr.get(prKey(l))?.view; if (v !== undefined && v.access === 'not_granted') void loadStatus(l); }
    } else if (project.ghRead === false && [...pr.values()].some((v) => v.view.access !== 'not_granted')) {
      // Withdrawn elsewhere (Settings, another window): the panel does not keep showing what `gh` read.
      markRevoked();
    }
  });

  function close(): void {
    if (session === null) return;
    session = null;
    panel.hidden = true;
    announce();
  }

  /** The page builds the message from its own data (`prepare`), sends it to the open session and tells the frame how it went. */
  async function sendRequest(
    prepare: (s: Session) => string | null,
    frameType: 'review-sent' | 'dv-sent' | 'pr-sent',
    keys: { failed: 'reviewSendFailed' | 'deliverableSendFailed' | 'prSendFailed'; sent: 'reviewSent' | 'deliverableSent' | 'prSent' },
  ): Promise<void> {
    const reply = (ok: boolean, note: string | null): void => frame.post({ type: frameType, ok, note });
    const s = deps.session();
    if (s === undefined || session !== s.id) { reply(false, P(keys.failed)); return; }
    const state = sendState();
    if (!state.allowed) { reply(false, state.reason ?? P('reviewCannot')); return; }
    const text = prepare(s);
    if (text === null) { reply(false, P(keys.failed)); return; }
    try {
      const r = await sendMessage(deps.client, s, text, []);
      reply(true, null);
      for (const note of r.notes) deps.notice(note);
      deps.notice(P(keys.sent));
      scheduleRefresh(s.id);
    } catch {
      reply(false, P(keys.failed));
    }
  }

  const sendFix = (m: Extract<FromFrame, { type: 'review-send' }>): Promise<void> =>
    sendRequest(() => prepareFix(data?.files ?? [], m), 'review-sent', { failed: 'reviewSendFailed', sent: 'reviewSent' });

  const askChange = (m: Extract<FromFrame, { type: 'dv-ask' }>): Promise<void> =>
    sendRequest(() => prepareAsk(deliv?.items ?? [], m), 'dv-sent', { failed: 'deliverableSendFailed', sent: 'deliverableSent' });

  const askComment = (m: Extract<FromFrame, { type: 'pr-ask' }>): Promise<void> =>
    sendRequest(() => preparePrAsk(sessionLinks(), prViews(), m), 'pr-sent', { failed: 'prSendFailed', sent: 'prSent' });

  async function openFile(m: Extract<FromFrame, { type: 'dv-open' }>): Promise<void> {
    const reply = (ok: boolean, note: string | null): void => frame.post({ type: 'dv-opened', ok, note });
    const id = session;
    // Only a deliverable the engine listed, and only an action it knows: the engine checks again and finds the file itself.
    if (id === null || !(deliv?.items ?? []).some((d) => d.id === m.id) || (m.action !== 'open' && m.action !== 'reveal')) { reply(false, P('deliverableOpenFailed')); return; }
    try {
      await deps.client.request('deliverable.open', { sessionId: id, deliverableId: m.id, action: m.action });
      reply(true, null);
    } catch (e) {
      reply(false, errorReason(e) ?? P('deliverableOpenFailed'));
    }
  }

  /** An image deliverable, read in chunks from the engine; the frame turns it into a `blob:` address. */
  async function readImage(m: Extract<FromFrame, { type: 'dv-image' }>): Promise<void> {
    const reply = (blob: Blob | null, note: string | null): void => frame.post({ type: 'dv-image', id: m.id, n: m.n, blob, note });
    const id = session;
    if (id === null || !(deliv?.items ?? []).some((d) => d.id === m.id)) { reply(null, null); return; }
    try {
      // 16 MiB at most (the engine's bound), in chunks of 512 KiB; another session watched in between: nothing more is read.
      // Closing the panel does not stop it: the frame keeps the image, and the reopened panel shows it rather than "Loading".
      const blob = await readChunked((offset) => deps.client.request<Chunk>('deliverable.read', { sessionId: id, deliverableId: m.id, offset }), 40, () => watched !== id);
      // Stopped (another session): the frame was reset and forgot this image; nothing to say.
      if (blob !== null) reply(blob, null);
    } catch (e) {
      reply(null, errorReason(e));
    }
  }

  function scheduleRefresh(id: string): void {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => { if (id === session || id === watched) void load(id); }, REFRESH_MS);
  }

  function toggle(id: string | null, want: ReviewTab = 'files', select: string | null = null): void {
    if (session !== null) {
      // The same button closes; the other one switches tab without closing.
      if ((tab === 'deliverables') === (want === 'deliverables')) { close(); return; }
      tab = want;
      frame.post({ type: 'review-tab', tab });
      announce();
      return;
    }
    if (id === null) return;
    session = id;
    tab = want;
    // The changes are read whenever a conversation shows; opening them is what counts as using the review.
    if (watched !== id) resetData();
    watched = id;
    panel.hidden = false;
    frame.post({ type: 'review-tab', tab });
    announce();
    post(data === null);
    postPr(data === null);
    postDeliverables(deliv === null, select);
    void load(id);
  }

  return {
    panel,
    frame,
    isOpen: () => session !== null,
    toggle,
    showDeliverable(id, deliverableId) {
      if (session !== null && (session !== id || tab !== 'deliverables')) close();
      if (session === null) { toggle(id, 'deliverables', deliverableId); return; }
      postDeliverables(deliv === null, deliverableId);
      void load(id);
    },
    close,
    prefetch(id) {
      if (id === null) { watched = null; resetData(); window.clearTimeout(timer); announce(); return; }
      if (watched !== id) { resetData(); announce(); }
      watched = id;
      void load(id);
    },
    touched(id) {
      if (id === session || id === watched) scheduleRefresh(id);
    },
    fromFrame(m) {
      if (m.type === 'escape' || m.type === 'review-back') close();
      else if (m.type === 'review-send') void sendFix(m);
      else if (m.type === 'dv-ask') void askChange(m);
      else if (m.type === 'dv-open') void openFile(m);
      else if (m.type === 'dv-image') void readImage(m);
      else if (m.type === 'pr-open') void openPr(m);
      else if (m.type === 'pr-status') { const l = findLink(sessionLinks(), m); if (l !== undefined) void loadStatus(l); }
      else if (m.type === 'pr-allow') void allowGh();
      else if (m.type === 'pr-revoke') void revokeGh();
      else if (m.type === 'pr-ask') void askComment(m);
      else if (m.type === 'review-tabbed') { tab = m.tab; announce(); }
    },
  };
}
