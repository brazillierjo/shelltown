// Page preferences, per viewer: language, ambience, animations, suggested model and effort, first launch.
// The app's web view has no persistent storage (a security choice): each preference is therefore also kept in the
// engine settings ("main" scope), and read back at each connection (`load`). In a tab, local storage is enough.
// Every access is guarded: storage may be missing.
import { isLang, type Lang } from './catalog.ts';
export type Ambiance = 'auto' | '1b' | '1a' | '1c' | 'nuit';
export type Motion = 'system' | 'reduced' | 'full';

/** The interface's text sizes, in percent: the host zooms the page by as much (native/Host/BridgePolicy.swift, TextZoom). */
export const TEXT_SIZES: readonly number[] = [80, 90, 100, 110, 120, 130, 140, 150];

/** What the New session dialog remembers: the CLI, the folder (a project id, `none` for no folder) and each CLI's own model and effort. */
export interface LastNew { agent: string; project: string; claudeModel: string; claudeEffort: string; codexModel: string; codexEffort: string }

const mem = new Map<string, string>();
/** Local preference → engine key. */
const ENGINE: Record<string, { key: string; type?: 'bool' | 'number' }> = {
  lang: { key: 'ui.lang' }, ambiance: { key: 'ui.ambiance' }, motion: { key: 'motion.mode' },
  model: { key: 'ui.defaultModel' }, effort: { key: 'ui.defaultEffort' }, onboarded: { key: 'ui.onboarded', type: 'bool' }, toured: { key: 'ui.toured', type: 'bool' }, toolbarFolded: { key: 'ui.toolbarFolded', type: 'bool' },
  avatar: { key: 'ui.avatar', type: 'bool' }, assistants: { key: 'ui.assistants', type: 'bool' }, seenVersion: { key: 'ui.seenVersion' }, dockWidth: { key: 'ui.dockWidth', type: 'number' }, toolDockWidth: { key: 'ui.toolDockWidth', type: 'number' }, terminalFloat: { key: 'ui.terminalFloat', type: 'bool' }, wallPerPage: { key: 'ui.wallPerPage', type: 'number' },
  sidebar: { key: 'ui.sidebar', type: 'bool' }, textSize: { key: 'ui.textSize', type: 'number' },
  keepAwake: { key: 'ui.keepAwake', type: 'bool' }, termRect: { key: 'ui.termRect' }, convFloat: { key: 'ui.convFloat', type: 'bool' }, convRect: { key: 'ui.convRect' },
  termFont: { key: 'ui.termFont' }, termFontSize: { key: 'ui.termFontSize', type: 'number' }, desktopOffered: { key: 'ui.desktopOffered', type: 'bool' },
  seasonal: { key: 'ui.seasonal', type: 'bool' }, seasonalOff: { key: 'ui.seasonalOff' }, dictationLocale: { key: 'ui.dictationLocale' },
  newAgent: { key: 'ui.newAgent' }, newProject: { key: 'ui.newProject' }, newClaudeModel: { key: 'ui.newClaudeModel' }, newClaudeEffort: { key: 'ui.newClaudeEffort' },
  newCodexModel: { key: 'ui.newCodexModel' }, newCodexEffort: { key: 'ui.newCodexEffort' },
};
let sync: ((key: string, value: unknown) => void) | null = null;
const read = (k: string): string | null => { const m = mem.get(k); if (m !== undefined) return m; try { return localStorage.getItem(`shelltown.${k}`); } catch { return null; } };
const write = (k: string, v: string): void => {
  mem.set(k, v);
  try { localStorage.setItem(`shelltown.${k}`, v); } catch { /* no storage: the engine keeps the value */ }
  const e = ENGINE[k];
  if (e !== undefined && sync !== null) sync(e.key, e.type === 'bool' ? v === '1' : e.type === 'number' ? Number(v) : v);
};

export const prefs = {
  /** Chosen language, or `null` for "System". */
  lang: (): Lang | null => { const v = read('lang'); return isLang(v) ? v : null; },
  setLang: (v: Lang | ''): void => write('lang', v),
  onboarded: (): boolean => read('onboarded') === '1',
  /** Ambience of the world: the real time, or one of the four directions of the mock-up. */
  ambiance: (): Ambiance => { const v = read('ambiance'); return v === '1b' || v === '1a' || v === '1c' || v === 'nuit' ? v : 'auto'; },
  setAmbiance: (v: Ambiance): void => write('ambiance', v),
  /** Animations: the system's, reduced or full. */
  motion: (): Motion => { const v = read('motion'); return v === 'reduced' || v === 'full' ? v : 'system'; },
  setMotion: (v: Motion): void => write('motion', v),
  /** Values suggested by the "New session" panel. */
  defaultModel: (): string => read('model') ?? '',
  setDefaultModel: (v: string): void => write('model', v),
  defaultEffort: (): string => read('effort') ?? '',
  setDefaultEffort: (v: string): void => write('effort', v),
  setOnboarded: (): void => write('onboarded', '1'),
  /** The guided tour of the demo was seen to its end or left: "Try the demo" no longer starts it (the help replays it). */
  toured: (): boolean => read('toured') === '1',
  setToured: (): void => write('toured', '1'),
  /** The tools bar folded into a tab (kept across launches). */
  toolbarFolded: (): boolean => read('toolbarFolded') === '1',
  setToolbarFolded: (on: boolean): void => write('toolbarFolded', on ? '1' : '0'),
  /** The sidebar shown (kept across launches). On by default. */
  sidebar: (): boolean => read('sidebar') !== '0',
  setSidebar: (on: boolean): void => write('sidebar', on ? '1' : '0'),
  /** Avatar that walks to the clicked agent. Off by default: a click opens the conversation directly. */
  avatar: (): boolean => read('avatar') === '1',
  setAvatar: (on: boolean): void => write('avatar', on ? '1' : '0'),
  /** Assistants (subagents at work) drawn at their desks beside their agent. On by default. */
  assistants: (): boolean => read('assistants') !== '0',
  setAssistants: (on: boolean): void => write('assistants', on ? '1' : '0'),
  /** Seasonal decorations (Settings › Office): on by default; `seasonalOff` lists the events unticked. */
  seasonal: (): boolean => read('seasonal') !== '0',
  setSeasonal: (on: boolean): void => write('seasonal', on ? '1' : '0'),
  /** The dictation's language (BCP-47 tag), or '' for the Mac's own: one choice for every conversation, kept across launches. */
  dictationLocale: (): string => read('dictationLocale') ?? '',
  setDictationLocale: (tag: string): void => write('dictationLocale', tag),
  seasonalOff: (): string[] => (read('seasonalOff') ?? '').split(',').filter((id) => /^[a-z-]{1,32}$/.test(id)),
  setSeasonalOff: (ids: readonly string[]): void => write('seasonalOff', [...new Set(ids)].sort().join(',')),
  /** The version whose news this person has seen: empty until the app has run once. */
  seenVersion: (): string => read('seenVersion') ?? '',
  setSeenVersion: (v: string): void => write('seenVersion', v),
  /** Width the person gave the conversation panel by dragging its edge, in CSS px; null until they do. */
  dockWidth: (): number | null => { const v = Number(read('dockWidth')); return Number.isInteger(v) && v > 0 ? v : null; },
  setDockWidth: (v: number): void => write('dockWidth', String(Math.round(v))),
  /** Width the person gave the tools' dock by dragging its edge, in CSS px; null until they do. */
  toolDockWidth: (): number | null => { const v = Number(read('toolDockWidth')); return Number.isInteger(v) && v > 0 ? v : null; },
  setToolDockWidth: (v: number): void => write('toolDockWidth', String(Math.round(v))),
  /** The tools' terminal floats at the top right (the default) rather than docking as a panel. */
  terminalFloat: (): boolean => read('terminalFloat') !== '0',
  setTerminalFloat: (on: boolean): void => write('terminalFloat', on ? '1' : '0'),
  /** The interface's text size, in percent (TEXT_SIZES): 100 until chosen. */
  textSize: (): number => { const v = Number(read('textSize')); return TEXT_SIZES.includes(v) ? v : 100; },
  setTextSize: (v: number): void => write('textSize', String(v)),
  /** The screen kept awake while the app is open (the top bar's cup, as `caffeinate -d`). Off until chosen. */
  keepAwake: (): boolean => read('keepAwake') === '1',
  setKeepAwake: (on: boolean): void => write('keepAwake', on ? '1' : '0'),
  /** Where the person placed the floating terminal of the tools ("x,y,w,h" in CSS px), or empty: the top right corner. */
  termRect: (): string | null => read('termRect') || null,
  setTermRect: (v: string): void => write('termRect', v),
  /** A conversation opens popped out, floating over the office (true), or docked beside it (false, the default). */
  convFloat: (): boolean => read('convFloat') === '1',
  setConvFloat: (on: boolean): void => write('convFloat', on ? '1' : '0'),
  /** Where the person placed a popped-out conversation ("x,y,w,h"), or empty. */
  convRect: (): string | null => read('convRect') || null,
  setConvRect: (v: string): void => write('convRect', v),
  /** The terminals' font (conversation/term-font-model.ts): its id, empty for the default. */
  termFont: (): string => read('termFont') ?? '',
  setTermFont: (id: string): void => write('termFont', id),
  /** The terminals' font size in px, 0 for the default. */
  termFontSize: (): number => { const v = Number(read('termFontSize')); return Number.isFinite(v) ? v : 0; },
  setTermFontSize: (v: number): void => write('termFontSize', String(v)),
  /** Listing Shelltown's conversations in the Claude app was offered once in a conversation's strip, and answered. */
  desktopOffered: (): boolean => read('desktopOffered') === '1',
  setDesktopOffered: (): void => write('desktopOffered', '1'),
  /** How many terminals a page of the terminals' wall shows: 1 to 8, 4 until chosen. */
  wallPerPage: (): number => { const v = Number(read('wallPerPage')); return Number.isInteger(v) && v >= 1 && v <= 8 ? v : 4; },
  setWallPerPage: (v: number): void => write('wallPerPage', String(v)),
  /** The New session dialog's last choices (issue 132), empty until a session was created. `project` is an id, or `none`. */
  lastNew: (): LastNew => ({ agent: read('newAgent') ?? '', project: read('newProject') ?? '', claudeModel: read('newClaudeModel') ?? '', claudeEffort: read('newClaudeEffort') ?? '', codexModel: read('newCodexModel') ?? '', codexEffort: read('newCodexEffort') ?? '' }),
  setLastNew: (v: LastNew): void => { write('newAgent', v.agent); write('newProject', v.project); write('newClaudeModel', v.claudeModel); write('newClaudeEffort', v.claudeEffort); write('newCodexModel', v.codexModel); write('newCodexEffort', v.codexEffort); },
  /** Copy of each change into the engine settings. */
  attach: (fn: (key: string, value: unknown) => void): void => { sync = fn; },
  /** A value the engine applied and saved itself (an agent's change, through Shelltown's MCP server): kept here and never copied
   *  back, since a write to the engine is the person's own choice. `false`: not a preference, or not a value it takes. */
  follow: (engineKey: string, value: unknown): boolean => {
    const entry = Object.entries(ENGINE).find(([, e]) => e.key === engineKey);
    if (entry === undefined) return false;
    const [k, e] = entry;
    const v = e.type === 'bool' ? (typeof value === 'boolean' ? (value ? '1' : '0') : null)
      : e.type === 'number' ? (typeof value === 'number' ? String(value) : null)
        : typeof value === 'string' ? value : null;
    if (v === null) return false;
    mem.set(k, v);
    try { localStorage.setItem(`shelltown.${k}`, v); } catch { /* no storage: the engine keeps the value */ }
    return true;
  },
  /** Values read back from the engine at connection: they take precedence over the local copy. */
  load: (principal: Record<string, unknown>): void => {
    for (const [k, e] of Object.entries(ENGINE)) {
      const v = principal[e.key];
      if (e.type === 'bool' && typeof v === 'boolean') mem.set(k, v ? '1' : '0');
      else if (e.type === 'number' && typeof v === 'number') mem.set(k, String(v));
      else if (e.type === undefined && typeof v === 'string') mem.set(k, v);
    }
  },
};

