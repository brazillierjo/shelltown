// Test build only (`vite build --mode test`): what the host's end-to-end tests (tests/host/e2e.py) read in the page, beside the
// app itself: the raw lines of the transport, its states, what the host says, and what the isolated frame manages to do.
// The final build does not contain this file: scripts/build-app.sh checks it.
import type { Transport, TransportStatus } from '../core/transport.ts';
import { workerScriptURL } from '../core/worker-url.ts';
import echoWorkerUrl from './echo-worker.ts?worker&url';

interface ProbeOptions {
  transport: Transport;
  /** Frames the world has drawn so far. */
  frameCount: () => number;
}

/** The conversation's isolated frames (frames.ts): the first one stands for both, they load the same document. */
const isolatedFrame = (): HTMLIFrameElement | null => document.querySelector<HTMLIFrameElement>('iframe.cw-frame');

export function installPageProbe({ transport, frameCount }: ProbeOptions): void {
  const lines: string[] = [];
  const statuses: TransportStatus[] = [];
  const batches: { at: number; count: number }[] = [];
  const violations: { directive: string; blocked: string }[] = [];
  const waiters: { match: (line: string) => boolean; resolve: (line: string) => void }[] = [];
  let keepLines = true;
  let received = 0;
  let floodNext = 0;
  let floodOutOfOrder = 0;

  transport.onStatus((status) => statuses.push(status));
  const hostEvents: unknown[] = [];
  transport.onHostEvent((event) => hostEvents.push(event));
  transport.onLines((incoming) => {
    received += incoming.length;
    batches.push({ at: performance.now(), count: incoming.length });
    for (const line of incoming) {
      if (keepLines) lines.push(line);
      if (line.startsWith('{"t":"flood","i":')) {
        const index = Number(line.slice(17, line.indexOf(',', 17)));
        if (index !== floodNext) floodOutOfOrder += 1;
        floodNext = index + 1;
      }
      for (let i = waiters.length - 1; i >= 0; i--) {
        const waiter = waiters[i];
        if (waiter !== undefined && waiter.match(line)) {
          waiters.splice(i, 1);
          waiter.resolve(line);
        }
      }
    }
  });
  document.addEventListener('securitypolicyviolation', (event) => {
    violations.push({ directive: event.effectiveDirective, blocked: event.blockedURI });
  });

  /** Asks the isolated frame what it can do. Asked again until it answers: the frame installs its own probe once loaded. */
  const panelProbe = (mainAsset?: string, timeoutMs = 8000): Promise<unknown> =>
    new Promise((resolve, reject) => {
      // Each call has its own mark: a late answer to an earlier call is not this one's.
      const call = crypto.randomUUID();
      const stop = (): void => {
        window.removeEventListener('message', onMessage);
        clearInterval(ask);
        clearTimeout(give);
      };
      const onMessage = (event: MessageEvent<unknown>): void => {
        if (event.source !== isolatedFrame()?.contentWindow) return;
        const data = event.data as { type?: unknown; call?: unknown; result?: unknown } | null;
        if (data?.type !== 'probe-result' || data.call !== call) return;
        stop();
        resolve(data.result);
      };
      const post = (): void => isolatedFrame()?.contentWindow?.postMessage({ type: 'probe', call, mainAsset }, '*');
      window.addEventListener('message', onMessage);
      const ask = setInterval(post, 250);
      const give = setTimeout(() => {
        stop();
        reject(new Error(isolatedFrame() === null ? 'no isolated frame in the page' : 'the isolated frame did not answer'));
      }, timeoutMs);
      post();
    });

  (window as unknown as { __shelltownTest: unknown }).__shelltownTest = {
    instanceId: crypto.randomUUID(),
    transportKind: transport.kind,
    crossOriginIsolated: window.crossOriginIsolated,
    isSecureContext: window.isSecureContext,
    frames: frameCount,
    statuses,
    hostEvents,
    floodState: () => ({ next: floodNext, outOfOrder: floodOutOfOrder }),
    lines,
    batches,
    violations,
    received: () => received,
    keepLines: (keep: boolean) => {
      keepLines = keep;
    },
    clear: () => {
      lines.length = 0;
      batches.length = 0;
      received = 0;
      floodNext = 0;
      floodOutOfOrder = 0;
    },
    send: (line: string) => transport.send(line),
    /** Waits for the first line that contains `needle` (after the reset, not counting the past). */
    waitForLine: (needle: string, timeoutMs = 5000) =>
      new Promise<string>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`no line containing ${needle}`)), timeoutMs);
        waiters.push({
          match: (line) => line.includes(needle),
          resolve: (line) => {
            clearTimeout(timer);
            resolve(line);
          },
        });
      }),
    panelProbe,
    /** The simulation will run off the render thread: worker module served by the scheme, buffers transferred. */
    workerProbe: (): Promise<unknown> =>
      new Promise((resolve) => {
        const worker = new Worker(workerScriptURL(echoWorkerUrl), { type: 'module' });
        worker.onmessage = (event: MessageEvent<{ reply: string; buffer: ArrayBuffer; sharedArrayBuffer: string }>) => {
          resolve({
            reply: event.data.reply,
            transferred: new Int32Array(event.data.buffer)[0],
            sharedArrayBufferInPage: typeof SharedArrayBuffer,
            sharedArrayBufferInWorker: event.data.sharedArrayBuffer,
          });
          worker.terminate();
        };
        worker.onerror = (event) => resolve({ error: event.message });
        const buffer = new ArrayBuffer(4);
        worker.postMessage(buffer, [buffer]);
      }),
  };
}
