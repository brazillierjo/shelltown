// Local replay transport: speaks like the engine (welcome, snapshot, synced, events), without an engine.
// For tests in a tab (`?replay=small|load`) and when no engine is reachable during development.
// This is NOT the engine's simulation: it is a fixed set of frames for developing the world.
import type { Room, Session, ToolStat } from './client.ts';
import type { Transport, TransportStatus } from './transport.ts';
import { rng } from '../art/pixel.ts';

const cap = (allowed: boolean) => ({ allowed, modes: allowed ? ['simulated'] : [], reason: null });
const NAMES = ['atlas', 'harbor', 'pixel', 'orchard', 'lantern', 'meridian', 'quartz', 'bramble', 'copper', 'tidal', 'aurora', 'fjord', 'granite', 'saffron', 'willow', 'zephyr', 'cobalt', 'ember', 'juniper', 'nimbus', 'onyx', 'prairie', 'quill', 'rivet', 'sable', 'thistle', 'umber', 'vesper', 'walnut', 'yarrow'];
const THEMES = ['bois', 'studio', 'bistrot', 'asie', 'trattoria', 'loft', 'deco', 'nuit'];
const TOOLS: [string, string, ToolStat['icon']][] = [
  ['Bash', 'Terminal', 'terminal'], ['Read', 'Lecture', 'file-read'], ['Edit', 'Édition', 'file-edit'], ['Grep', 'Recherche', 'file-search'],
  ['WebSearch', 'Web', 'web-search'], ['mcp__notes__search', 'Notes', 'mcp'], ['mcp__tracker__issue', 'Tickets', 'mcp'],
];

export interface ReplayOptions { sessions: number; rooms: number; script: boolean; seed: number }
export const REPLAY_SMALL: ReplayOptions = { sessions: 14, rooms: 4, script: true, seed: 7 };
export const REPLAY_LOAD: ReplayOptions = { sessions: 100, rooms: 30, script: true, seed: 42 };

/** The empty answers of the requests whose result the page reads as a list. */
const EMPTY_RESULTS: Record<string, object> = {
  'session.list': { sessions: [], next: null },
  'handover.links': { links: [] },
};

export function createReplayTransport(opts: ReplayOptions): Transport {
  const r = rng(opts.seed);
  const now = Date.now();
  let seq = 1000;
  const lineListeners = new Set<(l: readonly string[]) => void>();
  const statusListeners = new Set<(s: TransportStatus) => void>();
  let status: TransportStatus = { state: 'connecting', generation: 0, restarts: 0 };
  const timers: ReturnType<typeof setTimeout>[] = [];
  const out = (o: object): void => { const l = JSON.stringify(o); for (const f of lineListeners) f([l]); };
  const ev = (event: string, data: object): void => out({ type: 'event', seq: ++seq, at: Date.now(), event, data });

  const rooms: Room[] = [];
  const mkRoom = (id: string, kind: Room['kind'], name: string, row: number, order: number, seats: number, i: number): Room => ({
    id, projectId: kind === 'project' ? `pr-${id}` : null, kind, name, nameIsCustom: false, theme: THEMES[i % THEMES.length], themeIsCustom: false,
    row, order, seats, activeSessions: 0, createdAt: now - 3600000 * (i + 1),
  });
  rooms.push(mkRoom('rm-break', 'break', 'Pause', 0, 0, 0, 0));
  // Rows of at most 5 rooms, row 0 along the walkway under the bay window.
  const perRow = 5;
  const sessionsPerRoom = Math.max(1, Math.round(opts.sessions / opts.rooms));
  for (let i = 0; i < opts.rooms; i++) {
    const row = Math.floor((i + 1) / perRow), order = (i + 1) % perRow;
    const count = Math.max(1, sessionsPerRoom + (i % 3) - 1);
    rooms.push(mkRoom(`rm-${i}`, 'project', NAMES[i % NAMES.length], row, order, Math.max(4, Math.ceil(count / 4) * 4), i + 1));
  }
  // The hot desks, after the last project room.
  const slot = opts.rooms + 1;
  rooms.push(mkRoom('rm-desks', 'hotdesks', 'Hot desks', Math.floor(slot / perRow), slot % perRow, 4, 5));

  const sessions: Session[] = [];
  const mkSession = (id: string, room: Room, seat: number, source: Session['source'], state: Session['state']): Session => ({
    id, source, provider: { kind: 'simulation', sessionId: id, version: null, entry: 'unknown', app: null }, projectId: room.projectId, roomId: room.id,
    seat, title: `${NAMES[Math.floor(r() * NAMES.length)]} ${['refactor', 'fix', 'review', 'tests', 'docs'][Math.floor(r() * 5)]}`,
    appearanceSeed: Math.floor(r() * 2 ** 31), persona: null, state, stateSince: now - Math.floor(r() * 600000), stateSource: 'simulation', stateReason: null,
    processAlive: true, lastSignalAt: now, currentTool: null, activity: 'Working on a task', waiting: null,
    capabilities: { canRead: cap(true), canReply: cap(true), canApprove: cap(false), canStop: cap(true), canResume: cap(false) },
    branch: r() < 0.7 ? `feature/${NAMES[Math.floor(r() * NAMES.length)]}` : 'main', worktree: null, workdir: null, startedAt: now - Math.floor(r() * 7200000), endedAt: null,
    durationMs: null, context: null, cost: null, model: null, permissionMode: 'manual', codexMode: null, modeHeld: null, remoteControl: null, subagents: [], terminal: { level: 'none' } as Session['terminal'], outbox: null,
    stats: { messages: 3, turns: 2, filesTouched: 1, linesAdded: 10, linesRemoved: 2 }, warnings: [], experimental: false, archived: false, archivedAt: null,
    resumedFrom: null,
  });
  const states: Session['state'][] = ['working', 'working', 'tool', 'idle', 'break', 'waiting_permission', 'done', 'error', 'working'];
  const projectRooms = rooms.filter((x) => x.kind === 'project');
  let n = 0;
  for (const room of projectRooms) {
    const cnt = Math.min(room.seats, Math.max(1, sessionsPerRoom + (projectRooms.indexOf(room) % 3) - 1));
    for (let s = 0; s < cnt && n < opts.sessions; s++, n++) {
      const st = states[Math.floor(r() * states.length)];
      const ses = mkSession(`ses-${n}`, room, s, 'claude-local', st);
      if (st === 'tool') ses.currentTool = tool();
      if (st === 'waiting_permission') ses.waiting = { kind: 'permission', permissionId: `prm-${n}`, questionId: null, since: now - 20000, queued: 0 };
      sessions.push(ses);
      room.activeSessions++;
    }
  }
  const desks = rooms.find((x) => x.kind === 'hotdesks')!;
  for (let i = 0; i < 3; i++) { sessions.push(mkSession(`ses-d${i}`, desks, i, 'discussion', i === 0 ? 'working' : 'idle')); desks.activeSessions++; }

  function tool(): Session['currentTool'] {
    const [name, label, icon] = TOOLS[Math.floor(r() * TOOLS.length)];
    return { toolId: `t-${name}`, name, label, icon, mcpServer: name.startsWith('mcp__') ? name.split('__')[1] : null, startedAt: Date.now(), summary: null, toolUseId: null, subagentId: null };
  }

  const tools: ToolStat[] = TOOLS.map(([name, label, icon], i) => ({
    id: `t-${name}`, kind: name.startsWith('mcp__') ? 'mcp_tool' : 'builtin', name, label, icon, mcpServer: name.startsWith('mcp__') ? name.split('__')[1] : null,
    count: 10 + i * 7, activeCount: 0, failureCount: 0, deniedCount: 0, lastUsedAt: now - i * 60000, since: now - 43200000,
    outage: name === 'mcp__tracker__issue' ? { since: now - 90000, reason: { code: 'mcp.down', text: 'Serveur injoignable' } } : null,
  }));

  const counters = (list: Session[]) => {
    const c = { sessions: 0, working: 0, tool: 0, waiting: 0, idle: 0, onBreak: 0, done: 0, error: 0, stopped: 0, unknown: 0 };
    for (const s of list) {
      c.sessions++;
      if (s.state === 'working') c.working++; else if (s.state === 'tool') c.tool++; else if (s.state.startsWith('waiting')) c.waiting++;
      else if (s.state === 'idle') c.idle++; else if (s.state === 'break') c.onBreak++; else if (s.state === 'done') c.done++; else if (s.state === 'error') c.error++;
      else if (s.state === 'stopped') c.stopped++; else if (s.state === 'unknown') c.unknown++;
    }
    return c;
  };
  const usage = (): object => ({ asOf: Date.now(), counters: counters(sessions), tokens: { input: 0, output: 0 }, cost: null, limits: [] });
  const demo = { active: true, scenario: opts.sessions > 50 ? 'load-100-30' : 'replay-small', seed: opts.seed, speed: 1, startedAt: now };

  const handle = (line: string): void => {
    let f: { type?: string; id?: string; method?: string; params?: Record<string, unknown> };
    try { f = JSON.parse(line) as typeof f; } catch { return; }
    if (f.type === 'hello') {
      out({ type: 'welcome', protocol: { major: 1, minor: 0 }, engine: { name: 'replay', version: '0', instanceId: 'replay' }, connectionId: 'c1', principal: { id: 'p1', kind: 'local', displayName: null }, scopes: ['read'], features: [], serverTime: Date.now(), stream: { id: 'replay', headSeq: seq, oldestSeq: 0 }, sync: 'snapshot', limits: {}, media: { urlTemplate: null, allowedMimes: [] }, heartbeatMs: 15000, locale: 'fr' });
      out({ type: 'snapshot', seq, at: Date.now(), data: { rooms, projects: projectRooms.map((x) => ({ id: x.projectId, name: x.name, hint: null, kind: 'git', roomId: x.id, worktrees: 1, repoConfig: {}, lastActiveAt: now, createdAt: now })), sessions, archivedCount: 2, storeSetAside: false, tools, permissions: [], gestures: [], usage: usage(), adapters: [], protection: {}, settings: { engine: {}, principal: {} }, demo } });
      out({ type: 'synced', seq });
      if (opts.script) startScript();
    } else if (f.type === 'request') {
      // The replay simulates the floor only: every request gets an empty answer (no conversation content, ever), shaped like the
      // engine's where the page reads a list from it.
      out({ type: 'response', id: f.id, ok: true, result: EMPTY_RESULTS[f.method ?? ''] ?? {} });
    }
  };

  const touch = (ses: Session, patch: Partial<Session>): void => {
    Object.assign(ses, patch);
    ev('session.updated', { sessionId: ses.id, patch });
  };
  let started = false;
  function startScript(): void {
    if (started) return;
    started = true;
    const t0 = Date.now();
    const tick = (): void => {
      const ses = sessions[Math.floor(r() * sessions.length)];
      if (ses !== undefined && ses.source !== 'discussion') {
        const st = states[Math.floor(r() * states.length)];
        const patch: Partial<Session> = { state: st, stateSince: Date.now(), lastSignalAt: Date.now(), currentTool: st === 'tool' ? tool() : null, waiting: null };
        if (st === 'waiting_permission') patch.waiting = { kind: 'permission', permissionId: `prm-${Date.now()}`, questionId: null, since: Date.now(), queued: 0 };
        touch(ses, patch);
        if (st === 'tool' && patch.currentTool) { const ts = tools.find((x) => x.id === patch.currentTool!.toolId); if (ts) { ts.count++; ts.activeCount = 1; ev('toolstat.updated', { tool: ts }); } }
      }
      const elapsed = Date.now() - t0;
      if (!grown && elapsed > 12000) {
        grown = true;
        const room = mkRoom('rm-new', 'project', 'Nouveau', 1, 4, 4, 9);
        rooms.push(room);
        ev('room.added', { room });
        const s = mkSession('ses-new', room, 0, 'claude-spawned', 'working');
        sessions.push(s); room.activeSessions = 1;
        ev('session.added', { session: s });
        const target = rooms.find((x) => x.id === 'rm-0')!;
        target.seats += 4;
        ev('room.updated', { room: target });
      }
      if (!ended && elapsed > 25000) {
        ended = true;
        const ses = sessions.find((s) => s.state === 'working') ?? sessions[0];
        touch(ses, { state: 'stopped', endedAt: Date.now(), archived: true });
        timers.push(setTimeout(() => ev('session.removed', { sessionId: ses.id, reason: { code: 'archived', text: 'Archivée' } }), 3500));
      }
      timers.push(setTimeout(tick, opts.sessions > 50 ? 120 : 1400));
    };
    let grown = false, ended = false;
    timers.push(setTimeout(tick, 1500));
  }

  const setStatus = (s: TransportStatus): void => { status = s; for (const l of statusListeners) l(s); };
  queueMicrotask(() => setStatus({ state: 'open', generation: 1, restarts: 0 }));

  return {
    kind: 'websocket', devToken: null,
    send(line) { queueMicrotask(() => handle(line)); return true; },
    onLines(l) { lineListeners.add(l); return () => { lineListeners.delete(l); }; },
    onStatus(l) { statusListeners.add(l); l(status); return () => { statusListeners.delete(l); }; },
    onHostEvent() { return () => undefined; },
    close() { for (const t of timers) clearTimeout(t); setStatus({ state: 'stopped', generation: status.generation, restarts: 0 }); },
  };
}
