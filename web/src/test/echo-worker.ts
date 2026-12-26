// Test build only: checks a worker module under the CSP, Trusted Types and COEP.
self.onmessage = (event: MessageEvent<ArrayBuffer>) => {
  new Int32Array(event.data)[0] = 42;
  (self as unknown as Worker).postMessage(
    { reply: 'hello from the worker', buffer: event.data, sharedArrayBuffer: typeof SharedArrayBuffer },
    [event.data],
  );
};
