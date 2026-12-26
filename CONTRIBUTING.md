# Contributing to Shelltown

Shelltown is free and open source ([MIT](LICENSE)). It is provided as is and is no longer actively developed: the simplest way to change
it is to **fork it**. This guide is for people and agents alike (Claude Code, Codex); it says how to build, test and change the code
without breaking what protects the person who runs it. To understand the project, start with the [README](README.md),
[PRODUCT.md](PRODUCT.md), [DESIGN.md](DESIGN.md), the map of the code ([ARCHITECTURE.md](ARCHITECTURE.md)) and the protocol
([shared/protocol/PROTOCOL.md](shared/protocol/PROTOCOL.md)).

## Proposing a change

Issues and pull requests are welcome, without a promise that they are answered or merged.

1. **Fork, then branch from `main`**, named `<type>/<short-topic>` (`feat/source-badge`, `fix/unconnected-session`, `docs/readme`).
   Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`.
2. **One pull request per topic**, with the template filled in ([`.github/pull_request_template.md`](.github/pull_request_template.md)).
3. **It says what was tested, and how.** What was not seen is written **"not tested"**, with the reason. For any visible change, it
   attaches **screenshots of the real app** in demo mode (see "Screenshots").

By contributing, you agree that your contribution is under the MIT licence, like the rest.

Agents commit and push only when the person they work for asks ([CLAUDE.md](CLAUDE.md), [AGENTS.md](AGENTS.md)).

## Conventions

- **Language.** English for everything written in the repository and on GitHub: commit messages, branch names, code comments,
  documentation, PR titles and descriptions, issues and their comments. Code identifiers (variables, functions, types) and the protocol
  are in English as well. The app's interface is the exception: it keeps its 8 languages, through the catalogs in `web/src/locales/`
  and `engine/shelltown-core/locales/`.
- **Commit messages.** A first line `Subject: what changes`, in the present tense or nominal, saying the what and not the how. In the body, the
  why. Examples in this style: `Conversation: the outbox and notices in the status
  strip`, `Build: outputs out of Spotlight`, `Docs: test keychain entry removed`. An agent adds the `Co-Authored-By` line
  its tool asks for.
- **One PR per topic**, a diff you can read in one go. An unrelated cleanup goes in another PR.
- **Numbers in the comments.** Shelltown was developed in a private repository until version 1.1.1. Comments and documents still cite its
  records by number ("decision 0030", "F22", "issue #135"): they are not published, and the comment beside the number says what matters.
- **No generated files in the repository.** Nothing from `build/`, `build.noindex/`, `target/`, `node_modules/`, `dist/`, no generated
  icon (`AppIcon.icns`), no trial screenshot (`build/evidence/` is ignored). Deliberate exceptions: the files a script generates and the repository
  versions (`shared/protocol/protocol.d.ts`, `shared/protocol/schema/`, `engine/shelltown-core/src/protocol/generated.rs`):
  regenerate them with their script, never edit them by hand.
- **Nothing personal in a versioned file**: paths on your machine, signing identity, names of your projects, accounts. The
  `.signing.local` file is ignored by git; never add it.
- **Documentation up to date.** If a behavior, a command or a folder changes, the documentation concerned changes in the same PR.
- **Form of address.** The interface speaks to the person in one form per language, in every catalog of the app
  (`web/src/locales/`, `engine/shelltown-core/locales/`, `native/Host/Resources/`, `native/Notch/Resources/`) and in the demo's
  agents:

  | Language | Form |
  |---|---|
  | English | "you" |
  | French | "vous" (*cliquez*, *votre*), never "tu" |
  | German | "Sie" (*Klicken Sie*, *Ihre*), never "du" |
  | Spanish | "tú" (*haz clic*, *tu*), never "usted" |
  | Italian | "tu" (*fai clic*, *tuo*), never "Lei" |
  | Japanese | です/ます in every sentence; buttons and short labels stay in the noun or dictionary form (*閉じる*) |
  | Korean | 해요체 (*…해요*, *…하세요*), never 합니다체 |
  | Chinese | 你, never 您 |

  What the person writes to an agent keeps its own voice: the demo's prompts, and the handover note Shelltown pastes into a
  CLI in their name. `node scripts/check-register.mjs [language…]` reads every catalog and fails on a marker of the wrong form
  (`npm test` and the pre-commit hook run it); a string that does not address the person goes in its `ALLOWED` list, with the
  reason.

## Build and test

**Prerequisites**: macOS on Apple Silicon (target `arm64-apple-macos14.0`), Xcode 26 or later (`swiftc`, `codesign`, `iconutil`, the
macOS 26 SDK), Node 24 or later
(`brew install node@24`, keg-only: add `$(brew --prefix node@24)/bin` to the `PATH`), stable Rust (`brew install rustup && rustup
toolchain install stable`), Python 3.11 or later, and the `claude` and `codex` binaries only for real sessions (`claude` also for the `tools/cc-probe`
bench). Rust from Homebrew is not in the `PATH`: in each new terminal, `export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"`.

**Build.** `scripts/build-app.sh test` (identifiers in `.test`, data in `Shelltown-test`, `dev-ws` channel, web probes) or
`scripts/build-app.sh final` (no development channel or test command, hardware input filter on). It builds the web part, the notch helper,
the engine, the hook and the host into `build/<test|final>/Shelltown.app` (`build` links to `build.noindex`, which Spotlight ignores). The
first Rust build takes several minutes. `SHELLTOWN_SKIP_ENGINE=1` skips the engine. To try the app in demo mode without touching your real
sessions, see the README. Only run the final build's engine inside the app: alone, it reads the real `~/.claude`.

**Signing.** Without an Apple Developer account the bundle is signed ad hoc: the script warns and carries on, and everything works,
real sessions included. Two things are weaker: the parts of the app check each other by their exact code only, not by a team, and
macOS may ask again for its permissions after each build. With your own identity, create the ignored file `.signing.local` with
`SHELLTOWN_SIGN_ID` and `SHELLTOWN_TEAM_ID` (never version it, never copy the identity anywhere). A signature made with a certificate
shows the name on it to everyone who gets the app. The scripts do not notarize.

**No path of your Mac in the app.** The build rewrites the paths the compilers embed (`-file-prefix-map`, `--remap-path-prefix`) and fails
if a binary still contains your home folder.

**Tests.** With Rust in the `PATH`, depending on the files you touch:

| The PR touches | Mandatory |
|---|---|
| `web/` | `cd web && npm ci` (once per clone), then `npm run typecheck && npm run lint && npm run knip && npm test` (`npm test` also checks the version) |
| `shared/protocol/` | `node shared/protocol/build.mjs && node engine/gen-protocol.mjs` (if `model.mjs` or `examples.mjs` changes: they regenerate the schema, `protocol.d.ts`, the examples, the generated blocks of `PROTOCOL.md` and the Rust types), then `node shared/protocol/check.mjs`, then the engine tests below |
| `engine/` | `cd engine && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test -p shelltown-core -p shelltown-store && cargo test -p shelltown-engine --bin shelltown-engine` and `engine/verify-final.sh` |
| `engine/shelltown-engine`, `engine/shelltown-hook` | in addition: `cd engine && cargo test -p shelltown-engine --features test-tools` (about 2 minutes) |
| `native/Host`, `native/Notch` | `tests/host/run-unit.sh` and `scripts/build-app.sh test`. The end-to-end test (`tests/host/build-tools.sh && tests/host/e2e.py`, after the `test` and `final` builds, with the accessibility and screen recording permissions) is required for any change to the window, the bridge or the notch, otherwise write "not tested" |
| `scripts/build-app.sh`, `shared/product.json`, `VERSION` | `scripts/build-app.sh test` **and** `scripts/build-app.sh final`, and `node scripts/check-version.mjs` |
| `shared/release-notes/` | `node scripts/release-notes.mjs <x.y.z>` |
| A visible change (interface, world, conversation window, notch) | In addition to the above: look at it in the real app, with screenshots, and run `tests/host/e2e.py app` (20 seconds; after `scripts/build-app.sh test` and `tests/host/build-tools.sh`): the real engine in demo mode and a walk through the interface (sidebar, conversation and its terminal, review, search, dashboard, terminals' wall, tools, quit) |
| A catalog (`web/src/locales/`, `engine/shelltown-core/locales/`, `native/*/Resources/*.lproj/`) | `node scripts/check-register.mjs` (the form of address, see "Conventions"; `npm test` and the pre-commit hook run it too), and the tests of the part it belongs to |
| Documentation only | Check that every link and every cited command works |

`engine/verify-final.sh` builds the final engine, checks that it refuses every test option and that nothing from development is in the
binary. The Claude Code test bench (`tools/cc-probe`, see its [README](tools/cc-probe/README.md)) runs the real `claude` against a fake
local API in an isolated home folder: write its outputs to a file, not to a pipe. The engine tests run two of its suites
(`engine/shelltown-engine/tests/banc.rs`: the engine observing sessions, and the engine hosting them in its terminal) when `claude`,
`python3` and `node` are there. `tests/notch/` holds the notch helper's interface trials and the hook's attack suite (each script says how
to run it); no hook runs them. A suite that cannot run on your machine (for example because `claude` or `codex` is missing) is not
silently skipped: the PR says so. `tests/blocked_paths.rs` holds the engine to 500 ms of real time at start: on a busy Mac, or right after
a build (macOS checks a new binary at its first launch), it can go over; run it again alone before looking further.

**Pitfalls.** Trials with a real model: `claude` launched with `env -i`, `--strict-mcp-config`, a temporary folder, and a command that
really asks for a permission (`touch` asks, `echo` does not); `haiku` model, a few turns, subscription, never an API key. The test build
launched as is reads your real `~/.claude`: isolate it (README, or `tools/driver/mt launch`) for any trial or screenshot. In a folder it has
not trusted yet, Claude Code first asks "Do you trust this folder?" in its terminal: a first message waits in the outbox until it is
answered. Every text Shelltown composes and pastes into a CLI begins with a letter, never `/`, `!`, `#`, `@` or `$` (the CLIs give those a
meaning). A pixel-world object with no animation must be marked `still` in `web/src/pixel/plan.ts`. `web/.npmrc` blocks install scripts,
so `npm ci` runs no dependency hook.

## Git hooks and review

The git hooks check what a machine can check; the rest is up to you, in order, on your branch's diff
(`git diff origin/main...`).

1. **Enable the hooks**, once per clone: `cd web && npm ci && npm run hooks` (it sets `core.hooksPath` to `.husky/_`). The pre-commit
   runs, depending on the staged files, the typecheck, the lint and `knip` (`web/`, `scripts/`), `check-version.mjs` (version files),
   `check-register.mjs` (catalogs), `check.mjs` (protocol) and `cargo fmt --check` (`engine/`); the pre-push runs `npm test`, `check.mjs`, `cargo clippy -D warnings` and
   the fast engine tests for what the branch changed. Each hook prints what it runs. A hook launched from a graphical client does not
   inherit the terminal's `PATH`: it fails with a message naming the missing tool (it never skips the check); put the `PATH` in
   `~/.config/husky/init.sh`. `knip` has an empty baseline: never add an entry to `web/knip-baseline.json`, delete the unused code. The lint is ESLint with
   typescript-eslint's type-checked rules (`web/eslint.config.mjs`); a rule is turned off only for a deliberate pattern, with its
   reason. typescript-eslint needs TypeScript's JavaScript API, which TypeScript 7 no longer ships: `web/package.json` installs
   TypeScript 6 as `typescript` for the linter and knip, and TypeScript 7 as `@typescript/native` for `tsc`.
2. **Re-read your diff**: no debugging code, forgotten `console.log`, `TODO` without an issue, hand-edited generated file, or
   anything specific to your machine.
3. **Simplify**: reuse rather than duplicate, delete what is not needed. (Claude Code agents run `/simplify`.)
4. **Look for bugs** on the final code, with fresh eyes. (Claude Code: `/code-review`, after the simplification.)
5. **Review security** if the diff touches a safeguard listed in [Security rules](#security-rules): processes launched and their
   environment, git, hook, signing, secrets, untrusted content. (Claude Code: `/security-review`.)
6. **Run the tests** in the table above, including those the hooks do not run (full engine, native host).
7. **Screenshots** of the real app in demo mode if the rendering is touched, and in the PR: what was run and seen, "not tested" for the rest.

A failing hook gets fixed. `--no-verify` skips the hooks: reserved for a human in an emergency, who says so in the PR; **forbidden to
agents**. The hooks do not replace review, and a local hook can be bypassed: nothing runs on GitHub.

## Screenshots

Any visible change attaches screenshots of the **real app**: the test build, actually launched, not a JavaScript test (a
canvas can stay black without a test seeing it). **Demo mode only**: never a real conversation, real project name or
account in a screenshot or a log. Launch the app isolated, as in the README's quick start,
then start the demo. For a screenshot that must stay in the repository (the README), put it in `assets/`, small and optimized.

`tools/driver/mt` does this in the background, without taking the focus: `mt launch --demo all-states` starts the test build in an
isolated home on the built-in display, `mt eval '<js>'` drives the page (`window.__shelltown`; for example
`window.__shelltown.events.emit('open-conversation', { sessionId: 'ses_demo0000' })` opens a conversation),
`mt shot <name>` captures the window into `build/evidence/` (or `$MT_SHOTS`) and `mt quit` ends it; `mt launch --app <path>` takes
another build and `mt launch --real` keeps your real home for a trial with a real model (the executable is launched directly, never
through `open`); `mt launch --no-browser` opens no browser, and `mt raw '{"cmd":"links"}'` or
`'{"cmd":"project-pages"}'` says what would have opened. It works even when that display shows another app in full screen (the test command `offscreen` keeps the page
painting). One test app at a time: take the lock `mkdir "$(git rev-parse --git-common-dir)/testapp.lock"` before `mt launch`, and
`rmdir` it after `mt quit`. The README's screenshots are demo mode in English, converted with
`sips -s format jpeg -s formatOptions 70 -Z 1600`: `window.__shelltownSettingsSet('lang', 'en')` in the page switches the language and
reloads it, and the simulated titles keep the language the demo started in until the demo starts again.

## The project rules

- **What was not seen is called "not tested"**, never presented as a success: in the PR, in the documentation, in the comments.
- **Art generated by code, original, brand-free.** No graphics pack, no external image, no brand logo (not Claude, not
  OpenAI, not Codex): the tools have original pictograms and their name as text.
- **Never a real conversation** in a screenshot, a log, a fixture or a test: demo mode, or the `tools/cc-probe` bench.
- **Never edit `~/.claude/settings.json`.** Test a hook with `claude --settings <file>` or with a temporary home folder. The
  global hook is only installed by the app's native gesture, with the user's consent.
- **The protocol is edited in `shared/protocol/model.mjs`, never in `protocol.d.ts`** (generated), nor in the generated Rust and schema
  files. The protocol is the source of truth.
- **Subscription, never an API key** for trials with a real model (see the pitfalls above). Codex: ChatGPT subscription, never read `~/.codex/auth.json`.
- **Dependencies: the minimum, at an exact version.** `web/.npmrc` forbids install scripts and enforces `save-exact`; `Cargo.lock`
  is versioned and the engine is built with `--locked`.
- **Documentation lives next to the code**: this file, the README, `PRODUCT.md`, `DESIGN.md`, `CHANGELOG.md` and the protocol. A change
  worth a user's attention goes under "Unreleased" in `CHANGELOG.md`.

## Security rules

Every agent is treated as a possible local attacker. Weaken none of these without weighing what it exposes: a fork that drops one
should say so to the people who run it.

- **Permission decisions only come out of the native notch helper**, over an inherited channel that does not exist on disk, on a real
  hardware input. A client of the protocol (page, tab, agent) can never decide. The final build has no development channel
  and no test command (`engine/verify-final.sh` and the build's own checks enforce it). The one other place an approval is
  answered is the CLI's own dialog in a hosted terminal (Codex approvals and trust questions, Claude Code's permission dialog
  while the notch waits): there, and everywhere but a prompt the detectors read (a running turn, an unrecognised screen), the
  engine writes the page's `terminal.input` only within 1 second of an input the native host saw AppKit deliver to the page,
  announced on its own inherited connection (`host.input`, with no content). As in a terminal app, every source counts: a key
  from a keyboard or from an assistive tool (Accessibility Keyboard, Voice Control), a click or a turn of the wheel (a full-screen
  CLI such as Claude Code's `tui: fullscreen` takes the mouse), text the input system inserts (dictation, input methods), a menu,
  context-menu or Services action such as Paste; a pointer that only moves counts for nothing. The host says which kind it saw,
  and each lets through only what it produces: after the wheel only wheel reports (they scroll, they press nothing), after a
  click only mouse reports, after a key anything. Only what never went through AppKit, a page script on its own, cannot answer
  a dialog. The notch keeps its hardware-only rule; the buttons stay in view and
  a decision there never requires scrolling to the end of the request. Its click filter refuses a click while a program holds an
  active interception of the left button, with one exemption: Apple's accessibility agents
  listed in `TapOwner.agents`, recognised by the Apple signature and identifier of their running code and their exact path on the
  sealed system volume, never by name (`ARCHITECTURE.md`, "Why a click on the notch counts").
- **Remote Control is one more place the person answers.** Every Claude Code conversation
  Shelltown launches or resumes starts with Claude Code's own Remote Control (`remoteControlAtStartup` in the `--settings` file
  Shelltown gives it, as "Enable Remote Control for all sessions" does; never `--remote-control`, which notifies the person's phone
  at every conversation) while `claude.remoteControl` is on (the default) or
  the person turned it on for that conversation (`session.remoteControl`, which wins): the person's own claude.ai/code and Claude
  mobile app, signed in to their account, can then follow it, send it messages and answer its permission dialog, through
  Anthropic's servers, which keep the session's transcript while it is connected (Claude Code's own feature and terms). Shelltown
  never turns it on or off inside a running CLI (it never types `/remote-control`): a change relaunches that CLI in place, only
  at rest (an empty prompt, nothing queued, no running meeting), as a resume, with its checks. Off only means Shelltown does not
  ask for it: the person's own Claude Code setting ("Enable Remote Control for all sessions") still applies in the CLI. Never in
  the demo; Codex has none. An agent cannot change it through the MCP server (named, never its value).
- **The protocol never sends an absolute path to a client** (`node shared/protocol/check.mjs` checks it): a path is only shown on a native
  gesture from the notch or the host.
- **Anything that writes the person's files** (the Claude Code hook, `CLAUDE.md` or `AGENTS.md`, capabilities, repository approval,
  the MCP server's entry in a CLI's configuration)
  goes through a **native gesture** with a diff or an explicit consent, never through a page or an agent request. Files opened from
  deliverables stay confined to the project folder.
- **Shelltown's MCP server is closed by the engine.** `shelltown-mcp`, which Claude Code or Codex runs (in the sessions Shelltown
  launches, given on their command line while the person's consent holds or for a setup session; outside Shelltown, through the
  user-wide entry Connect registers), relays tool calls on `mcp.sock`; anything can start it, so the engine serves
  only the signed helper and decides everything (`mcp.rs`). Nothing is served before the person confirmed Connect on the notch (a flag
  per CLI, cleared by the confirmed Disconnect, which needs no usable CLI and which no command still running can undo) or outside a
  live setup session. An agent lists and changes the settings of an
  allow-list of comfort settings (`mcp/policy.rs`: ambience, animations, seasonal decorations, assistants, avatar, folded tools bar,
  the sounds when an agent finishes and of the interface), through the same validation as `settings.set`, scalar values only, five
  at once then one every 12 seconds; it reads how many agents work, wait or rest (no name, no path, no content), and may suggest the
  tour or the demo as a notice with a button the person clicks. The language, the sounds' switch, volume and needs-you cue, the mode
  new conversations start in, Remote Control and any permission, approval or sandbox default are the person's: named, never their value. Never
  `setup.*`, `open.*`, `visibility.*`, `notify.*`, `notch.*`, `launchAtLogin`, the environment variables, the hook, a
  repository's approval, a capability or a file. The page never writes an agent's change back (it applies the one the notice
  carries), so every `settings.set` of a comfort setting is the person's: refused to agents for ten minutes. Undo puts back the
  value from before the agent's first change of a burst (two minutes after its last change, a burst is over). Who acted is read from the signature of the helper's parent
  (Claude Code, Codex, or "an agent"), never from the client; the page shows every change in a notice it composes, with Undo.
  Refused and rate-limited calls are journaled as one summary row a minute. One call per connection, with an absolute deadline; the
  nesting depth is bounded before any parse; a call that timed out is never applied. Connecting and disconnecting are native gestures
  that show the CLI's command line and the entry it adds or removes, then run the verified CLI off the engine's thread, in its own
  domain; the registration is user-wide. Whether it is connected is read from the CLI's configuration file off the engine's thread,
  never by running the CLI (`claude mcp get` starts the entry's command), and never from `~/.codex/auth.json`. A setup session never
  starts in the demo; a Codex setup session keeps the person's other MCP servers.
- **Shelltown's four MCP tools run without a prompt in the sessions Shelltown launches, and only there.** A setup session, and while the person's consent for that CLI holds every session Shelltown starts or resumes of
  it, gets the server on its command line, pointing at this copy's helper, with exactly `list_settings`, `change_setting`,
  `office_status` and `suggest_tour` pre-approved; nothing is written to the person's files (`mcp_session_args`, `mcp/cli.rs`).
  So the consent governs Shelltown's sessions and Disconnect stops the tools there; the user-wide entry governs the CLI outside
  Shelltown only, and removing it by hand is for after deleting the app (it does not stop the tools in Shelltown's sessions).
  The definition on the command line is what makes it safe, never the name: Claude Code 2.1.292 then starts that `shelltown`
  and none of the person's user-, local- or project-scope ones (measured in print mode and interactive), and the rule
  (`--allowedTools`, the four full tool names, never the server-wide `mcp__shelltown`, which also matches a server named
  `shelltown__x`) opens no dialog and no `PermissionRequest` hook (`tools/cc-probe/tests/t17.py`, and the `mcp` flow of
  `engine_driven.py`). **Re-run `t17.py precedence`, `allow` and `pty` whenever the supported Claude Code version changes**:
  this behaviour is the CLI's, not ours. Codex 0.167.1 merges `-c mcp_servers.shelltown={…}` into the person's entry and a
  trusted project's field by field, the command line winning (`tools/cc-probe/tests/t18.py`, no account and no model):
  Shelltown sets the command, arguments, folder, passed variables, tool lists and `tools.<name>.approval_mode = "approve"` for
  the four (any other tool asks), never the session's approval policy; their `env` merges in (the helper ignores its
  environment), and an HTTP field of theirs makes Codex refuse to start. Re-run `t18.py` when the supported Codex version
  changes. That "approve" skips Codex's prompt is not seen in a real Codex turn. Every other tool, command, edit and MCP server
  asks as before, the setup session keeps its cautious mode, and sessions outside Shelltown ask as their CLI does. Since a
  change no longer asks, the notice with Undo is the person's control: the engine sends one for every change it applies, and
  keeps the last four made while no page is connected for the next page (`mcp_notice`, `mcp_notices_to`).
- **Conversation content is untrusted.** Transcripts, files, diffs, deliverables and GitHub content are rendered only in the isolated
  frame (`web/panel-frame.html`: opaque origin, no script but Shelltown's own, no reach to the engine), secrets are masked, control and
  bidirectional characters are neutralized; what the main page shows of them (a line of the strip, a search hit) is plain text. The
  CLI's screen reaches the terminal only as bytes the engine cleaned (no OSC, DCS, query or window operation), and the emulator acts on
  nothing outside its view (no clipboard, reply to a query or title; links only as the next bullet says).
- **A link in a terminal opens only on a real ⌘-click, and its text is untrusted.** An address is `http` or `https` with a host and no
  user name, and goes to the host's own sheet (`openExternal`: the person sees the host, then the browser opens); `javascript:`, `file:`
  and any app scheme are never offered. A path goes to the engine (`terminal.openPath`), which checks the text is still on the CLI's
  screen, resolves it itself from the folder the terminal started in (`termlinks.rs`) and refuses a link, a hard link, a hidden
  component, an executable, a script, an installer or a web page. A file in the project opens in its default application and a folder
  is shown in Finder; anything elsewhere needs a native confirmation on the notch (`open_path`) that shows the full path. The page never
  receives an absolute path, and the ⌘-click is swallowed before it can become a mouse report or input for the CLI. While the CLI
  takes the mouse, a plain click on an `http`, `https` or `file` address is swallowed too, so the person's click does not make
  Claude Code's full-screen view open it itself, outside the sheet (issue #148): a guard for that click, not a boundary (the CLI can
  open what it likes). An OSC 8 link keeps only its visible text (the engine removes the sequence).
- **Terminal input is bounded**: what Shelltown types into a hosted CLI is a single paste at an idle prompt (never at a dialog the CLI
  opened), size-limited, with control sequences stripped; a screen the detectors do not recognise means "do not write". The person's
  keys reach the CLI only from real (`isTrusted`) events, through `terminal.input`, which drops anything a keyboard or a mouse does not
  produce, and at a dialog writes nothing without an input the host attested (above).
- **The microphone listens only on the person's click.** The host carries the microphone entitlement for two things: a CLI the
  engine starts answers to macOS for it (Claude Code's `/voice`), and the microphone of a conversation's status bar
  (`Dictation.swift`). That one listens only right after a click or a key the host itself
  saw reach the page, until the next click, a cancel, three minutes, another input device or sleep; it transcribes on this Mac, in the language the person chose or the Mac's own (`ui.dictationLocale`; the page's start signal carries a
  BCP-47 tag that `DictationPolicy` validates, and listing the languages touches no microphone) (Speech's dictation model: no
  audio and no text leaves the Mac, nothing is stored) and hands the text to the page, which pastes it into the CLI's input box as
  the person's own paste (no Enter, never into a dialog, never a leading `/`, `!`, `#`, `@` or `$`). The page has no capture API in
  any frame (`WebHost.turnOffCapture`: WebKit asks macOS before the host's delegate). Once the person allows it, any process a
  hosted session runs can open the microphone without a new prompt, as in a terminal app; macOS shows its indicator.
- **The terminal of the tools' dock is the person's own shell** (`shell.rs`). The engine
  starts it only right after a key or a click the host saw (`shell.open`), as a login shell (the account's own when `/etc/shells`
  lists it, else `/bin/zsh`) in a project's folder; four at most; it ends with its tab, its connection, its exit or the engine
  (SIGHUP to its process group) and is never restored; not in the demo. Its output is cleaned like a CLI's, and since nothing
  reads its screen, every key is written only within a second of an input the host attested. The risks accepted with it: a key
  pressed anywhere in the window attests for that second, so a page script could slip keys into an open shell then; the shell
  has the person's whole environment and rights (their profile, the variables of the setup), as in their own terminal app; and
  a git-aware prompt of theirs runs `git` in the project, so a repository's own `.git/config` (an fsmonitor command, say) can run
  there, as it would in their own terminal. Only `pty.rs` opens a pseudo-terminal, and only `hosted.rs` and `shell.rs` hold one
  (`tests/security.rs`).
- **The dock's browser is a web view apart** (`BrowserPane.swift`, `BrowserPolicy.swift`). Its own data store (its sign-ins stay
  there; the app's page keeps nothing), no script message handler, no capture, no download; only http and https load at its top,
  never `file:`; a new window opens in place. A page's `alert`, `confirm` and `prompt` are sheets that name its origin and show its
  text as plain bounded text (no hidden or format characters, 12 lines at most), only while the person uses that page (the app
  active, the keys in the pane: a page cannot take what they type elsewhere); from the third since the person last navigated the
  pane, they can be stopped for the whole pane, and there are 20 at most; a dialog answered without a sheet is said in a line under
  the page whose "Show Them Again" (a native click) gives them back. HTTP authentication that asks for a password is cancelled (no
  password is ever typed there; Kerberos or NTLM single sign-on keeps WebKit's handling); the page's own server's is said, like a
  refused download, in a line under the page that names it and opens it in the person's own browser through the link prompt, any
  other is silent. Plain http pages load there, as in a browser (a project's `http://myapp.test`): App
  Transport Security is lifted for web content only (`NSAllowsArbitraryLoadsInWebContent`), which leaves the app's own page as it was,
  since that page comes from the app's own scheme under a CSP that refuses every remote connection (`ResourcePolicy.mainCSP`), and
  the host's own network requests (the weather) keep ATS. What it reports (address, title) is cleaned and bounded before the page shows it as
  text, and a click or a turn of the wheel on it is never an input of the page (`host.input`). The artifacts tool opens only
  `https://claude.ai/artifact/…` (or `/code/artifact/…`) links an agent delivered, in the person's own browser, where they are signed
  in (Google refuses its sign-in in an embedded view), through the native link prompt that names the site.
- **The engine never runs `git` on an observed path.** Only exception: creating a worktree in an approved repository, with hardened git
  (and removing that same worktree and its `shelltown/<tag>` branch when the launch it was made for fails).
  Sessions started by Shelltown use `--setting-sources user` as long as the repository is not approved; a Codex one runs with the
  folder and those above it marked untrusted on its command line (`-c projects={…}`), which keeps the project's `.codex/` out of
  that run (Codex 0.167: a project's layer applies only when the folder is trusted, and the command line wins over the person's
  configuration). Codex then shows its folder-access dialog ("Open restricted") before its prompt: the person answers it in the
  terminal. Until the footer under Codex's prompt names the model, that prompt reads as start-up: nothing is pasted and only the
  person's own input goes in; after 5 seconds without that sign the prompt counts (issue 147).
  Codex never reads a project's `notify`, `model_provider`, `model_providers` or base URLs, even when trusted.
  The approval covers the project folder's own `.codex/` only: in a project that is a folder inside a larger repository, Codex
  also applies the `.codex/` of the folders above it, up to the repository's root, once those are trusted in Codex.
- **The CLIs get the person's login-shell environment, filtered** (as VS Code and Claude
  Desktop do; `login_env.rs`). Once per engine start, off the engine loop, the account's login shell (the one `/etc/shells` lists,
  else `/bin/zsh`) runs `env -0` as an interactive login shell, with no terminal, in a process group of its own killed after 5 s,
  its output bounded (1 MiB, 2,000 variables, names `[A-Za-z_][A-Za-z0-9_]*`); a launch asked for meanwhile waits for it, and a
  read that fails leaves the closed environment of before. The `claude` and `codex` Shelltown launches (and their `app-server`,
  `claude --desktop`, the dock's shell) get those variables minus what Shelltown sets itself (`HOME`, `USER`, `LOGNAME`, `SHELL`,
  `TMPDIR`), the terminal's (`TERM`, `TERM_PROGRAM*`, `COLORTERM`, `SHLVL`, `PWD`, `OLDPWD`, `_`) and every API key or provider
  switch (`ANTHROPIC_*`, `CLAUDE*`, `OPENAI_*`, `CODEX_*`, `AWS_BEARER_TOKEN_BEDROCK`), `SHELLTOWN_*` and `DYLD_*`: the
  subscription is what counts. The person's `LANG` and `LC_*` are kept. Shelltown's own variables and those chosen in Settings
  come on top; `PATH` is the shell's (absolute folders only), then the fixed folders and Settings' it lacks. The risk accepted
  with it: the secrets the profile exports (tokens) reach the agent and what it runs, as in the person's own terminal, and the
  profile runs once at each engine start. The short commands that need none of it (`--version`, the background `claude agents`
  list, `claude mcp add` and `remove`, `gh`, `open`) keep a closed environment. No value of it goes to a client, a log or a message; only the outcome of the read is
  logged. Claude Code's auto-updater and "non-essential" traffic stay on (turning that traffic off also turns off Remote
  Control); telemetry and error reporting stay off.
- **The notch helper launches one thing: its media bridge.** A fixed script run by `/usr/bin/osascript` with an empty environment, only
  while the pointer rests on the notch or on its summary, to read what the Mac is playing and to send play/pause, next or previous. What it reads is untrusted
  (any app, any web page names its track): cleaned to one bounded line of visible characters, shown in the summary only, never next to a
  request, and sent neither to the engine nor to a log. No cover art is decoded.
- **The app sends nothing about the person or their work.** There is no update check, no crash report and no usage count, and the engine
  never connects to the network. Help › Report a Problem and Send feedback copy a diagnostic (versions, counts and states: never a
  path, a project, a prompt or an account) and open the project's issues in the browser: the person reads it, and pastes it or not.
- **The weather is the native host's alone, off until the person turns it on and types a city** (issue #135; rules and tests in
  `native/Host/WeatherPolicy.swift`). Nothing is sent before. Then the typed name goes to Apple's geocoder (`CLGeocoder`, once per
  city; no location permission) and the place's position, rounded to 0.1° (about 11 km), to MET Norway's Locationforecast over
  HTTPS, in an ephemeral session, with only the User-Agent their terms ask for (`Shelltown/<version> <repository>`, the address in `shared/product.json`),
  `Accept-Language: en` and `If-Modified-Since`: at most every 30 minutes, never before the last `Expires`, a failure waiting as
  long, and only while the page says the Manhattan view shows (`weather`, a signal with no parameter) or right after the person's
  own change. The answer is read strictly (1 MB, a closed list of skies, bounded numbers); the page gets a closed event, never a
  reading older than 3 hours. The switch and the city are the host's Settings rows (a `weather.*` row the page describes is
  dropped); the engine and the MCP helper never see them, and the log never names the city or a position.
- **Nothing machine-specific or personal** in a versioned file: paths, signing identity, project names, accounts.

## Versioning and releases

Shelltown follows [Semantic Versioning](https://semver.org/). The root `VERSION` file is the single source of truth; the Cargo workspace
(`engine/Cargo.toml` and its lockfile), `web/package.json` and its lockfile must say the same thing, which `node scripts/check-version.mjs`
verifies (run by `npm test`, the pre-commit hook and the build). `scripts/build-app.sh` stamps `CFBundleShortVersionString` from `VERSION`
and `CFBundleVersion` with the number of commits (`git rev-list --count HEAD`) for the app and the notch helper; the version and build
number are shown in the About panel and in Settings › General. The [changelog](CHANGELOG.md) follows Keep a Changelog.

To release: add the changes under `## [Unreleased]` in `CHANGELOG.md` while you work, then, on a clean `main` that matches `origin/main`,
run `scripts/release.sh <x.y.z>`. It bumps `VERSION` and the derived files, moves "Unreleased" into a dated section, commits
"Release vX.Y.Z" and creates the annotated tag `vX.Y.Z`. Review, then `git push origin main && git push origin vX.Y.Z`. To give people a copy,
build it on the tag with `scripts/build-app.sh final` and zip it: `ditto -c -k --keepParent build/final/Shelltown.app
build/Shelltown-<x.y.z>.zip` (the README says how to open an app that is not notarized).

**Release notes.** `CHANGELOG.md` is for developers. What a version brings to the people who use the app is written in
`shared/release-notes/<x.y.z>.md`, **in English only**: a title (`# …`) and a short list (`- …`; `**words**` are strong,
`` `words` `` are code, nothing else is markup). The app bundles these files and shows them under "What's new" (Settings ›
General, and once after a new version is installed); `node scripts/release-notes.mjs <x.y.z>` checks one. `scripts/release.sh` refuses to cut a version whose notes are
missing.
