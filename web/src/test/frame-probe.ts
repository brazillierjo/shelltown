// Test build only: what the isolated panel frame manages to do, or not. All these attempts must fail,
// except `scripts`: the frame runs, and nothing else.

function attempt(action: () => unknown): string {
  try {
    const value = action();
    return `allowed: ${String(value)}`;
  } catch (error) {
    return `refused: ${error instanceof Error ? error.name : String(error)}`;
  }
}

async function attemptAsync(action: () => Promise<unknown>): Promise<string> {
  try {
    const value = await action();
    return `allowed: ${String(value)}`;
  } catch (error) {
    return `refused: ${error instanceof Error ? error.name : String(error)}`;
  }
}

function imageLoads(url: string): Promise<boolean> {
  return new Promise((resolve) => {
    const image = new Image();
    image.onload = () => resolve(true);
    image.onerror = () => resolve(false);
    image.src = url;
  });
}

export function installFrameProbe(): void {
  window.addEventListener('message', (event: MessageEvent<unknown>) => {
    if (event.source !== window.parent) return;
    const request = event.data as { type?: unknown; call?: unknown; mainAsset?: string } | null;
    if (request?.type !== 'probe') return;
    void (async () => {
      const webkit = (window as unknown as { webkit?: { messageHandlers?: { shelltown?: { postMessage(body: string): void }; shelltownHost?: { postMessage(body: string): void } } } }).webkit;
      const element = document.createElement('div');
      const result = {
        origin: self.origin,
        href: location.href,
        scripts: 'allowed',
        bridgeVisible: webkit?.messageHandlers?.shelltown !== undefined,
        webkitVisible: webkit !== undefined,
        parentDom: attempt(() => window.parent.document.title),
        innerHTML: attempt(() => {
          element.innerHTML = '<b>x</b>';
          return element.innerHTML;
        }),
        eval: attempt(() => (0, eval)('1 + 1')),
        // eslint-disable-next-line @typescript-eslint/no-implied-eval, @typescript-eslint/no-unsafe-call -- the probe checks that the CSP refuses it
        newFunction: attempt(() => new Function('return 1')()),
        localStorage: attempt(() => localStorage.length),
        windowOpen: attempt(() => window.open('https://example.invalid/')),
        // From a real module: the request goes out with Origin: null, and the host must refuse it.
        importMainAsset: await attemptAsync(() => import(/* @vite-ignore */ String(request.mainAsset))),
        fetchLocal: await attemptAsync(() => fetch(new URL('index.html', location.href)).then((r) => r.status)),
        fetchRemote: await attemptAsync(() => fetch('https://example.invalid/').then((r) => r.status)),
        remoteImage: await imageLoads('https://example.invalid/x.png'),
        dataImage: await imageLoads('data:image/gif;base64,R0lGODlhAQABAAAAACw='),
        blobImageAllowed: await imageLoads(URL.createObjectURL(new Blob(['<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>'], { type: 'image/svg+xml' }))),
      };
      window.parent.postMessage({ type: 'probe-result', call: request.call, result }, '*');
    })();
  });
}
