// The app settings, described once: `describe()` is the only list. The native window (Shelltown › Settings… menu, ⌘,)
// draws it in AppKit; the web modal (browser tab) draws it with settings-view.ts. The page applies each change, to the engine (settings.set) or to its local preferences.
// The host calls these three functions through callAsyncJavaScript, with arguments: no string is ever executed.
// Nothing privileged here: protection goes through protection.request, hence through the native notch gesture.
import { CLAUDE_MODEL_CHOICES } from '../core/claude-models.ts';
import type { Client } from '../core/client.ts';
import type { AppEvents, SettingsPaneId } from '../core/appcontext.ts';
import type { Ai } from '../core/ai.ts';
import type { Bus } from '../core/bus.ts';
import { signalLanguage, signalSettingsChanged } from '../core/host.ts';
import { reasonText } from '../core/util.ts';
import { detectLang, getLang, isLang, LANG_NAMES, LANGS, t, tn, type Key } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import type { SoundEngine } from '../sound/engine.ts';
import { SOUND_NAMES, type SoundName } from '../sound/recipes.ts';
import type { PixelWorld } from '../pixel/world.ts';
import { CLAUDE_MODES, CODEX_PRESETS, modeLabel, codexPair, codexPreset } from './modes-model.ts';
import { EVENTS } from '../sim/events.ts';
import { defaultFontName, setTermFont, termFonts } from '../conversation/term-font.ts';
import { fontSize, TERM_SIZES } from '../conversation/term-font-model.ts';
import { dictationLanguageRows, dictationLanguages, loadDictationLanguages, onDictationLanguages, setDictationLocale } from '../conversation/dictation-languages.ts';
import { settingsLanguages } from '../conversation/dictation-model.ts';


type Option = { value: string; label: string };
export type Row =
  | { kind: 'switch'; key: string; label: string; help?: string; value: boolean }
  | { kind: 'popup'; key: string; label: string; help?: string; value: string; options: Option[] }
  | { kind: 'slider'; key: string; label: string; help?: string; value: number; min: number; max: number; step: number }
  | { kind: 'info'; key: string; label: string; help?: string; value: string }
  | { kind: 'button'; key: string; label: string; help?: string; title: string }
  /** Text field: the value is validated at the end of typing (Return or focus loss). `secure`: dots, value never read back. */
  | { kind: 'field'; key: string; label: string; help?: string; value: string; placeholder: string; secure?: boolean }
  /** A heading over the rows that follow (Claude Code, Codex…): it groups them inside a pane. No help, no control. */
  | { kind: 'section'; key: string; label: string; help?: undefined };
interface Pane { id: SettingsPaneId; title: string; symbol: string; rows: Row[] }
/** `focus`: the panel to show when the native window opens (once), for example "alerts". */
export interface Description { version: 1; panes: Pane[]; focus?: SettingsPaneId }
/** `refresh: false`: a value the page only keeps in its memory (the cue to preview, the demo's scenario), nothing else to read again. */
export interface SettingsApi { describe: () => Promise<Description>; set: (key: string, value: unknown) => Promise<{ ok: boolean; refresh?: boolean }>; action: (name: string) => Promise<{ ok: boolean }>; diagnostic: () => Promise<string>; diagnosticData: () => Promise<unknown> }

type Settings = Record<string, unknown>;
const ENGINE_KEYS = new Set(['breakAfterMs', 'doneHoldMs', 'adapters.codex.enabled', 'claude.focusView', 'claude.remoteControl',
  'open.terminal', 'open.editor', 'defaults.permissionMode', 'defaults.allowBypass', 'defaults.worktree', 'defaults.discussionModel', 'defaults.meetingModel', 'meetings.maxAgents', 'meetings.maxTurns', 'meetings.defaultTurns',
  'visibility.followDesktop', 'visibility.terminal', 'visibility.otherInstance', 'visibility.tempScripts']);
const TERMINAL_NAMES: Record<string, string> = { terminal: 'Terminal', iterm: 'iTerm', ghostty: 'Ghostty', warp: 'Warp', wezterm: 'WezTerm', kitty: 'kitty' };
const EDITOR_NAMES: Record<string, string> = { vscode: 'Visual Studio Code', cursor: 'Cursor', zed: 'Zed' };
/** The fixed `PATH` of launched sessions has six folders (decision 0018): the number alone, never their names. */
const FIXED_PATH_DIRS = 6;
const PRINCIPAL_KEYS = new Set(['sound.enabled', 'sound.volume', 'sound.needsYou', 'sound.finished', 'sound.interface', 'notify.notch', 'notch.screen']);
const MODELS: Option[] = [{ value: '', label: '' }, ...CLAUDE_MODEL_CHOICES.map(([value, label]) => ({ value, label }))];
const EFFORTS = ['', 'low', 'medium', 'high', 'xhigh', 'max'];
const DEMOS = ['tour', 'load-100-30', 'all-states', 'growth', 'permission-burst', 'meeting'];
/** A pane holds 24 rows at most (the native window refuses more). The sessions' PATH takes 8 folders of the person's (the engine's
 *  EXTRA_MAX) and 16 variables (ENV_MAX), all listed; the projects whose pull requests `gh` reads have no bound: past 6, counted. */
const PATH_DIRS = 8, GH_LISTED = 6;
/** A setting's text, or `d` when it is missing or not a text. */
const str = (v: unknown, d: string): string => (typeof v === 'string' ? v : d);

/** The dictation's language (conversation/dictation-languages.ts): only where the transcriber lists any (macOS 26). The popup keeps
 *  within the native bound; the microphone's right-click menu lists every language. */
function dictationRows(): Row[] {
  if (dictationLanguages().length === 0) return [];
  const value = dictationLanguages().some((l) => l.id === prefs.dictationLocale()) ? prefs.dictationLocale() : '';
  const { rows, more } = settingsLanguages(dictationLanguageRows(getLang()), value);
  const options = rows.map((l) => ({ value: l.id, label: l.name + (l.installed ? '' : ` (${t('dictation.not_downloaded')})`) }));
  const help = more ? `${t('set.dictation_language_help')} ${t('set.dictation_language_more')}` : t('set.dictation_language_help');
  return [{ kind: 'popup', key: 'dictation.locale', label: t('set.dictation_language'), value, options, help }];
}

export interface NativeSettingsDeps { events: Bus<AppEvents>; client: Client; world: PixelWorld; sound: SoundEngine; startDemo(scenario: string): Promise<boolean>; stopDemo(): Promise<void>; replayIntro(): void; openWhatsNew(): void; openSeasons(): void }

let current: SettingsApi | null = null;
/** The single description of the settings, once the page is mounted. Null before. */
export const settingsApi = (): SettingsApi | null => current;
let focusPane: SettingsPaneId | null = null;
/** The next opening of the native window shows this panel. */
export const focusSettingsPane = (id: SettingsPaneId): void => { focusPane = id; };

export function createSettings(deps: NativeSettingsDeps): SettingsApi {
  const { client, world, sound } = deps;
  let demoScenario = 'tour';
  /** The cue the Alerts pane plays on "Preview". */
  let soundPick: SoundName = SOUND_NAMES[0];

  async function engineSettings(): Promise<{ engine: Settings; principal: Settings }> {
    try { return await client.request<{ engine: Settings; principal: Settings }>('settings.get', {}); } catch { return { engine: {}, principal: {} }; }
  }

  /** Installation (issue #29): no path comes from the engine, only "found, version, from where". */
  interface SetupTool { found: boolean; version: string | null; source: string; place: string; problem?: { text?: string } }
  interface SetupDir { id: string; label: string; node: boolean }
  interface SetupApp { id: string; installed: boolean }
  interface SetupInfo { claude: SetupTool; codex: SetupTool; extraPath: SetupDir[]; suggested: SetupDir[]; env?: { name: string }[]; terminals?: SetupApp[]; editors?: SetupApp[]; refusal?: { text?: string } | null }
  async function setupInfo(): Promise<SetupInfo | null> {
    try { return (await client.request<{ setup?: SetupInfo }>('setup.get', {})).setup ?? null; } catch { return null; }
  }
  /** Why the last proposal was refused by the engine (path or variable-name validation). Empty otherwise. */
  let refusal = '';
  /** Draft of a variable being typed: kept here, in the page's memory, never written nor logged. */
  const draft = { name: '', value: '' };
  const PLACES: Record<string, Key> = { homebrew: 'set.setup.place.homebrew', home: 'set.setup.place.home', system: 'set.setup.place.system', custom: 'set.setup.place.custom', unknown: 'set.setup.place.unknown' };
  const ORIGINS: Record<string, Key> = { auto: 'set.setup.source.auto', setting: 'set.setup.source.setting', option: 'set.setup.source.option' };
  const toolText = (x: SetupTool): string => (x.found
    ? [x.version, Object.hasOwn(PLACES, x.place) ? t(PLACES[x.place]) : '', Object.hasOwn(ORIGINS, x.source) ? t(ORIGINS[x.source]) : ''].filter((v) => v !== null && v !== '').join(' · ').slice(0, 120)
    : t('set.setup.not_found'));
  const refusalOf = (info: SetupInfo | null): string => (refusal !== '' ? refusal : info?.refusal?.text ?? '');
  const refusalRows = (info: SetupInfo | null): Row[] => {
    const text = refusalOf(info);
    return text === '' ? [] : [{ kind: 'info', key: 'setup.refusal', label: t('set.setup.refused'), value: text.slice(0, 120), help: text.length > 120 ? text.slice(0, 400) : undefined }];
  };
  const pathSummary = (info: SetupInfo): string => (info.extraPath.length === 0 ? t('set.setup.path_value0', { fixed: FIXED_PATH_DIRS }) : tn('set.setup.path_value', info.extraPath.length, { fixed: FIXED_PATH_DIRS, names: info.extraPath.map((d) => d.label).join(', ') })).slice(0, 120);
  /** One CLI as Shelltown found it, and the path the person may impose instead (each change confirmed on the notch). The native window
   *  refuses the whole description if an information value exceeds 120 characters: the explanation goes in the help. */
  function cliRows(cli: Ai, info: SetupInfo | null): Row[] {
    const tool = info?.[cli] ?? null;
    // Found, but Shelltown cannot run it (a `claude` that fails the signature check): said on the row, why and what to do in its help.
    const problem = tool?.found === true ? tool.problem?.text ?? '' : '';
    const rows: Row[] = [
      problem !== ''
        ? { kind: 'info', key: `setup.${cli}`, label: t('set.installed'), value: t('set.setup.unusable'), help: problem.slice(0, 400) }
        : { kind: 'info', key: `setup.${cli}`, label: t('set.installed'), value: tool === null ? t('set.setup.not_found') : toolText(tool), help: t('set.setup.help') },
      { kind: 'field', key: `setup.${cli}.path`, label: t(`set.setup.${cli}_path`), value: '', placeholder: t('set.setup.path_ph'), help: t('set.setup.path_help') },
    ];
    if (tool?.source === 'setting') rows.push({ kind: 'button', key: `setup.${cli}.auto`, label: '', title: t('set.setup.back_to_auto') });
    return rows;
  }
  /** The sessions' PATH, the projects whose pull requests `gh` reads, the data folder and the diagnostic. */
  function advancedRows(info: SetupInfo | null): Row[] {
    const rows: Row[] = [{ kind: 'section', key: 'sec.path', label: t('set.setup.path_effective') }];
    if (info !== null) {
      rows.push({ kind: 'info', key: 'diag.path', label: '', value: pathSummary(info), help: t('set.setup.help') });
      // Folders already added first, then those suggested: as many as the engine takes (EXTRA_MAX), the rest is typed.
      const dirs = [...info.extraPath.map((d) => ({ d, on: true })), ...info.suggested.map((d) => ({ d, on: false }))].slice(0, PATH_DIRS);
      for (const { d, on } of dirs) rows.push({ kind: 'switch', key: `setup.dir.${d.id}`, label: t('set.setup.dir', { label: d.label }), value: on, help: t('set.setup.dir_help') });
      rows.push({ kind: 'field', key: 'setup.dir.add', label: t('set.setup.dir_add'), value: '', placeholder: t('set.setup.path_ph'), help: dirs.length === 0 ? t('set.setup.no_dir') : undefined });
    }
    rows.push(...refusalRows(info), { kind: 'section', key: 'sec.gh', label: t('set.gh.title') }, ...ghRows(), { kind: 'section', key: 'sec.diag', label: t('set.setup.diag') },
      { kind: 'button', key: 'diag.reveal', label: t('set.setup.data_dir'), title: t('set.setup.reveal') },
      { kind: 'button', key: 'diag.copy', label: t('set.setup.diag'), title: t('set.setup.copy_diag'), help: t('set.setup.diag_help') });
    return rows;
  }
  /** Projects whose pull requests Shelltown may read with `gh` (issue #38), in a stable order. */
  const ghProjects = (): { id: string; name: string }[] => [...client.model.projects.values()].filter((p) => p.ghRead === true).map((p) => ({ id: p.id, name: p.name })).sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id));
  /** Withdrawing is immediate; allowing is done from a conversation's pull request panel, with a native gesture. A pane holds 24 rows
   *  at most and nothing bounds this list: past `GH_LISTED`, the rest is counted. A row is keyed by its project, not by its place:
   *  the list can change between the moment it is shown and the click. */
  function ghRows(): Row[] {
    const list = ghProjects();
    if (list.length === 0) return [{ kind: 'info', key: 'gh.none', label: '', value: t('set.gh.none'), help: t('set.gh.help') }];
    const rows = list.slice(0, GH_LISTED).map((p, i): Row => ({ kind: 'button', key: `gh.stop.${p.id}`, label: p.name.slice(0, 120), title: t('set.gh.stop'), help: i === 0 ? t('set.gh.help') : undefined }));
    if (list.length > GH_LISTED) rows.push({ kind: 'info', key: 'gh.more', label: '', value: t('set.more', { n: list.length - GH_LISTED }) });
    return rows;
  }
  /** Environment variables of sessions: the names only, the values never come back from the engine (which keeps 16 at most).
   *  A row is keyed by its name, not by its place in the list. */
  function envRows(info: SetupInfo | null): Row[] {
    const names = (info?.env ?? []).map((v) => v.name);
    const rows: Row[] = names.length === 0
      ? [{ kind: 'info', key: 'setup.env.none', label: t('set.env.vars'), value: t('set.env.none'), help: t('set.env.help') }]
      : names.map((n, i): Row => ({ kind: 'button', key: `setup.env.rm.${n}`, label: `${n} = ••••••••`.slice(0, 120), title: t('set.env.remove'), help: i === 0 ? t('set.env.help') : undefined }));
    rows.push(
      { kind: 'section', key: 'sec.env.add', label: t('set.env.add') },
      { kind: 'field', key: 'setup.env.name', label: t('set.env.name'), value: draft.name, placeholder: t('set.env.name_ph') },
      { kind: 'field', key: 'setup.env.value', label: t('set.env.value'), value: '', placeholder: draft.value === '' ? t('set.env.value_ph') : t('set.env.value_kept'), secure: true },
      { kind: 'button', key: 'setup.env.add', label: '', title: t('set.env.add') },
      ...refusalRows(info),
    );
    return rows;
  }
  /** Shelltown's MCP server and each CLI (issue #90): what the CLI's configuration says, whether the person allowed it, the command
   *  a gesture runs, and the one button the state calls for (the notch shows the command first). No path comes from the engine. */
  interface McpLast { action: string; ok: boolean; reason: { text?: string } | null }
  interface McpCli { enabled: boolean; found: boolean; connected: 'yes' | 'no' | 'other' | 'elsewhere' | 'unknown'; reading: boolean; allowed: boolean; running: boolean; last: McpLast | null; setup: boolean }
  /** Read when Settings describes its panes, never at first launch (the welcome card asks without `read`). */
  async function mcpStatus(): Promise<Record<Ai, McpCli> | null> {
    try { return (await client.request<{ status: Record<Ai, McpCli> }>('mcp.status', { read: true })).status; } catch { return null; }
  }
  /** Why the last request to connect was refused, per CLI (the engine's own text). */
  const mcpRefused: Partial<Record<Ai, string>> = {};
  const REMOVE: Record<Ai, string> = { claude: 'claude mcp remove shelltown -s user', codex: 'codex mcp remove shelltown' };
  function mcpRows(cli: Ai, status: Record<Ai, McpCli> | null): Row[] {
    const st = status?.[cli] ?? null, name = t(cli === 'claude' ? 'set.setup.claude' : 'set.setup.codex');
    const help = t('set.mcp.help', { cli: name });
    let state: string, button: 'connect' | 'reconnect' | null = null, more: string | undefined;
    if (st === null) state = t('set.mcp.unknown');
    else if (!st.enabled) state = t('set.mcp.codex_off');
    else if (!st.found) state = t('set.setup.not_found');
    else if (st.running) state = t('set.mcp.running');
    else if (st.reading) state = t('set.mcp.checking');
    else if (st.connected === 'other') { state = t('set.mcp.other'); button = 'reconnect'; }
    else if (st.connected === 'elsewhere') { state = t('set.mcp.elsewhere'); more = t('set.mcp.elsewhere_help'); if (!st.allowed) button = 'connect'; }
    else if (st.allowed) state = st.connected === 'yes' ? t('set.mcp.connected') : st.connected === 'no' ? t('set.mcp.missing', { cli: name }) : t('set.mcp.unknown');
    else { state = st.connected === 'yes' ? t('set.mcp.off') : st.connected === 'no' ? t('set.mcp.not_connected') : t('set.mcp.unknown'); button = 'connect'; }
    const rows: Row[] = [
      { kind: 'section', key: `sec.mcp.${cli}`, label: t('set.mcp', { cli: name }) },
      { kind: 'info', key: `mcp.${cli}.state`, label: t('set.mcp.state'), value: state.slice(0, 120), help: more ?? help },
    ];
    const refused = mcpRefused[cli];
    const failed = st?.last?.ok === false && st.running !== true ? (st.last.reason?.text ?? '') : '';
    if (refused !== undefined) rows.push({ kind: 'info', key: `mcp.${cli}.refused`, label: t('set.setup.refused'), value: refused.slice(0, 120), help: refused.length > 120 ? refused.slice(0, 400) : undefined });
    else if (failed !== '') rows.push({ kind: 'info', key: `mcp.${cli}.failed`, label: t('set.mcp.failed'), value: failed.slice(0, 120), help: failed.length > 120 ? failed.slice(0, 400) : undefined });
    if (button !== null) rows.push({ kind: 'button', key: `mcp.${cli}.${button}`, label: '', title: t(`set.mcp.${button}`) });
    // Withdrawing the consent needs no CLI: offered whenever it is on, whatever else the pane says (found or not, a command running).
    if (st?.allowed === true) rows.push({ kind: 'button', key: `mcp.${cli}.disconnect`, label: '', title: t('set.mcp.disconnect') });
    // The entry is user-wide, serves the CLI outside Shelltown and outlives the app: how to remove it by hand once the app is gone.
    // In Shelltown's own sessions the consent alone gives the tools, and Disconnect stops them.
    if (st?.enabled !== false) rows.push({ kind: 'info', key: `mcp.${cli}.remove`, label: t('set.mcp.remove'), value: REMOVE[cli], help: t('set.mcp.remove_help', { cli: name }) });
    return rows;
  }
  /** Connect, reconnect or disconnect: the notch shows the commands first. A refusal is said in the pane. */
  async function mcpConnect(cli: Ai, action: 'connect' | 'disconnect' | 'reconnect'): Promise<boolean> {
    delete mcpRefused[cli];
    try { await client.request('mcp.connect', { agent: cli, action }, 30000); return true; } catch (e) {
      mcpRefused[cli] = reasonText(e) ?? t('set.mcp.not_started');
      return false;
    }
  }
  // An open Settings window shows the state again when it changes: a read ended, a command started or ended.
  client.bus.on('event', (e) => { if (e.name === 'mcp.updated') signalSettingsChanged(); });
  loadDictationLanguages(client);
  // The host reads the window again after a change made in it: only a change made elsewhere (the microphone's menu) is signalled.
  const followDictation = (): void => signalSettingsChanged();
  onDictationLanguages(followDictation);

  /** Proposes a change: nothing applies before the notch gesture. An engine refusal keeps its reason readable. */
  async function propose(params: Record<string, unknown>): Promise<boolean> {
    refusal = '';
    try { await client.request('setup.propose', params, 30000); return true; } catch (e) {
      refusal = (reasonText(e) ?? '').slice(0, 400);
      return false;
    }
  }
  /** Diagnostic data, with known keys: the native host builds the copied text itself (filtered, bounded values). No path, no secret. */
  interface DiagTool { found: boolean; version: string; source: string; place: string }
  interface DiagData { claude: DiagTool; codex: DiagTool; pathFixed: number; pathAdded: number; vars: number; terminal: string; editor: string }
  async function diagnosticData(): Promise<DiagData | null> {
    const [info, { engine }] = await Promise.all([setupInfo(), engineSettings()]);
    if (info === null) return null;
    const tool = (x: SetupTool): DiagTool => ({ found: x.found, version: x.version ?? '', source: x.source, place: x.place });
    return { claude: tool(info.claude), codex: tool(info.codex), pathFixed: FIXED_PATH_DIRS, pathAdded: info.extraPath.length, vars: (info.env ?? []).length, terminal: str(engine['open.terminal'], 'terminal'), editor: str(engine['open.editor'], '') };
  }
  /** The same summary as text, for the browser-tab modal (the native window builds it itself). */
  async function diagnostic(): Promise<string> {
    const d = await diagnosticData();
    if (d === null) return t('set.setup.not_found');
    const tool = (name: string, x: DiagTool): string => `${name}: ${x.found ? [x.version, x.place, x.source].filter((v) => v !== '').join(' ') : 'not found'}`;
    return ['Shelltown', tool('claude', d.claude), tool('codex', d.codex), `PATH: ${d.pathFixed} fixed, ${d.pathAdded} added`, `Variables: ${d.vars}`, `Terminal: ${d.terminal}`, `Editor: ${d.editor || 'none'}`].join('\n');
  }

  async function describe(): Promise<Description> {
    const [{ engine, principal }, setup, mcp] = await Promise.all([engineSettings(), setupInfo(), mcpStatus()]);
    const num = (v: unknown, d: number): number => (typeof v === 'number' && Number.isFinite(v) ? v : d);
    const bool = (v: unknown, d: boolean): boolean => (typeof v === 'boolean' ? v : d);
    const protection = client.model.protection?.state ?? 'not_installed';
    const protLabel: Record<string, string> = { not_installed: t('set.not_installed'), active: t('set.active'), inactive: t('set.inactive_settings_changed_elsewhere'), tampered: t('set.changed_by_another_program') };
    const minutes = (ms: number): string => (ms % 60000 === 0 ? t('set.min', { v: ms / 60000 }) : t('set.s', { v: ms / 1000 }));
    const msOptions = (list: number[], cur: number): Option[] => [...new Set([...list, cur])].sort((a, b) => a - b).map((v) => ({ value: String(v), label: minutes(v) }));
    const bool2 = (k: string, d: boolean): boolean => bool(engine[k], d);
    const choice = (k: string, d: string, allowed: string[]): string => { const v = str(engine[k], d); return allowed.includes(v) ? v : d; };
    const numList = (list: number[], cur: number): Option[] => [...new Set([...list, cur])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: String(n) }));
    const apps = (list: SetupApp[] | undefined, names: Record<string, string>, cur: string): Option[] => {
      const known = list ?? Object.keys(names).map((id) => ({ id, installed: id === cur }));
      return known.filter((a) => a.installed || a.id === cur).map((a) => ({ value: a.id, label: `${names[a.id] ?? a.id}${a.installed ? '' : ` ${t('set.open.not_installed')}`}` }));
    };
    const terminal = str(engine['open.terminal'], 'terminal'), editor = str(engine['open.editor'], '');
    const codex = codexPreset(engine['adapters.codex.approval'], engine['adapters.codex.sandbox']);
    const MODEL_CHOICES = (): Option[] => MODELS.map((m) => ({ value: m.value, label: m.value === '' ? t('set.new.same_as_default') : m.label }));
    const breakMs = num(engine.breakAfterMs, 90000), doneMs = num(engine.doneHoldMs, 8000);
    // Claude Code's own folder missing: the only state of the sources worth a line (the others work, or show in their pane).
    const claudeHome = client.model.adapters.find((a) => a.id === 'claude-local' && a.state === 'unavailable');
    return {
      version: 1,
      panes: [
        { id: 'general', title: t('set.general'), symbol: 'gearshape', rows: [
          { kind: 'popup', key: 'lang', label: t('set.language'), value: prefs.lang() ?? 'system', options: [{ value: 'system', label: t('set.language_system') }, ...LANGS.map((l) => ({ value: l, label: LANG_NAMES[l] }))], help: t('set.the_window_reloads_to_apply') },
          { kind: 'info', key: 'about.version', label: t('set.version'), value: t('set.version.value', { version: __SHELLTOWN_VERSION__, build: __SHELLTOWN_BUILD__ === '' ? 'dev' : __SHELLTOWN_BUILD__ }) },
          { kind: 'button', key: 'whatsnew.open', label: t('set.whats_new'), title: t('set.whats_new.show') },
          { kind: 'button', key: 'intro.replay', label: t('set.introduction'), title: t('set.replay_the_intro') },
          { kind: 'section', key: 'sec.demo', label: t('set.demo') },
          { kind: 'switch', key: 'demo', label: t('set.demo_mode'), value: client.model.demo?.active === true, help: t('set.a_simulated_city_flagged_at') },
          { kind: 'popup', key: 'demoScenario', label: t('set.demo_scenario'), value: demoScenario, options: DEMOS.map((d) => ({ value: d, label: ({ tour: t('set.guided_tour'), 'load-100-30': t('set.100_agents_30_rooms'), 'all-states': t('set.every_state'), growth: t('set.a_growing_room'), 'permission-burst': t('set.burst_of_requests'), meeting: t('set.a_meeting') } as Record<string, string>)[d] ?? d })) },
        ] },
        { id: 'office', title: t('set.office'), symbol: 'building.2', rows: [
          { kind: 'popup', key: 'ambiance', label: t('set.ambience'), value: prefs.ambiance(), options: [{ value: 'auto', label: t('set.follows_the_time') }, { value: '1b', label: t('set.morning') }, { value: '1a', label: t('set.afternoon') }, { value: '1c', label: t('set.golden_hour') }, { value: 'nuit', label: t('set.night') }], help: t('set.the_light_the_sky_and') },
          { kind: 'popup', key: 'motion', label: t('set.animations'), value: prefs.motion(), options: [{ value: 'system', label: t('set.like_the_system') }, { value: 'reduced', label: t('set.reduced') }, { value: 'full', label: t('set.full') }], help: t('set.reduced_the_camera_cuts_to') },
          { kind: 'switch', key: 'seasonal', label: t('set.seasonal'), value: prefs.seasonal(), help: t('set.seasonal.help') },
          { kind: 'button', key: 'seasonal.open', label: t('seasonal.events'), title: t('seasonal.choose') },
          { kind: 'section', key: 'sec.characters', label: t('set.sec.characters') },
          { kind: 'switch', key: 'avatar', label: t('set.walking_avatar'), value: prefs.avatar(), help: t('set.your_character_walks_to_the') },
          { kind: 'switch', key: 'assistants', label: t('set.assistants'), value: prefs.assistants(), help: t('set.assistants.help') },
          { kind: 'popup', key: 'breakAfterMs', label: t('set.break_after'), value: String(breakMs), options: msOptions([60000, 90000, 120000, 180000, 300000], breakMs), help: t('set.after_this_long_without_activity') },
          { kind: 'popup', key: 'doneHoldMs', label: t('set.celebration'), value: String(doneMs), options: msOptions([4000, 8000, 15000], doneMs), help: t('set.how_long_the_little_celebration') },
        ] },
        { id: 'alerts', title: t('set.alerts'), symbol: 'bell.badge', rows: [
          { kind: 'section', key: 'sec.sound', label: t('set.sound') },
          { kind: 'switch', key: 'sound.enabled', label: t('set.sound'), value: sound.enabled, help: t('set.sound.help') },
          { kind: 'slider', key: 'sound.volume', label: t('set.volume'), value: num(principal['sound.volume'], sound.volume), min: 0, max: 1, step: 0.05 },
          ...(['needsYou', 'finished', 'interface'] as const).map((category): Row => ({ kind: 'switch', key: `sound.${category}`, label: t(`set.sound.${category}`), value: bool(principal[`sound.${category}`], true) })),
          { kind: 'popup', key: 'sound.pick', label: t('set.sound.pick'), value: soundPick, options: SOUND_NAMES.map((name) => ({ value: name, label: t(`set.sound.${name}_preview`) })) },
          { kind: 'button', key: 'sound.preview', label: '', title: t('set.sound.preview') },
          { kind: 'section', key: 'sec.notch', label: t('set.notch') },
          { kind: 'switch', key: 'notify.notch', label: t('set.sessions_started_elsewhere'), value: bool(principal['notify.notch'], true), help: t('set.their_permission_requests_open_in') },
          { kind: 'popup', key: 'notch.screen', label: t('set.show_notch_on'), value: str(principal['notch.screen'], 'all'), options: [{ value: 'all', label: t('set.notch_on_all') }, { value: 'shelltown', label: t('set.notch_on_shelltown') }, { value: 'main', label: t('set.notch_on_main') }, { value: 'builtin', label: t('set.notch_on_builtin') }], help: t('set.notch_on_help') },
          { kind: 'info', key: 'protection.state', label: t('set.protection'), value: protLabel[protection] ?? protection, help: t('set.the_hook_that_lets_you') },
          protection === 'not_installed' || protection === 'tampered'
            ? { kind: 'button', key: 'protection.install', label: '', title: t('set.install_protection') }
            : { kind: 'button', key: 'protection.uninstall', label: '', title: t('set.remove_protection') },
        ] },
        // One pane per CLI, in its own words (issue #73). A permissive starting mode waits for the notch: the popup shows the mode in
        // place until it is confirmed there.
        { id: 'claude', title: t('set.setup.claude'), symbol: 'sparkles', rows: [
          ...cliRows('claude', setup),
          ...(claudeHome === undefined ? [] : [{ kind: 'info', key: 'claude.home', label: t('set.claude_home'), value: (claudeHome.reason?.text ?? t('set.setup.not_found')).slice(0, 120) } satisfies Row]),
          { kind: 'section', key: 'sec.claude.new', label: t('set.sec.new_conversations') },
          { kind: 'popup', key: 'defaults.permissionMode', label: t('set.new.permission'), value: choice('defaults.permissionMode', 'auto', [...CLAUDE_MODES]), options: CLAUDE_MODES.map((m) => ({ value: m, label: t(modeLabel(m)) })), help: t('set.new.permission_help') },
          // "Allow skipping permissions" (issue 143): turned on through the notch only, off at once for the next launches.
          { kind: 'switch', key: 'defaults.allowBypass', label: t('set.allow_bypass'), value: bool(engine['defaults.allowBypass'], false), help: t('set.allow_bypass_help') },
          { kind: 'popup', key: 'model.default', label: t('panel.default_model'), value: prefs.defaultModel(), options: MODELS.map((m) => ({ value: m.value, label: m.value === '' ? t('set.claude_code_s_own') : m.label })) },
          { kind: 'popup', key: 'effort.default', label: t('panel.default_effort'), value: prefs.defaultEffort(), options: EFFORTS.map((e) => ({ value: e, label: e === '' ? t('set.claude_code_s_own') : ({ low: t('set.low'), medium: t('set.medium_2'), high: t('set.high_2'), xhigh: t('set.extra_high'), max: t('set.max') } as Record<string, string>)[e] ?? e })), help: t('set.preselected_in_new_session') },
          { kind: 'switch', key: 'claude.focusView', label: t('set.focus_view'), value: bool(engine['claude.focusView'], false), help: t('set.focus_view_help') },
          // Remote Control for the conversations Shelltown launches or resumes (on by default); one conversation's own choice wins.
          { kind: 'switch', key: 'claude.remoteControl', label: t('set.remote_control'), value: bool(engine['claude.remoteControl'], true), help: t('set.remote_control_help') },
          // Listed in the Claude app (issue 103): turned on through the notch only, off at once.
          { kind: 'info', key: 'desktop.state', label: t('set.desktop_list'), value: bool(engine['claude.listInDesktop'], false) ? t('set.desktop_list.on') : t('set.desktop_list.off'), help: t('set.desktop_list.help') },
          { kind: 'button', key: bool(engine['claude.listInDesktop'], false) ? 'desktop.off' : 'desktop.on', label: '', title: t(bool(engine['claude.listInDesktop'], false) ? 'set.desktop_list.stop' : 'set.desktop_list.start') },
          ...mcpRows('claude', mcp),
        ] },
        { id: 'codex', title: t('set.setup.codex'), symbol: 'chevron.left.forwardslash.chevron.right', rows: [
          { kind: 'switch', key: 'adapters.codex.enabled', label: t('set.codex_on'), value: bool(engine['adapters.codex.enabled'], true), help: t('set.codex_help') },
          ...cliRows('codex', setup),
          { kind: 'section', key: 'sec.codex.new', label: t('set.sec.new_conversations') },
          { kind: 'popup', key: 'defaults.codexMode', label: t('set.new.codex_mode'), value: codex, options: [...CODEX_PRESETS, ...(codex === 'custom' ? ['custom' as const] : [])].map((m) => ({ value: m, label: t(modeLabel(m)) })), help: t('set.new.codex_mode_help') },
          ...mcpRows('codex', mcp),
        ] },
        { id: 'conversations', title: t('set.conversations'), symbol: 'bubble.left.and.text.bubble.right', rows: [
          { kind: 'switch', key: 'defaults.worktree', label: t('set.new.worktree'), value: bool2('defaults.worktree', false), help: t('set.new.worktree_help') },
          // The terminals' font: the fonts this Mac has (conversation/term-font.ts), as the status bar's "Aa" offers them.
          { kind: 'section', key: 'sec.terminal', label: t('set.sec.terminal') },
          { kind: 'popup', key: 'term.font', label: t('set.term_font'), value: termFonts().some((f) => f.id === prefs.termFont()) ? prefs.termFont() : '', options: [{ value: '', label: t('set.term_font_default', { font: defaultFontName() }) }, ...termFonts().map((f) => ({ value: f.id, label: f.name }))], help: t('set.term_font_help') },
          { kind: 'popup', key: 'term.size', label: t('set.term_size'), value: String(prefs.termFontSize() === 0 ? 0 : fontSize(prefs.termFontSize())), options: [{ value: '0', label: t('set.term_size_default') }, ...TERM_SIZES.map((n) => ({ value: String(n), label: `${n} px` }))] },
          ...dictationRows(),
          { kind: 'popup', key: 'open.terminal', label: t('set.open.terminal'), value: terminal, options: apps(setup?.terminals, TERMINAL_NAMES, terminal), help: t('set.open.help') },
          { kind: 'popup', key: 'open.editor', label: t('set.open.editor'), value: editor, options: [{ value: '', label: t('set.open.none') }, ...apps(setup?.editors, EDITOR_NAMES, editor)] },
          { kind: 'section', key: 'sec.together', label: t('set.sec.together') },
          { kind: 'popup', key: 'defaults.discussionModel', label: t('set.new.discussion_model'), value: choice('defaults.discussionModel', '', ['', 'haiku', 'sonnet', 'opus']), options: MODEL_CHOICES() },
          { kind: 'popup', key: 'defaults.meetingModel', label: t('set.new.meeting_model'), value: choice('defaults.meetingModel', '', ['', 'haiku', 'sonnet', 'opus']), options: MODEL_CHOICES() },
          { kind: 'popup', key: 'meetings.maxAgents', label: t('set.new.meeting_agents'), value: String(num(engine['meetings.maxAgents'], 4)), options: numList([2, 3, 4], num(engine['meetings.maxAgents'], 4)), help: t('set.new.meeting_help') },
          { kind: 'popup', key: 'meetings.maxTurns', label: t('set.new.meeting_max_turns'), value: String(num(engine['meetings.maxTurns'], 24)), options: numList([6, 12, 18, 24], num(engine['meetings.maxTurns'], 24)) },
          { kind: 'popup', key: 'meetings.defaultTurns', label: t('set.new.meeting_turns'), value: String(num(engine['meetings.defaultTurns'], 12)), options: numList([4, 8, 12, 16, 24], num(engine['meetings.defaultTurns'], 12)) },
          { kind: 'section', key: 'sec.shown', label: t('set.vis') },
          { kind: 'switch', key: 'visibility.followDesktop', label: t('set.vis.desktop'), value: bool2('visibility.followDesktop', true), help: t('set.vis.desktop_help') },
          { kind: 'switch', key: 'visibility.terminal', label: t('set.vis.terminal'), value: bool2('visibility.terminal', true), help: t('set.vis.terminal_help') },
          { kind: 'switch', key: 'visibility.otherInstance', label: t('set.vis.other'), value: bool2('visibility.otherInstance', false), help: t('set.vis.other_help') },
          { kind: 'switch', key: 'visibility.tempScripts', label: t('set.vis.temp'), value: bool2('visibility.tempScripts', false), help: t('set.vis.temp_help') },
        ] },
        { id: 'advanced', title: t('set.advanced'), symbol: 'wrench.and.screwdriver', rows: advancedRows(setup) },
        { id: 'environment', title: t('set.env'), symbol: 'terminal', rows: envRows(setup) },
      ],
    };
  }

  async function engineSet(scope: 'engine' | 'principal', key: string, value: unknown): Promise<boolean> {
    try {
      const r = await client.request<{ applied: Settings }>('settings.set', { scope, values: { [key]: value } });
      return key in (r.applied ?? {});
    } catch { return false; }
  }

  /** A default mode: applied, or (a permissive one) waiting for its native gesture on the notch, which says what it allows. Once
   *  the notch answers, the window shows the pane again with what the engine now holds. */
  async function modeSet(values: Settings, pane: SettingsPaneId): Promise<boolean> {
    try {
      const r = await client.request<{ applied?: Settings; gestures?: { id: string }[] }>('settings.set', { scope: 'engine', values });
      const gestures = r.gestures ?? [];
      if (gestures.length > 0) waitForNotch(new Set(gestures.map((g) => g.id)), pane);
      return gestures.length > 0 || Object.keys(values).every((k) => k in (r.applied ?? {}));
    } catch { return false; }
  }
  function waitForNotch(ids: Set<string>, pane: SettingsPaneId): void {
    const off = client.bus.on('event', (e) => {
      if (e.name !== 'gesture.updated') return;
      const g = (e.data as { gesture?: { id: string; state: string } }).gesture;
      if (g === undefined || !ids.has(g.id) || g.state === 'pending') return;
      off();
      deps.events.emit('open-settings', { pane });
    });
  }

  /** A validated text field: a typed path goes out as a proposal (the notch gesture shows the exact path), a variable as a draft. */
  async function setField(key: string, text: string): Promise<{ ok: boolean }> {
    if (key === 'setup.env.name') { draft.name = text.slice(0, 64); return { ok: true }; }
    if (key === 'setup.env.value') { draft.value = text.slice(0, 1024); return { ok: true }; }
    if (text === '') return { ok: true };
    if (key === 'setup.claude.path') return { ok: await propose({ claudePath: text }) };
    if (key === 'setup.codex.path') return { ok: await propose({ codexPath: text }) };
    const info = await setupInfo();
    if (info === null) return { ok: false };
    return { ok: await propose({ extraPath: [...info.extraPath.map((d) => d.id), text] }) };
  }

  async function set(key: string, value: unknown): Promise<{ ok: boolean; refresh?: boolean }> {
    if (key.startsWith('setup.dir.') && typeof value === 'boolean') {
      const info = await setupInfo();
      if (info === null) return { ok: false };
      const id = key.slice('setup.dir.'.length);
      const ids = info.extraPath.map((d) => d.id).filter((d) => d !== id);
      return { ok: await propose({ extraPath: value ? [...ids, id] : ids }) };
    }
    // One seasonal event ticked or unticked (Settings › Office › Choose the events…).
    if (key.startsWith('seasonal.') && typeof value === 'boolean') {
      const id = key.slice('seasonal.'.length);
      if (!EVENTS.some((e) => e.id === id)) return { ok: false };
      const off = new Set(prefs.seasonalOff());
      if (value) off.delete(id); else off.add(id);
      prefs.setSeasonalOff([...off]); world.refreshSeason();
      return { ok: true };
    }
    if (typeof value === 'string' && key.startsWith('setup.') && (key.endsWith('.path') || key === 'setup.dir.add' || key === 'setup.env.name' || key === 'setup.env.value')) return setField(key, value.trim());
    switch (key) {
      case 'lang': {
        if (value !== 'system' && !isLang(value)) return { ok: false };
        prefs.setLang(value === 'system' ? '' : value);
        signalLanguage(value);
        void engineSet('principal', 'locale', value === 'system' ? detectLang() : value);
        setTimeout(() => location.reload(), 150);
        return { ok: true };
      }
      case 'term.font': if (value === '' || (typeof value === 'string' && termFonts().some((f) => f.id === value))) { setTermFont(value); return { ok: true }; } return { ok: false };
      case 'dictation.locale': if (value === '' || (typeof value === 'string' && dictationLanguages().some((l) => l.id === value))) { setDictationLocale(value, followDictation); return { ok: true }; } return { ok: false };
      case 'term.size': { const n = Number(value); if (n === 0 || TERM_SIZES.includes(n)) { setTermFont(prefs.termFont(), n); return { ok: true }; } return { ok: false }; }
      case 'avatar': if (typeof value === 'boolean') { prefs.setAvatar(value); world.setAvatar(value); return { ok: true }; } return { ok: false };
      case 'assistants': if (typeof value === 'boolean') { prefs.setAssistants(value); world.setAssistants(value); return { ok: true }; } return { ok: false };
      case 'seasonal': if (typeof value === 'boolean') { prefs.setSeasonal(value); world.refreshSeason(); return { ok: true }; } return { ok: false };
      case 'demo': return { ok: value === true ? await deps.startDemo(demoScenario) : (await deps.stopDemo(), true) };
      case 'demoScenario': if (typeof value === 'string' && DEMOS.includes(value)) { demoScenario = value; return { ok: true, refresh: false }; } return { ok: false };
      case 'sound.pick': { const cue = SOUND_NAMES.find((name) => name === value); if (cue === undefined) return { ok: false }; soundPick = cue; return { ok: true, refresh: false }; }
      case 'ambiance': if (value === 'auto' || value === '1b' || value === '1a' || value === '1c' || value === 'nuit') { prefs.setAmbiance(value); world.refreshLook(); return { ok: true }; } return { ok: false };
      case 'motion': if (value === 'system' || value === 'reduced' || value === 'full') { prefs.setMotion(value); void engineSet('principal', 'motion.mode', value); return { ok: true }; } return { ok: false };
      case 'sound.enabled': if (typeof value === 'boolean') { await sound.set(value); return { ok: await engineSet('principal', key, value) }; } return { ok: false };
      case 'sound.needsYou': case 'sound.finished': case 'sound.interface': {
        if (typeof value !== 'boolean') return { ok: false };
        const category = key.slice(6) as 'needsYou' | 'finished' | 'interface';
        const ok = await engineSet('principal', key, value);
        if (ok) sound.categories[category] = value;
        return { ok };
      }
      case 'sound.volume': if (typeof value === 'number' && value >= 0 && value <= 1) { sound.setVolume(value); return { ok: await engineSet('principal', key, Math.round(value * 100) / 100) }; } return { ok: false };
      case 'model.default': if (typeof value === 'string' && MODELS.some((m) => m.value === value)) { prefs.setDefaultModel(value); return { ok: true }; } return { ok: false };
      case 'effort.default': if (typeof value === 'string' && EFFORTS.includes(value)) { prefs.setDefaultEffort(value); return { ok: true }; } return { ok: false };
      case 'defaults.allowBypass': return { ok: typeof value === 'boolean' && await modeSet({ [key]: value }, 'claude') };
      case 'defaults.permissionMode': return { ok: typeof value === 'string' && (CLAUDE_MODES as readonly string[]).includes(value) && await modeSet({ [key]: value }, 'claude') };
      case 'defaults.codexMode': {
        // A pair that is no preset (set elsewhere) shows as Custom: choosing it again keeps it.
        if (value === 'custom') return { ok: true };
        const preset = CODEX_PRESETS.find((p) => p === value);
        if (preset === undefined) return { ok: false };
        const { approval, sandbox } = codexPair(preset);
        return { ok: await modeSet({ 'adapters.codex.approval': approval, 'adapters.codex.sandbox': sandbox }, 'codex') };
      }
      default: break;
    }
    if (ENGINE_KEYS.has(key)) {
      const v = typeof value === 'string' && /^\d+$/.test(value) ? Number(value) : value;
      return { ok: await engineSet('engine', key, v) };
    }
    if (PRINCIPAL_KEYS.has(key)) return { ok: await engineSet('principal', key, value) };
    return { ok: false };
  }

  async function action(name: string): Promise<{ ok: boolean }> {
    if (name === 'sound.preview') { await sound.preview(soundPick); return { ok: true }; }
    if (name === 'intro.replay') { deps.replayIntro(); return { ok: true }; }
    if (name === 'whatsnew.open') { deps.openWhatsNew(); return { ok: true }; }
    if (name === 'seasonal.open') { deps.openSeasons(); return { ok: true }; }
    if (name === 'setup.env.add') {
      if (draft.name === '' && draft.value === '') return { ok: true };
      const ok = await propose({ envSet: [{ name: draft.name, value: draft.value }] });
      if (ok) { draft.name = ''; draft.value = ''; }
      return { ok };
    }
    if (name.startsWith('gh.stop.')) {
      const id = name.slice('gh.stop.'.length);
      const target = ghProjects().find((p) => p.id === id);
      if (target === undefined) return { ok: false };
      try { await client.request('project.requestGhAccess', { projectId: target.id, enabled: false }); return { ok: true }; } catch { return { ok: false }; }
    }
    if (name.startsWith('setup.env.rm.')) {
      const names = ((await setupInfo())?.env ?? []).map((v) => v.name);
      const wanted = name.slice('setup.env.rm.'.length);
      const target = names.find((n) => n === wanted);
      return { ok: target === undefined ? false : await propose({ envRemove: [target] }) };
    }
    // "Show in Finder" is a gesture of the native window itself; here, nothing to do in a tab.
    if (name === 'diag.reveal') return { ok: true };
    if (name === 'diag.copy') { try { await navigator.clipboard.writeText(await diagnostic()); } catch { /* the native host copies by itself */ } return { ok: true }; }
    if (name === 'desktop.on' || name === 'desktop.off') {
      try { await client.request('claude.desktopListing', { on: name === 'desktop.on' }, 30000); return { ok: true }; } catch { return { ok: false }; }
    }
    const mcp = /^mcp\.(claude|codex)\.(connect|disconnect|reconnect)$/.exec(name);
    if (mcp !== null) return { ok: await mcpConnect(mcp[1] as Ai, mcp[2] as 'connect' | 'disconnect' | 'reconnect') };
    if (name === 'setup.claude.auto') return { ok: await propose({ claudePath: '' }) };
    if (name === 'setup.codex.auto') return { ok: await propose({ codexPath: '' }) };
    if (name !== 'protection.install' && name !== 'protection.uninstall') return { ok: false };
    try { await client.request('protection.request', { action: name === 'protection.install' ? 'install' : 'uninstall' }, 30000); return { ok: true }; } catch { return { ok: false }; }
  }

  return { describe, set, action, diagnostic, diagnosticData };
}

/** Makes the single description available to the page, and to the native host that calls it through callAsyncJavaScript. */
export function installNativeSettings(deps: NativeSettingsDeps): void {
  const api = createSettings(deps);
  current = api;
  const w = window as unknown as Record<string, unknown>;
  // The native host also reads the requested panel (`focus`), once.
  w.__shelltownSettingsGet = async (): Promise<Description> => {
    const d = await api.describe();
    if (focusPane !== null) { const f = focusPane; focusPane = null; return { ...d, focus: f }; }
    return d;
  };
  w.__shelltownSettingsSet = api.set;
  w.__shelltownSettingsAction = api.action;
  w.__shelltownSettingsDiagnostic = api.diagnosticData;
}
