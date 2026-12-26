// The app's own licence and the notices of the open-source software it ships: one text file, under Help > Acknowledgements.
//   node scripts/third-party.mjs OUT.txt
// It lists the npm packages the interface is built with (the production dependencies of web/package.json and theirs) and the
// crates the engine, the hook and the MCP helper link (their normal dependencies, for this Mac's target: no development or build-only
// dependency, no optional feature). Each licence text is printed once, under the packages that carry it. A package without a
// licence file is still listed, with the licence its manifest declares. Run by scripts/build-app.sh.
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const out = process.argv[2];
if (!out) { console.error('usage: third-party.mjs OUT.txt'); process.exit(2); }

/** The licence texts found at the top of a package's folder (LICENSE, LICENSE-MIT, COPYING…), in name order. */
function licenceTexts(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((f) => /^(licen[cs]e|copying|notice)([-.].*)?$/i.test(f)).sort()
    .map((f) => readFileSync(join(dir, f), 'utf8').replace(/\r\n/g, '\n').trim()).filter((t) => t !== '');
}

const packages = new Map();   // "name version" → { name, version, licence, texts }
const add = (name, version, licence, dir) => packages.set(`${name} ${version}`, { name, version, licence: licence || 'see the text', texts: licenceTexts(dir) });

// npm: the production dependencies of the interface, and what they depend on.
const modules = join(root, 'web', 'node_modules');
const seen = new Set();
const walk = (name) => {
  if (seen.has(name)) return;
  seen.add(name);
  const dir = join(modules, name), manifest = join(dir, 'package.json');
  if (!existsSync(manifest)) throw new Error(`web/node_modules/${name} is missing: run npm ci in web/`);
  const pkg = JSON.parse(readFileSync(manifest, 'utf8'));
  add(pkg.name, pkg.version, typeof pkg.license === 'string' ? pkg.license : pkg.license?.type, dir);
  Object.keys(pkg.dependencies ?? {}).forEach(walk);
};
Object.keys(JSON.parse(readFileSync(join(root, 'web', 'package.json'), 'utf8')).dependencies ?? {}).forEach(walk);

// Cargo: what the shipped binaries link.
const meta = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', 'aarch64-apple-darwin',
  '--manifest-path', join(root, 'engine', 'Cargo.toml')], { maxBuffer: 1 << 28 }).toString());
const byId = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const members = new Set(meta.workspace_members);
const linked = new Set();
const follow = (id) => {
  if (linked.has(id)) return;
  linked.add(id);
  for (const dep of nodes.get(id)?.deps ?? []) if (dep.dep_kinds.some((k) => k.kind === null)) follow(dep.pkg);
};
for (const id of members) if (['shelltown-engine', 'shelltown-hook', 'shelltown-mcp'].includes(byId.get(id).name)) follow(id);
for (const id of linked) {
  if (members.has(id)) continue;
  const p = byId.get(id);
  add(p.name, p.version, p.license, dirname(p.manifest_path));
}

// One section per distinct licence text; the packages that have no text of their own at the end.
const sorted = [...packages.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
const groups = new Map();
const bare = [];
for (const p of sorted) {
  if (p.texts.length === 0) { bare.push(p); continue; }
  for (const text of p.texts) { if (!groups.has(text)) groups.set(text, []); groups.get(text).push(p); }
}
const line = (p) => `  ${p.name} ${p.version} (${p.licence})`;
const rule = '-'.repeat(100);
let text = `Shelltown is free software, under the MIT licence.

Shelltown is an independent project, not affiliated with Anthropic or OpenAI. Claude Code and Codex are not part of it and come
with their own terms.

The weather of the Manhattan view, when turned on, comes from MET Norway, under the CC BY 4.0 licence.

${rule}
Shelltown
${rule}

${readFileSync(join(root, 'LICENSE'), 'utf8').trim()}

${rule}

Shelltown includes the open-source software listed here, with thanks to its authors.\n${sorted.length} packages: ${sorted.map((p) => p.name).join(', ')}.\n`;
for (const [licence, users] of groups) text += `\n${rule}\n${users.map(line).join('\n')}\n${rule}\n\n${licence}\n`;
if (bare.length > 0) text += `\n${rule}\nUnder the licence their manifest declares, without a text of their own in the package:\n${bare.map(line).join('\n')}\n${rule}\n`;
writeFileSync(out, text);
console.log(`${sorted.length} packages, ${groups.size} licence texts, ${bare.length} without a text: ${out}`);
