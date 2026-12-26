<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logotype-sombre.svg">
    <img alt="Shelltown" src="assets/logotype.svg" height="72">
  </picture>
</p>

# Shelltown

**Your coding agents, at their desks.** Shelltown is a Mac app that replaces the Claude Code desktop app, the Codex app and the
terminal for working with coding agents. Each session is a character at their desk in a living pixel-art office drawn by code: at a
glance you see who is working, who is waiting for you and who is done. Each conversation is the real `claude` or `codex` CLI, in a
terminal Shelltown owns; Shelltown is everything around it.

![The office in demo mode: the project rooms with agents at their desks, the break room, the sidebar with the agents waiting for an answer](assets/floor.jpg)

*All the screenshots of this README are of demo mode: the sessions, projects and conversations are simulated, and the CLI in the
terminal is drawn by the demo.*

> **Project status.** Shelltown was sold as an app for a short while. It no longer is: it is now free and open source, under the
> [MIT licence](LICENSE). It is provided as is, with no support and no promise of new versions, and it does not update itself. Fork it,
> change it, make it yours.
>
> Shelltown is an independent project. It is not made, endorsed or supported by Anthropic or OpenAI; Claude and Claude Code are
> Anthropic's, Codex and ChatGPT are OpenAI's.

## What you get

- **An office instead of a list.** A room per project inside a ring of corridors, a break room, a meeting room, an open space for
  discussions. One character per session, whose posture is the session's real state (work, rest, waiting), with its Git branch, its
  sub-agents and the tools in use. A sidebar (⌘B folds it; folded, it comes back while you point at its button) lists the agents
  waiting for you first, then every conversation by room; the camera frames the room of the conversation you open. `⌘K` finds rooms, agents and the words of conversations.
- **The real CLI, not a chat.** A conversation opens in a panel on the right of the office, which you resize by its edge and fold
  away from the top bar: it is the `claude` or `codex` terminal, with the CLI's own commands, modes and dialogs (Claude Code's focus
  view, `/focus`, is a setting), or pop out into a window of its own that you place anywhere over the office. Around it, a status
  strip shows what there is to act on and a status bar shows the CLI's state, model and context, the terminals' font (any coding
  font your Mac has) and a microphone to dictate into it (transcribed on the Mac). The terminal icon shows every terminal at once,
  side by side, in the columns you pick. A discussion (no project: the web and your connectors) runs Claude Code or Codex.
- **Your agent sets Shelltown up.** Connect Shelltown's small MCP server to Claude Code or Codex in Settings › Claude Code (or
  Codex); the notch shows the command first. Then ask your agent to set Shelltown up: it shows you the ambience, the animations,
  the seasonal decorations, the assistants, the walking avatar, the folded tools bar, and the sounds when an agent finishes and
  of the interface, asks what to change, and applies your choices: only these. In the conversations Shelltown opens, the tools
  are there as long as the server is connected in Settings (*Disconnect* stops them), and a change applies without a permission
  prompt (Shelltown gives that session the server itself, with only its four tools pre-approved), with a notice and Undo. The
  entry Connect registers is user-wide and serves the CLI outside Shelltown, where it may ask first; after deleting the app,
  remove it by hand with `claude mcp remove shelltown -s user` or `codex mcp remove shelltown`. On first launch, *Set up
  Shelltown with Claude Code* (or Codex) opens a conversation that walks you through them.
- **Tools beside the conversation**: a terminal of your own in a project's folder (a window you move and resize anywhere), a
  browser (a local server, the docs, an artifact), the iOS Simulator's screen, and the artifacts your agents shared. The cup in
  the top bar keeps the screen awake while Shelltown is open, as `caffeinate -d` does.
- **Permissions on the notch.** Claude Code's permission requests are decided from the Mac's notch by a native helper, on a real
  hardware input. The protection hook is installed only with your consent. With no request waiting, pointing at the notch shows
  the latest decisions and a small player for what the Mac is playing (play, pause, next, previous).
- **What Shelltown sends for you** (a quick message, a handover note, review feedback, a meeting relay) is pasted at an idle
  prompt, never into a dialog. Until it is delivered it waits in the session's outbox, where you can
  send it again or discard it; a quit or a crash loses nothing.
- **Sessions started elsewhere** (a terminal, Claude Desktop, the ChatGPT app, `codex exec`) show on the floor like Shelltown's
  own. A Claude conversation follows you from one app to another: it continues in Shelltown by itself as soon as the other app lets it
  go (or at once with *Continue here now*, which closes it there), and Shelltown steps aside when you open it elsewhere.
- **Handover and review.** Hand a conversation from Claude to Codex or back with a prepared note. Review the files a session
  changed, the checks it ran, its pull requests and its deliverables.
- **Meetings.** A meeting room relays between two to four sessions. Each participant is the CLI in its own terminal, which you
  can watch.
- **Quotas, model, context and cost**, read from the CLIs' own data. Shelltown uses your subscriptions through the CLIs and never
  asks for an API key.
- **Your lock screen.** Zoom out of the office to Manhattan: a big pixel clock, the date, the weather if you turn it on
  (Settings › Office, a city you type), and how many of your agents work, rest and wait for you.
- **Eight languages** (en, fr, it, es, de, ja, zh, ko), keyboard navigation, reduced motion, and a **demo mode**: a
  simulated project whose agents run nothing, shown beside your own sessions until you leave it.

![A conversation docked on the right of the office, in demo mode: the agent's terminal with its status bar below, and the office still alive beside it](assets/terminal.jpg)

![Zoomed out, in demo mode: Manhattan at night under a big pixel clock, the date, a made-up weather and the count of agents working, on a break and waiting](assets/city.jpg)

## What you need

To run it:

- A Mac with Apple Silicon and macOS 14 or later.
- [Claude Code](https://code.claude.com) and/or [Codex](https://developers.openai.com/codex), installed and signed in with your own
  account. The demo needs neither.

To build it, on that Mac:

- **Xcode 26 or later** (the code uses the macOS 26 SDK), opened once so that its tools are ready. Built and tested with Xcode 27.3.
- **Node.js 24 or later**: `brew install node@24`, then follow what Homebrew says about the `PATH`.
- **Rust**, stable: `brew install rustup && rustup toolchain install stable`, or the installer of [rustup.rs](https://rustup.rs).

The tests and the driver in `tools/` also need Python 3.11 or later.

## Build and install

```bash
git clone https://github.com/brazillierjo/shelltown.git
cd shelltown
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"   # cargo, if it is not in your PATH yet
scripts/build-app.sh final
ditto build/final/Shelltown.app /Applications/Shelltown.app
open /Applications/Shelltown.app
```

The first build downloads the dependencies and takes several minutes. The app runs your real sessions at once: there is no account, no
key and nothing to enter. On the welcome card, "Try the demo" shows it with simulated sessions first.

An app you build yourself opens like any other. It is signed ad hoc, or with your own Apple identity if you write one in
`.signing.local` ([CONTRIBUTING.md](CONTRIBUTING.md#build-and-test)). With an ad hoc signature, macOS may ask again for the permissions
you gave (folders, microphone, Accessibility) after each new build.

### If you downloaded the app instead

A copy somebody built and shared (a `Shelltown-<version>.zip` on the
[releases page](https://github.com/brazillierjo/shelltown/releases), for example) is **not notarized by Apple**, so macOS blocks it the
first time. Open it only if you trust who made it:

1. Unzip it, move `Shelltown.app` to Applications and open it: macOS says it cannot check it. Click Done.
2. Open System Settings › Privacy & Security, scroll to Security, and click **Open Anyway** beside Shelltown.
3. Confirm. macOS does not ask again for that copy.

Or, in a terminal, remove the mark macOS puts on downloads: `xattr -dr com.apple.quarantine /Applications/Shelltown.app`.

## Try the demo only

The test build is a separate app (its own name in the data folder, its own identifiers), and these commands keep it away from your real
sessions, in a temporary home folder:

```bash
scripts/build-app.sh test
H=$(mktemp -d); mkdir -p "$H/.claude" "$H/data"
open -n --env CFFIXED_USER_HOME="$H" \
  --env "SHELLTOWN_TEST_ENGINE_ARGS=--home $H --claude-home $H/.claude --data-dir $H/data" \
  build/test/Shelltown.app
```

Then choose "Try the demo" on the welcome card. `tools/driver/mt launch --demo all-states` starts the test build isolated in the
same way, already in the demo, without taking the focus ([CONTRIBUTING.md](CONTRIBUTING.md#screenshots)).

## What it reads, writes and sends

- It reads the session files of Claude Code (`~/.claude`), Codex (`~/.codex`) and Claude Desktop to show your sessions. It changes the
  files of the CLIs (the protection hook, the MCP server's entry) only after you confirm it on the notch.
- Its own data stays on your Mac: `~/Library/Application Support/Shelltown`, its preferences, and a signing key of its own in your
  keychain (`app.shelltown.mac.tasks`), with which it recognises the approvals you gave.
- The app has no server: no account, no update check, no crash report, no usage count. What goes on the network is what you use: the
  `claude` and `codex` CLIs talk to their own services; pull requests are read with your `gh`; the pages you open in its browser; and
  the weather, if you turn it on and type a city (Apple's geocoder, then MET Norway).

Shelltown reads conversations and can approve agent actions, so every agent is treated as a possible local attacker. The safeguards are
listed in [CONTRIBUTING.md](CONTRIBUTING.md#security-rules).

## Remove it

1. In Shelltown, Settings › Alerts: remove the protection hook if you installed it. Settings › Claude Code and › Codex: Disconnect the
   MCP server if you connected it. (Afterwards, the same is done with `claude mcp remove shelltown -s user` and
   `codex mcp remove shelltown`; the hook is the `shelltown-hook` entry of `~/.claude/settings.json`.)
2. Quit Shelltown and put `/Applications/Shelltown.app` in the Trash.
3. To delete its data and preferences too:

   ```bash
   rm -rf ~/Library/"Application Support"/Shelltown ~/Library/{Caches,HTTPStorages,WebKit}/app.shelltown.mac
   defaults delete app.shelltown.mac; defaults delete app.shelltown.mac.notch
   while security delete-generic-password -s app.shelltown.mac.tasks >/dev/null 2>&1; do :; done
   ```

   If you ran the test build: `defaults delete app.shelltown.mac.test`.

Your conversations are the CLIs' own files: removing Shelltown leaves them where they are.

## Make it yours

Fork the repository and build your fork. Most of what names the project is in one file, `shared/product.json`:

- `repository`: your fork's address. Help › Report a Problem, the project's link in the Help menu and the name the weather service sees
  follow it.
- `name`, `dataDirName` and the identifiers (`app.shelltown.mac…`): change them if you give your copy to other people, so that it does
  not share its data folder and its macOS permissions with this one.

[ARCHITECTURE.md](ARCHITECTURE.md) is a map of the code and [CONTRIBUTING.md](CONTRIBUTING.md) has the build, the tests, the security
rules and the pitfalls. Coding agents read [CLAUDE.md](CLAUDE.md) or [AGENTS.md](AGENTS.md). [PRODUCT.md](PRODUCT.md) describes the
product and [DESIGN.md](DESIGN.md) the design system.

```
VERSION      The version (SemVer), single source of truth
shared/      Product name and identifiers, sound bank, protocol v1 (PROTOCOL.md, schema, examples), release notes
engine/      Rust engine: shelltown-core, shelltown-store, shelltown-engine, shelltown-hook, shelltown-mcp
native/      Swift: Host (window and web view), Notch (notch, decisions)
web/         The app's interface in TypeScript (loaded by the host, not a website)
scripts/     Build, release, version check, art and icon generation
tests/       Native host and notch tests
tools/       Test driver, benches, measurements, probes
assets/      Logotype and screenshots of this README
```

The engine owns the data and the processes; interfaces only go through the protocol
([shared/protocol/PROTOCOL.md](shared/protocol/PROTOCOL.md)).

Bugs and ideas can go in the [issues](https://github.com/brazillierjo/shelltown/issues), without a promise of an answer. What each
version contains is in [CHANGELOG.md](CHANGELOG.md).

## Licence

[MIT](LICENSE). The notices of the open-source software inside the app are written by the build and shown in Help › Acknowledgements.
Weather data, when the weather is on: [MET Norway](https://api.met.no), CC BY 4.0.
