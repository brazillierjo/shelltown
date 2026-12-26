#!/bin/zsh
# Cuts a release: scripts/release.sh <x.y.z>
#
# Checks a clean tree on `main`, bumps VERSION and every file derived from it (engine/Cargo.toml and Cargo.lock,
# web/package.json and its lockfile), requires the release notes of that version
# (shared/release-notes/<x.y.z>.md), moves the "Unreleased" section of CHANGELOG.md into a dated section, commits
# "Release vX.Y.Z" and creates the annotated tag vX.Y.Z. It pushes nothing: review, then
# `git push origin main && git push origin vX.Y.Z`. The app itself is then `scripts/build-app.sh final`.
set -euo pipefail
cd "${0:A:h}/.."

die() { print -u2 -- "release: $*"; exit 1; }

[[ $# -eq 1 ]] || die "usage: scripts/release.sh <x.y.z>"
NEW=$1
[[ $NEW =~ '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ]] || die "\"$NEW\" is not a SemVer version (x.y.z)"

[[ $(git branch --show-current) == main ]] || die "run it on main"
[[ -z $(git status --porcelain) ]] || die "the working tree is not clean"
git fetch -q origin main
[[ $(git rev-parse HEAD) == $(git rev-parse origin/main) ]] || die "main is not at origin/main: pull or push first"
git rev-parse -q --verify "refs/tags/v$NEW" >/dev/null && die "tag v$NEW already exists"

NOTES=shared/release-notes/$NEW.md
node scripts/release-notes.mjs "$NEW" >/dev/null 2>&1 \
  || die "write $NOTES first: a title (# …) and a list (- …), in English, for the people who use the app"

OLD=$(<VERSION); OLD=${OLD//[[:space:]]/}
node scripts/check-version.mjs >/dev/null || die "the current version is not consistent: run node scripts/check-version.mjs"
[[ $(printf '%s\n%s\n' "$OLD" "$NEW" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1) == $NEW && $OLD != $NEW ]] || die "$NEW is not greater than $OLD"

DATE=$(date +%F)
OLD=$OLD NEW=$NEW DATE=$DATE node --input-type=module <<'JS'
import { readFileSync, writeFileSync } from 'node:fs';
const { OLD, NEW, DATE } = process.env;
const edit = (path, fn) => writeFileSync(path, fn(readFileSync(path, 'utf8')));
const once = (text, from, to, where) => {
  if (!text.includes(from)) { console.error(`release: ${where}: "${from}" not found`); process.exit(1); }
  return text.replace(from, to);
};

writeFileSync('VERSION', `${NEW}\n`);
edit('engine/Cargo.toml', (t) => once(t, `[workspace.package]\nversion = "${OLD}"`, `[workspace.package]\nversion = "${NEW}"`, 'engine/Cargo.toml'));
edit('engine/Cargo.lock', (t) => t.replace(/(name = "shelltown-(?:core|store|engine|hook|mcp)"\nversion = )"[^"]+"/g, `$1"${NEW}"`));
edit('web/package.json', (t) => once(t, `"version": "${OLD}"`, `"version": "${NEW}"`, 'web/package.json'));
edit('web/package-lock.json', (t) => t.replace(`"version": "${OLD}"`, `"version": "${NEW}"`).replace(`"version": "${OLD}"`, `"version": "${NEW}"`));

edit('CHANGELOG.md', (t) => {
  const m = /^## \[Unreleased\]\n([\s\S]*?)(?=^## \[|^\[Unreleased\]:)/m.exec(t);
  if (!m || m[1].trim() === '') { console.error('release: CHANGELOG.md has nothing under "Unreleased"'); process.exit(1); }
  let out = t.replace(m[0], `## [Unreleased]\n\n## [${NEW}] - ${DATE}\n\n${m[1].trim()}\n\n`);
  const link = /^\[Unreleased\]: (.*)\/compare\/v[^.]+\.[^.]+\.[^.]+\.\.\.HEAD$/m.exec(out);
  if (!link) { console.error('release: CHANGELOG.md has no [Unreleased] compare link'); process.exit(1); }
  return out.replace(link[0], `[Unreleased]: ${link[1]}/compare/v${NEW}...HEAD\n[${NEW}]: ${link[1]}/compare/v${OLD}...v${NEW}`);
});
JS

node scripts/check-version.mjs
git add VERSION CHANGELOG.md engine/Cargo.toml engine/Cargo.lock web/package.json web/package-lock.json
git commit -q -m "Release v$NEW"
git tag -a "v$NEW" -m "Shelltown $NEW"
print -- "release: v$NEW committed and tagged. Push with: git push origin main && git push origin v$NEW"
