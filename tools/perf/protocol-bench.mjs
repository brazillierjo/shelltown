#!/usr/bin/env node
// Protocol benchmark: size and parse time of a snapshot of 100 sessions and 30 rooms, in JavaScriptCore (WKWebView's engine, outside WKWebView).
// Usage: node tools/perf/protocol-bench.mjs <temporary-folder>
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const EX = join(HERE, '../../shared/protocol/examples');
const out = process.argv[2];
if (!out) { console.error('temporary folder expected'); process.exit(2); }
const read = (n) => JSON.parse(readFileSync(join(EX, `${n}.json`), 'utf8'));

const base = read('client.snapshot');
const data = structuredClone(base.data);
const sources = data.sessions.filter((s) => s.source === 'claude-spawned' || s.source === 'claude-local');
data.rooms = [];
for (let i = 0; i < 30; i += 1) data.rooms.push({ ...base.data.rooms[1], id: `rom_${i}`, name: `salle-${i}`, row: Math.floor(i / 10), order: i % 10 });
data.sessions = [];
for (let i = 0; i < 100; i += 1) data.sessions.push({ ...sources[i % sources.length], id: `ses_${i}`, roomId: `rom_${i % 30}`, seat: i % 8, appearanceSeed: i });
data.projects = [];
for (let i = 0; i < 30; i += 1) data.projects.push({ ...base.data.projects[0], id: `prj_${i}`, name: `projet-${i}`, roomId: `rom_${i}` });
data.tools = [];
for (let i = 0; i < 40; i += 1) data.tools.push({ ...base.data.tools[2], id: `tol_${i}`, name: `mcp__serveur${i}__outil` });
const snapshot = JSON.stringify({ ...base, data });
const patch = JSON.stringify(read('client.evt.session.updated'));
const message = JSON.stringify(read('client.evt.message.upserted'));
const frame = JSON.stringify(read('client.str.terminal.frame'));
const welcome = JSON.stringify(read('client.welcome'));
const page = { ...read('client.res.transcript.page') };
const humans = page.result.messages;
page.result.messages = [];
for (let i = 0; i < 100; i += 1) page.result.messages.push({ ...humans[i % 2], id: `msg_${i}`, ordinal: i });
const pageText = JSON.stringify(page);
for (const [n, t] of Object.entries({ snapshot, patch, message, frame, welcome, page: pageText })) writeFileSync(join(out, `${n}.line`), t);

const script = `
var names = ['snapshot','page','message','welcome','patch','frame'];
for (var i = 0; i < names.length; i++) {
  var t = read('${out}/' + names[i] + '.line');
  var n = t.length > 100000 ? 200 : 5000;
  var xs = [];
  for (var r = 0; r < n; r++) { var a = preciseTime(); JSON.parse(t); xs.push((preciseTime() - a) * 1e6); }
  xs.sort(function (p, q) { return p - q; });
  print(names[i] + ' bytes=' + t.length + ' parse_us_median=' + xs[n >> 1].toFixed(1) + ' p99=' + xs[Math.floor(n * 0.99)].toFixed(1));
}
`;
writeFileSync(join(out, 'bench.js'), script);
const jsc = '/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc';
console.log(execFileSync(jsc, [join(out, 'bench.js')], { encoding: 'utf8' }));
console.log(`node: snapshot ${Buffer.byteLength(snapshot)} bytes, 100 sessions, 30 rooms, 40 tools`);
