// Sanitising: all conversation content is hostile. Pure functions, no DOM.
/* eslint-disable no-control-regex -- these expressions look for control characters on purpose, to remove or refuse them */

// Escape sequences: CSI, OSC (title, OSC 8 link, OSC 52 clipboard), DCS, APC, PM, SOS, and short forms.
// biome-ignore lint: deliberately broad expressions.
const ESC_SEQ = /\u001b(?:\][^\u0007\u001b]*(?:\u0007|\u001b\\)?|[P^_X][^\u001b]*(?:\u001b\\)?|\[[0-?]*[ -/]*[@-~]?|[ -/]+[0-~]?|[@-Z\\-_0-9=>]?)/g;
const C1_SEQ = /\u009b[0-?]*[ -/]*[@-~]?|[\u009d\u0090\u009e\u009f\u0098][^\u0007\u009c]*[\u0007\u009c]?/g;
const CONTROLS = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/g;
const BIDI = /[‪-‮⁦-⁩]/g;

/** Conversation text: no escape sequence, no control character, no bidirectional override. Keeps \n and \t. */
export function neutralize(text: string): string {
  return text.replace(ESC_SEQ, '').replace(C1_SEQ, '').replace(/\r\n?/g, '\n').replace(/[\u2028\u2029]/g, '\n').replace(CONTROLS, '').replace(BIDI, '');
}

/** One bounded line of untrusted text the native host reports (an address, a title, a simulator's name): no control character,
 *  no bidirectional mark or override, at most `max` characters; '' for what is no string. */
export const boundedText = (v: unknown, max: number): string => (typeof v === 'string' ? v.replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '').slice(0, max) : '');

/** Terminal output: like `neutralize`, and a lone carriage return erases the current line (progress bars). */
export type LinkVerdict =
  | { ok: true; url: string; host: string; idn: boolean }
  | { ok: false; reason: 'length' | 'invalid' | 'scheme' | 'credentials' | 'blank' };

/** External link: http and https only, real host (punycode as the browser computes it), never credentials in the address. */
export function classifyUrl(raw: string): LinkVerdict {
  const s = raw.trim();
  if (s === '') return { ok: false, reason: 'blank' };
  if (s.length > 2048) return { ok: false, reason: 'length' };
  if (/[\u0000- \u007f-\u009f‪-‮⁦-⁩]/.test(s)) return { ok: false, reason: 'invalid' };
  let u: URL;
  try { u = new URL(s); } catch { return { ok: false, reason: 'invalid' }; }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return { ok: false, reason: 'scheme' };
  if (u.username !== '' || u.password !== '') return { ok: false, reason: 'credentials' };
  if (u.hostname === '') return { ok: false, reason: 'invalid' };
  return { ok: true, url: u.href, host: u.hostname, idn: u.hostname.split('.').some((p) => p.startsWith('xn--')) };
}

/** Real host of an http(s) address, to display next to a blocked remote image. */
export function hostOf(raw: string): string | null {
  const v = classifyUrl(raw);
  return v.ok ? v.host : null;
}

/** Image type the frame agrees to display (never SVG). */
export const SAFE_IMAGE_MIME = /^image\/(png|jpeg|gif|webp)$/;

/** Frame side: a `blob:` address for an image of a safe type, null for anything else. */
export const safeImageUrl = (blob: Blob | null): string | null => (blob !== null && SAFE_IMAGE_MIME.test(blob.type) ? URL.createObjectURL(blob) : null);

export const clip = (s: string, n: number): string => (s.length <= n ? s : `${s.slice(0, n - 1)}…`);
