// What each version brings, for the person who uses the app: one file per version in shared/release-notes, in English only,
// bundled at build time.
//
// A file is a title (`# …`) and a list (`- …`, a continuation line indented by two spaces). Inside an item, `**words**` are
// strong and `` `words` `` are code; nothing else is markup, and nothing is ever inserted as HTML.

export interface Release { version: string; title: string; items: string[] }
/** A run of an item: plain, strong or code. */
export interface Run { text: string; kind: 'plain' | 'strong' | 'code' }

/** Reads one notes file. Lines that are neither the title nor an item (nor its continuation) are ignored. */
export function parseNotes(version: string, text: string): Release {
  const release: Release = { version, title: '', items: [] };
  for (const line of text.split('\n')) {
    if (line.startsWith('# ') && release.title === '') release.title = line.slice(2).trim();
    else if (line.startsWith('- ')) release.items.push(line.slice(2).trim());
    else if (line.startsWith('  ') && line.trim() !== '' && release.items.length > 0) release.items[release.items.length - 1] += ` ${line.trim()}`;
  }
  return release;
}

/** An item cut into runs: `**strong**` and `` `code` ``. An unclosed mark stays as it was written. */
export function runsOf(item: string): Run[] {
  const runs: Run[] = [];
  const re = /\*\*([^*]+)\*\*|`([^`]+)`/g;
  let at = 0;
  for (let m = re.exec(item); m !== null; m = re.exec(item)) {
    if (m.index > at) runs.push({ text: item.slice(at, m.index), kind: 'plain' });
    runs.push(m[1] !== undefined ? { text: m[1], kind: 'strong' } : { text: m[2] ?? '', kind: 'code' });
    at = m.index + m[0].length;
  }
  if (at < item.length) runs.push({ text: item.slice(at), kind: 'plain' });
  return runs;
}

/** 1 when a is the newer version, -1 when b is, 0 when equal: numbers compared part by part (1.10.0 is newer than 1.9.0). */
export function compareVersions(a: string, b: string): number {
  const pa = a.split('.').map(Number), pb = b.split('.').map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d !== 0 && !Number.isNaN(d)) return d > 0 ? 1 : -1;
  }
  return 0;
}

/** Every bundled release, the newest first. */
export function releases(): Release[] {
  const files = import.meta.glob<string>('../../../shared/release-notes/[0-9]*.md', { query: '?raw', import: 'default', eager: true });
  return Object.entries(files)
    .map(([path, text]) => parseNotes(path.slice(path.lastIndexOf('/') + 1, -'.md'.length), text))
    .sort((a, b) => compareVersions(b.version, a.version));
}
