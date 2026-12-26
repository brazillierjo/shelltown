// The dock's browser, without DOM so it can be tested: what the address field turns into an address, and what the host's report of
// its web view becomes for the page (bounded text, never markup).
import { boundedText } from '../../conversation/safe.ts';

/** What the person typed into an address: http for this Mac and local names (`localhost:5173`, `127.0.0.1:8000`, `mac.local`),
 *  https otherwise; only http and https. Null for what is no web address. */
export function toAddress(input: string): string | null {
  const text = input.trim();
  if (text === '' || /\s/.test(text)) return null;
  const local = /^(localhost|127\.\d+\.\d+\.\d+|\[::1\]|[\w-]+\.local)(:\d+)?(\/|$)/i.test(text);
  const withScheme = /^[a-z][a-z\d+.-]*:/i.test(text) && !/^(localhost|[\w.-]+):\d+/i.test(text) ? text : `${local ? 'http' : 'https'}://${text}`;
  let url: URL;
  try { url = new URL(withScheme); } catch { return null; }
  if ((url.protocol !== 'http:' && url.protocol !== 'https:') || url.hostname === '') return null;
  // What the host would refuse anyway (BrowserPolicy.loadable): too long, or a name and a password in the address.
  if (url.href.length > 2048 || url.username !== '' || url.password !== '') return null;
  if (!local && !url.hostname.includes('.') && url.hostname !== 'localhost') return null;
  return url.href;
}

/** Why the last load failed (native/Host/BrowserPolicy.swift `Failure`): one translated line each, `browser.failed.<reason>`. */
const BROWSER_FAILURES = ['connect', 'host', 'certificate', 'insecure', 'crashed', 'other'] as const;
type BrowserFailure = (typeof BROWSER_FAILURES)[number];

/** What the page shows of the browser: its address and title (text, bounded), whether it can go back or forward, loads, and why
 *  the last load failed (null when it did not). */
export interface BrowserView { url: string; title: string; canGoBack: boolean; canGoForward: boolean; loading: boolean; failure: BrowserFailure | null }

/** The host's report (`{type: 'browser', …}`), as the page keeps it; null for anything else. */
export function browserView(e: { readonly type: string; readonly [field: string]: unknown }): BrowserView | null {
  if (e.type !== 'browser') return null;
  const failure = BROWSER_FAILURES.find((f) => f === e.failure) ?? null;
  return { url: boundedText(e.url, 2048), title: boundedText(e.title, 300), canGoBack: e.canGoBack === true, canGoForward: e.canGoForward === true, loading: e.loading === true, failure };
}
