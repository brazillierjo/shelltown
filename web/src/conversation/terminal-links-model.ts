// Addresses and files in the text a CLI printed (issue 127). Pure: the terminal view asks it what a line of the screen could be
// clicked for. What it finds is only a candidate: terminal text is untrusted, so the host decides what an address may do (its
// sheet), and the engine decides what a path may do (it resolves it itself, from the folder the terminal started in).

/** Longest address and longest path text the page offers (the engine takes 512 bytes of path). */
const URL_MAX = 2048;
const PATH_MAX = 512;
/** Rows a link may run over. The engine reads the same number of rows back (`WRAP_ROWS`). */
export const LINK_ROWS = 4;

export interface LinkSpan {
  /** Offsets in the line given to `findLinks` (end excluded). */
  start: number;
  end: number;
  kind: 'url' | 'path';
  /** What is sent on: the address as the URL parser writes it, or the exact path text on screen. */
  text: string;
}

const URL_RE = /https?:\/\/[^\s<>"'`]+/gi;
const TOKEN_RE = /[^\s<>"'`()[\]{}|,;]+/g;
const TRAILING = /[.,;:!?)\]}>]+$/;

/** An address worth a click: http or https, a host, no user name or password, no control character. */
function validUrl(raw: string): string | null {
  if (raw.length > URL_MAX || !/^https?:\/\/[^/\\?#]/i.test(raw)) return null; // the parser would mend `https:///host`
  for (let i = 0; i < raw.length; i++) if (raw.charCodeAt(i) < 0x20 || raw.charCodeAt(i) === 0x7f) return null;
  let u: URL;
  try { u = new URL(raw); } catch { return null; }
  if (u.protocol !== 'https:' && u.protocol !== 'http:') return null;
  if (u.username !== '' || u.password !== '' || u.hostname === '') return null;
  return u.href;
}

/** Drops what ends a sentence, not an address: a `)` stays when the address opened one. */
function trimUrl(s: string): string {
  let t = s;
  for (;;) {
    const last = t.at(-1) ?? '';
    const closes = (t.match(/\)/g) ?? []).length, opens = (t.match(/\(/g) ?? []).length;
    if ('.,;:!?>]}'.includes(last) || (last === ')' && closes > opens)) t = t.slice(0, -1);
    else return t;
  }
}

/** The path part of a token, without a `:line` or `:line:column` suffix. */
function pathCore(token: string): string {
  let s = token;
  for (let i = 0; i < 2; i++) {
    const m = /^(.*):\d+$/.exec(s);
    if (m === null) break;
    s = m[1] ?? s;
  }
  return s;
}

const EXT = /\.[A-Za-z][A-Za-z0-9]{1,7}$/;

/** Whether a token looks like a file or a folder (the engine checks that it is one). */
function pathLike(core: string): boolean {
  if (core.length < 3 || core.length > PATH_MAX || core.includes(':') || core.startsWith('//') || core.includes('://')) return false;
  if (core.includes('@') && !core.includes('/')) return false; // user@host
  if (core.startsWith('~/') || core.startsWith('./') || core.startsWith('../')) return true;
  if (core.startsWith('/')) return EXT.test(core) || core.indexOf('/', 1) > 0; // not a slash command such as /clear
  if (core.includes('/')) return EXT.test(core) || core.endsWith('/');
  return EXT.test(core) && !core.startsWith('.');
}

/** The addresses and the paths of one line, left to right, never overlapping. */
export function findLinks(line: string): LinkSpan[] {
  const out: LinkSpan[] = [];
  const taken: Array<[number, number]> = [];
  for (const m of line.matchAll(URL_RE)) {
    const raw = trimUrl(m[0]);
    const href = validUrl(raw);
    taken.push([m.index, m.index + m[0].length]);
    if (href !== null) out.push({ start: m.index, end: m.index + raw.length, kind: 'url', text: href });
  }
  for (const m of line.matchAll(TOKEN_RE)) {
    const start = m.index, end = start + m[0].length;
    if (taken.some(([a, b]) => start < b && end > a)) continue;
    const token = m[0].replace(TRAILING, '');
    if (token === '') continue;
    const core = pathCore(token);
    if (!pathLike(core)) continue;
    out.push({ start, end: start + token.length, kind: 'path', text: token });
  }
  return out.sort((a, b) => a.start - b.start);
}

const CLI_URL_RE = /(?:https?|file):\/\/\S+/gi;

/** Whether the character at `i` is in an address the CLI itself would open on a plain click: Claude Code's full-screen renderer opens
 *  an http, https or file address under the pointer (issue 148), outside the host's sheet. A little wider than what it takes. */
export function cliOpensAt(line: string, i: number): boolean {
  for (const m of line.matchAll(CLI_URL_RE)) if (i >= m.index && i < m.index + m[0].length) return true;
  return false;
}

/** Whether a row carries on the line of the row above: the terminal wrapped it, or the text fills the last column and goes on in
 *  the first column of the next row (what a CLI that wraps itself draws). */
export function continues(prevLast: string, nextFirst: string, nextWrapped: boolean): boolean {
  if (nextWrapped) return true;
  const filled = (c: string): boolean => c !== '' && c !== ' ' && c !== ' ';
  return filled(prevLast) && filled(nextFirst);
}
