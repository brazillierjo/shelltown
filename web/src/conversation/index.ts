// The conversation panel: docked on the right of the window, beside the stage (the office and its HUD), which stays alive and
// clickable: another agent clicked shows its conversation here. The person drags the panel's edge to give it the width they want
// (kept across launches); "Enlarge" lays it over the whole window; "Pop out" makes it a window floating over the office, moved by its
// header and resized by its edges where the person wants it (ui/float.ts), which conversations then open in until docked again. Every conversation IS the CLI's own terminal (decision of 11
// November 2026): no chat, no message field. The panel is a header, a status strip (what there is to act on), the body (the live
// terminal, or a placard with one action when the session has no process here) and a slim status bar. Untrusted content (raw log,
// changes, deliverables, pull requests) is only drawn in the isolated frame (panel-frame.html).
// Each part lives in its own module; this file builds the panel from them, holds which conversation it shows and how (docked,
// enlarged, folded away), and wires it to the engine, the keyboard and the rest of the app.
// xterm.js's own sheet first, so the rules of this window (the well behind the terminal) win over it at equal weight.
import '@xterm/xterm/css/xterm.css';
import './conversation.css';
import type { Message, OutboxItem, PermissionSummary, Session, SessionDetails, SessionNotice } from '../../../shared/protocol/protocol.d.ts';
import type { ConversationContext } from '../core/appcontext.ts';
import { h, isTextField } from '../core/dom.ts';
import { getLang, t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { onStageChange, setDock, TOP_BAR } from '../core/stage.ts';
import { assistantTitle } from '../core/team.ts';
import { rise, slide } from '../ui/slide.ts';
import { makeFloating } from '../ui/float.ts';
import { stacked } from '../ui/stack.ts';
import { parseRect, rectText, type Rect } from '../ui/float-model.ts';
import { createBody } from './body.ts';
import { createDictation } from './dictation.ts';
import { createDesktopOffer } from './desktop-offer.ts';
import { createDock } from './dock.ts';
import { createFontMenu } from './font-menu.ts';
import { escapeLeftToTarget } from './escape-model.ts';
import { conversationToMarkdown } from './export.ts';
import { listenToFrames, makeFrame } from './frames.ts';
import { createHeader } from './header.ts';
import { createJournal } from './journal.ts';
import { createOpenIn } from './open-in.ts';
import { P } from './page-strings.ts';
import { createPersonaPanel } from './persona.ts';
import { createPlacard } from './placard.ts';
import type { Portrait } from './portrait.ts';
import { createRemoteButton } from './remote.ts';
import { createReview } from './review.ts';
import { neutralize } from './safe.ts';
import { createSearchPanel } from './search-panel.ts';
import { createStatusBar, NEXT_MODE_KEY } from './statusbar.ts';
import type { ChatLang } from './strings.ts';
import { createStrip } from './strip.ts';
import { createStripFeed } from './strip-feed.ts';
import { createTerminalView, pressesForTest } from './terminal-view.ts';
import { createTools } from './tools.ts';
import { createWall } from './wall.ts';

export function mountConversation(ctx: ConversationContext): void {
  const { client, events, root } = ctx;
  const lang: ChatLang = getLang();

  // ------------------------------------------------------------------ panel DOM
  const layer = h('div', { class: 'cw-layer' });
  layer.hidden = true;
  // Its width beside the stage, and the left edge that sets it (dock.ts).
  const dock = createDock({
    layer, open: () => sessionId !== null, folded: () => folded, enlarged: () => winMode === 'cover', hold: (on) => termView.hold(on),
    float: { on: () => winMode === 'float', place: () => floatWin.place(), stop: () => floatWin.stop() },
  });

  // The header: who and where (header.ts), then the tools and their "More" menu (tools.ts).
  const portrait: Portrait | null = ctx.portrait !== undefined ? ctx.portrait() : null;
  const header = createHeader({ client, events, portrait, current: () => sessionId, session: () => session(), flash: (text, tone) => strip.flash(text, tone), open: (id) => ctx.open(id) });
  const openIn = createOpenIn({ client, session: () => session(), notice: (text) => strip.flash(text) });
  const personaPanel = createPersonaPanel({ client, ctx, session: () => (sessionId === null ? undefined : session()), notice: (text) => strip.flash(text) });
  const tools = createTools({
    review: (tab) => review.toggle(sessionId, tab),
    search: () => search.toggle(),
    handover: () => { if (sessionId !== null) events.emit('open-handover', { sessionId }); },
    knowledge: () => events.emit('open-knowledge', { sessionId }),
    capabilities: () => events.emit('open-capabilities', { sessionId }),
    journal: () => journal.toggle(sessionId),
    exportMarkdown: () => void exportMarkdown(),
    rename: (back) => header.rename(back),
    archive: () => { if (sessionId !== null) events.emit('archive-session', { sessionId }); },
    enlarge: () => setMode(winMode === 'cover' ? restMode() : 'cover'),
    popOut: () => { const next = winMode === 'float' ? 'docked' : 'float'; prefs.setConvFloat(next === 'float'); setMode(next); },
    close: () => ctx.close(),
    openIn, persona: personaPanel,
    head: () => head, win: () => win,
  });
  const head = h('div', { class: 'cw-head' }, header.portraitBox, header.id, tools.el);
  /** Popped out, the first time: over the office's right half, a margin around it. */
  const startRect = (): Rect => {
    const w = Math.min(760, Math.max(480, Math.round(window.innerWidth * 0.45))), h0 = Math.min(720, window.innerHeight - TOP_BAR - 48);
    return { x: window.innerWidth - w - 32, y: TOP_BAR + 24, w, h: h0 };
  };
  // Popped out: dragged by its header, resized by its edges and corners; its place is kept for the next ones.
  const floatWin = makeFloating({
    el: layer, handle: head, min: { w: 420, h: 260 },
    rect: () => parseRect(prefs.convRect()) ?? startRect(),
    changed: (r, done) => { if (done) prefs.setConvRect(rectText(r)); },
    moving: (on) => termView.hold(on),
  });

  const strip = createStrip();
  // A click on Claude Code's mode asks it for the next one, as Shift+Tab in its terminal does; the terminal keeps the keyboard. A
  // repository not approved yet, why the mode is Ask, is approved on the notch (issue 152).
  const bar = createStatusBar({
    nextMode: (e) => { if (termView.pressFor(e, NEXT_MODE_KEY)) termView.focus(); },
    repo: (projectId) => client.model.projects.get(projectId)?.repoConfig.state ?? null,
    approve: (projectId) => {
      client.request('project.requestTrust', { projectId }).catch(() => strip.flash(P('surfaceFailed'), 'bad'));
    },
  });
  const search = createSearchPanel({ client, button: tools.searchButton, current: () => sessionId, focusBody: () => body.focus() });
  const journal = createJournal({ client, makeFrame: (mode, title) => makeFrame(mode, title, lang), notice: (text) => strip.flash(text), changed: (open) => tools.pressJournal(open) });
  const review = createReview({
    client, makeFrame: (mode, title) => makeFrame(mode, title, lang), session: () => (sessionId === null ? undefined : session()), notice: (text) => strip.flash(text),
    project: () => { const projectId = sessionId === null ? undefined : session()?.projectId; return projectId === undefined || projectId === null ? undefined : client.model.projects.get(projectId); },
    changed: (state) => tools.paintReview(state),
  });
  const termView = createTerminalView({
    // While the panel shows the scene never takes the keys, whatever has the focus inside it; folded away, the office has them back.
    client, setTyping: (on) => ctx.setTyping(on || (sessionId !== null && !folded)), leave: () => body.leaveTerminal(), notice: (text) => strip.flash(text, 'bad'),
    files: (list) => void body.attachImages(list),
  });
  // The microphone, last on the status bar: what the person dictates goes into the CLI's input box, Claude Code and Codex alike.
  const dictation = createDictation({
    client,
    target: () => (sessionId !== null && !termView.el.hidden && termView.session() === sessionId ? sessionId : null),
    screen: () => session()?.terminal.screen,
    paste: (id, text) => termView.dictate(id, text),
    changed: (on) => bar.el.classList.toggle('dictating', on),
  });
  // Before it, the bar's own tools: Remote Control (remote.ts) and the terminals' font (font-menu.ts).
  const fontMenu = createFontMenu();
  const remote = createRemoteButton({ client, notice: (text, tone) => strip.flash(text, tone) });
  const barTools = h('div', { class: 'sb-tools' }, remote.button, fontMenu.button);
  bar.el.append(dictation.line, barTools, h('span', { class: 'sb-mics' }, dictation.locale, dictation.button));
  const placard = createPlacard({ client, act: (action, s) => body.act(action, s) });
  const bodyEl = h('div', { class: 'cw-body' }, termView.el, placard.el, search.panel, journal.panel, review.panel, personaPanel.panel);
  const win = h('div', { class: 'cw', role: 'region', tabindex: -1, aria: { label: P('conversation') } }, head, header.todos, strip.el, bodyEl, bar.el, openIn.menu, tools.menu, fontMenu.menu, dictation.menu);
  layer.append(win, dock.grip);
  root.append(layer);
  // Pressed, focused or opened, it comes over a floating terminal (ui/stack.ts).
  const toFront = stacked(layer);
  // The body's terminal or placard (body.ts), and the strip's lines of the open conversation (strip-feed.ts).
  const body = createBody({ client, termView, placard, bar, dictation, strip, win, current: () => sessionId, session: () => session() });
  const feed = createStripFeed({ client, strip, current: () => sessionId, open: (id) => ctx.open(id) });
  const desktopOffer = createDesktopOffer({ client, strip });

  // ------------------------------------------------------------------ state
  let sessionId: string | null = null;
  /** `cover`: "Enlarge", the panel lies over the whole window; `float`: popped out, a window over the office. */
  let winMode: 'docked' | 'cover' | 'float' = 'docked';
  /** Where a conversation rests when it is not enlarged: popped out or docked, as the person last chose. */
  const restMode = (): 'docked' | 'float' => (prefs.convFloat() ? 'float' : 'docked');
  /** Folded away (the top bar's button, a click on an empty spot of the office): the conversation goes on, the top bar brings it back. */
  let folded = false;
  let closing = 0;
  let loadToken = 0;
  let subscribed: string | null = null;

  const session = (): Session | undefined => (sessionId === null ? undefined : ctx.session(sessionId));
  const reduce = (): boolean => ctx.reducedMotion();

  /** Copies the conversation (up to 1,000 messages, read from the engine's transcript) as Markdown to the clipboard. */
  async function exportMarkdown(): Promise<void> {
    const id = sessionId;
    if (id === null) return;
    try {
      const all: Message[] = [];
      let cursor: string | null = null;
      for (let i = 0; i < 5; i++) {
        const r: { messages: Message[]; olderCursor: string | null } = await client.request('transcript.page', cursor === null ? { sessionId: id, limit: 200 } : { sessionId: id, cursor, direction: 'older', limit: 200 });
        all.push(...r.messages);
        cursor = r.olderCursor;
        if (cursor === null) break;
      }
      const s = ctx.session(id);
      const md = conversationToMarkdown(s?.title ?? P('untitled'), all, { you: P('mdYou'), agent: P('mdAgent'), tool: P('mdTool'), result: P('mdResult'), failed: P('mdFailed'), ok: P('mdOk'), image: P('mdImage'), file: P('mdFile'), unnamed: P('mdUnnamed'), permission: P('mdPermission'), simulated: P('mdSimulated'), pair: P('labelPair'), isSimulated: s?.source === 'demo' });
      await navigator.clipboard.writeText(md);
      strip.flash(P('exported'));
    } catch { strip.flash(P('exportFailed'), 'bad'); }
  }

  // ------------------------------------------------------------------ panel animations
  // The panel slides in from the window's right edge and back (ui/slide.ts, shared with the tools' panel on the left); popped out, it
  // rises in place.
  const motion = slide(layer, 'right', reduce);
  const pop = rise(layer, reduce);
  const animateIn = (): void => (winMode === 'float' ? pop : motion).in();
  const animateOut = (done: () => void): void => (winMode === 'float' ? pop : motion).out(done);

  /** "Enlarge": the panel lies over the whole window (the terminal gets more columns); back beside the stage, or popped out. */
  function setMode(m: 'docked' | 'cover' | 'float'): void {
    if (m === winMode || sessionId === null) return;
    paintMode(m);
    dock.layout();
    if (!reduce()) win.animate([{ opacity: 0.6 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
  }
  /** Folded away (the top bar's button, a click on an empty spot of the office): the panel leaves for the window's edge and the office
   *  takes the keys back; the conversation goes on (its terminal keeps its size) and the top bar brings it back, where it was. */
  function setFolded(on: boolean): void {
    if (sessionId === null || on === folded) return;
    folded = on;
    if (on) {
      tools.closeMore(false);
      openIn.close(false);
      termView.hold(true);
      ctx.setTyping(false);
      ctx.cue('close');
      // The keys go back to the office with the panel: nothing hidden keeps the focus.
      if (layer.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
      animateOut(() => {
        if (!folded) return;
        layer.hidden = true;
        dock.layout();
      });
    } else {
      layer.hidden = false;
      dock.layout();
      ctx.cue('open');
      animateIn();
      termView.hold(false);
      ctx.setTyping(true);
      body.focus();
    }
    reportShown();
  }
  /** Says whether a conversation shows now (open and not folded away): the camera frames its room, the top bar's button follows. */
  let reported = '';
  function reportShown(): void {
    const shown = sessionId !== null && !folded;
    const key = `${sessionId}|${shown}`;
    if (key === reported) return;
    reported = key;
    events.emit('conversation-shown', { sessionId, shown });
  }
  function paintMode(m: 'docked' | 'cover' | 'float'): void {
    winMode = m;
    tools.paintMode(m);
  }

  // ------------------------------------------------------------------ opening and closing
  // A deliverable asked for from the project list: shown as soon as that conversation is open (the agent may still be walking).
  let pendingDeliverable: { sessionId: string; deliverableId: string; at: number } | null = null;
  function applyPendingDeliverable(id: string): void {
    const p = pendingDeliverable;
    if (p === null || p.sessionId !== id || performance.now() - p.at > 20000) return;
    pendingDeliverable = null;
    review.showDeliverable(id, p.deliverableId);
  }
  function openFor(id: string): void {
    toFront();
    if (sessionId === id && closing === 0) {
      // The same conversation (the agent, or one of its assistants, clicked again): a panel folded away comes back.
      if (folded) setFolded(false);
      return;
    }
    layer.classList.toggle('reduce', reduce()); // the app's "Reduce animations", in addition to the system's
    const switching = sessionId !== null && closing === 0;
    window.clearTimeout(closing);
    closing = 0;
    if (!switching) {
      paintMode(restMode());
      layer.hidden = false;
      sessionId = id;
      dock.layout();
      ctx.cue('open');
      animateIn();
      portrait?.start();
    } else {
      leaveSession();
      sessionId = id;
      win.animate([{ opacity: 0.4 }, { opacity: 1 }], { duration: 80, easing: 'ease-out' });
    }
    // Another agent clicked while the panel is folded away: it comes back with that conversation.
    if (folded) setFolded(false);
    ctx.setTyping(true);
    enter(id);
    applyPendingDeliverable(id);
    // The keyboard: the terminal when it shows (body.ts), otherwise the placard's button, otherwise the panel itself.
    if (!termView.hasFocus()) body.focus();
    reportShown();
  }

  function leaveSession(): void {
    body.forget();
    dictation.cancel();
    termView.close();
    termView.el.hidden = true;
    placard.hide();
    strip.reset();
    feed.reset();
    header.forget();
    if (subscribed !== null) { void client.request('transcript.unsubscribe', { sessionId: subscribed }).catch(() => undefined); subscribed = null; }
    search.close(false);
    journal.close();
    review.close();
    review.prefetch(null);
    personaPanel.close();
    tools.closeMore(false);
    openIn.close(false);
    fontMenu.close(false);
    dictation.closeMenu(false);
  }

  function closeUI(): void {
    if (sessionId === null) return;
    leaveSession();
    portrait?.stop();
    sessionId = null;
    // A panel folded away has already gone: it closes without a sound.
    if (folded) { folded = false; termView.hold(false); }
    else ctx.cue('close');
    ctx.setTyping(false);
    closing = window.setTimeout(() => { closing = 0; }, 200);
    // The stage takes the whole window back once the panel has gone.
    animateOut(() => { if (sessionId === null) { layer.hidden = true; setDock(0); } });
    reportShown();
  }

  // ------------------------------------------------------------------ loading the conversation
  function enter(id: string): void {
    const token = ++loadToken;
    const s = ctx.session(id);
    if (s === undefined) { strip.flash(P('gone'), 'bad'); return; }
    paintSession(s);
    desktopOffer.check(s);
    void header.paintLinks(id);
    subscribed = id;
    review.prefetch(id);
    void feed.loadOutbox(id);
    // The transcript feed stays: the Changes and Deliverables counts follow the session's tool calls.
    void client.request('transcript.subscribe', { sessionId: id }).catch(() => undefined);
    void client.request<{ session: Session; details: SessionDetails }>('session.details', { sessionId: id }).then((det) => {
      if (token !== loadToken) return;
      header.paintTodos(det.details);
      feed.recent(det.details.notices);
    }).catch(() => undefined);
  }
  /** The session changed: the header and its tools, the strip's lines, the body. */
  function paintSession(s: Session): void {
    header.paint(s);
    remote.paint(s);
    tools.paint(s);
    personaPanel.refresh(s);
    feed.paint(s);
    body.apply(s);
  }

  // ------------------------------------------------------------------ frame messages
  listenToFrames(journal, review);

  // ------------------------------------------------------------------ engine events
  client.bus.on('event', ({ name, data }) => {
    if (name === 'outbox.updated' && data.sessionId === sessionId) { feed.outboxUpdated(data.items as OutboxItem[]); return; }
    // A repository approved (or changed): the status bar says it, beside the mode it explained.
    if (name === 'project.updated') { bar.refresh(); return; }
    if (name === 'session.notice' && data.sessionId === sessionId) { feed.notice(data.notice as SessionNotice); return; }
    // The request can reach the page after the session's own update: the strip is painted again when it does.
    if ((name === 'permission.requested' || name === 'permission.resolved') && (data.permission as PermissionSummary).sessionId === sessionId) {
      const s = client.model.sessions.get(sessionId);
      if (s !== undefined) feed.paint(s);
      return;
    }
    if (name === 'message.upserted' && data.sessionId === sessionId) {
      const msg = data.message as Message;
      if (msg.blocks.some((b) => b.kind === 'tool' && (b.name === 'Bash' || b.name === 'Edit' || b.name === 'Write' || b.name === 'MultiEdit' || b.name === 'NotebookEdit'))) review.touched(data.sessionId as string);
    }
  });
  client.bus.on('stream', ({ type, data }) => {
    const payload = (data as { data?: Record<string, unknown> }).data;
    if (payload === undefined) return;
    if (type === 'journal.entry') journal.stream(payload);
    else if (type === 'terminal.frame') { termView.frame(payload); wall.frame(payload); }
  });
  // Archived (from here, the card, or elsewhere): its agent leaves the floor, and its window closes.
  client.bus.on('session:updated', ({ session: s }) => { if (s.id !== sessionId) return; if (s.archived) ctx.close(); else paintSession(s); });
  client.bus.on('session:removed', (s) => { if (s.id === sessionId) strip.flash(P('gone'), 'bad'); });
  // Connected again: the engine dropped this connection's subscriptions, so the terminal shown draws nothing and takes no key. The
  // conversation is painted again from the new model: a new terminal subscription (or the placard, for a CLI that ended meanwhile),
  // the transcript feed, the outbox and the review's counts; or it says it is gone.
  client.bus.on('snapshot', () => {
    const id = sessionId;
    if (id === null || closing !== 0) return;
    termView.close();
    const s = ctx.session(id);
    if (s === undefined) { termView.el.hidden = true; placard.hide(); strip.flash(P('gone'), 'bad'); return; }
    if (s.archived) { ctx.close(); return; }
    subscribed = id;
    void client.request('transcript.subscribe', { sessionId: id }).catch(() => undefined);
    void feed.loadOutbox(id);
    review.prefetch(id);
    paintSession(s);
  });

  // ------------------------------------------------------------------ keyboard
  function escapeKey(): void {
    if (dictation.menuOpen()) { dictation.closeMenu(); return; }
    if (tools.moreOpen()) { tools.closeMore(); return; }
    if (openIn.isOpen()) { openIn.close(); return; }
    if (journal.isOpen()) { journal.close(); return; }
    if (review.isOpen()) { review.close(); return; }
    if (personaPanel.isOpen()) { personaPanel.close(); return; }
    if (search.isOpen()) { search.close(); return; }
    if (winMode === 'cover') { setMode(restMode()); return; }
    ctx.close();
  }
  window.addEventListener('keydown', (e) => {
    if (layer.hidden || sessionId === null) return;
    if (e.key === 'Escape') {
      // A terminal has the keyboard (this one, the dock's shell): Escape belongs to the program in it (the CLI interrupts a turn, vim
      // leaves its mode); Shift+Escape leaves a terminal (terminal-view.ts). A text field that handles Escape itself keeps it too: the
      // dock browser's address, a dialog's field, the title's rename (escape-model.ts).
      const at = e.target instanceof Element ? e.target : null;
      if (escapeLeftToTarget({
        inTerminal: at?.closest('[data-term]') != null, textField: isTextField(at), inPanel: at !== null && win.contains(at), ownsEscape: at?.hasAttribute('data-own-escape') === true,
      })) return;
      // A scene panel (search, dashboard, help…) takes precedence over the conversation: one press, one layer.
      if (e.defaultPrevented) return;
      if (ctx.closeOverlay()) { e.preventDefault(); e.stopPropagation(); return; }
      // The world ignores keys while typing: Escape is therefore handled here, end to end.
      e.preventDefault(); e.stopPropagation(); escapeKey();
      return;
    }
    // ⌘F only: Ctrl+F belongs to the CLI (forward one character).
    if (e.metaKey && !e.ctrlKey && e.key.toLowerCase() === 'f') { e.preventDefault(); e.stopPropagation(); if (search.isOpen()) search.focus(); else search.open(); }
  }, true);
  // A file dropped anywhere else on the page never opens and never navigates: only the terminal of a hosted Claude Code takes
  // images (terminal-view.ts). The native host already lets nothing but local image files be dragged in (DropPolicy.swift).
  window.addEventListener('dragover', (e) => { if (termView.el.hidden || !termView.el.contains(e.target as Node)) { e.preventDefault(); if (e.dataTransfer !== null) e.dataTransfer.dropEffect = 'none'; } });
  window.addEventListener('drop', (e) => { if (termView.el.hidden || !termView.el.contains(e.target as Node)) e.preventDefault(); });

  // ------------------------------------------------------------------ wiring
  // The terminals' wall: never with the panel at once (a terminal has one size); opening a conversation closes it.
  const wall = createWall({
    client, root, setTyping: (on) => ctx.setTyping(on), openConversation: (id) => ctx.open(id),
    closePanel: () => { if (sessionId !== null) ctx.close(); },
    shown: (open) => events.emit('terminals-shown', { open }),
    reduce,
  });
  events.on('toggle-terminals', () => wall.toggle());
  events.on('open-conversation', ({ sessionId: id, subagentId }) => {
    wall.close();
    openFor(id);
    // Opened from one of its assistants, which has no terminal of its own: the strip names it, for a few seconds.
    const sub = subagentId === undefined ? undefined : ctx.session(id)?.subagents.find((x) => x.id === subagentId);
    if (sub !== undefined) strip.flash(t('team.opened', { name: neutralize(assistantTitle(sub) || t('team.assistant')) }));
  });
  events.on('rename-session', ({ sessionId: id }) => { if (sessionId === id) header.rename(win); });
  events.on('close-conversation', () => closeUI());
  // A click on an empty spot of the office folds the docked panel away; a popped-out window stays where the person put it.
  events.on('void-click', () => { if (winMode !== 'float') setFolded(true); });
  // The top bar's button: a conversation behind a floating window comes to the front rather than folding away.
  events.on('fold-conversation', ({ folded: on }) => { if (on === undefined && !folded && sessionId !== null && toFront()) return; setFolded(on ?? !folded); });
  events.on('handover-done', ({ from, to }) => { if (sessionId === from || sessionId === to) void header.paintLinks(sessionId); });
  events.on('show-deliverable', ({ sessionId: id, deliverableId }) => {
    pendingDeliverable = { sessionId: id, deliverableId, at: performance.now() };
    if (sessionId === id) applyPendingDeliverable(id);
  });
  window.addEventListener('resize', () => dock.layout());
  // The sidebar folded or unfolded, the tools' dock opened or closed: the panel keeps within the room they leave.
  onStageChange(() => dock.layout());

  if (__SHELLTOWN_TEST__ || (__SHELLTOWN_DEV_TRANSPORT__ && new URLSearchParams(location.search).has('probe'))) {
    (window as unknown as Record<string, unknown>).__chat = {
      state: () => ({ sessionId, winMode, width: dock.width(), cover: layer.classList.contains('cover'), terminal: !termView.el.hidden, placard: !placard.el.hidden, strip: strip.el.textContent, reviewOpen: review.isOpen() }),
      setMode, toggleSearch: () => search.toggle(), review, termView, strip, attachImages: (files: File[]) => body.attachImages(files), wall, pressesForTest,
    };
  }
}
