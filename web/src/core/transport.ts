// Transport of NDJSON lines between the web core and the engine, independent of the channel.
//
// - Native: the Swift host's bridge (page to engine, see bridge.ts) and window.__shelltownRecv (engine to page),
//   relayed over an inherited socket. The host passes lines as arguments, never inside a script's text.
// - WebSocket: development in a browser tab, connected to the engine compiled with `dev-ws`.
//
// The transport does not read the content of the lines. The protocol (shared/protocol) sits on top of this interface.

import { nativeBridgePort, type BridgePort } from './bridge.ts';

/** Host limit (BridgePolicy.maxOutgoingLineBytes). Also checked here to answer the caller right away. */
export const MAX_OUTGOING_LINE_BYTES = 8 * 1024 * 1024;

type LinkState =
  /** Connecting, or the engine is starting. */
  | 'connecting'
  /** The engine is listening. A new generation means: start the handshake again. */
  | 'open'
  /** Link lost, new attempt scheduled. */
  | 'down'
  /** No engine to reach: binary missing, or no channel configured. */
  | 'absent'
  /** The engine did not pass the host's signature check. */
  | 'refused'
  | 'stopped';

export interface TransportStatus {
  readonly state: LinkState;
  /** Increases with each new engine or new connection. */
  readonly generation: number;
  readonly restarts: number;
  readonly retryInMs?: number;
  /** Native host: the engine keeps stopping (a few stops in a row, native/Host/BridgePolicy.swift, `CrashLoop`). */
  readonly crashing?: boolean;
  /** Native host: the notch helper failed its signature check, so nothing can be decided on the notch. */
  readonly notchRefused?: boolean;
}

export interface Transport {
  readonly kind: 'native' | 'websocket' | 'none';
  /** For `hello.auth`: the development channel's token. Null on the native bridge, where the inherited descriptor is enough. */
  readonly devToken: string | null;
  /** Sends a line, without a line ending. Returns false if the line is refused or the link is cut. */
  send(line: string): boolean;
  /** The lines that arrived before the first subscription are handed to it. Returns the unsubscribe function. */
  onLines(listener: (lines: readonly string[]) => void): () => void;
  /** The last known state is given right away. Returns the unsubscribe function. */
  onStatus(listener: (status: TransportStatus) => void): () => void;
  /** What the native host says outside the protocol: for now `{type: 'motion', reduce}`. Nothing in a tab. */
  onHostEvent(listener: (event: HostEvent) => void): () => void;
  close(): void;
}

// ---------------------------------------------------------------------------------------------------------------------

/** Done by the host: window.__shelltownHost. Distinct from the engine's lines, so that a line can never pass itself off as one. */
export interface HostEvent {
  readonly type: string;
  readonly state?: string;
  readonly generation?: number;
  readonly restarts?: number;
  readonly retryInMs?: number;
  /** `type: 'engine'`: the engine keeps stopping; the notch helper was refused. */
  readonly crashing?: boolean;
  readonly notchRefused?: boolean;
  /** `type: 'motion'`: the system's "Reduce animations", live. */
  readonly reduce?: boolean;
}

export interface NativeScope {
  __shelltownRecv?: (lines: string[]) => void;
  __shelltownHost?: (event: HostEvent) => void;
}

/** What the transport needs to know about the browser, so that it can be tested without a browser. */
export interface TransportEnvironment {
  readonly scope: NativeScope;
  /** The channel to the native bridge, if it exists. */
  readonly nativePort: BridgePort | null;
  readonly devWebSocketUrl: string | null;
  readonly devToken: string | null;
  readonly createWebSocket: ((url: string) => WebSocketLike) | null;
  readonly setTimer: (callback: () => void, ms: number) => unknown;
  readonly clearTimer: (handle: unknown) => void;
}

export interface WebSocketLike {
  onopen: ((event: unknown) => void) | null;
  onclose: ((event: unknown) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: ((event: unknown) => void) | null;
  readonly readyState: number;
  send(data: string): void;
  close(): void;
}

const MAX_EARLY_LINES = 65536;

/** Common part: subscribers, lines received too early, last state. */
abstract class BaseTransport implements Transport {
  abstract readonly kind: Transport['kind'];
  readonly devToken: string | null = null;
  private lineListeners = new Set<(lines: readonly string[]) => void>();
  private statusListeners = new Set<(status: TransportStatus) => void>();
  private hostListeners = new Set<(event: HostEvent) => void>();
  private lastHostEvents = new Map<string, HostEvent>();
  private early: string[] = [];
  protected status: TransportStatus;

  protected constructor(initial: TransportStatus) {
    this.status = initial;
  }

  abstract send(line: string): boolean;
  abstract close(): void;

  onLines(listener: (lines: readonly string[]) => void): () => void {
    this.lineListeners.add(listener);
    if (this.early.length > 0) {
      const lines = this.early;
      this.early = [];
      listener(lines);
    }
    return () => this.lineListeners.delete(listener);
  }

  onStatus(listener: (status: TransportStatus) => void): () => void {
    this.statusListeners.add(listener);
    listener(this.status);
    return () => this.statusListeners.delete(listener);
  }

  onHostEvent(listener: (event: HostEvent) => void): () => void {
    this.hostListeners.add(listener);
    for (const event of this.lastHostEvents.values()) listener(event);
    return () => this.hostListeners.delete(listener);
  }

  protected dispatchHostEvent(event: HostEvent): void {
    this.lastHostEvents.set(event.type, event);
    for (const listener of this.hostListeners) listener(event);
  }

  protected dispatchLines(lines: readonly string[]): void {
    if (this.lineListeners.size === 0) {
      for (const line of lines) {
        if (this.early.length < MAX_EARLY_LINES) this.early.push(line);
      }
      return;
    }
    for (const listener of this.lineListeners) listener(lines);
  }

  protected setStatus(status: TransportStatus): void {
    this.status = status;
    for (const listener of this.statusListeners) listener(status);
  }
}

/** An NDJSON line fits on one line: the check is done on both sides of the channel. */
export function isSendableLine(line: string): boolean {
  if (line.length === 0 || line.length > MAX_OUTGOING_LINE_BYTES) return false;
  return !/[\r\n\0]/.test(line);
}

// ---------------------------------------------------------------------------------------------------------------------

const NATIVE_STATES: Readonly<Record<string, LinkState>> = {
  starting: 'connecting',
  up: 'open',
  down: 'down',
  absent: 'absent',
  refused: 'refused',
  stopped: 'stopped',
};

class NativeTransport extends BaseTransport {
  readonly kind = 'native' as const;

  constructor(private readonly scope: NativeScope, private readonly port: BridgePort) {
    super({ state: 'connecting', generation: 0, restarts: 0 });
    scope.__shelltownRecv = (lines) => this.dispatchLines(lines);
    scope.__shelltownHost = (event) => this.receiveHostEvent(event);
  }

  private receiveHostEvent(event: HostEvent): void {
    if (event.type !== 'engine') {
      this.dispatchHostEvent(event);
      return;
    }
    if (typeof event.state !== 'string') return;
    const state = NATIVE_STATES[event.state];
    if (state === undefined) return;
    const status: TransportStatus = {
      state,
      generation: event.generation ?? this.status.generation,
      restarts: event.restarts ?? this.status.restarts,
      ...(event.retryInMs !== undefined ? { retryInMs: event.retryInMs } : {}),
      ...(event.crashing === true ? { crashing: true } : {}),
      ...(event.notchRefused === true ? { notchRefused: true } : {}),
    };
    this.setStatus(status);
  }

  send(line: string): boolean {
    if (!isSendableLine(line)) return false;
    if (this.status.state !== 'open') return false;
    this.port.postMessage(line);
    return true;
  }

  close(): void {
    delete this.scope.__shelltownRecv;
    delete this.scope.__shelltownHost;
  }
}

// ---------------------------------------------------------------------------------------------------------------------

const WS_OPEN = 1;
const WS_BACKOFF_MS = [250, 500, 1000, 2000, 4000];

class WebSocketTransport extends BaseTransport {
  readonly kind = 'websocket' as const;
  override readonly devToken: string | null;
  private socket: WebSocketLike | null = null;
  private failures = 0;
  private retry: unknown = null;
  private closed = false;

  constructor(private readonly url: string, token: string | null, private readonly env: TransportEnvironment) {
    super({ state: 'connecting', generation: 0, restarts: 0 });
    this.devToken = token;
    this.connect();
  }

  private connect(): void {
    const create = this.env.createWebSocket;
    if (create === null) return;
    // The token does not go in the address: it goes in `hello.auth`, the protocol's first frame.
    const socket = create(this.url);
    this.socket = socket;
    socket.onopen = () => {
      this.failures = 0;
      this.setStatus({ state: 'open', generation: this.status.generation + 1, restarts: this.status.restarts });
    };
    socket.onmessage = (event) => {
      if (typeof event.data !== 'string') return;
      const lines = event.data.split('\n').filter((line) => line.length > 0);
      if (lines.length > 0) this.dispatchLines(lines);
    };
    socket.onclose = () => this.scheduleRetry();
    socket.onerror = () => {};
  }

  private scheduleRetry(): void {
    if (this.closed) return;
    const delay = WS_BACKOFF_MS[Math.min(this.failures, WS_BACKOFF_MS.length - 1)] ?? 4000;
    this.failures += 1;
    this.setStatus({ state: 'down', generation: this.status.generation, restarts: this.status.restarts + 1, retryInMs: delay });
    this.retry = this.env.setTimer(() => this.connect(), delay);
  }

  send(line: string): boolean {
    if (!isSendableLine(line)) return false;
    if (this.socket === null || this.socket.readyState !== WS_OPEN) return false;
    this.socket.send(line);
    return true;
  }

  close(): void {
    this.closed = true;
    if (this.retry !== null) this.env.clearTimer(this.retry);
    this.socket?.close();
    this.setStatus({ state: 'stopped', generation: this.status.generation, restarts: this.status.restarts });
  }
}

// ---------------------------------------------------------------------------------------------------------------------

/** Neither native host nor development channel: a lone tab, without an engine. */
class NoTransport extends BaseTransport {
  readonly kind = 'none' as const;

  constructor() {
    super({ state: 'absent', generation: 0, restarts: 0 });
  }

  send(): boolean {
    return false;
  }

  close(): void {}
}

function browserEnvironment(): TransportEnvironment {
  let devWebSocketUrl: string | null = null;
  let devToken: string | null = null;
  if (__SHELLTOWN_DEV_TRANSPORT__) {
    const query = new URLSearchParams(location.search);
    devWebSocketUrl = query.get('ws') ?? (import.meta.env.VITE_SHELLTOWN_WS as string | undefined) ?? null;
    devToken = query.get('token');
  }
  return {
    scope: window as unknown as NativeScope,
    nativePort: nativeBridgePort(),
    devWebSocketUrl,
    devToken,
    createWebSocket: __SHELLTOWN_DEV_TRANSPORT__ ? (url) => new WebSocket(url) as unknown as WebSocketLike : null,
    setTimer: (callback, ms) => setTimeout(callback, ms),
    clearTimer: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
  };
}

/**
 * Picks the channel: the native bridge if it exists, otherwise the development WebSocket if configured.
 * In the final build, the WebSocket code is not shipped.
 */
export function createTransport(env: TransportEnvironment = browserEnvironment()): Transport {
  if (env.nativePort !== null) return new NativeTransport(env.scope, env.nativePort);
  if (__SHELLTOWN_DEV_TRANSPORT__ && env.devWebSocketUrl !== null && env.createWebSocket !== null) {
    return new WebSocketTransport(env.devWebSocketUrl, env.devToken, env);
  }
  return new NoTransport();
}
