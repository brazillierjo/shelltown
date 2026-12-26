<!-- One pull request per topic. See CONTRIBUTING.md. -->

## Linked issue, if any

<!-- Closes #N -->

## What changes

<!-- Two to five lines: what the PR does, and why. Main files or modules touched. -->

## Tests run

<!-- Paste the commands actually run and their result. See the table in CONTRIBUTING.md. -->

- [ ] `cd web && npm run typecheck && npm run lint && npm run knip && npm test`
- [ ] `node shared/protocol/check.mjs`
- [ ] `cd engine && cargo test -p shelltown-core -p shelltown-store`
- [ ] `cd engine && cargo test -p shelltown-engine --features test-tools`
- [ ] `engine/verify-final.sh`
- [ ] Native host: `tests/host/run-unit.sh`
- [ ] Other:

## Screenshots

<!-- Mandatory for any visible change: screenshots of the real app (test build), in demo mode.
     Never a real conversation or a personal project name. With no visible change: write "n/a". -->

## Not tested

<!-- Everything that was not seen or run, written "not tested", with the reason. If everything was seen: "nothing". -->

## Before asking for review

- [ ] No generated file, no personal path, no real conversation in the diff
- [ ] Documentation updated if a behavior, a command or a folder changes
