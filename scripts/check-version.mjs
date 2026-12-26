// Checks that every place that carries the version says the same thing as the root VERSION file (SemVer, x.y.z).
// Run by `npm test`, by the pre-commit hook and by scripts/build-app.sh. `scripts/release.sh` bumps all of them together.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..');
const read = (path) => readFileSync(resolve(ROOT, path), 'utf8');
const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;

const version = read('VERSION').trim();
const problems = [];
if (!SEMVER.test(version)) problems.push(`VERSION: "${version}" is not x.y.z`);

const expect = (where, found) => {
  if (found !== version) problems.push(`${where}: ${found ?? 'missing'} (VERSION is ${version})`);
};

const cargo = read('engine/Cargo.toml');
expect('engine/Cargo.toml [workspace.package] version', /\[workspace\.package\]\s*\nversion = "([^"]+)"/.exec(cargo)?.[1]);
for (const crate of ['core', 'store', 'engine', 'hook', 'mcp']) {
  const manifest = read(`engine/shelltown-${crate}/Cargo.toml`);
  if (!/^version\.workspace = true$/m.test(manifest)) problems.push(`engine/shelltown-${crate}/Cargo.toml: must use version.workspace = true`);
  expect(`engine/Cargo.lock shelltown-${crate}`, new RegExp(`name = "shelltown-${crate}"\\nversion = "([^"]+)"`).exec(read('engine/Cargo.lock'))?.[1]);
}

const pkg = JSON.parse(read('web/package.json'));
expect('web/package.json', pkg.version);
const lock = JSON.parse(read('web/package-lock.json'));
expect('web/package-lock.json', lock.version);
expect('web/package-lock.json packages[""]', lock.packages?.['']?.version);

if (!new RegExp(`^## \\[${version.replaceAll('.', '\\.')}\\]`, 'm').test(read('CHANGELOG.md'))) {
  problems.push(`CHANGELOG.md: no "## [${version}]" section`);
}

if (problems.length > 0) {
  console.error(`check-version: the version is not consistent:\n  ${problems.join('\n  ')}`);
  process.exit(1);
}
console.log(`check-version: ${version} everywhere`);
