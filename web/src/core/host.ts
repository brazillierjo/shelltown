// What the page tells the native host, outside the engine protocol. No effect in a browser tab.
import { nativeBridgePort } from './bridge.ts';

/**
 * To be called once, two rAF after the first render. The host keeps the web view invisible until then, so that the window
 * never shows a white flash. Without this signal, the view appears anyway after 4 s.
 */
export function signalFirstFrame(): void {
  nativeBridgePort()?.postMessage({ signal: 'first-frame' });
}

/** Native Settings window (⌘,). Returns false in a browser tab: the page then opens its own panel. */
export function openNativeSettings(): boolean {
  const port = nativeBridgePort();
  if (port === null || port === undefined) return false;
  port.postMessage({ signal: 'open-settings' });
  return true;
}

/** Something the Settings window shows changed by itself (Shelltown's MCP server, issue #90): an open window describes its panes
 *  again; a closed one stays closed. No parameter. */
export function signalSettingsChanged(): void {
  nativeBridgePort()?.postMessage({ signal: 'settings-changed' });
}

/** Whether the page runs in the app, which "Send feedback…" needs (the host copies the diagnostic and opens the browser). */
export const inNativeHost = (): boolean => nativeBridgePort() !== null;

/** "Send feedback…" (help panel, corner menu) and "Report a Problem…" (where the page says the engine keeps stopping): the host
 *  copies the diagnostic and opens the project's issues in the browser, as Help › Report a Problem does. Only on a real click or key (`isTrusted`): a script's click asks for nothing. The signal carries
 *  nothing; the host knows the address and opens it at most every 2 s. */
export function sendFeedback(e: Event): void {
  if (e.isTrusted) nativeBridgePort()?.postMessage({ signal: 'feedback' });
}

/** The chosen language (`system`: the Mac's), so that native menus and windows follow. No effect in a tab. */
export function signalLanguage(choice: string): void {
  nativeBridgePort()?.postMessage({ signal: 'lang', lang: choice });
}

/** The interface's text size, in percent: the host zooms the whole page by as much. No effect in a tab. */
export function signalZoom(percent: number): void {
  nativeBridgePort()?.postMessage({ signal: 'zoom', percent });
}

/** The Manhattan view shows (sent when it opens, then once a minute while it stays): the host refreshes the weather if the person
 *  turned it on and its own rule says it is due (at most every 30 minutes). Nothing else is said. No effect in a tab. */
export function signalWeather(): void {
  nativeBridgePort()?.postMessage({ signal: 'weather' });
}

/** The screen kept awake (on) while the app is open, as `caffeinate -d`, or let sleep again (off). No effect in a tab. */
export function signalAwake(on: boolean): void {
  nativeBridgePort()?.postMessage({ signal: 'awake', on });
}

/** Rectangles `[x, y, width, height]` (CSS px) of the controls under the title bar: the window cannot be dragged from them. No effect in a tab. */
export function signalDragHoles(rects: number[][]): void {
  nativeBridgePort()?.postMessage({ signal: 'holes', rects });
}

/** The browser of the tools' dock (the host's own web view): load an address (http or https only, the host checks it again), go back,
 *  forward, reload or stop. No effect in a tab. */
export function signalBrowser(op: 'open' | 'back' | 'forward' | 'reload' | 'stop', url?: string): void {
  nativeBridgePort()?.postMessage(url === undefined ? { signal: 'browser', op } : { signal: 'browser', op, url });
}

/** Where a native view of the dock lies (`[x, y, width, height]`, CSS px from the window's top left), or null to hide it. No effect
 *  in a tab. */
export function signalPane(kind: 'browser' | 'simulator', rect: number[] | null): void {
  nativeBridgePort()?.postMessage({ signal: 'pane', kind, rect });
}

/** The iOS Simulator of the tools' dock (the host's `SimulatorPane`): list the simulators, boot or shut one down (`udid`), show one
 *  (`select`, null for none), or open the app where the person taps and types into them. No effect in a tab. */
export function signalSimulator(op: 'refresh' | 'boot' | 'shutdown' | 'select' | 'open-app', udid?: string | null): void {
  nativeBridgePort()?.postMessage(udid === undefined ? { signal: 'simulator', op } : { signal: 'simulator', op, udid });
}

/** The microphone beside a conversation's terminal (the host's `Dictation`): start (taken only right after a click or a key the host
 *  saw), stop and hand over the text, cancel, or open the System Settings page that grants the microphone or speech recognition. `start` may name a language (a BCP-47 tag; none
 *  is the Mac's own); `locales` asks which languages the transcriber offers (answered as a host event, no microphone involved).
 *  Returns false in a browser tab, where there is no microphone to ask for. */
export function signalDictation(op: 'start' | 'stop' | 'cancel' | 'settings' | 'locales', arg?: string): boolean {
  const port = nativeBridgePort();
  if (op === 'settings') { if (arg === 'microphone' || arg === 'speech') port?.postMessage({ signal: 'dictation', op, pane: arg }); }
  else if (op === 'start' && arg !== undefined && arg !== '') port?.postMessage({ signal: 'dictation', op, locale: arg });
  else port?.postMessage({ signal: 'dictation', op });
  return port !== null;
}

/** External link: goes through the host's explicit prompt, which shows the real host name. In a tab, opens normally. */
export function openExternal(url: string): void {
  window.open(url, '_blank', 'noopener');
}
