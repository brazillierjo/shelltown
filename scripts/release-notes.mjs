// Checks the release notes of one version, which "What's new" shows in the app:
//   node scripts/release-notes.mjs 1.0.0          prints the title and the number of items
// The source is shared/release-notes/<x.y.z>.md, read with the app's own reader (web/src/core/release-notes.ts).
// Fails when the file is missing or has no title or no item: scripts/release.sh relies on it.
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseNotes } from '../web/src/core/release-notes.ts';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const fail = (message) => { console.error(`release-notes: ${message}`); process.exit(1); };

const version = process.argv[2] ?? '';
if (!/^\d+\.\d+\.\d+$/.test(version)) fail(`"${version}" is not a version (x.y.z)`);
let source;
try { source = readFileSync(join(root, 'shared', 'release-notes', `${version}.md`), 'utf8'); } catch { fail(`shared/release-notes/${version}.md is missing`); }
const release = parseNotes(version, source);
if (release.title === '' || release.items.length === 0) fail(`shared/release-notes/${version}.md needs a title (# …) and a list (- …)`);
console.log(`release-notes: ${version}, "${release.title}", ${release.items.length} items`);
