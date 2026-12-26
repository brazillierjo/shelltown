# Architecture

A map of the code: what runs, how the parts talk, and where to look for what. It says where things are, not how each one works:
every module starts with a short comment that does. [PRODUCT.md](PRODUCT.md) says what Shelltown is, [DESIGN.md](DESIGN.md) how
it looks, [shared/protocol/PROTOCOL.md](shared/protocol/PROTOCOL.md) every message, [CONTRIBUTING.md](CONTRIBUTING.md) how to
build, test and deliver.

## Four programs, one protocol

```
                    ┌──────────────────────────── Shelltown.app ────────────────────────────┐
  the person ──▶    │  Host (Swift, AppKit)                                                  │
                    │   window, menus, Settings, the web view that shows web/, native panes  │
                    │        │ page ⇄ engine: protocol frames relayed over a socket          │
                    │        ▼                                                               │
                    │  Engine (Rust)  ◀── decision channel ──▶  Notch helper (Swift)          │
                    │   data, processes, sources                 permissions, native gestures │
                    └────────┬───────────────────────────────────────────────────────────────┘
                             │ pseudo-terminals: the real `claude` and `codex`
                             │ hook socket ◀── shelltown-hook (run by Claude Code)
                             │ MCP socket ◀── shelltown-mcp (run by Claude Code or Codex)
                             ▼ read-only: ~/.claude, ~/.codex, Claude Desktop's index
```

- **The engine owns the data and the processes.** The interfaces never touch a file or a process: they send requests and receive
  events, as the protocol defines them. A conversation is always the CLI's own terminal, which the engine hosts.
- **The notch helper is the only place a permission or a native gesture is decided**, with a hardware input; the page can only
  ask for one.
- **`shelltown-hook`** is the small binary Claude Code runs as its hook: it forwards what a session does, and its permission
  requests, to the engine's hook socket; it also draws Claude Code's status line.
- **`shelltown-mcp`** is Shelltown's MCP server (stdio), which Claude Code or Codex runs once the person connected it in Settings,
  or for one setup session: it relays an agent's tool calls to the engine's MCP socket, and the engine decides what they may do
  (comfort settings only, `mcp.rs`).

## The protocol

`shared/protocol/model.mjs` is the single source of truth. `node shared/protocol/build.mjs && node engine/gen-protocol.mjs` generate
from it the TypeScript types (`protocol.d.ts`), the JSON schema, the examples, the generated blocks of `PROTOCOL.md` and the engine's
Rust types (`engine/shelltown-core/src/protocol/generated.rs`). Never edit a generated file; `node shared/protocol/check.mjs` checks
them all.

## The engine (`engine/`)

A Cargo workspace of five crates. The engine runs one event loop on one thread (tokio `current_thread`): every change to the
model happens there, in order, so there are no locks. What could block (reading a big file, a process) runs on a guard thread
(`guard.rs`) and comes back as an event; a request that needs a process run (`claude agents`, the signature check, `git
worktree add`…) is parked and handled again when it is back (`runs.rs`). Directories next to a module (`local.rs` + `local/`)
hold its parts; the root module says what they are.

| Crate | What it holds |
|---|---|
| `shelltown-core` | Pure logic, no process and no database: the protocol types, the transcript reader (`transcript/`), the rule that derives a session's state from facts (`derive.rs`), texts in eight languages (`label.rs`, `locales/`), the neutralization of hostile text (`neutralize.rs`), the terminal screen model (`vtscreen.rs`), the rules for a path clicked in a terminal (`termlinks.rs`), readers for Codex threads, pull requests, reviews and deliverables. |
| `shelltown-store` | The SQLite database: schema and migrations, messages and their search index, sessions, projects and rooms, the security journal, cursors, settings and media. |
| `shelltown-engine` | The engine binary, below. |
| `shelltown-hook` | The hook and status-line binary Claude Code runs. |
| `shelltown-mcp` | Shelltown's MCP server, the small stdio binary Claude Code or Codex runs; it relays tool calls and decides nothing. |

`shelltown-engine/src`, by area:

| Area | Modules |
|---|---|
| The core | `main.rs`, `args.rs`; `engine.rs` + `engine/` (startup, the event loop, deadlines, the numbered stream and snapshot, merging, rooms, sessions in the world, connections, the start of the real sources); `requests.rs` + `requests/` (one file per group of requests); `conn.rs`, `watcher.rs` (kqueue), `guard.rs`, `runs.rs` (the process runs a request waits for), `spawn.rs` (every process launch), `util.rs` |
| Sessions seen on this Mac | `local.rs` + `local/` (Claude Code's session files, transcripts, subagents, history, `claude agents`, Claude Desktop, and Codex threads in `codexwatch/`), `observe.rs` (hook events), `statusline.rs`, `quota.rs`, `projects.rs` |
| CLIs the engine runs | `hosted.rs` + `hosted/` (launch, output, sending, views, attachments, Codex, rollouts, Remote Control's relaunch, the demo's drawn screen), `pty.rs`, `terminal.rs`, `shell.rs` (the tools dock's terminal), `sessions.rs` + `sessions/` (create, resume, discussions, routing), `codex_cli.rs`, `pending.rs` and `outbox.rs` (what Shelltown sends, durably), `turns.rs`, `settings.rs`, `setup.rs`, `envvars.rs`, `login_env.rs` (the person's login-shell environment the CLIs get), `desktop_list.rs` (the sessions listed in the Claude app), `terminal_links.rs` (`terminal.openPath`: a ⌘-clicked path, checked against the screen, opened or confirmed on the notch) |
| Orchestration | `meeting.rs` (+ `meeting/`), `handover.rs` and `handback.rs`, `open_elsewhere.rs`, `continuity.rs` (what quitting would stop), `notices.rs`, `rawlog.rs` |
| Safety | `decisions.rs` + `decisions/` (permission requests: the hook socket, the helper channel, the journal), `strict.rs` (the strict reader of a request), `gestures.rs` (native gestures), `seal.rs` (the signing key and its revocation) with `repo_trust.rs` (a repository's approval), `modes.rs` (default modes), `repo_scan.rs` (what a repository would run), `hook_install.rs`, `managed.rs` and `managed_config.rs` (files written for the person), `mcp.rs` + `mcp/` (what an agent may do through the MCP server: the comfort allow-list, the rate limit, the helper's socket, the CLIs' `mcp` commands) |
| Project features | `knowledge.rs` + `knowledge/` (project notes), `capabilities.rs` + `capabilities/` (skills, commands, MCP servers, plugins), `memory.rs` (+ `memory/`), `deliverables.rs`, `pullrequests.rs`, `persona.rs` |
| Demo mode | `demo.rs` + `demo/` (a pure, replayable script: the world, motion, sessions, conversations as data, messages, images drawn by code), `demo_rt.rs` (applies it to the world) |

Tests: `engine/*/tests/` drive the real engine binary over its sockets, with fake `claude` and `codex` terminals
(`shelltown-engine/tests/common/`); unit tests sit at the bottom of the module they test. `engine/fixtures/` holds recorded hook
payloads and transcripts (`tools/cc-probe` records them from the real CLIs).

## The interface (`web/`)

TypeScript with no framework, built by Vite, loaded by the host from the app's bundle (it is not a website). `src/main.ts` boots it.

| Folder | What it holds |
|---|---|
| `core/` | The protocol client and its model (`client.ts`), the bus, the transport to the host, translations (`catalog.ts`), preferences, the app context |
| `ui/` | The frame around the office: sidebar, top bar, tools dock (`tools/`), dashboard, panels, search, quick send, help, the tour, the pages of the native Settings window |
| `conversation/` | The conversation window: the CLI's terminal (xterm), its header, status strip, outbox, review and deliverables views, in an isolated frame |
| `pixel/` | The office: the floor plan, the world and its renderer, the city behind the windows, palettes |
| `art/` | Characters and objects drawn by code (no image file) |
| `sim/` | Pure layout of rooms and desks |
| `sound/`, `styles/`, `locales/` | Sounds made by code, CSS (tokens first), the texts in eight languages |

A `*-model.ts` file holds pure logic with its unit tests (`*.test.ts`, next to it); the file of the same name without `-model`
mounts it in the page.

## The native side (`native/`)

- **`Host/`**: the app. `AppDelegate.swift` assembles it; `Supervisor.swift` starts the engine and the notch helper and checks
  their signatures (`CodeIdentity.swift`); `WebHost.swift`, `SchemeHandler.swift` and `ResourcePolicy.swift` serve `web/` from the
  bundle; `Bridge.swift` and `PageDelivery.swift` relay frames between the page and the engine; `MainWindowController.swift`,
  `MainMenu.swift`, `SettingsWindowController.swift` (drawn from what the page describes, `SettingsSchema.swift`); the tools
  dock's native panes (`BrowserPane.swift`, `SimulatorPane.swift`, `Dictation.swift`); the problem report (`ProblemReport.swift`); the Manhattan view's
  weather (`Weather.swift`: the switch, the city, the requests to Apple's geocoder and MET Norway; `WeatherPolicy.swift`: their
  rules, and the clock's 12/24-hour and temperature choices). Each `*Policy.swift`
  file is pure logic tested by `tests/host/unit`.
- **`Notch/`**: the notch helper. `NotchController.swift` queues the requests and sends the decision; `DisplayModel.swift` reads
  what the engine asks to show, strictly; `HardwareInput.swift` proves a real key or click; the rest draws the notch and its
  little character.

### Why a click on the notch counts

A permission is decided on the notch by a real click of the person (`HardwareInput.swift`, `InputSignals.swift`). Another process
of the same user that has Accessibility can post clicks and, from an active event tap, rewrite a click in flight down to its source
pid. So a click counts only through every layer:

0. The buttons answer the mouse only; an accessibility press (`AXPress`) is refused.
1. The event says it comes from the HID system (source pid 0, HID source state), is under a second old and lands under the pointer.
2. No active interception could have rewritten it. `CGGetEventTapList` (public, no permission) lists the taps: an active one, in
   service, on the left button refuses the click, now or if it was seen since the panel opened (a watcher reads the list every
   4 ms; a tap that lives only for the click is not always seen). A listen-only tap changes nothing; one out of service is logged.
3. The IOHID stack, which never sees a CGEvent, heard the pointing device's button at that moment (`HIDWitness`), or a Force
   Touch trackpad measured a finger pressing at the press and still touching at the release (`TrackpadWitness`).

Layer 2 is the only one that stands against a real click rewritten in flight. Apple's accessibility agents hold such a tap while
their feature is on (AXVisualSupportAgent backs Zoom and Hover Text, issue 130): they are exempt (`TapOwner`) by code signature,
never by name. The process must run the executable at its exact path on the sealed system volume, and its running code must satisfy
`anchor apple and identifier "<its identifier>"`, checked by the system. `TapOwner.agents` holds one entry; another goes in only
once it has been seen holding a tap and its identity read on a real Mac. Any other Apple-signed program under `/System/Library` is
still refused, telling the person to turn off the macOS feature that uses it (launchd starts it again if quit); anything else, to
quit it. Every program is named.

What it leaves:

- The tap list gives only a pid. The owner is decided once per process (pid and start time) and the start time is read again after
  the signature check, so a pid taken over during the check is refused. A process keeps both across `exec`, but the exempt one is
  Apple's agent, and system protection (platform binary, sealed volume, no code injection) keeps any other code out of it. Not
  covered: a process that creates a tap, hands its port to another process, then becomes Apple's agent by `exec` before the panel
  first sees it (only if the tap survives the `exec`, not tested); layers 1 and 3 still apply to that click.
- What was seen since the panel opened is not forgotten when the tap goes away: clearing it after a quiet moment would give a tap
  that appears only during each click a new chance at every click. A refusal takes Cancel and a new request.
- Layer 3 counts any HID device that says it is a pointer; a virtual one was not tested. A device another program holds
  exclusively (a remapper that seizes it) is not heard: the witness keeps the others, and the remapper's virtual device reports
  instead. A tap to click and the button of a multitouch mouse may reach the system without any button report: refused, the
  message says to press until it clicks.
- A Mac's built-in trackpad sends IOHID nothing another program hears, not even its frames (issue #158). Its frames come from the
  private multitouch framework, loaded at run time; a press is a finger's force at the click threshold of the click pressure set in
  System Settings (measured for "Medium", where macOS clicks at about 110: 90; "Light" keeps it, "Firm" is scaled, neither
  measured). A finger at rest does not count. It listens only while a panel is open, listing the trackpads and reading the setting
  again at each opening. If the framework or its layout changes, the trackpad is not heard and its clicks are refused, as before.

## Everything else

- `shared/`: the protocol, the product's identifiers (`product.json`), the sound bank, release notes.
- `scripts/`: the app build (`build-app.sh test|final`), releases (`release.sh`), the version check, icon
  and art generation.
- `tests/host`, `tests/notch`: the native unit checks (`run-unit.sh`) and end-to-end runs of the real app.
- `tools/`: `driver/mt` drives the test build in the background; `cc-probe` is the bench against the real `claude` and `codex`;
  `perf/`, `sec-probe/`, `permission-probe/` measure and probe.
