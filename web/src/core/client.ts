// Protocol client (shared/protocol/PROTOCOL.md): handshake, snapshot, numbered events, resume cursor,
// correlated requests. It holds the world model and publishes it on a bus. It touches nothing but the transport.
import type {
  Meeting, Project, Room, Session, SessionPatch, Snapshot, ToolStat, Usage, DemoStatus, PermissionSummary, Adapter, Protection,
  GestureStatus,
} from '../../../shared/protocol/protocol.d.ts';
import { Bus } from './bus.ts';
import type { Transport, TransportStatus } from './transport.ts';

export type { Meeting, Project, Room, Session, ToolStat, Snapshot };

export interface WorldModel {
  rooms: Map<string, Room>;
  projects: Map<string, Project>;
  sessions: Map<string, Session>;
  /** At most one meeting: the one running, or the last one finished. */
  meetings: Map<string, Meeting>;
  tools: Map<string, ToolStat>;
  permissions: Map<string, PermissionSummary>;
  /** The native gestures still pending: one that ended leaves the map (`gesture.updated`). */
  gestures: Map<string, GestureStatus>;
  usage: Usage | null;
  demo: DemoStatus | null;
  /** State of the global hook (notch protection). */
  protection: Protection | null;
  adapters: Adapter[];
  archivedCount: number;
  /** At this start the database could not be trusted: it was set aside, untouched. */
  storeSetAside: boolean;
}

/** `crashing`: the engine keeps stopping; `notchRefused`: the notch helper failed its signature check (both said by the native host). */
export type LinkInfo = { state: TransportStatus['state']; synced: boolean; crashing: boolean; notchRefused: boolean };

export interface ClientEvents {
  snapshot: WorldModel;
  'session:added': Session;
  'session:updated': { session: Session; previous: Session; patch: SessionPatch };
  'session:removed': Session;
  'room:changed': { room: Room; added: boolean };
  'room:removed': Room;
  'tools': ToolStat[];
  'usage': Usage;
  'demo': DemoStatus;
  'meetings': Meeting[];
  'link': LinkInfo;
  'stream': { type: string; data: unknown };
  /** What the native host says of its own views, outside the protocol (the tools' dock's browser: `type: 'browser'`). Untrusted where
   *  it repeats a web page (its address, its title): shown as text only. */
  'host': { readonly type: string; readonly [field: string]: unknown };
  /** Each numbered event, already applied to the model (the chat reads messages and permissions here). */
  'event': { name: string; data: Record<string, unknown> };
}

const emptyModel = (): WorldModel => ({
  rooms: new Map(), projects: new Map(), sessions: new Map(), meetings: new Map(), tools: new Map(),
  permissions: new Map(), gestures: new Map(), usage: null, demo: null, protection: null, adapters: [], archivedCount: 0, storeSetAside: false,
});

/** JSON Merge Patch-style merge (RFC 7396): null deletes, object merges, array replaces. */
export function mergePatch<T extends object>(target: T, patch: object): T {
  const out = { ...target } as Record<string, unknown>;
  for (const [k, v] of Object.entries(patch)) {
    if (v !== null && typeof v === 'object' && !Array.isArray(v) && out[k] !== null && typeof out[k] === 'object' && !Array.isArray(out[k])) {
      out[k] = mergePatch(out[k], v as object);
    } else out[k] = v;
  }
  return out as T;
}

interface Pending { resolve: (v: unknown) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> }

export class Client {
  readonly bus = new Bus<ClientEvents>();
  model: WorldModel = emptyModel();
  link: LinkInfo = { state: 'connecting', synced: false, crashing: false, notchRefused: false };
  /** The engine's health as the host last said it, kept across the link's other changes. */
  private health = { crashing: false, notchRefused: false };
  private streamId: string | null = null;
  private lastSeq = 0;
  private helloGeneration = -1;
  private nextId = 1;
  private pending = new Map<string, Pending>();
  private building: WorldModel | null = null;
  private stops: (() => void)[] = [];
  motionReduced = false;
  /** True as soon as the host has itself said whether to reduce animations (it follows the system setting, or the test variable). */
  motionKnown = false;
  /** The host's last word of each type (`clock`, `weather`, `browser`…): a part mounted after it came still reads it. */
  readonly hostLast = new Map<string, ClientEvents['host']>();

  constructor(private transport: Transport, private locale: string) {
    this.stops.push(transport.onStatus((s) => this.onStatus(s)));
    this.stops.push(transport.onLines((lines) => { for (const l of lines) this.onLine(l); }));
    this.stops.push(transport.onHostEvent((e) => {
      if (e.type === 'motion') { this.motionKnown = true; this.motionReduced = e.reduce === true; this.bus.emit('stream', { type: 'motion', data: e.reduce }); return; }
      this.hostLast.set(e.type, e as ClientEvents['host']);
      this.bus.emit('host', e as ClientEvents['host']);
    }));
  }

  close(): void { for (const s of this.stops) s(); this.transport.close(); }

  private setLink(state: TransportStatus['state'], synced: boolean): void {
    this.link = { state, synced, ...this.health };
    this.bus.emit('link', this.link);
  }

  private onStatus(s: TransportStatus): void {
    this.health = { crashing: s.crashing === true, notchRefused: s.notchRefused === true };
    if (s.state === 'open') {
      if (s.generation !== this.helloGeneration) {
        this.helloGeneration = s.generation;
        this.transport.send(JSON.stringify({
          type: 'hello', protocol: { major: 1, minor: 0 },
          client: { kind: this.transport.kind === 'native' ? 'host-webview' : 'browser-dev', name: 'shelltown-web', version: __SHELLTOWN_VERSION__ },
          locale: this.locale, features: [],
          resume: this.streamId === null ? null : { streamId: this.streamId, seq: this.lastSeq },
          auth: this.transport.devToken === null ? null : { scheme: 'dev-token', token: this.transport.devToken },
        }));
      }
      this.setLink('open', this.link.synced);
    } else {
      for (const [, p] of this.pending) { clearTimeout(p.timer); p.reject(new Error('link lost')); }
      this.pending.clear();
      this.setLink(s.state, false);
    }
  }

  private onLine(line: string): void {
    let f: { type?: string; [k: string]: unknown };
    try { f = JSON.parse(line) as typeof f; } catch { return; }
    switch (f.type) {
      case 'welcome': {
        const stream = f.stream as { id: string; headSeq: number };
        if (this.streamId !== stream.id) { this.streamId = stream.id; this.lastSeq = 0; }
        if (f.sync === 'snapshot') this.building = emptyModel();
        break;
      }
      case 'snapshot': {
        const data = f.data as Snapshot;
        this.lastSeq = f.seq as number;
        this.building = this.fromSnapshot(data);
        break;
      }
      case 'synced':
        if (this.building !== null) { this.model = this.building; this.building = null; }
        this.lastSeq = (f.seq as number) ?? this.lastSeq;
        this.setLink('open', true);
        this.bus.emit('snapshot', this.model);
        break;
      case 'heartbeat': this.lastSeq = Math.max(this.lastSeq, (f.seq as number) ?? 0); break;
      case 'event': {
        const seq = f.seq as number;
        if (seq > this.lastSeq) this.lastSeq = seq;
        this.applyEvent(f.event as string, f.data as Record<string, unknown>);
        break;
      }
      case 'response': {
        const p = this.pending.get(f.id as string);
        if (p === undefined) break;
        this.pending.delete(f.id as string);
        clearTimeout(p.timer);
        if (f.ok === true) p.resolve(f.result); else p.reject(new Error(JSON.stringify(f.error ?? 'erreur')));
        break;
      }
      case 'stream': this.bus.emit('stream', { type: typeof f.stream === 'string' ? f.stream : typeof f.event === 'string' ? f.event : 'stream', data: f }); break;
      case 'goodbye': this.setLink('down', false); break;
      default: break;
    }
  }

  private fromSnapshot(s: Snapshot): WorldModel {
    const m = emptyModel();
    for (const x of s.rooms) m.rooms.set(x.id, x);
    for (const x of s.projects) m.projects.set(x.id, x);
    for (const x of s.sessions) m.sessions.set(x.id, x);
    for (const x of s.meetings ?? []) m.meetings.set(x.id, x);
    for (const x of s.tools) m.tools.set(x.id, x);
    for (const x of s.permissions) m.permissions.set(x.id, x);
    for (const x of s.gestures ?? []) if (x.state === 'pending') m.gestures.set(x.id, x);
    m.usage = s.usage; m.demo = s.demo; m.adapters = s.adapters; m.archivedCount = s.archivedCount; m.storeSetAside = s.storeSetAside === true; m.protection = s.protection ?? null;
    return m;
  }

  private applyEvent(name: string, d: Record<string, unknown>): void {
    const m = this.model;
    queueMicrotask(() => this.bus.emit('event', { name, data: d }));
    switch (name) {
      case 'session.added': { const s = d.session as Session; m.sessions.set(s.id, s); this.bus.emit('session:added', s); break; }
      case 'session.updated': {
        const prev = m.sessions.get(d.sessionId as string);
        if (prev === undefined) break;
        const patch = d.patch as SessionPatch;
        const next = mergePatch(prev, patch);
        m.sessions.set(next.id, next);
        this.bus.emit('session:updated', { session: next, previous: prev, patch });
        break;
      }
      case 'session.removed': { const s = m.sessions.get(d.sessionId as string); if (s !== undefined) { m.sessions.delete(s.id); this.bus.emit('session:removed', s); } break; }
      case 'room.added': case 'room.updated': { const r = d.room as Room; const had = m.rooms.has(r.id); m.rooms.set(r.id, r); this.bus.emit('room:changed', { room: r, added: !had }); break; }
      case 'room.removed': { const r = m.rooms.get(d.roomId as string); if (r !== undefined) { m.rooms.delete(r.id); this.bus.emit('room:removed', r); } break; }
      case 'project.added': case 'project.updated': { const p = d.project as Project; m.projects.set(p.id, p); break; }
      case 'project.removed': m.projects.delete(d.projectId as string); break;
      case 'toolstat.updated': { const t = d.tool as ToolStat; m.tools.set(t.id, t); this.bus.emit('tools', [...m.tools.values()]); break; }
      case 'meeting.added': case 'meeting.updated': { const x = d.meeting as Meeting; m.meetings.set(x.id, x); this.bus.emit('meetings', [...m.meetings.values()]); break; }
      case 'meeting.removed': m.meetings.delete(d.meetingId as string); this.bus.emit('meetings', [...m.meetings.values()]); break;
      case 'usage.updated': m.usage = d.usage as Usage; this.bus.emit('usage', m.usage); break;
      case 'demo.updated': m.demo = d.demo as DemoStatus; this.bus.emit('demo', m.demo); break;
      case 'protection.updated': m.protection = (d.protection as Protection | undefined) ?? m.protection; break;
      // A source's state as it changes (Claude Code's folder found or gone): Settings reads it when it describes its panes.
      case 'adapter.updated': { const a = d.adapter as Adapter; m.adapters = [...m.adapters.filter((x) => x.id !== a.id), a]; break; }
      case 'gesture.updated': { const g = d.gesture as GestureStatus; if (g.state === 'pending') m.gestures.set(g.id, g); else m.gestures.delete(g.id); break; }
      case 'permission.requested': case 'permission.resolved': { const p = d.permission as PermissionSummary; m.permissions.set(p.id, p); break; }
      case 'sync.reset': this.helloGeneration = -1; this.streamId = null; this.setLink(this.link.state, false); break;
      default: break;
    }
  }

  request<T = unknown>(method: string, params: object = {}, timeoutMs = 10000): Promise<T> {
    const id = `w-${this.nextId++}`;
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error('timed out')); }, timeoutMs);
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
      if (!this.transport.send(JSON.stringify({ type: 'request', id, method, params }))) {
        this.pending.delete(id); clearTimeout(timer); reject(new Error('link cut'));
      }
    });
  }

  setVisibility(visible: boolean): void { void this.request('client.setVisibility', { visible }).catch(() => undefined); }
}
