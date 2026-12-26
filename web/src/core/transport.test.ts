import { describe, expect, it, vi } from 'vitest';
import type { BridgePort } from './bridge.ts';
import { createTransport, isSendableLine, MAX_OUTGOING_LINE_BYTES, type HostEvent, type NativeScope, type TransportEnvironment, type TransportStatus, type WebSocketLike } from './transport.ts';

function environment(overrides: Partial<TransportEnvironment> = {}): TransportEnvironment {
  return {
    scope: {},
    nativePort: null,
    devWebSocketUrl: null,
    devToken: null,
    createWebSocket: null,
    setTimer: (callback, ms) => setTimeout(callback, ms),
    clearTimer: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
    ...overrides,
  };
}

function nativeScope(): { scope: NativeScope; nativePort: BridgePort; sent: unknown[] } {
  const sent: unknown[] = [];
  return { scope: {}, nativePort: { postMessage: (message) => void sent.push(message) }, sent };
}

class FakeSocket implements WebSocketLike {
  onopen: ((event: unknown) => void) | null = null;
  onclose: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  readyState = 0;
  sent: string[] = [];
  constructor(readonly url: string) {}
  send(data: string): void {
    this.sent.push(data);
  }
  close(): void {
    this.readyState = 3;
  }
  open(): void {
    this.readyState = 1;
    this.onopen?.({});
  }
}

const up: HostEvent = { type: 'engine', state: 'up', generation: 1, restarts: 0 };

describe('isSendableLine', () => {
  it('rejects what would break the NDJSON framing', () => {
    expect(isSendableLine('{"a":1}')).toBe(true);
    expect(isSendableLine('')).toBe(false);
    expect(isSendableLine('{"a":1}\n{"b":2}')).toBe(false);
    expect(isSendableLine('{"a":1}\r')).toBe(false);
    expect(isSendableLine('a\0b')).toBe(false);
    expect(isSendableLine('x'.repeat(MAX_OUTGOING_LINE_BYTES + 1))).toBe(false);
  });
});

describe('transport natif', () => {
  it('is chosen when the bridge exists, even if a WebSocket is configured', () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort, devWebSocketUrl: 'ws://127.0.0.1:1/', createWebSocket: (url) => new FakeSocket(url) }));
    expect(transport.kind).toBe('native');
    expect(transport.devToken).toBeNull();
  });

  it("sends nothing while the engine is not there", () => {
    const { scope, nativePort, sent } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    expect(transport.send('{"a":1}')).toBe(false);
    scope.__shelltownHost?.(up);
    expect(transport.send('{"a":1}')).toBe(true);
    expect(sent).toEqual(['{"a":1}']);
  });

  it('hands over the lines received before the first subscription, without reinterpreting them', () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    const hostile = ['{"x":"</script><script>alert(1)</script>"}', "');alert(1);//", '`${alert(1)}`', '  '];
    scope.__shelltownRecv?.(hostile);
    const received: (readonly string[])[] = [];
    transport.onLines((lines) => received.push(lines));
    expect(received).toEqual([hostile]);
    scope.__shelltownRecv?.(['suite']);
    expect(received[1]).toEqual(['suite']);
  });

  it("gives the known state right away, then each change, generation included", () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    const statuses: TransportStatus[] = [];
    transport.onStatus((status) => statuses.push(status));
    scope.__shelltownHost?.(up);
    scope.__shelltownHost?.({ type: 'engine', state: 'down', generation: 1, restarts: 1, retryInMs: 250 });
    scope.__shelltownHost?.({ type: 'engine', state: 'up', generation: 2, restarts: 1 });
    expect(statuses.map((s) => s.state)).toEqual(['connecting', 'open', 'down', 'open']);
    expect(statuses[3]?.generation).toBe(2);
    expect(statuses[2]?.retryInMs).toBe(250);
  });

  it("carries the engine's health: an engine that keeps stopping, a notch helper refused", () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    const statuses: TransportStatus[] = [];
    transport.onStatus((status) => statuses.push(status));
    scope.__shelltownHost?.({ type: 'engine', state: 'down', generation: 3, restarts: 3, retryInMs: 1000, crashing: true, notchRefused: false });
    scope.__shelltownHost?.({ type: 'engine', state: 'up', generation: 4, restarts: 3, crashing: false, notchRefused: true });
    expect(statuses[1]?.crashing).toBe(true);
    expect(statuses[1]?.notchRefused).toBeUndefined();
    expect(statuses[2]?.crashing).toBeUndefined();
    expect(statuses[2]?.notchRefused).toBe(true);
  });

  it('ignores an unknown event', () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    const statuses: TransportStatus[] = [];
    transport.onStatus((status) => statuses.push(status));
    scope.__shelltownHost?.({ type: 'autre', state: 'up' });
    scope.__shelltownHost?.({ type: 'engine', state: 'nimporte' });
    expect(statuses.length).toBe(1);
  });

  it('gives the last event of each type to whoever arrives later, then the following ones', () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    scope.__shelltownHost?.({ type: 'motion', reduce: true });
    const events: HostEvent[] = [];
    transport.onHostEvent((event) => events.push(event));
    expect(events).toEqual([{ type: 'motion', reduce: true }]);
    scope.__shelltownHost?.({ type: 'motion', reduce: false });
    expect(events[1]).toEqual({ type: 'motion', reduce: false });
    scope.__shelltownHost?.(up);
    expect(events.length).toBe(2);
  });

  it('removes its entry points on close', () => {
    const { scope, nativePort } = nativeScope();
    const transport = createTransport(environment({ scope, nativePort }));
    transport.close();
    expect(scope.__shelltownRecv).toBeUndefined();
    expect(scope.__shelltownHost).toBeUndefined();
  });
});

describe('development WebSocket transport', () => {
  it('splits frames into lines and keeps the token out of the address, for hello.auth', () => {
    const sockets: FakeSocket[] = [];
    const transport = createTransport(
      environment({
        devWebSocketUrl: 'ws://127.0.0.1:9/',
        devToken: 'abc',
        createWebSocket: (url) => {
          const socket = new FakeSocket(url);
          sockets.push(socket);
          return socket;
        },
      }),
    );
    expect(transport.kind).toBe('websocket');
    expect(transport.devToken).toBe('abc');
    const socket = sockets[0];
    if (socket === undefined) throw new Error('no socket');
    expect(socket.url).toBe('ws://127.0.0.1:9/');
    expect(transport.send('{"a":1}')).toBe(false);
    socket.open();
    expect(transport.send('{"a":1}')).toBe(true);
    expect(socket.sent).toEqual(['{"a":1}']);
    const received: string[] = [];
    transport.onLines((lines) => received.push(...lines));
    socket.onmessage?.({ data: '{"b":1}\n{"c":2}\n' });
    expect(received).toEqual(['{"b":1}', '{"c":2}']);
  });

  it('reconnects with progressive backoff, and a new generation', () => {
    vi.useFakeTimers();
    const sockets: FakeSocket[] = [];
    const transport = createTransport(
      environment({
        devWebSocketUrl: 'ws://127.0.0.1:9/',
        createWebSocket: (url) => {
          const socket = new FakeSocket(url);
          sockets.push(socket);
          return socket;
        },
      }),
    );
    const statuses: TransportStatus[] = [];
    transport.onStatus((status) => statuses.push(status));
    sockets[0]?.open();
    sockets[0]?.onclose?.({});
    expect(statuses.at(-1)?.state).toBe('down');
    expect(statuses.at(-1)?.retryInMs).toBe(250);
    vi.advanceTimersByTime(250);
    expect(sockets.length).toBe(2);
    sockets[1]?.open();
    expect(statuses.at(-1)?.state).toBe('open');
    expect(statuses.at(-1)?.generation).toBe(2);
    transport.close();
    vi.useRealTimers();
  });
});

describe('without a channel', () => {
  it('announces the engine as absent and refuses any send', () => {
    const transport = createTransport(environment());
    expect(transport.kind).toBe('none');
    expect(transport.send('{"a":1}')).toBe(false);
    const statuses: TransportStatus[] = [];
    transport.onStatus((status) => statuses.push(status));
    expect(statuses[0]?.state).toBe('absent');
  });
});
