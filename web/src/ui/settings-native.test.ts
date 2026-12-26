import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Client } from '../core/client.ts';
import type { PixelWorld } from '../pixel/world.ts';
import type { SoundEngine } from '../sound/engine.ts';
import { createSettings, type Description, type Row } from './settings-native.ts';
import { prefs } from '../core/prefs.ts';

const calls: string[] = [];
const proposals: Record<string, unknown>[] = [];
const gh: Record<string, unknown>[] = [];
/** What `mcp.connect` received. */
const mcp: Record<string, unknown>[] = [];
/** What `mcp.status` received, and what Codex's line says beyond its defaults. */
const mcpReads: Record<string, unknown>[] = [];
let mcpCodex: Record<string, unknown> = {};
let refuse: string | null = null;
/** What `settings.set` received, and whether the engine answers with a native gesture instead of applying (a permissive default). */
const sets: Record<string, unknown>[] = [];
let gesture = false;
let notchListeners = 0;
/** How many session variables the engine says it keeps. */
let envCount = 1;
/** Why the `claude` found cannot be used, when the engine says so (`setup.get`). */
let claudeProblem: string | null = null;
const client = {
  bus: { on: () => { notchListeners++; return () => { notchListeners--; }; } },
  model: { demo: null, protection: null, projects: new Map([['prj_1', { id: 'prj_1', name: 'november', ghRead: true }], ['prj_2', { id: 'prj_2', name: 'other' }]]), adapters: [{ id: 'claude-local', state: 'active', experimental: false, testedForReal: true, reason: null }] },
  request: async (method: string, params?: Record<string, unknown>) => {
    calls.push(method);
    if (method === 'project.requestGhAccess') gh.push(params ?? {});
    // Shelltown's MCP server: connected to Codex, not to Claude Code; a connection waits for its gesture on the notch.
    if (method === 'mcp.status') {
      mcpReads.push(params ?? {});
      const cli = { enabled: true, found: true, reading: false, running: false, last: null, setup: true };
      return { status: { claude: { ...cli, connected: 'no', allowed: false }, codex: { ...cli, connected: 'yes', allowed: true, ...mcpCodex } } };
    }
    if (method === 'mcp.connect') { mcp.push(params ?? {}); return { status: 'needs_gesture', gesture: { id: 'ges_2', kind: 'mcp_connect', state: 'pending' } }; }
    if (method === 'settings.set') {
      sets.push(params ?? {});
      if (gesture) return { applied: {}, rejected: [], gestures: [{ id: 'ges_1', kind: 'default_mode', state: 'pending' }] };
    }
    if (method === 'setup.propose') {
      proposals.push(params ?? {});
      if (refuse !== null) throw new Error(JSON.stringify({ code: 'bad_request', reason: { code: 'x', text: refuse } }));
    }
    return method === 'settings.get' ? { engine: {}, principal: {} } : method === 'setup.get' ? { setup: { claude: { found: true, version: '2.1.292', source: 'setting', place: 'custom', ...(claudeProblem === null ? {} : { problem: { code: 'setup.claude_unsigned', text: claudeProblem } }) }, codex: { found: false, version: null, source: 'absent', place: 'unknown' }, extraPath: [{ id: 'dir_000000000001', label: 'fnm', node: true }], suggested: [{ id: 'dir_000000000002', label: 'volta', node: true }],
      env: Array.from({ length: envCount }, (_, i) => ({ name: i === 0 ? 'MY_FLAG' : `VAR_${i}` })), terminals: [{ id: 'terminal', installed: true }, { id: 'iterm', installed: false }], editors: [{ id: 'zed', installed: true }], refusal: null } } : { applied: new Proxy({}, { has: () => true }) };
  },
} as unknown as Client;
const world = { setAvatar: () => undefined, setAssistants: () => undefined, refreshLook: () => undefined, refreshSeason: () => undefined } as unknown as PixelWorld;
const sound = { enabled: false, volume: 0.5, set: async () => undefined, setVolume: () => undefined, categories: { needsYou: true, finished: true, interface: false }, preview: async () => undefined } as unknown as SoundEngine;
const events = { emit: () => undefined } as never;
const api = createSettings({ client, world, sound, events, startDemo: async () => true, stopDemo: async () => undefined, replayIntro: () => undefined, openWhatsNew: () => undefined, openSeasons: () => undefined });
const rowsOf = (d: Description): Row[] => d.panes.flatMap((p) => p.rows);

describe('settings: a single description', () => {
  beforeEach(() => { vi.useFakeTimers(); calls.length = 0; proposals.length = 0; sets.length = 0; refuse = null; gesture = false; });
  afterEach(() => { vi.useRealTimers(); });

  it('every key exists in one place only', async () => {
    const keys = rowsOf(await api.describe()).map((r) => r.key);
    expect(new Set(keys).size).toBe(keys.length);
  });

  it('every editable row has its handling in set() or action()', async () => {
    for (const row of rowsOf(await api.describe())) {
      if (row.kind === 'info' || row.kind === 'section') continue;
      if (row.kind === 'button') { expect((await api.action(row.key)).ok, row.key).toBe(true); continue; }
      const value = row.kind === 'popup' ? row.options[row.options.length - 1].value : row.kind === 'switch' ? !row.value : row.value;
      expect((await api.set(row.key, value)).ok, row.key).toBe(true);
    }
  });

  it('Shelltown\'s MCP server: its state in each CLI\'s pane, and the button that asks the notch to connect or disconnect it', async () => {
    mcp.length = 0;
    const d = await api.describe();
    const pane = (id: string): Row[] => d.panes.find((p) => p.id === id)?.rows ?? [];
    expect(pane('claude').find((r) => r.key === 'mcp.claude.state')).toMatchObject({ kind: 'info', value: 'Not connected' });
    expect(pane('claude').some((r) => r.key === 'mcp.claude.connect')).toBe(true);
    expect(pane('codex').find((r) => r.key === 'mcp.codex.state')).toMatchObject({ value: 'Connected' });
    expect(pane('codex').some((r) => r.key === 'mcp.codex.disconnect')).toBe(true);
    expect((await api.action('mcp.claude.connect')).ok).toBe(true);
    expect((await api.action('mcp.codex.disconnect')).ok).toBe(true);
    expect(mcp).toEqual([{ agent: 'claude', action: 'connect' }, { agent: 'codex', action: 'disconnect' }]);
    expect((await api.action('mcp.other.connect')).ok).toBe(false);
    // Settings reads the CLIs' files when it describes its panes.
    expect(mcpReads.every((p) => p.read === true)).toBe(true);
  });

  it('the MCP row says what is running, what failed and what is off, with the one button the state calls for', async () => {
    const codexRows = async (): Promise<Row[]> => (await api.describe()).panes.find((p) => p.id === 'codex')?.rows ?? [];
    const buttons = (rows: Row[]): string[] => rows.filter((r) => r.kind === 'button' && r.key.startsWith('mcp.')).map((r) => r.key);
    mcpCodex = { running: true, allowed: false };
    let rows = await codexRows();
    expect(rows.find((r) => r.key === 'mcp.codex.state')).toMatchObject({ value: 'Running the command…' });
    expect(buttons(rows)).toEqual([]);
    // The consent can always be withdrawn: while a command runs, with the CLI missing or Codex turned off.
    for (const state of [{ running: true }, { found: false }, { enabled: false, found: false }, { connected: 'elsewhere' }]) {
      mcpCodex = { allowed: true, ...state };
      expect(buttons(await codexRows()), JSON.stringify(state)).toEqual(['mcp.codex.disconnect']);
    }
    mcpCodex = { allowed: false, found: false };
    expect(buttons(await codexRows())).toEqual([]);
    mcpCodex = { allowed: false, last: { action: 'connect', ok: false, reason: { code: 'mcp.cli_failed', text: 'The command failed.' }, at: 1 } };
    rows = await codexRows();
    expect(rows.find((r) => r.key === 'mcp.codex.state')).toMatchObject({ value: 'Off: Connect lets it in' });
    expect(rows.find((r) => r.key === 'mcp.codex.failed')).toMatchObject({ value: 'The command failed.' });
    expect(rows.some((r) => r.key === 'mcp.codex.connect')).toBe(true);
    mcpCodex = { connected: 'other' };
    rows = await codexRows();
    expect(rows.find((r) => r.key === 'mcp.codex.state')).toMatchObject({ value: 'Connected from another location of Shelltown' });
    expect(buttons(rows)).toEqual(['mcp.codex.reconnect', 'mcp.codex.disconnect']);
    mcpCodex = { enabled: false, found: false };
    rows = await codexRows();
    expect(rows.find((r) => r.key === 'mcp.codex.state')).toMatchObject({ value: 'Codex is turned off above' });
    mcpCodex = {};
  });

  it('seasonal decorations: one switch for all in Appearance, each event ticked or unticked by its own key', async () => {
    const rows = rowsOf(await api.describe());
    expect(rows.find((r) => r.key === 'seasonal')?.kind).toBe('switch');
    expect(rows.find((r) => r.key === 'seasonal.open')?.kind).toBe('button');
    expect((await api.set('seasonal.halloween', false)).ok).toBe(true);
    expect(prefs.seasonalOff()).toContain('halloween');
    expect((await api.set('seasonal.halloween', true)).ok).toBe(true);
    expect(prefs.seasonalOff()).not.toContain('halloween');
    expect((await api.set('seasonal.not-an-event', false)).ok).toBe(false);
    expect((await api.set('seasonal.snow', 'off')).ok).toBe(false);
  });

  it('the projects whose pull requests may be read with gh are listed, and withdrawing is immediate', async () => {
    gh.length = 0;
    const rows = rowsOf(await api.describe()).filter((r) => r.key.startsWith('gh.'));
    expect(rows.map((r) => r.key)).toEqual(['gh.stop.prj_1']);
    expect(rows[0]?.label).toContain('november');
    // Another project allowed between the display and the click, listed before it: the click still withdraws the one it showed.
    const projects = (client.model as unknown as { projects: Map<string, unknown> }).projects;
    projects.set('prj_0', { id: 'prj_0', name: 'alpha', ghRead: true });
    try {
      expect((await api.action('gh.stop.prj_1')).ok).toBe(true);
    } finally {
      projects.delete('prj_0');
    }
    expect(gh).toEqual([{ projectId: 'prj_1', enabled: false }]);
    expect((await api.action('gh.stop.prj_2')).ok).toBe(false);
    expect((await api.action('gh.stop.0')).ok).toBe(false);
  });

  it('the notch shows on every screen until a single one is chosen, the first choice of its menu', async () => {
    const row = rowsOf(await api.describe()).find((r) => r.key === 'notch.screen');
    expect(row?.kind === 'popup' && row.value).toBe('all');
    expect(row?.kind === 'popup' && row.options.map((o) => o.value)).toEqual(['all', 'shelltown', 'main', 'builtin']);
  });

  it('an unknown key is refused', async () => {
    expect((await api.set('inconnue', 1)).ok).toBe(false);
    expect((await api.action('inconnue')).ok).toBe(false);
  });

  it('there is no chat to set up any more: no Chat pane, no "run in" choice', async () => {
    const d = await api.describe();
    expect(d.panes.map((p) => p.id as string)).not.toContain('chat');
    expect(d.panes.flatMap((p) => p.rows.map((r) => r.key))).not.toContain('sessions.runIn');
  });

  it('a CLI found but that cannot be used says so on its row, with why and what to do in the help', async () => {
    const row = async (): Promise<Row | undefined> => rowsOf(await api.describe()).find((r) => r.key === 'setup.claude');
    const valueOf = (r: Row | undefined): unknown => (r !== undefined && 'value' in r ? r.value : '');
    expect(valueOf(await row())).toContain('2.1.292');
    claudeProblem = 'Not the signed Claude Code program: install it with its native installer.';
    try {
      const shown = await row();
      expect(shown).toMatchObject({ kind: 'info', help: claudeProblem });
      expect(valueOf(shown)).not.toContain('2.1.292');
    } finally {
      claudeProblem = null;
    }
  });

  it('a typed path goes out as a proposal (never saved directly), an empty field changes nothing', async () => {
    expect((await api.set('setup.claude.path', '  /opt/x/claude ')).ok).toBe(true);
    expect((await api.set('setup.codex.path', '/opt/x/codex')).ok).toBe(true);
    expect((await api.set('setup.dir.add', '/opt/x/bin')).ok).toBe(true);
    expect(proposals).toEqual([{ claudePath: '/opt/x/claude' }, { codexPath: '/opt/x/codex' }, { extraPath: ['dir_000000000001', '/opt/x/bin'] }]);
    proposals.length = 0;
    expect((await api.set('setup.claude.path', '   ')).ok).toBe(true);
    expect(proposals).toEqual([]);
    expect(calls).not.toContain('settings.set');
  });

  it('a variable is entered in two fields then proposed; the value comes back in no row nor in the summary', async () => {
    await api.set('setup.env.name', 'MY_TOKEN');
    await api.set('setup.env.value', 'valeur-secrete-xyz');
    const d = await api.describe();
    const env = d.panes.find((p) => p.id === 'environment');
    expect(JSON.stringify(d)).not.toContain('valeur-secrete');
    expect(env?.rows.find((r) => r.key === 'setup.env.value')).toMatchObject({ kind: 'field', secure: true, value: '' });
    expect(env?.rows.some((r) => r.key === 'setup.env.rm.MY_FLAG')).toBe(true);
    expect((await api.action('setup.env.add')).ok).toBe(true);
    expect(proposals).toEqual([{ envSet: [{ name: 'MY_TOKEN', value: 'valeur-secrete-xyz' }] }]);
    // Draft emptied after sending.
    expect((await api.action('setup.env.add')).ok).toBe(true);
    expect(proposals.length).toBe(1);
    expect((await api.action('setup.env.rm.MY_FLAG')).ok).toBe(true);
    expect(proposals[1]).toEqual({ envRemove: ['MY_FLAG'] });
    // A name no longer kept (or an index, the old key) removes nothing.
    expect((await api.action('setup.env.rm.GONE')).ok).toBe(false);
    expect((await api.action('setup.env.rm.0')).ok).toBe(false);
    expect(proposals.length).toBe(2);
    expect((await api.diagnostic()).toLowerCase()).not.toContain('my_flag');
  });

  it('the engine refusal is shown in the panel, with its reason', async () => {
    refuse = 'This variable is refused';
    await api.set('setup.env.name', 'ANTHROPIC_API_KEY');
    await api.set('setup.env.value', 'x');
    expect((await api.action('setup.env.add')).ok).toBe(false);
    const rows = (await api.describe()).panes.find((p) => p.id === 'environment')?.rows ?? [];
    expect(rows.find((r) => r.key === 'setup.refusal')).toMatchObject({ kind: 'info', value: 'This variable is refused' });
  });

  it('terminal, editor, defaults and visibility go through the engine settings, with the values of the list', async () => {
    const d = await api.describe();
    const pane = (id: string) => d.panes.find((p) => p.id === id)?.rows ?? [];
    const terminal = pane('conversations').find((r) => r.key === 'open.terminal');
    const editor = pane('conversations').find((r) => r.key === 'open.editor');
    expect(terminal?.kind === 'popup' && terminal.options.map((o) => o.value)).toEqual(['terminal']);
    expect(editor?.kind === 'popup' && editor.options.map((o) => o.value)).toEqual(['', 'zed']);
    const perm = pane('claude').find((r) => r.key === 'defaults.permissionMode');
    expect(perm?.kind === 'popup' && perm.options.map((o) => o.value)).toEqual(['manual', 'acceptEdits', 'plan', 'auto', 'bypassPermissions']);
    const shown = pane('conversations').map((r) => r.key);
    expect(shown.slice(shown.indexOf('sec.shown') + 1)).toEqual(['visibility.followDesktop', 'visibility.terminal', 'visibility.otherInstance', 'visibility.tempScripts']);
    expect((await api.set('meetings.maxAgents', '3')).ok).toBe(true);
    expect((await api.set('visibility.terminal', false)).ok).toBe(true);
    expect(calls.filter((c) => c === 'settings.set').length).toBe(2);
  });

  it('one picker per CLI: Codex\'s presets write its approval and sandbox together, and a permissive one waits for the notch', async () => {
    // Listeners other rows left waiting (an MCP connection waits for the CLI's result) are not this test's.
    const listening = notchListeners;
    const d = await api.describe();
    const rows = d.panes.find((p) => p.id === 'codex')?.rows ?? [];
    const codex = rows.find((r) => r.key === 'defaults.codexMode');
    expect(codex?.kind === 'popup' && codex.options.map((o) => o.value)).toEqual(['read-only', 'workspace', 'full-access', 'custom']);
    expect(codex?.kind === 'popup' && codex.value).toBe('custom');
    expect(rows.some((r) => r.key.startsWith('adapters.codex.approval') || r.key.startsWith('adapters.codex.sandbox'))).toBe(false);
    expect((await api.set('defaults.codexMode', 'read-only')).ok).toBe(true);
    expect(sets.at(-1)).toEqual({ scope: 'engine', values: { 'adapters.codex.approval': 'on-request', 'adapters.codex.sandbox': 'read-only' } });
    gesture = true;
    expect((await api.set('defaults.permissionMode', 'bypassPermissions')).ok).toBe(true);
    expect(sets.at(-1)).toEqual({ scope: 'engine', values: { 'defaults.permissionMode': 'bypassPermissions' } });
    // "Allow skipping permissions" (issue 143): a switch, confirmed on the notch like a permissive default.
    expect((await api.set('defaults.allowBypass', true)).ok).toBe(true);
    expect(sets.at(-1)).toEqual({ scope: 'engine', values: { 'defaults.allowBypass': true } });
    expect((await api.set('defaults.codexMode', 'full-access')).ok).toBe(true);
    expect(sets.at(-1)).toEqual({ scope: 'engine', values: { 'adapters.codex.approval': 'never', 'adapters.codex.sandbox': 'danger-full-access' } });
    expect(notchListeners - listening).toBe(3);
    expect((await api.set('defaults.codexMode', 'anything')).ok).toBe(false);
    expect((await api.set('defaults.permissionMode', 'dontAsk')).ok).toBe(false);
    expect((await api.set('defaults.allowBypass', 'yes')).ok).toBe(false);
  });

  it('eight panes, by what a person wants to do, and no row that changes nothing', async () => {
    const d = await api.describe();
    expect(d.panes.map((p) => p.id)).toEqual(['general', 'office', 'alerts', 'claude', 'codex', 'conversations', 'advanced', 'environment']);
    const keys = rowsOf(d).map((r) => r.key);
    expect(keys).not.toContain('quality');
    expect(keys.some((k) => k.startsWith('source.'))).toBe(false);
    // Each CLI in its own pane: where it was found, its path, how its conversations start.
    const pane = (id: string): string[] => d.panes.find((p) => p.id === id)?.rows.map((r) => r.key) ?? [];
    expect(pane('claude')).toEqual(expect.arrayContaining(['setup.claude', 'setup.claude.path', 'setup.claude.auto', 'defaults.permissionMode', 'defaults.allowBypass', 'model.default', 'effort.default', 'claude.focusView', 'claude.remoteControl']));
    // Remote Control is on until the person turns it off.
    expect(rowsOf(d).find((r) => r.key === 'claude.remoteControl')).toMatchObject({ kind: 'switch', value: true });
    expect(pane('codex')).toEqual(expect.arrayContaining(['adapters.codex.enabled', 'setup.codex', 'setup.codex.path', 'defaults.codexMode']));
    expect(pane('codex')).not.toContain('setup.codex.auto');
  });

  it('the Alerts pane plays the cue picked in its list', async () => {
    const played: string[] = [];
    (sound as unknown as { preview: (id: string) => Promise<void> }).preview = async (id) => { played.push(id); };
    const pick = rowsOf(await api.describe()).find((r) => r.key === 'sound.pick');
    const last = pick?.kind === 'popup' ? pick.options[pick.options.length - 1].value : '';
    expect(last).not.toBe('');
    expect((await api.set('sound.pick', last)).ok).toBe(true);
    expect((await api.action('sound.preview')).ok).toBe(true);
    expect(played).toEqual([last]);
    expect((await api.set('sound.pick', 'nope')).ok).toBe(false);
  });

  it('says when Claude Code\'s folder is missing, and only then', async () => {
    const adapters = (client.model as unknown as { adapters: unknown[] }).adapters;
    expect(rowsOf(await api.describe()).some((r) => r.key === 'claude.home')).toBe(false);
    adapters[0] = { id: 'claude-local', state: 'unavailable', experimental: false, testedForReal: true, reason: { code: 'adapter.claude_home_missing', text: 'Claude Code folder not found' } };
    expect(rowsOf(await api.describe()).find((r) => r.key === 'claude.home')).toMatchObject({ kind: 'info', value: 'Claude Code folder not found' });
    adapters[0] = { id: 'claude-local', state: 'active', experimental: false, testedForReal: true, reason: null };
  });

  it('a pane never passes 24 rows: the 16 variables the engine keeps are all listed, projects read by gh past six are counted', async () => {
    envCount = 16;
    const projects = (client.model as unknown as { projects: Map<string, unknown> }).projects;
    for (let i = 0; i < 20; i++) projects.set(`prj_x${i}`, { id: `prj_x${i}`, name: `p${i}`, ghRead: true });
    try {
      const d = await api.describe();
      for (const p of d.panes) expect(p.rows.length, p.id).toBeLessThanOrEqual(24);
      const keys = rowsOf(d).map((r) => r.key);
      expect(keys.filter((k) => k.startsWith('setup.env.rm.')).length).toBe(16); expect(keys).toContain('gh.more');
    } finally {
      envCount = 1; for (let i = 0; i < 20; i++) projects.delete(`prj_x${i}`);
    }
  });

  it('every panel has at least one row, and the native window accepts at most twelve', async () => {
    const d = await api.describe();
    expect(d.panes.length).toBeLessThanOrEqual(12);
    for (const p of d.panes) { expect(p.rows.length, p.id).toBeGreaterThan(0); expect(p.rows.length, p.id).toBeLessThanOrEqual(24); }
  });
  it('every row fits within the limits of the native window (otherwise it refuses the whole description)', async () => {
    const d = await api.describe();
    for (const pane of d.panes) {
      expect(pane.rows.length, pane.id).toBeLessThanOrEqual(24);
      for (const r of pane.rows) {
        expect(r.key.length, r.key).toBeLessThanOrEqual(60);
        expect(r.label.length, r.key).toBeLessThanOrEqual(120);
        if (r.help !== undefined) expect(r.help.length, r.key).toBeLessThanOrEqual(400);
        if (r.kind === 'info') expect(r.value.length, r.key).toBeLessThanOrEqual(120);
        if (r.kind === 'field') { expect(r.placeholder.length, r.key).toBeLessThanOrEqual(120); expect(r.value.length, r.key).toBeLessThanOrEqual(1024); }
      }
    }
  });
});
