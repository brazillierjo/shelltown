// The live terminal of a hosted session (decision 0030, F22b of the threat model): the provider's own CLI, drawn by xterm.js.
// It lives in the main frame (never in the isolated panel frame, which has no verb for `terminal.input`).
//
// What this view is allowed to do, and nothing else:
// - draw the bytes the engine already cleaned (`terminal.frame` kind `screen`);
// - send to `terminal.input` what a real keyboard, a real paste, an input method, a real click or a real turn of the wheel produced: an
//   event the page's script made up (`isTrusted` false) never opens the door, and neither does a reply the emulator would write for a
//   query. Claude Code's full-screen renderer (`tui: fullscreen`) takes the mouse: a click picks a dialog's option, a drag selects
//   text (Claude Code copies it on the release), the wheel scrolls its transcript. The wheel opens the door only while the CLI takes
//   the mouse (then it writes scroll reports and nothing else); otherwise it scrolls the view, or would be arrow keys on an alternate
//   screen. A drag lets through mouse reports and nothing else, from a real press on the terminal to its release (issue 155).
//   Moving the pointer and a change of focus never open it (F22b): what a motion could let through is exactly what the output of an
//   agent could ask the emulator to write. At a dialog or under a running turn the engine still writes only within a second of an
//   input the native host saw;
//   Shift+Enter goes as a line feed, a new line in the prompt of either CLI (xterm.js would send CR, the same as Enter);
// - tell the engine its size (`terminal.resize`);
// - open an address or a file the CLI printed, on a real ⌘-click only (issues 127, 148): bare, in brackets or over several rows. The text
//   on the screen is untrusted: an address goes to the host's own sheet (`openExternal`: http and https, the person confirms the host),
//   a path goes to the engine (`terminal.openPath`), which resolves it itself and refuses what leaves the project, what runs, or what is
//   no longer on screen. A ⌘-click never reaches the CLI (no mouse report) and never opens the input door. While the CLI takes the
//   mouse, a plain click on an address does not reach it either: Claude Code would open it itself, outside the sheet;
// - paste what the person dictated with the status bar's microphone (`dictate`): the native host listened only after their click and
//   transcribed it on the Mac; it goes in as one paste, without Enter, like their own.
// The emulator runs with every feature that acts outside the view turned off: no clipboard access (OSC 52), no title change, no link
// opening of its own (OSC 8 links are removed by the engine; only the ⌘-click above), no replies to queries, no window operations, no
// images, no bell. Nothing tells a CLI the terminal takes OSC 8 links, so neither Claude Code nor Codex sends one: they print the
// address itself, which the ⌘-click opens.
import '@xterm/xterm/css/xterm.css';
import { Terminal, type ILink, type ITheme } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import type { Client } from '../core/client.ts';
import { h } from '../core/dom.ts';
import { openExternal } from '../core/host.ts';
import { token } from '../core/tokens.ts';
import { pasteBytes } from './dictation-model.ts';
import { P } from './page-strings.ts';
import { neutralize } from './safe.ts';
import { onTermFont, termFont } from './term-font.ts';
import { inputPieces, keepsMouseMode, newLineKey, selectionSpan, theirs } from './terminal-input.ts';
import { cliOpensAt, continues, findLinks, LINK_ROWS } from './terminal-links-model.ts';

/** Test build only: a press a script makes counts as the person's (`pressesForTest`), for the page's drag trials. */
let testPresses = false;
/** Fallback size before the first measure. */
const FALLBACK = { cols: 100, rows: 30 };

export interface TerminalViewDeps {
  client: Client;
  /** The terminal gained or lost the keyboard: the world must not read these keys. */
  setTyping(on: boolean): void;
  /** Leave the terminal (Shift+Escape): the keyboard goes back to the window. */
  leave(): void;
  /** Text shown to the person for something this view cannot say itself (a paste too large). */
  notice(text: string): void;
  /** Files dropped or pasted on the terminal: never typed into it, the page decides what to do with them (images for Claude Code,
   *  put into its input box with `attach`). */
  files(list: File[]): void;
  /** False: the view never takes a WebGL context and draws with the DOM renderer. A browser keeps a limited number of live contexts
   *  (about 16) and drops the oldest: what shows many terminals at once gives one to the first ones only. Default true. */
  webgl?: boolean;
}

export interface TerminalView {
  el: HTMLElement;
  /** Draws the screen of a session (or, `kind` 'shell', of a shell the engine started for the tools' dock) and takes the keyboard. The
   *  element must already be on screen (it is measured). */
  open(id: string, keepScroll?: boolean, kind?: 'session' | 'shell'): Promise<void>;
  /** Stops: unsubscribes and empties the screen. */
  close(): void;
  /** Stops for good: the subscription, the emulator, its observers and its mirrored styles. The element leaves the page. */
  dispose(): void;
  /** A `terminal.frame` of the stream. */
  frame(payload: Record<string, unknown>): void;
  focus(): void;
  hasFocus(): boolean;
  /** While the panel's edge is dragged the screen keeps its size; it is fitted once, and the engine told, when the hold ends. */
  hold(on: boolean): void;
  /** The session the view shows now, or null. */
  session(): string | null;
  /** The text on the screen, for the page's tests. */
  text(): string;
  /** The screen's columns, and how many of its rows carry on a line too long for them (the terminal cut it), for the page's tests. */
  measure(): { cols: number; cut: number };
  /** Types as the person would, for the test build only. */
  typeForTest(data: string): void;
  /** A key the person asked for with a real click elsewhere in the panel (the status bar's mode, issue 122): sent as their own
   *  keystroke, through the same door, and only from a trusted event. Says whether it went. */
  pressFor(e: Event, data: string): boolean;
  /** Images already sent with `media.put`: the engine pastes them into the CLI's input box, no Enter (`terminal.attach`). Only into
   *  `sessionId`'s terminal, still shown here (the upload may outlast a switch to another conversation). Returns how many were
   *  pasted; throws the engine's refusal. */
  attach(sessionId: string, media: string[]): Promise<number>;
  /** Text the person dictated (the microphone of the status bar: the host listened on their click and transcribed it on the Mac): one
   *  paste into `sessionId`'s input box, no Enter, through `terminal.input` like the person's own paste (the engine cleans it, and
   *  takes it at a dialog or under a turn only right after an input the host saw). Throws the engine's refusal. */
  dictate(sessionId: string, text: string): Promise<void>;
}

/** Test build only: the presses a script makes on any terminal count as the person's, so that a synthetic drag goes where a real
 *  one goes (a script cannot make a trusted event). Keys, clicks and the wheel keep their own rule. */
export function pressesForTest(on: boolean): void { if (__SHELLTOWN_TEST__) testPresses = on; }

const decode = (b64: string): Uint8Array => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));

/** The ANSI palette and the surfaces come from the token file, like everything else on the page. */
function theme(): ITheme {
  const t = (n: string): string => token(n);
  return {
    background: t('--well'), foreground: t('--text'), cursor: t('--accent'), cursorAccent: t('--well'),
    selectionBackground: t('--term-selection'), selectionInactiveBackground: t('--surface-3'),
    black: t('--term-black'), red: t('--term-red'), green: t('--term-green'), yellow: t('--term-yellow'),
    blue: t('--term-blue'), magenta: t('--term-magenta'), cyan: t('--term-cyan'), white: t('--term-white'),
    brightBlack: t('--term-bright-black'), brightRed: t('--term-bright-red'), brightGreen: t('--term-bright-green'),
    brightYellow: t('--term-bright-yellow'), brightBlue: t('--term-bright-blue'), brightMagenta: t('--term-bright-magenta'),
    brightCyan: t('--term-bright-cyan'), brightWhite: t('--term-bright-white'),
  };
}

/**
 * The page's style-src is 'self': a <style> element xterm.js builds (cell sizes, scrollbar) is not applied. The text of those
 * elements is copied into a constructable stylesheet, which the policy does not restrict. The selectors are scoped to the terminal.
 */
function mirrorStyles(host: HTMLElement): () => void {
  if (typeof CSSStyleSheet === 'undefined' || !('adoptedStyleSheets' in document)) return () => undefined;
  const sheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  const sync = (): void => { sheet.replaceSync([...host.querySelectorAll('style')].map((s) => s.textContent ?? '').join('\n')); };
  // The DOM renderer (no WebGL) changes rows all the time: only a change that touches a <style> element is worth a copy.
  const isStyle = (n: Node): boolean => n.nodeName === 'STYLE' || n.parentNode?.nodeName === 'STYLE';
  const watch = new MutationObserver((records) => {
    if (records.some((r) => isStyle(r.target) || [...r.addedNodes, ...r.removedNodes].some(isStyle))) sync();
  });
  watch.observe(host, { subtree: true, childList: true, characterData: true });
  sync();
  return () => { watch.disconnect(); document.adoptedStyleSheets = document.adoptedStyleSheets.filter((x) => x !== sheet); };
}

export function createTerminalView(deps: TerminalViewDeps): TerminalView {
  const { client } = deps;
  const screen = h('div', { class: 'tv-screen' });
  const note = h('div', { class: 'tv-note', role: 'status' });
  note.hidden = true;
  const el = h('div', { class: 'tv', attrs: { 'data-term': '1' } }, screen, note);
  el.hidden = true;

  let term: Terminal | null = null;
  let fit: FitAddon | null = null;
  let unmirror: () => void = () => undefined;
  let current: { sessionId: string; kind: 'session' | 'shell'; sub: string | null; readOnly: boolean } | null = null;
  /** Frames that arrive before the response of `terminal.subscribe` is processed. */
  let early: Record<string, unknown>[] = [];
  let sent = { cols: 0, rows: 0 };
  let lastTrusted = -Infinity;
  let synthetic = false;
  let chain: Promise<unknown> = Promise.resolve();
  let token0 = 0;
  /** The browser took this view's WebGL context back and the DOM renderer draws since: the addon is loaded again at the next `open`. */
  let glLost = false;

  // ⌘ held: the address or file under the pointer is underlined, and a ⌘-click opens it. The CLI never sees that click.
  let cmd = false;
  /** The link under the pointer (xterm's `hover` and `leave`): its underline follows ⌘ at once. */
  let hovered: ILink | null = null;
  const paint = (l: ILink): void => { if (l.decorations !== undefined) { l.decorations.underline = cmd; l.decorations.pointerCursor = cmd; } };
  const setCmd = (on: boolean): void => { if (on !== cmd) { cmd = on; if (hovered !== null) paint(hovered); } };
  const onKey = (e: KeyboardEvent): void => setCmd(e.metaKey);
  const onBlur = (): void => { setCmd(false); release(); };
  window.addEventListener('keydown', onKey, true);
  window.addEventListener('keyup', onKey, true);
  window.addEventListener('blur', onBlur);
  // Before the `trust` listeners and before xterm's own, a trusted press decides what its whole gesture is: 'follow' with ⌘ held (it
  // opens what is under the release), 'swallow' for a plain press on an address while the CLI takes the mouse (Claude Code would open
  // it). Every event of that gesture stops here: no mouse report goes to the CLI (a click on a dialog never picks an option) and it
  // does not count as the person's input. Its release comes as `pointerup` (cancelling the press drops the mouse events after it).
  // `mousedown`, `mouseup` and `click` are stopped too, should a browser still send them. Any press elsewhere ends the gesture first
  // (window before `el`): a release over the terminal after a press outside it is never taken for the last ⌘-click.
  let gesture: 'follow' | 'swallow' | null = null;
  const endGesture = (): void => { gesture = null; };
  window.addEventListener('pointerdown', endGesture, true);
  const gestureOf = (e: MouseEvent, t: Terminal): typeof gesture => {
    if (e.metaKey) return 'follow';
    if (e.altKey || e.ctrlKey || e.shiftKey || t.modes.mouseTrackingMode === 'none') return null;
    const at = charAt(t, e.clientX, e.clientY);
    return at !== null && cliOpensAt(at.line.text, at.i) ? 'swallow' : null;
  };
  const guard = (e: MouseEvent): void => {
    if (e.type === 'pointerdown') gesture = e.isTrusted && e.button === 0 && term !== null ? gestureOf(e, term) : null;
    if (gesture === null || !e.isTrusted || e.button !== 0) return;
    e.stopImmediatePropagation(); e.preventDefault();
    if (e.type === 'pointerup' && gesture === 'follow') followAt(e.clientX, e.clientY);
  };
  for (const type of ['pointerdown', 'mousedown', 'mouseup', 'pointerup', 'click']) el.addEventListener(type, guard as EventListener, true);

  // A real event of the person: the only thing that may open the door in `onData`.
  const trust = (e: Event): void => { if (e.isTrusted) lastTrusted = performance.now(); };
  for (const type of ['keydown', 'keypress', 'beforeinput', 'input', 'compositionstart', 'compositionupdate', 'compositionend', 'paste', 'pointerdown', 'pointerup', 'mousedown', 'mouseup'])
    el.addEventListener(type, trust, true);
  el.addEventListener('wheel', (e) => { if (term !== null && term.modes.mouseTrackingMode !== 'none') trust(e); }, { capture: true, passive: true });
  // A real press of the main button on the terminal (not a ⌘-click: `guard` stopped it), held until it is let go anywhere in the
  // window (issue 155). Meanwhile what the emulator writes for the drag goes to a CLI that takes the mouse (mouse reports only: its
  // own selection follows the pointer, beyond the terminal's edges too, and its release is the last report), and the screen keeps
  // its size: a change of rows would end the selection, the emulator's or the CLI's. The release is taken last (the window hears
  // `mouseup` after the emulator, which listens on the document); a move without the button, a cancelled pointer or the window
  // losing the focus (`onBlur`) end it too. The window is listened to only while a press lasts: a wall of terminals keeps no
  // listener per view at rest.
  let pressed = false;
  const onMove = (e: PointerEvent): void => { if ((e.buttons & 1) === 0) release(); };
  const unlisten = (): void => {
    window.removeEventListener('mouseup', release); window.removeEventListener('pointercancel', release, true);
    window.removeEventListener('pointermove', onMove, true);
  };
  // Fitted on the next frame: the release report leaves first, then the new size (the CLI redraws for it).
  const release = (): void => { if (pressed) { pressed = false; unlisten(); window.requestAnimationFrame(refit); } };
  el.addEventListener('pointerdown', (e) => {
    if (pressed || !(e.isTrusted || (__SHELLTOWN_TEST__ && testPresses)) || e.button !== 0) return;
    pressed = true;
    window.addEventListener('mouseup', release);
    window.addEventListener('pointercancel', release, true);
    window.addEventListener('pointermove', onMove, true);
  }, true);
  // The terminal owns the keys while it has focus: nothing it handles reaches the scene's shortcuts (a ⌘ combination still does).
  el.addEventListener('keydown', (e) => { if (!e.metaKey) e.stopPropagation(); });
  el.addEventListener('keyup', (e) => e.stopPropagation());
  // A file never reaches the emulator: pasted or dropped, it goes to the page (decision 0032: an image for Claude Code is uploaded and its
  // path pasted by the engine at an idle prompt). Captured here, before xterm's own paste handler on its text area.
  el.addEventListener('paste', (e) => {
    const list = [...(e.clipboardData?.files ?? [])];
    if (list.length === 0) return;
    e.preventDefault(); e.stopPropagation();
    if (e.isTrusted) deps.files(list);
  }, true);
  const carriesFiles = (e: DragEvent): boolean => e.dataTransfer?.types.includes('Files') === true;
  el.addEventListener('dragover', (e) => {
    if (!carriesFiles(e)) return;
    e.preventDefault();
    if (e.dataTransfer !== null) e.dataTransfer.dropEffect = 'copy';
    el.classList.add('drop');
  });
  el.addEventListener('dragleave', (e) => { if (!el.contains(e.relatedTarget as Node | null)) el.classList.remove('drop'); });
  el.addEventListener('drop', (e) => {
    el.classList.remove('drop');
    if (!carriesFiles(e)) return;
    e.preventDefault();
    if (e.isTrusted) deps.files([...(e.dataTransfer?.files ?? [])]);
  });
  el.addEventListener('focusin', () => deps.setTyping(true));
  el.addEventListener('focusout', () => deps.setTyping(false));

  /** The WebGL renderer. Without it the DOM renderer draws (its truecolor cells need an inline style the page does not allow). */
  function loadGl(t: Terminal): void {
    if (deps.webgl === false) return;
    try {
      const gl = new WebglAddon();
      gl.onContextLoss(() => { gl.dispose(); glLost = true; });
      t.loadAddon(gl);
      glLost = false;
    } catch { /* no WebGL, or no context left: the DOM renderer draws */ }
  }

  function ensure(): Terminal {
    if (term !== null) return term;
    const font = termFont();
    const t = new Terminal({
      fontFamily: font.family, fontSize: font.size, lineHeight: 1.15, scrollback: 5000, theme: theme(),
      cursorBlink: true, cursorInactiveStyle: 'outline', drawBoldTextInBrightColors: true,
      // When the CLI takes the mouse, Option + drag still selects text to copy (the CLI's own copy goes through OSC 52, removed).
      macOptionClickForcesSelection: true,
      // Nothing that acts outside the view: no window operation, no clipboard, no automatic reply.
      windowOptions: {}, allowProposedApi: false, screenReaderMode: false,
      linkHandler: { activate: () => undefined, allowNonHttpProtocols: false },
    });
    fit = new FitAddon();
    t.loadAddon(fit);
    t.open(screen);
    t.textarea?.setAttribute('aria-label', P('termInputLabel'));
    unmirror = mirrorStyles(screen);
    loadGl(t);
    // Defence in depth: the engine already removes every query and OSC from the output. If one ever reached here, it is swallowed.
    const swallow = (): boolean => true;
    for (const id of [0, 1, 2, 4, 8, 10, 11, 12, 52, 104, 110, 111, 112, 133, 777]) t.parser.registerOscHandler(id, swallow);
    for (const spec of [{ final: 'c' }, { prefix: '>', final: 'c' }, { prefix: '=', final: 'c' }, { final: 'n' }, { prefix: '?', final: 'n' }, { final: 't' }, { intermediates: '$', final: 'p' }, { prefix: '?', intermediates: '$', final: 'p' }, { final: 'x' }, { prefix: '>', final: 'q' }])
      t.parser.registerCsiHandler(spec, swallow);
    t.parser.registerDcsHandler({ intermediates: '$', final: 'q' }, swallow);
    t.parser.registerDcsHandler({ intermediates: '+', final: 'q' }, swallow);
    // A mouse mode set again, no wider than the one in force, changes nothing (as in a terminal): a drag goes on being reported.
    t.parser.registerCsiHandler({ prefix: '?', final: 'h' }, (params) => keepsMouseMode(params, t.modes.mouseTrackingMode));
    t.attachCustomKeyEventHandler((e) => {
      if (e.type === 'keydown' && e.key === 'Escape' && e.shiftKey) { e.preventDefault(); deps.leave(); return false; }
      // Shift+Enter: a line feed instead of the emulator's CR, on the key's own press only (`forward` still wants a real event).
      if (newLineKey(e)) { e.preventDefault(); if (e.type === 'keydown' && e.isTrusted) forward('\n'); return false; }
      return true;
    });
    // Always provided (xterm keeps a row's answer while the pointer stays on it): ⌘ only shows or hides the underline.
    t.registerLinkProvider({ provideLinks: (y, done) => done(linksOnRow(t, y - 1)) });
    t.onData((data) => forward(data));
    t.onBinary(() => undefined); // never forwarded: the engine takes text and escape sequences only
    t.onResize(() => pushSize());
    // The fonts, then the first measure.
    void document.fonts?.ready.then(() => { if (current !== null) refit(); });
    term = t;
    return t;
  }

  /** The text of the rows around `idx` that make one line, with where each character is. Rows join when the terminal wrapped them or
   *  the text fills one row to its last column and goes on in the next (at most `LINK_ROWS`). */
  function lineAround(t: Terminal, idx: number): { text: string; pos: Array<[number, number, number]> } {
    const b = t.buffer.active;
    const edge = (r: number, last: boolean): string => b.getLine(r)?.getCell(last ? t.cols - 1 : 0)?.getChars() ?? '';
    const joins = (r: number): boolean => { const l = b.getLine(r); return l !== undefined && continues(edge(r - 1, true), edge(r, false), l.isWrapped); };
    let first = idx, last = idx;
    while (first > idx - (LINK_ROWS - 1) && first > 0 && joins(first)) first--;
    while (last < first + LINK_ROWS - 1 && last < b.length - 1 && joins(last + 1)) last++;
    let text = '';
    const pos: Array<[number, number, number]> = [];
    for (let r = first; r <= last; r++) {
      const line = b.getLine(r);
      if (line === undefined) continue;
      for (let x = 0; x < t.cols; x++) {
        const cell = line.getCell(x);
        if (cell === undefined || cell.getWidth() === 0) continue;
        const ch = cell.getChars() || ' ';
        text += ch;
        for (let i = 0; i < ch.length; i++) pos.push([r, x, cell.getWidth()]);
      }
    }
    return { text, pos };
  }

  /** The links to underline on a row (0-based buffer line). */
  function linksOnRow(t: Terminal, row: number): ILink[] {
    const { text, pos } = lineAround(t, row);
    const out: ILink[] = [];
    for (const sp of findLinks(text)) {
      const a = pos[sp.start], z = pos[sp.end - 1];
      if (a === undefined || z === undefined || row < a[0] || row > z[0]) continue;
      const link: ILink = {
        range: { start: { x: a[1] + 1, y: a[0] + 1 }, end: { x: z[1] + z[2], y: z[0] + 1 } },
        text: sp.text,
        // The click is handled by `followAt`, from the capture listener: nothing is activated by xterm itself.
        activate: () => undefined,
        decorations: { underline: false, pointerCursor: false },
        // xterm puts its own decorations on the link right after `hover`: ⌘'s state goes there.
        hover: () => { hovered = link; queueMicrotask(() => { if (hovered === link) paint(link); }); },
        leave: () => { if (hovered === link) hovered = null; },
      };
      out.push(link);
    }
    return out;
  }

  /** The character at this point of the screen: the line around it and its offset in that line's text. */
  function charAt(t: Terminal, clientX: number, clientY: number): { line: ReturnType<typeof lineAround>; i: number } | null {
    const area = t.element?.querySelector('.xterm-screen');
    if (area == null) return null;
    const rect = area.getBoundingClientRect();
    const col = Math.floor(((clientX - rect.left) / rect.width) * t.cols), vrow = Math.floor(((clientY - rect.top) / rect.height) * t.rows);
    if (col < 0 || col >= t.cols || vrow < 0 || vrow >= t.rows) return null;
    const row = t.buffer.active.viewportY + vrow;
    const line = lineAround(t, row);
    const i = line.pos.findIndex(([r, x, w]) => r === row && col >= x && col < x + w);
    return i < 0 ? null : { line, i };
  }

  /** A real ⌘-click at this point of the screen: opens the address or the file there, if there is one. */
  function followAt(clientX: number, clientY: number): void {
    const t = term, c = current;
    if (t === null || c === null || c.sub === null) return;
    const at = charAt(t, clientX, clientY);
    const sp = at === null ? undefined : findLinks(at.line.text).find((s) => at.i >= s.start && at.i < s.end);
    if (sp === undefined) return;
    if (sp.kind === 'url') { openExternal(sp.text); return; }
    client.request('terminal.openPath', { subscriptionId: c.sub, text: sp.text }).catch(() => deps.notice(P('termLinkRefused')));
  }

  /** What leaves for the engine. Real events only, in order, in pieces the engine accepts. */
  function forward(data: string): void {
    const c = current;
    if (c === null || c.sub === null || c.readOnly) return;
    if (!(__SHELLTOWN_TEST__ && synthetic) && !theirs(data, performance.now() - lastTrusted, pressed)) return;
    const sub = c.sub;
    const pieces = inputPieces(data);
    if (pieces === null) { deps.notice(P('termPasteTooLarge')); return; }
    for (const p of pieces) chain = chain.then(() => client.request('terminal.input', { subscriptionId: sub, data: p })).catch(() => undefined);
  }

  /** The screen's size changed: the engine resizes the pseudo-terminal, the CLI redraws. */
  function pushSize(): void {
    const c = current;
    if (term === null || c === null || c.sub === null || c.readOnly) return;
    if (term.cols === sent.cols && term.rows === sent.rows) return;
    sent = { cols: term.cols, rows: term.rows };
    void client.request('terminal.resize', { subscriptionId: c.sub, cols: term.cols, rows: term.rows }).catch(() => undefined);
  }

  let held = false;
  function refit(): void {
    if (held || pressed || term === null || fit === null || el.hidden) return;
    // The emulator drops its selection when the rows change: a notice coming or going above the terminal would take away what the
    // person selected (issue 155). On the main screen, with the same columns, the lines stay where they are: it is selected again.
    const t = term, was = t.getSelectionPosition(), cols = t.cols;
    try { fit.fit(); } catch { /* not measurable yet */ }
    if (was !== undefined && !t.hasSelection() && t.cols === cols && t.buffer.active.type === 'normal') t.select(was.start.x, was.start.y, selectionSpan(was, cols));
    pushSize();
  }
  const observer = new ResizeObserver(() => { if (current !== null) window.requestAnimationFrame(refit); });
  observer.observe(el);
  // The font chosen (the status bar's menu, Settings): every terminal draws with it at once, and fits its new cells.
  const offFont = onTermFont(() => {
    if (term === null) return;
    const f = termFont();
    term.options.fontFamily = f.family;
    term.options.fontSize = f.size;
    refit();
  });

  function say(text: string | null): void { note.hidden = text === null; note.textContent = text === null ? '' : neutralize(text); }

  function apply(f: Record<string, unknown>): void {
    if (term === null) return;
    if (f.kind === 'screen' && typeof f.data === 'string') {
      try { term.write(f.encoding === 'base64' ? decode(f.data) : f.data); } catch { /* a damaged frame is not drawn */ }
    } else if (f.kind === 'stale' && current !== null) {
      // The connection was hidden while the screen changed and the engine sent nothing: draw it again, where the person was reading.
      void open(current.sessionId, true, current.kind);
    } else if (f.kind === 'closed') {
      if (current !== null) current.readOnly = true;
      term.options.disableStdin = true;
      const n = f.notice as { text?: unknown } | null | undefined;
      say(typeof n?.text === 'string' ? n.text : P('termClosed'));
    }
  }

  async function open(sessionId: string, keepScroll = false, kind: 'session' | 'shell' = 'session'): Promise<void> {
    const mine = ++token0;
    // How far above the bottom the person was reading (lines), to go back there once the screen is drawn again.
    const above = keepScroll && term !== null ? Math.max(0, term.buffer.active.baseY - term.buffer.active.viewportY) : 0;
    closeSub();
    const t = ensure();
    if (glLost) loadGl(t);
    t.reset();
    t.options.disableStdin = false;
    say(null);
    current = { sessionId, kind, sub: null, readOnly: false };
    early = [];
    sent = { cols: 0, rows: 0 };
    try { fit?.fit(); } catch { /* not measurable yet */ }
    const cols = Number.isFinite(t.cols) && t.cols > 1 ? t.cols : FALLBACK.cols, rows = Number.isFinite(t.rows) && t.rows > 1 ? t.rows : FALLBACK.rows;
    try {
      const r = await client.request<{ subscriptionId: string; readOnly: boolean; notice: { text: string } | null }>('terminal.subscribe', kind === 'shell' ? { shellId: sessionId, cols, rows } : { sessionId, cols, rows });
      if (mine !== token0) { void client.request('terminal.unsubscribe', { subscriptionId: r.subscriptionId }).catch(() => undefined); return; }
      current.sub = r.subscriptionId;
      current.readOnly = r.readOnly;
      t.options.disableStdin = r.readOnly;
      if (r.readOnly) say(r.notice?.text ?? P('termNotRunning'));
      for (const f of early.splice(0)) if (f.subscriptionId === r.subscriptionId) apply(f);
      sent = { cols, rows };
      if (above > 0) window.requestAnimationFrame(() => window.requestAnimationFrame(() => { if (mine === token0 && term !== null) term.scrollToLine(Math.max(0, term.buffer.active.baseY - above)); }));
      // The engine makes the CLI draw its whole screen again on every `terminal.subscribe`: after the replay of what it kept, the
      // view only fits, and tells the engine its size when that changed since the subscription.
      window.requestAnimationFrame(() => { if (mine === token0 && current !== null) refit(); });
    } catch {
      if (mine === token0) say(P('termFailed'));
    }
  }

  function closeSub(): void {
    const c = current;
    current = null;
    if (c?.sub != null) void client.request('terminal.unsubscribe', { subscriptionId: c.sub }).catch(() => undefined);
  }

  function close(): void { token0++; closeSub(); term?.reset(); say(null); if (el.contains(document.activeElement)) deps.setTyping(false); }

  return {
    el,
    open,
    close,
    dispose() {
      close();
      observer.disconnect(); unmirror(); offFont();
      window.removeEventListener('keydown', onKey, true); window.removeEventListener('keyup', onKey, true); window.removeEventListener('blur', onBlur);
      window.removeEventListener('pointerdown', endGesture, true);
      unlisten();
      term?.dispose(); term = null; fit = null;
      el.remove();
    },
    frame(payload) {
      const c = current;
      if (c === null) return;
      if (c.sub === null) { if (early.length < 2000) early.push(payload); return; }
      if (payload.subscriptionId === c.sub) apply(payload);
    },
    focus() { term?.focus(); },
    hasFocus: () => el.contains(document.activeElement),
    hold(on) { held = on; if (!on) refit(); },
    session: () => (current?.kind === 'session' ? current.sessionId : null),
    text() {
      const b = term?.buffer.active;
      if (b === undefined) return '';
      return Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n').trimEnd();
    },
    measure() {
      const b = term?.buffer.active;
      if (term === null || b === undefined) return { cols: 0, cut: 0 };
      let cut = 0;
      for (let i = 0; i < b.length; i++) if (b.getLine(i)?.isWrapped === true) cut++;
      return { cols: term.cols, cut };
    },
    typeForTest(data) { if (!__SHELLTOWN_TEST__) return; synthetic = true; try { term?.input(data, true); } finally { synthetic = false; } },
    pressFor(e, data) {
      if (!e.isTrusted || term === null || current === null || current.readOnly) return false;
      lastTrusted = performance.now();
      term.input(data, true);
      return true;
    },
    async attach(sessionId, media) {
      const c = current;
      if (c === null || c.sessionId !== sessionId || c.sub === null || c.readOnly) throw new Error('no terminal to paste into');
      const r = await client.request<{ pasted: number }>('terminal.attach', { subscriptionId: c.sub, attachments: media });
      return r.pasted;
    },
    async dictate(sessionId, text) {
      const c = current;
      if (term === null || c === null || c.kind !== 'session' || c.sessionId !== sessionId || c.sub === null || c.readOnly) throw new Error('no terminal to paste into');
      const pieces = inputPieces(pasteBytes(text, term.modes.bracketedPasteMode));
      if (pieces === null) throw new Error('too large');
      const sub = c.sub;
      for (const p of pieces) {
        // A refusal goes to the caller, never into the chain the person's keys follow.
        const sent = chain.then(() => client.request('terminal.input', { subscriptionId: sub, data: p }));
        chain = sent.catch(() => undefined);
        await sent;
      }
    },
  };
}
