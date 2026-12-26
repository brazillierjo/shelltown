// "Send feedback…": the page asks the host only on a real click. Logic only: the bridge is a stand-in.
import { beforeEach, describe, expect, it, vi } from 'vitest';

const port = { postMessage: vi.fn() };
let inApp = true;
vi.mock('./bridge.ts', () => ({ nativeBridgePort: () => (inApp ? port : null) }));
const { inNativeHost, sendFeedback } = await import('./host.ts');

const click = (isTrusted: boolean): Event => ({ isTrusted }) as Event;

describe('send feedback', () => {
  beforeEach(() => { port.postMessage.mockClear(); inApp = true; });

  it('a real click asks the host, with nothing but the signal', () => {
    sendFeedback(click(true));
    expect(port.postMessage).toHaveBeenCalledExactlyOnceWith({ signal: 'feedback' });
  });

  it("a script's click asks for nothing", () => {
    sendFeedback(click(false));
    expect(port.postMessage).not.toHaveBeenCalled();
  });

  it('a browser tab has no host: no entry, and a click does nothing', () => {
    inApp = false;
    expect(inNativeHost()).toBe(false);
    sendFeedback(click(true));
    expect(port.postMessage).not.toHaveBeenCalled();
  });
});
