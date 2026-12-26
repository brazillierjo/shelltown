// Access to the native bridge from the page.
//
// The bridge lives in a separate JavaScript world (native/Host/WebHost.swift). The page's world does not see
// window.webkit.messageHandlers, and the isolated panel frame even less. The page opens a channel only once, at startup:
// a MessagePort handed by window.postMessage to the bridge script, which accepts only the page itself.

/** What the bridge accepts: a string is a line for the engine, an object is a signal for the host. */
export interface BridgePort {
  postMessage(message: string | { signal: 'first-frame' | 'open-settings' | 'settings-changed' | 'feedback' | 'weather' } | { signal: 'lang'; lang: string } | { signal: 'holes'; rects: number[][] } | { signal: 'zoom'; percent: number } | { signal: 'awake'; on: boolean }
    | { signal: 'browser'; op: 'open' | 'back' | 'forward' | 'reload' | 'stop'; url?: string }
    | { signal: 'pane'; kind: 'browser' | 'simulator'; rect: number[] | null }
    | { signal: 'dictation'; op: 'start' | 'stop' | 'cancel' | 'settings' | 'locales'; pane?: 'microphone' | 'speech'; locale?: string }
    | { signal: 'simulator'; op: 'refresh' | 'boot' | 'shutdown' | 'select' | 'open-app'; udid?: string | null }): void;
}

let opened: BridgePort | null | undefined;

/** The channel to the native bridge, or `null` in an ordinary browser tab. */
export function nativeBridgePort(): BridgePort | null {
  if (opened !== undefined) return opened;
  if (typeof location === 'undefined' || location.protocol !== 'shelltown:') {
    opened = null;
    return null;
  }
  const channel = new MessageChannel();
  window.postMessage('shelltown-bridge', '*', [channel.port2]);
  opened = channel.port1;
  return opened;
}
