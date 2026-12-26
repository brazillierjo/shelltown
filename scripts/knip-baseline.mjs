#!/usr/bin/env node
// Runs knip in web/ and compares its findings with the known list `web/knip-baseline.json`.
//
//   node scripts/knip-baseline.mjs            fails if knip finds something that is not in the known list
//   node scripts/knip-baseline.mjs --update   rewrites the known list (do this when dead code is removed)
//
// Why a known list: the existing dead code (issue #11) must not block commits, but nothing new may be added to it. The list may
// only shrink. `npm run knip:strict` (knip alone) shows everything, without the list.
// Key of a finding: "category|file|name" (no line number, so it does not move on every edit).
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { resolve } from 'node:path';

const web = resolve(import.meta.dirname, '../web');
const baselinePath = resolve(web, 'knip-baseline.json');
const update = process.argv.includes('--update');

const run = spawnSync('npx', ['--no-install', 'knip', '--reporter', 'json', '--no-progress'], { cwd: web, encoding: 'utf8', maxBuffer: 64 << 20 });
let report;
try {
  report = JSON.parse(run.stdout);
} catch {
  console.error('knip did not produce a readable report.\n' + (run.stderr || run.stdout || '(no output)'));
  process.exit(2);
}

const found = new Set();
for (const issue of report.issues ?? []) {
  for (const [category, items] of Object.entries(issue)) {
    if (!Array.isArray(items)) continue;
    for (const item of items) found.add(`${category}|${issue.file}|${item.name}`);
  }
}

if (update) {
  writeFileSync(baselinePath, JSON.stringify({ comment: 'Known knip findings, to be removed with issue #11. Do not add to it by hand.', known: [...found].sort() }, null, 2) + '\n');
  console.log(`knip: ${found.size} known findings recorded in web/knip-baseline.json`);
  process.exit(0);
}

const known = new Set(existsSync(baselinePath) ? JSON.parse(readFileSync(baselinePath, 'utf8')).known : []);
const added = [...found].filter((k) => !known.has(k)).sort();
const fixed = [...known].filter((k) => !found.has(k)).sort();

if (fixed.length > 0) {
  console.log(`knip: ${fixed.length} known finding(s) fixed. Rerun "node scripts/knip-baseline.mjs --update" to record it.`);
}
if (added.length > 0) {
  console.error(`knip: ${added.length} new unused-code finding(s) (category|file|name):`);
  for (const k of added) console.error(`  ${k}`);
  console.error('Remove them (unused export, file, dependency), or drop "export". Details: cd web && npm run knip:strict');
  process.exit(1);
}
console.log(`knip: nothing new (${known.size} known findings remain to be handled, issue #11).`);
