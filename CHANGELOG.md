# Changelog

All notable changes to Shelltown are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). The version lives in the root `VERSION` file.

Shelltown was developed in a private repository until version 1.1.1: the numbers such as (#135) in the older entries are issues of
that repository, which are not published.

## [Unreleased]

## [1.2.0] - 2026-12-26

Shelltown is free and open source, under the MIT licence. Clone it, build it, change it.

### Changed
- **Real sessions for everyone**: the app people build runs their Claude Code and Codex sessions at once, with nothing to enter.
  The demo stays, as an option: "Try the demo" on the welcome card, or Settings › General.
- **Report a Problem and Send feedback open the project's issues on GitHub**, in your browser. The diagnostic (versions and
  counts, never a conversation or a path) is still copied for you to paste; nothing is sent by itself.
- **The project's address is one value**, `repository` in `shared/product.json`: a fork changes it there, and the Help menu, the
  problem reports and the weather's User-Agent follow.
- **The build embeds no path of the Mac it ran on**, and fails if a binary still names the home folder.

### Removed
- What served the sale of the app and its website: the licence key and its check, the purchase links, and their texts,
  protocol messages and settings.
- **The automatic updates, the crash reports and the usage counts**: the servers they talked to are gone. The app connects to
  nothing by itself; the optional weather, `gh` and the CLIs still go where they went.

## 1.1.1 - 2026-11-27

### Fixed
- **Accept on the notch works with a Mac's built-in trackpad** (#158). Every press on it was refused ("no press reported"):
  the trackpad tells IOHID nothing, so the hardware witness never heard it. The witness now also reads the trackpad's own
  frames and counts a finger pressing with the force macOS clicks at; a finger at rest, or a click posted by a program, is
  still refused.
- **A new conversation in Auto no longer asks the notch** (#158) when "Allow skipping permissions" is on and its repository is
  not approved yet. That option replaced the Auto default with bypass, which holds only in an approved repository; it now only
  adds bypass there, and Auto starts at once everywhere, as it does with the option off.

## 1.1.0 - 2026-11-21

### Added
- **Manhattan is your lock screen** (#135): zooming out of the office goes straight to Manhattan, with a large pixel clock
  (12/24 h as the Mac says), the date and your agents at work, on break and waiting for you, the same counts as the sidebar.
  A click, Enter or Escape goes back to the office.
- **Optional weather on the lock screen** (#135), off by default: the person types a city in Settings; the host asks Apple's
  geocoder once for it, then MET Norway for the forecast of a position rounded to about 11 km, at most every 30 minutes and
  only while the lock screen shows. The engine stays offline.

### Changed
- **Agents with work run to their desk** (#153): a turn, a tool, a question or an arrival (a new, resumed or restored
  conversation) makes the agent run with a running gait, seated in about two seconds; reduced motion puts it there at once.
  Break-room walks and errands keep their calm pace.
- **Why Ask** (#152): when a conversation starts in Ask (or Codex's Default) although the default of Settings is a
  permissive one, the status bar and the New session dialog say why in one line (repository not approved, outside its
  root, a discussion, a handover, a meeting), with the repository's approval as the way out. Discussions keep their rule.
- **Taken-over conversations can reach Bypass** (#154): with "Allow skipping permissions" on, a Claude Code conversation
  taken over from another terminal resumes in the default of Settings at an approved repository root, launched with
  `--allow-dangerously-skip-permissions`; a Codex thread taken over resumes in the Codex default. The mode read in the
  transcript never counts. A Codex conversation now resumes in the policy Shelltown launched it with (Read only stays Read only).
- **The notch fits what it shows**: its panel is as tall as its content, at most 40 % of the screen's height (and never
  taller than before); a longer request scrolls. Accept re-arms whenever the panel changes height.

### Removed
- **Floors** (#135): the elevator panel, the floor label, ⌘↑/⌘↓, the tour's floors step, and the block and district zoom
  levels. Old data with several floors is merged into the one office (store migration 14).

### Fixed
- **Codex questions on the notch** (#151): a question Codex asks in its terminal (an approval, or its question tool) opens
  the notch, to be answered in the terminal, and its agent waits with its hand up, as for Claude Code.
- **The terminals view hid what the top bar opens** (#151): the quotas, the floating terminal, the archive, the dashboard,
  the help and the quick message now open in front of the wall of terminals (one z-order scale in `tokens.css`).
- **Conversation titles from the Claude app** (#151): a conversation listed in the Claude app keeps its own title instead of
  "Shelltown", and one archived in Shelltown no longer comes back at the next start.
- **Several pasted images** (#156): a third image pasted after typed text, or a ninth, goes into Claude Code's input box
  (a wrapped input box now reads as typing); a drop over 8 images or 20 MB says why. Codex still takes no image and says so.
- **Drag selection in terminals** (#155): a drag selects to the release, including over Claude Code's full-screen renderer,
  while it prints, and past the terminal's edges.

## 1.0.0 - 2026-11-17

The first public release.

## 0.0.2 - 2026-11-17

Shelltown no longer has a chat of its own: every conversation is the real `claude` or `codex` CLI in a terminal Shelltown owns, and
Shelltown is what surrounds it (the office, the notch, the strip, orchestration).

### Added
- **A living break room** (#137): it is always the largest room, with café tables, a lounge corner, a TV and a kitchen counter.
  Resting agents sit, read, talk in pairs and refill their mugs, never standing still for long (no movement with reduced motion).
- **The agent you are on stands out** (#136): an orange frame stays on the selected agent at every zoom, with its bubble, and the
  minimap marks it in orange.
- **Allow skipping permissions** (#143): one switch in Settings › Claude Code, confirmed once on the notch and sealed like the other
  permissive defaults. While it is on, Claude Code conversations in approved repositories launch with
  `--allow-dangerously-skip-permissions`, so the mode button or Shift+Tab enters and leaves bypass mid-conversation without a relaunch,
  and Codex conversations can be created in Full access without another gesture. Never for a handover, a discussion or a meeting's
  participant; a conversation launched in bypass resumes in it while the switch is on (otherwise in its launch mode, bypass one
  Shift+Tab away); turning it off applies to the next launches. Bypass and Full access are flagged in the status bar and by a framed
  vermilion badge on the agent in the office.
- **Right-click menu and multi-select in the sidebar**: right-click a conversation to open, rename or archive it; ⌘-click adds a
  row to the selection, ⇧-click selects a range, and the menu then archives them all at once (one confirmation, one Undo).
- **New session reuses the last choices**: the dialog opens on the CLI, the folder (or no folder) and each CLI's own model and effort
  of the last session created, also after a relaunch. A folder or a model that no longer exists falls back on the Settings defaults;
  the permission mode, the worktree and the project notes are never remembered (issue 132).
- **Archive a whole project** (`project.archive`): right-click a project's room in the sidebar and choose "Archive project" to file all its
  idle conversations at once (a running one stays) and close its room, with an Undo. The Archives sheet lists archived projects with
  "Unarchive"; opening the project again (a new conversation in it) brings it back by itself. The card a room's sign opens has the
  same "Archive project" button, and the sidebar's pencil turns on checkboxes beside the conversations: tick one or more and
  "Archive (n)" files them together (#149, #150).
- **Dictation language** (#131): dictation no longer always follows the Mac's first language. Pick it in Settings › Conversations
  ("Dictation language", default "The Mac's language") or by right-clicking the microphone: the list is what the transcriber offers on
  this Mac, languages not downloaded yet are marked (Settings lists up to 24, the downloaded ones first; the microphone's menu lists
  them all). The choice is kept and shared by every conversation. The status bar names the
  language in use while it listens, shows "Downloading …" with its progress when a language's model is fetched, and says so when a
  language is not offered or its model cannot be downloaded (it never falls back to another language). macOS 14 and 15 are unchanged.
  The status bar shows the dictation language beside the microphone; click it for the same menu (#144).
- **Settings keeps a fixed height** and its content scrolls, keeping its place after a change (#145).
- **⌘-click opens what a CLI printed**: hold ⌘ over an address or a file name in a terminal (conversation, wall or tools dock) and it is
  underlined; click it and the address opens after the usual host sheet, the file in its default application, a folder in Finder. A
  file outside the project asks on the notch first; programs, scripts, links and text no longer on screen are refused. The click never
  reaches the CLI. Every printed link works this way, bare, in brackets, wrapped over two lines or an OSC 8 hyperlink, and a plain
  click on an address only selects (#148).
- **A Claude Code conversation's header names Claude Code**, as a Codex one names Codex (#146).
- **Three more steps in the demo tour**: the terminals' font ("Aa" on a conversation's status bar, in the conversation the tour
  opens for it), the cup that keeps the screen awake, and the text size of the window.
- **Tooltips on every control**: pointed at, a button says briefly what it does (and its shortcut) in a tip drawn like the rest of
  the interface, half a second after the pointer rests on it, then at once from button to button; no more slow system tooltips.
- **The sidebar on hover**: folded away, it comes over the office while the pointer rests on its button in the top bar or on it,
  as in a desktop app; a click on the button keeps it.
- **Keep the screen awake**: the cup in the top bar keeps the Mac's screen on while Shelltown is open, as `caffeinate -d` does
  (the app holds the display assertion itself; nothing is launched). Kept across launches.
- **Windows you place yourself**: the tools' floating terminal is dragged by its head anywhere in the window and resized by its
  edges and corners; a conversation pops out of its panel into a window of its own (the button beside Enlarge), moved and
  resized the same way, and conversations then open popped out until you dock them again. Places are kept across launches. The
  window you click or type in comes to the front: a floating terminal no longer stays hidden behind the conversation's panel, and
  its top bar button brings a window lying behind to the front before it closes it.
- **The terminals' font**: "Aa" in a conversation's status bar, or Settings › Conversations › Terminal, picks the font and size
  of every terminal (conversations, the wall, the tools' terminal) among the fonts your Mac has (SF Mono, Menlo, Monaco… and
  JetBrains Mono, Fira Code, Geist Mono and other coding fonts when installed). Applied at once, kept across launches. The default
  is Maple Mono when your Mac has it, SF Mono otherwise.
- **The Claude app's list, offered once**: the strip of a project's Claude Code conversation Shelltown started offers to list Shelltown's
  conversations in the Claude app (#103), since the switch in Settings › Claude Code went unnoticed; the consent is still given
  on the notch.
- **Remote Control for the Claude Code conversations Shelltown runs.** On by default (Settings › Claude Code › Remote Control):
  each conversation Shelltown starts or resumes runs with Claude Code's own `--remote-control`, so you can follow and continue
  it from claude.ai/code and the Claude mobile app, and answer its permission requests there. One conversation can be turned
  on or off on its own (`session.remoteControl`): if it runs, its CLI is relaunched in place once it is at rest, never during a
  turn: the button with waves on the conversation's status bar shows it and turns it on or off. Your own Claude Code setting
  "Enable Remote Control for all sessions" still applies. Not in the demo; Codex has none, and its button says so.
- **The CLIs get your shell's environment.** The `claude` and `codex` Shelltown launches now start with your login shell's
  variables and `PATH`, as Visual Studio Code and Claude Desktop do: tools installed with nvm, pyenv, asdf or Homebrew in your
  profile are found, and so are the variables your profile exports. Your shell is read once when Shelltown starts, for 5 seconds
  at most; API keys and provider switches (`ANTHROPIC_*`, `CLAUDE*`, `OPENAI_*`, `CODEX_*`) are never passed on, so the
  subscription is what counts.
- **Text size** in the top bar: "Aa" between − and + makes every word and panel of the window smaller or larger, from 80 % to
  150 %; the office stays crisp; ⌘+ and ⌘− do the same. Kept across launches.
- **Shortcuts written beside their buttons**, as plain quiet text: ⌘N for New session, ⌘T for All terminals, beside ⌘K and ⌘D.
- **Shelltown's Claude Code sessions in the Claude app** (#103). Settings › Claude Code › In the Claude app: once you approve it
  in the native window, each Claude Code session Shelltown starts gets an entry in the Claude app's own session list, so the
  app lists it and can resume it. Shelltown only adds files of its own there and never changes the app's; turning it off
  takes effect at once.
- **Shelltown's MCP server: your agent sets Shelltown's comfort settings with you** (#90). In Settings › Claude Code or Codex,
  *Connect* registers it with the CLI's own command, shown on the notch before it runs; *Disconnect* removes it. Once
  connected, Claude Code or Codex can read and change the comfort settings (ambience, animations, seasonal decorations,
  assistants, avatar, the folded tools bar, the "finished" and interface sounds) and suggest the guided tour, and nothing
  else: the language, the sounds that say a request is waiting, the mode new conversations start in and everything about
  permissions stay yours. Each change shows a notice with Undo, and your own choice wins over the agent's for ten minutes.
  Ask "help me set up Shelltown" in any words: the agent shows you the settings with their values, asks what to change and
  applies your choices directly. In the conversations Shelltown opens, those four tools run without a permission prompt, in
  Claude Code and in Codex: Shelltown gives the session its own copy of the server on its command line, so a `shelltown` entry
  of yours that runs something else is never the one allowed. Everything else asks as before, nothing is written to your CLI's
  files, and sessions outside Shelltown ask as usual. (Codex's side is checked against its configuration, not yet in a real
  Codex conversation.)
- **"Set up Shelltown with Claude Code" (or Codex) on the welcome card**, beside "Try the demo": a conversation that walks you
  through those settings and changes the ones you choose. The server is given to that conversation only; nothing is registered.
- **Settings › Claude Code and Codex say where the MCP connection stands**: Connecting…, Connected, Could not connect (with why),
  and Reconnect for an entry left by a copy of the app that has moved. The registration is user-wide: the tools appear in every
  Claude Code or Codex session on the Mac, and the help says how to remove it by hand.
- **A frame around the office, like a desktop app.** A sidebar on the left lists who needs you first, then every conversation by
  room (a room's name frames that room), with the places (office, dashboard, terminals' wall, meeting, archives), the counters as
  filters, quota, help and "More" at its foot; ⌘B or the top bar's button folds it, and the choice is kept. A top bar holds the
  sidebar's button, where you are, and on the right the conversation's button and the tools. The office stays in the middle: its
  camera frames the room of the conversation you open, gives the whole studio back when the panel folds or closes (its window wall
  and walls included, with a thin dark margin; the square of the zoom does the same), and fits whatever room the sidebar, the
  panel and the tools leave it.
- **Tools on the right, beside the conversation.** One at a time, from the top bar: a **terminal** of your own (your login shell
  in one of your projects' folders, the latest used first, for a build, git or a server: up to four tabs, ended with their tab;
  not in the demo), a **browser**
  (back, forward, reload, an address; a project's local server opens over http; its sign-ins are kept apart from Shelltown's own
  page), the **iOS Simulator** (pick a simulator, start or shut it down, see its screen live; to tap and type, open it in
  Simulator or DeviceHub with one click) and the **artifacts** your agents shared (`claude.ai` links, opened in your own browser,
  where you are already signed in).
- **Dictate into a terminal.** A microphone at the end of the bar under a conversation's terminal: click, speak, click again,
  and the text goes into the CLI's input box without Enter, to read and send. Claude Code and Codex alike; transcribed on this
  Mac (macOS 26 or later), nothing leaves it. The bar shows what it hears as you speak; a text that arrives while the CLI works or asks a
  question waits on the bar and goes in once the turn ends or the question is answered.
- **Claude Code's focus view, when you want it.** Settings › Claude Code can start every conversation in it: your message, one line
  for its steps and the answer (`/focus`); `/focus` in its terminal shows every step again. Off by default, so a long task shows
  its progress (#108); Codex has no such view, and the help ("?") explains it.
- **Every conversation in the dashboard.** After the project cards, the dashboard lists the conversations no card shows, one
  group per room under its name (the discussions first), with the same rows and the same counter filter; a row opens the
  conversation.
- **Archive from the conversation's header.** An Archive button beside the handover does what the "…" menu's does (it asks first
  when the CLI still runs, and offers Undo).
- **Every terminal at once.** The top bar's Office | Terminals switch (or ⌘T) opens a wall of every conversation running in a
  terminal, working or at rest, side by side: 1 to 8 a page with one click (kept across launches; side by side up to three, then
  two rows), and when there are more, pages one slide apart (‹ › beside the count, or the arrow keys). Each pane is the CLI's own terminal,
  the same as the panel's (you type in it, scroll it, drop an image in it), under one line with its state, its name, its project
  and branch, and a button to open it in the panel. Escape, or opening a conversation, closes the wall.
- **Send feedback from the window.** "Send feedback…" sits at the foot of the help panel ("?") and last in the corner's "More"
  menu: for an idea or a bug, with the same diagnostic as Help › Report a Problem copied (versions and counts, never a
  conversation or a path), to paste if wanted. Nothing is sent by itself.
- **The tools bar folds away, and the office is centred without it.** A chevron at the end of the bar at the bottom folds it
  into a small tab (the toolbox and how many tools are in use) and unfolds it again; the choice is kept across launches. The
  bar and the zoom box float over the office: centring the office (the fit, its rests, the full-screen button) no longer
  leaves room for them.
- **Office life.** The office cat goes and sits by an agent that has waited for you for a few minutes, facing the room, until
  the wait ends; click it (or press E beside it with your avatar) and it rolls over under a small heart, or puffs if you woke it
  from a nap. An agent whose tool runs for more than 20 seconds leans back at its desk until the tool returns, and after two hours
  of work without a break empty mugs gather on its desk (three at most), cleared by a break.
- **Claude artifacts in the deliverables.** A page a Claude Code session publishes on claude.ai with its `Artifact` tool is now
  one of the session's deliverables (and so of its project's, in the dashboard): its title and its link, one
  entry per link with a version for each new publication. "Open in browser" opens it in the default browser; Shelltown never
  shows the page itself (it runs its own scripts) and never calls claude.ai. Only `https://claude.ai/artifact/<id>` and
  `https://claude.ai/code/artifact/<id>` links are taken from the transcript; the engine checks the link again before it opens it.
- **A guided tour of the demo** (issue #69). "Try the demo" on the welcome card now starts a short tour over the simulated
  office: a brass frame around one zone at a time (a project room, an agent and its conversation, an assistant, who works and
  who waits, the zoom, the floors, the dashboard, a memory cabinet, the quotas, the help) and one line on
  each, with Back, Next and Skip (Escape; the arrow keys too). A zone that is not on screen has no step. Leaving the tour keeps the demo
  running, and the tour ends with the demo however the demo is left (the banner, Settings, an engine restarted). The tour comes
  once: the help's introduction section and Help › Replay the Demo Tour play it again, starting the demo first if it is not
  running.
- **A way out of the demo, always in reach.** The "Demo" banner at the top now has "Leave the demo", back to your
  sessions.
- **Seasonal decorations.** The office and the city outside dress up on the dates of the events you choose: Christmas (a
  decorated tree with presents by the lift, a smaller one in the break room, a garland under the bay window), New Year and
  Independence Day (balloons, streamers or bunting, fireworks over the city at dusk and at night), Lunar New Year (a mandarin tree
  and red lanterns), Valentine's Day, Easter, Halloween (pumpkins, orange lights, bats under a full moon), Thanksgiving, and snow
  on the city all winter. Each project room gets one small touch of its own. Settings › Office has one switch for them all
  and "Choose the events…", which lists each event with its dates, its own switch and a preview of the office drawn by the same
  code as the world; a click on the preview shows it large.
- **The mode new conversations start in, chosen once.** Settings › Claude Code and Settings › Codex each have one picker, in the CLI's own words:
  Claude Code starts in Ask, Accept edits, Plan, Auto or Bypass permissions; Codex in Read only, Default or Full access (Codex's
  presets, replacing its two approval and sandbox menus). A choice that lets the agent act without asking is confirmed once on
  the notch, which says in one sentence what it allows; new conversations of that CLI then start in it with no further
  confirmation, and going back to a cautious mode asks nothing. The new conversation dialog can still pick another mode for one
  conversation (Codex included); a wider one than the default asks the notch, as before. Each conversation's status bar names
  its mode in one word, Bypass and Full access in a colour of their own. Claude Code asks once, in its own terminal, before its
  first conversation in Bypass permissions: answer it there. A handover and a discussion keep their cautious mode, and so does a
  repository not yet approved, except under the Auto default.
- **Help, one "?" away.** A "?" now sits at the top right beside "More" (and `?` still opens it): one panel, six folded sections
  read in a few seconds. Shelltown in one minute (the office, the rooms and the city, the conversation, the notch, the dashboard,
  memories, handover), with "Show" pointing at the zone when there is one; what the signs mean (the
  legend, as it was); the terminal of Claude Code and of Codex (new line, interrupt, going back, `@`, `!`, `/`, images, `/voice`,
  `/model`, `/compact` and a few more), each tip checked on the installed CLI's version and hidden when the CLI lacks it, no
  Codex section without Codex; Shelltown's keys; and Replay the introduction. The legend left "More", and the Go menu's item is
  now "Help".
- **Every desk has its own objects.** An agent's desk now carries one to three small objects (plant, photo, mug, lamp, books,
  cactus) drawn from the agent itself, like its look: the same desk at every launch, rarely the same as its neighbour's.
  "Customize the agent" › Desk shows them switched on; a click turns one off or another on and makes the desk yours, everything
  off leaves it bare for good, and "Back to the original" brings the draw back. The room's own decor stays on the free desks.
- **The whole office in full screen.** A button now always sits above zoom + and − (and the 0 key does the same): from any zoom,
  or from the city, it shows every room and the elevator whole, with room around them and nothing under the controls at the top and
  bottom of the window, as large as that allows. With the tools' panel, the conversation or both open, it fits the space between
  them, and follows when a panel opens, closes or is resized; a view you framed yourself is never moved.
- **Who leads, who assists.** Assistants (subagents at work) are drawn three quarters of an agent's size at the desk nearest it,
  or on a stool at its own desk when none is beside it, with a light "Assistant" label (in the eight languages) up close or when
  their team is pointed at; their agent wears their count, "+N", over its head, and the project card's agent rows say how many
  assistants each has. You only talk to the agent: a click on an assistant opens its agent's conversation, never one of its own.
  Settings › Office › Show assistants hides them (the "+N" stays).
- **A conversation follows you from app to app.** A Claude conversation open in Claude Desktop, a terminal or VS Code no longer
  asks you to close it there first: while you look at it in Shelltown, it continues here by itself as soon as that app lets it go,
  and *Continue here now* (confirmed with a second click) closes it there for you, only when it is a real Claude Code of yours. Open
  a conversation Shelltown runs in another app and Shelltown steps aside at its next empty prompt, then takes it back when that app
  closes it. One app at a time on a conversation, never two writing the same history.
- **Who needs you, at a glance.** Under the counters, one row per agent waiting for you (permission or question), then one per
  agent that finished a turn since you last looked at it, with its AI, its title and how long ago; a row opens the conversation.
  Nothing shows while nobody needs you.
- **A discussion with Codex.** The New session dialog asks which agent starts a discussion, as it does for a session in a folder,
  from one list of agents (`Agent` in the protocol, `agent` in `session.create`) that another AI will join. A Codex discussion works
  in Shelltown's own discussions folder with the Web and the person's own connectors (live web search; no shell, no image read from
  disk, the files read-only, anything else asked in its terminal), never with the Codex policy of the settings, and resumes the same
  way, after a restart too. The dialog says so for both agents: the connectors a person set up stay available, and may reach files.
  With Codex, the dialog's model and effort are the ones Codex lists on this Mac, for a discussion and a session in a folder alike.
- **The notch on every screen.** By default a request now shows on every connected screen at once, at the hardware notch where
  there is one and at the top centre otherwise, and a decision on any of them closes them all; resting the pointer at the top
  centre of any screen opens the summary there. Settings › Alerts › Show the notch on adds "All screens" (the default) and can still
  keep it to one screen, where the summary now lives too.
- **Move the view by dragging.** Held and moved anywhere in the office, the pointer drags the view like a game map, at every zoom,
  the conversation open or not.
- **A Help menu.** "Report a Problem…" copies the diagnostic (versions and counts, never a conversation or a path) for
  you to paste in your report. The notices of the open-source software in the app open from the same menu.
- **What's new.** What each version brings, written for the people who use the app (in English): shown once after an
  update, and from Settings › General at any time.
- **A player in the notch.** With no request waiting, resting the pointer on the Mac's notch shows what the Mac is playing, whatever
  the app: title, artist, progress, and previous, play or pause, next, beside a pixel-art turntable whose record turns while it
  plays. Nothing about what you listen to leaves the notch helper. The summary now opens only when the pointer rests on the notch,
  and closes when it leaves.
- **Archive a conversation from the office.** "Archive" in the conversation window's More menu and on the agent's hover card:
  the window closes, the agent leaves the floor, and a notice offers Undo (or ⌘Z) for a few seconds. A CLI still running is
  stopped first, after one confirmation that says so; the conversation can be resumed later from the Archives.
- **The outbox, in the conversation's status strip.** What Shelltown still holds for a session: a message waiting for an idle
  prompt (Discard), one pasted whose delivery is not confirmed yet, one not delivered (Send again, Discard). One that was pasted
  but never confirmed may already be in the CLI: it says so, and is sent again only on "Send again anyway". A message is never
  lost to a quit, a crash or the end of the session: it stays in the outbox with its text (24 hours at most). The agent's hover
  card says when a message was not delivered.
- **Notices around the terminal.** What Shelltown did to a conversation (continued in Shelltown, brought back from the archives, a
  handover or a hand-back, with a link to the other conversation) shows as a short line in the strip.
- **Quotas, model, context and cost from the CLIs' own data.** A Claude Code session Shelltown hosts reports them through its
  status line (your own status line still shows); Codex quotas come from its rollouts, for hosted and observed threads alike.
- Images (PNG, JPEG, WebP, GIF) dropped or pasted on a Claude Code terminal are attached to a message.
- ⌘K also finds the words of conversations; ⌘F in a conversation lists its matching messages, with who wrote them and when.
- **Codex sessions can receive the project's notes.** In Project knowledge, "Give these notes to Codex sessions" writes them,
  after a native confirmation of the exact file, into a Codex profile in `~/.codex`; Codex sessions Shelltown starts or resumes
  then use it (`-p`). The panel says when that copy is older than the notes, or was changed outside Shelltown (then Codex gets
  nothing), and "Show exactly what is sent" shows what Codex really receives.
- **Microphone access for the CLI's own dictation.** A CLI in Shelltown's terminal answers to Shelltown before macOS, so Shelltown
  now carries what Claude Code's `/voice` (hold Space to speak) needs to open the microphone: macOS asks once, in Shelltown's name
  and in your language, the first time a CLI opens it, never at launch. Shelltown itself never records, and its page has no
  capture API at all, in any frame. Not yet tried with a real microphone.

### Changed
- **One "Hot desks" room for the sessions without a project** (#134): it replaces the Commons and the Lounge, and the sessions
  they held move into it at the first launch, none lost. Pointed at, the plate of a special room (Hot desks, Break room, Meeting)
  says in one line what the room holds, and the help names them all. The default demo shows each of them.
- **Claude Code updates itself again, and keeps its online features**, in the conversations Shelltown launches: Shelltown no
  longer turns off its auto-updater nor its "non-essential" traffic, which also turned off Remote Control, the fast mode's
  check, the release notes and the pull request badges. Telemetry and error reporting stay off.
- **Your sessions in the Claude app, also those already running** (#103): once you approve the listing on the notch, the Claude
  Code sessions Shelltown runs at that moment get their entry at once, and a session Shelltown resumes gets one if it has none.
  A session is never listed twice: Shelltown reads what the app's list already names first.
- **A black and white interface, like the logo**: true black around the office and in the terminal for OLED screens, near-black
  plates and controls for depth, a softened white for running text, the brightest white for what is selected and acted on, and
  quieter borders. A button with words is now a white tile with black text, so actions stand out. With macOS "Increase
  contrast" the borders come up.
- **A new Shelltown logo** (#124): on a white plate, like the other apps of the Dock, the tower in black in front of its
  Manhattan district, drawn on a pixel grid in two greys. It replaces the purple pixel-art icon in the Dock, the notch, the
  logotypes.
- **New session, shorter** (#107, #111, #112, #115): one Session tab whose folder list starts with "No folder" (Claude Code or
  Codex in Shelltown's neutral discussion folder, as the Discussion tab did); no Title or First message field: the new
  conversation's terminal opens at once with the keyboard in it, and you type there; the options stay folded until you open them.
- **The quotas' gauge sits in the top bar**, beside the Terminal button (#126).
- **Claude Code's real model and effort, every version** (#113, #114): New session, Settings and the handover list each
  Claude model (aliases, and the versions Claude Code knows: Opus 5.5, 5, 4.8, Sonnet 5.5, 5, 4.6, Haiku 4.5, the 1M context),
  and the first entry names what Claude Code runs by itself, from your `~/.claude/settings.json` ("Opus · 1M · your Claude
  Code setting").
- **Click the mode under a Claude Code terminal to switch it** (#122): the click sends Claude Code's own Shift+Tab, and the
  status line shows the new mode at once (it is read from Claude Code's footer). Codex's mode stays a label (its modes change
  with `/approvals` in its terminal).
- **Meetings with Codex too** (#116): each participant is Claude Code or Codex. Codex asks before acting (approvals on
  request, read-only sandbox; without a folder, its discussion launch), runs its own default model, and its final answer is
  relayed like Claude Code's.
- **Codex shows the model and effort it really runs** (#104): with Codex chosen, New session and the handover list each model
  Codex offers by its name, the one of your `~/.codex/config.toml` (else Codex's first) preselected with its reasoning effort,
  and the efforts of the model chosen; no empty "default" entry.
- **The terminals' view** shows one button per open terminal (eight at most) after "Terminals per page", the CLI (Claude Code or
  Codex) above each terminal, and folds the sidebar away while it shows, bringing it back as it was (#117, #118, #119).
- **The Terminal button opens a floating terminal** at the top right of the office; a button of its head docks it as a panel
  and back (#121). Docked, the tools' panel is resized by dragging its left edge, double-click for the default width, and keeps
  its width (#106).
- **Artifacts open in Shelltown's browser**, in the tools' panel, rather than in your own browser (#120).
- **One form of address per language, everywhere** (#100): "vous" in French, "Sie" in German, "tú" in Spanish, "tu" in Italian,
  polite です/ます in Japanese, 해요체 in Korean, 你 in Chinese, in the app, the notch, the menus and the demo. A check
  (`scripts/check-register.mjs`, run by the hooks) keeps the catalogs consistent.
- **A conversation's title can be renamed from the keyboard** (#96): Tab reaches it, Enter or F2 opens the field, and the
  "More" menu has a Rename row. Enter keeps the new name, Escape gives the old one back, and the focus returns where it was.
- **One size limit for a message, whatever the way it is sent: 1 MB** (#93). A message that resumed a stopped conversation was
  refused over 16 KB, a hand-back or a hand-over note over 64 KB; a longer message now says the limit.
- **Settings, regrouped by what you want to do**, in eight panes instead of twelve: General (language, version, what's new, the
  demo), Office (the light, the animations, seasons, the characters), Alerts (sound, with one list to preview the
  cues, and the notch), **Claude Code** and **Codex** (each: where it was found, its path, how its new conversations start),
  Conversations (worktree, "Open elsewhere", discussions and meetings, which sessions are shown), Advanced (the sessions' PATH,
  pull requests read with `gh`, data folder, diagnostic) and Environment. Headings group the rows inside a pane, and a pane
  taller than the screen scrolls.
- **Studios grow down, towards a square.** A new conversation's office in a project room now goes below the first one, on the
  right wall, whenever the room would otherwise get wider than tall on screen (the conversation panel takes the right of the
  window), and the open spaces add a row of desks the same way: two conversations make an 8 × 11.5 room instead of 10 × 6.5, three
  a 10 × 11.5 room instead of 14 × 6.5. An office keeps its wall when another conversation arrives.
- **Claude Code conversations start in Auto mode.** Out of the box, a new Claude Code conversation starts in `auto`, and a
  conversation resumes in the mode it was started in when the default covers it (one started in Ask stays in Ask, one started
  in Auto stays in Auto; it came back in Ask every time before): Claude Code's classifier lets through what it judges safe and asks for the
  rest, on the notch. This holds in a repository you have not approved yet too (a `CLAUDE.md` alone asks for an approval): such
  a conversation still runs with your own settings only until you approve it. Settings › Claude Code still narrows it (Ask,
  Plan) without a gesture; widening it again, or choosing Accept edits or Bypass permissions, is confirmed once on the notch as
  before, and those two start in Ask in a repository not yet approved. Discussions and handovers start in Ask.
- **The notch never asks to scroll before accepting.** Accept is no longer held until a long request has been scrolled to its
  end (the engine no longer refuses it either): the buttons stay in view, and the status line says when more is below.
- **A tip for the focus view.** Among Claude Code's own tips under the spinner, a hosted Claude Code now suggests `/focus`, which
  keeps just the prompt, a summary and the answer (your own tips and settings are kept).
- **Characters stand out from the office.** Every agent and assistant on the floor has a one-pixel ink outline, so a character
  is found at a glance on any floor, rug or desk.
- **Panels, sheets and menus move with one light motion; the conversation panel slides again.** The conversation panel and the
  tools' panel reached the screen already 37 to 74 % of the way in (WebKit starts a slide at the frame that first lays the panel
  out, and the curve spent a quarter of the way in the first frame), so they seemed to appear rather than slide: they now slide
  from their edge on a curve with a short ramp, first seen 4 to 16 % in. Popups and menus, the
  hover card, the quick message, notices, the undo line, dialogs and the search fade in with a 4 px rise and now also leave
  with a short fade instead of vanishing; the demo banner drops in from the top edge, the help comes from its side, the panels
  over the terminal and a new line of the status strip fade in place, and the toolbar settles when it folds or unfolds. Only
  opacity and transforms move, nothing runs at rest, a move asked on the way turns back from where it is, and with reduced
  motion everything fades in place.
- **The office is drawn from cached pictures.** People and animated furniture made of plain rectangles are drawn once into a small
  picture and reused while they look the same: with 100 sessions, about 2,500 rectangles a frame instead of 9,000, and the graphics
  process at about a third of a core instead of 40 % at 60 frames a second. The picture is identical, pixel for pixel.
- **A private office for each manager, an open space for the assistants.** In a project's room, each conversation works in its
  own small closed office along the back wall, and a large team's offices also line the side walls, so the room keeps a normal
  office's proportions and the floor fills the window. The assistants sit at benches of computers in the open space between
  the offices, on both sides, under their manager's door, already at their desks when the app opens. Every room keeps its own
  walls, separated by honey oak corridors, and the rooms fill each row of the floor, sized to their teams.
- **Each project room has its own look.** A few things drawn by code, chosen from the project and the same at every launch: plants
  of several kinds, a bookshelf, a whiteboard, a floor lamp, a printer, a small coffee corner or a sideboard, against the walls,
  and a rug under the open space's benches. Two to four by the room's size, never on a way, a door or a seat.
- **A New York office.** The office is warm and sober, like a Manhattan loft: honey oak floors, a band of exposed brick,
  black steel glass partitions, light desks on black legs, cognac leather and a muted rug per room. The skyline through the
  windows has the colours of the real city: red and brown brick, limestone, blue-green glass, copper roofs and water towers.
- **A quiet office costs less than half as much.** With Shelltown in front, the camera still and nobody walking, the office is
  drawn at the pace of its own animation (8 frames a second) instead of up to 30: at rest, about 4 % of a core instead of 10 %, for
  the same picture.
- **Many agents cost half as much to draw.** The office is drawn in the page's memory instead of being replayed rectangle by
  rectangle in the graphics process: with 100 sessions at work, the app takes about 40 % of a core instead of 53 % at its usual pace,
  and 60 % instead of 111 % at 60 frames a second, for the same picture.
- **A permissive default is the notch's to set.** Settings could make Accept edits or Auto, and Codex's "Never ask" or "Full
  access, no sandbox", the default from the page, and each new conversation then asked the notch again. Such a default is now
  written only by its confirmation on the notch and kept sealed by the engine: one chosen in an earlier version reads as Ask (or
  Codex's Default) until it is chosen again.
- **Each counter shows its own agents.** A click on "working", "on break" or "waiting" at the top left, even at 0, opens the
  projects dashboard with only the agents in that state, in the cards that hold some (or one line saying nobody is), and the counter
  stays pressed; the rows under the counters follow it. The same counter again, or "Show everyone", shows every project; Escape
  closes. "Waiting" no longer jumps to the next agent waiting: the rows under the counters already lead to each one, and ⌘J still does.
- **The toolbar shows only while a tool is in use.** With no agent using a tool, the bar at the bottom is gone, "All tools"
  included; it fades back with the first tool and leaves once the last one has faded (reduced motion: a fade alone, nothing moves).
  It stays while you point at it, have its focus or read its sheet, and the office in full screen keeps its place as it comes and
  goes. "All tools", the totals since the start, is also under "More" at the top right, once a tool was used.
- **Zooming glides.** Each zoom step (the buttons, + and −, the wheel, the pinch, the whole office in full screen) moves smoothly to
  its scale in about a third of a second, quick at first and soft at the end, keeping the point under the pointer still for the
  wheel and the pinch, and the picture lands crisp. With reduced motion (macOS's Reduce motion, followed by default) the zoom
  dissolves from one picture to the next instead; Settings › Office › Animations › Full shows the glide.
- **A click on an agent leaves the camera alone.** It opens the conversation without panning, zooming or changing the framing, and
  closing the conversation leaves the view where it is. Only the bar, the search, the rows under the counters, ⌘J and the keyboard
  focus bring an agent into view, by the smallest pan, and only when it is out of the space the panels leave or under the controls
  at the top and bottom of the window.
- **An image pasted in the terminal waits for your words.** Pasting or dropping an image on a Claude Code terminal sent it at once,
  alone. It now goes into the CLI's input box where the cursor is, as `[Image #n]`, as in your own terminal: add your words, then
  press Enter. Only while the input box shows; at a question of the CLI, Shelltown says to answer it first. Protocol:
  `terminal.attach` (the engine pastes the image's private path, never sent to the page, and presses nothing).
- **Panels with reduced motion.** With reduced motion (the app's setting, or macOS's Reduce motion, which it follows by default), the
  tools' and conversation panels fade in and out over a quarter of a second instead of a near-instant blink; Settings › Office
  › Animations › Full brings their slide back. The setting's help says so.
- **The conversation is a panel on the right, over the office**, instead of a window floating next to the agent. The office does
  not move and stays clickable beside it (another agent clicked shows its conversation there); the HUD's buttons keep to what is
  left of the window. Drag the panel's edge to resize it (the arrow keys move it too); the width is kept across launches, and a
  double-click goes back to the default. Its burger folds it away to the window's edge, where a tab says whether the conversation
  works, waits or rests, and brings it back; a click on an empty spot of the office folds it too. It slides in from the edge and
  back with a short rising or falling brass run. "Enlarge" lays the panel over the whole window. The panel is drawn in pixel art,
  like the office: its edge, its header, its tools and their pictograms.
- **The tools open in a panel on the left.** The memories, the capabilities, the project knowledge and the projects dashboard
  no longer float in the corner: they open in a panel on the left of the window, drawn and animated like the
  conversation's on the right, and both can stay open together. One tool at a time; Escape, its close button or a click on an
  empty spot of the office close it. Lists scroll without a scroll bar, and the memories read more easily: the title on its own
  line, its kind and date under it, two lines of summary, and the full text without a box of its own.
- **See what can be clicked.** The memory cabinet shows its name and a brass outline when pointed at, and a badge with its count
  that beats softly when a memory arrives. Hold Option to show everything that can be clicked in the office at once.
- **A room's plate opens its project.** Click the painted name of a project room: its card opens in the tools' panel, with its
  agents listed, its deliverables and a way back to every project. Pointed at, the plate says how many agents it has.
- **Interface sounds are on with the others.** Once sounds are on, the panel opening and closing, the elevator's arrival and a notch
  decision play their quiet cue (Settings › Alerts › Interface feedback turns them off). They answer your own gesture: they never hold back a
  Needs you or Finished cue, and a panel closed right after it opened still sounds.
- **The app is now called Shelltown.** The name, the bundle identifiers (`app.shelltown.mac`), the data folder
  (`Application Support/Shelltown`), the helpers, the `SHELLTOWN_*` variables and the logotype all carry it. A data folder made under the earlier name is not read: move it to the new name once, with the app closed.
- **Zoom.** One step out of the office now rests on the whole office, centred, with a dark band all around; the next one is an
  overview of the whole studio at about half size, its agents still clickable, before the view leaves for Manhattan. Zooming back
  in stops at both.
- **Corridors all around the office.** The rooms stand inside a ring: the elevator spine on the left, a corridor as wide on the
  right, a walkway along the bay window and the corridor at the bottom. The first row now has its back wall and name plate like
  the others, and agents on their way to the break room or the elevator may take any side of the ring.
- **Sub-agents.** A sub-agent's name plate shows only for the one you point at or select: a plate over every seated
  sub-agent covered the room as soon as a session had a few of them.
- **The conversation window is the CLI's own terminal**: a header, a status strip (what there is to act on: a permission on
  the notch, the outbox, notices, warnings), the terminal, and a status bar (the CLI's state, model and context). Commands,
  model choice and modes are the CLI's own (`/model`, Shift+Tab…). A session with no process here shows a placard with one
  action: Resume or Continue in Shelltown. A sub-agent opens its parent's terminal.
- **Every session is the real CLI in a terminal**: discussions with no project, meeting participants and every Codex session,
  whatever its policy (a permissive Codex policy still asks for its native gesture first; a resumed thread never keeps one). A
  conversation an older version started (in the chat, a discussion, a Codex thread) resumes the same way. A meeting says which
  participant's terminal waits for an answer, and ends with a reason when a message could not be delivered.
- Questions (`AskUserQuestion`), Codex approvals and trust questions are answered in the CLI's own dialog, in the terminal;
  Shelltown shows the session as waiting. Claude Code's permission requests still go to the notch.
- New discussions share one working folder, so Claude Code asks "Do you trust this folder?" once instead of every time.
- **Colours of Shelltown's own.** One master palette of hue-shifted ramps (onyx, stone, brass, brick, oak, jade, steel, night)
  for the interface, the terminal and the notch: onyx plates framed in brass with ivory text, quieter rims and tints, states in
  jade, steel blue, vermilion and taxi yellow. The pixel world uses the same ramps: each ambience is the same materials under
  another light, night sinks into onyx and a deep blue-green, the island by day has real contrast and dark shores, and the
  Financial District is calmer.
- **Less on screen.** The top-right corner keeps search, New session, the dashboard, quotas and archives; capabilities,
  knowledge, sound, the legend and Settings are under "More". In a conversation, the header keeps Changes, Deliverables,
  Open in… and the handover; every other tool is a named row of its "More" menu. The agent card says its state, its branch
  (and how many share it) and since when; the dashboard drops its lead sentence and an unknown cost; quotas say nothing more
  than the bar when all is normal; explanations (knowledge, handover) are behind "?"; the new-session dialog asks for the agent,
  the folder and the first message, the rest under "Options". Durations over two days read in days ("7 d 18 h").
- An idle agent waits 45 to 90 seconds before going to the break room, instead of 12 to 24: reading an answer no longer sends
  it on a break.
- The archive's Recall resumes the conversation and opens it. A conversation stopped when Shelltown closed says to resume it.
- French uses "vous" everywhere, and German "Sie": the handover, hand-back and knowledge texts still used the informal form.
- **The demo plays the CLI in its terminal.** Every simulated session but the two held by another application shows a drawn
  terminal of its own CLI (an original pictogram, no brand mark), with meeting relays and sent messages drawn in it, and an
  outbox and notices around it. A stopped one shows its placard and resumes. The terminal opens on the session's own
  conversation as the CLI prints it (the request, the answers, the tool calls and their outcomes, the lines an edit changed),
  in the demo's language, instead of three placeholder lines.
- What older versions stored still reads: the database update rewrites, once, the rows that held a value of the chat era.

### Removed
- **The sidebar's Office button** (#110): the top bar's Office view does the same.
- **Settings that changed nothing**: "Image quality" (the office is drawn in whole pixels whatever it says), and the seven
  "Sources" lines, which said "not available in this version yet" of conversations, discussions and meetings that work. Only
  "Claude Code's folder not found" stays, in the Claude Code pane, when it is true.
- **Goals**: the Goals panel and its button, the goal in a conversation's header, the goal counts on the
  dashboard's project cards, starting a conversation from a goal, and the `goal.*` requests of the protocol. The goals a project
  kept are deleted from Shelltown's database the first time this version opens it; conversations, notes and deliverables stay
  as they are.
- **Scheduled tasks and Claude Code in the cloud**: no screen created either. With them go the engine's
  scheduler (it ran `claude` unattended, in `dontAsk` with the tools a task declared) and its `--no-scheduler` option, the task
  gestures on the notch, the tasks in ⌘K, "Run again" and the run history, the quit dialog's count of task runs, adding a
  claude.ai/code session by its address and its sends without a reply, their settings ("Cloud sessions"; the tasks' switch, daily
  limit, model and turns), and the `task.*` requests and events of the protocol. The conversations they left (task runs, cloud
  sessions) and the tasks' room are deleted from Shelltown's database the first time this version opens it.
- The status plate at the top left, the buttons of the top-right corner and the list of who needs you under the counters: they
  are in the sidebar and the top bar now; so are the conversation panel's fold button and its edge tab (the top bar's button).
- The chat view, the Shelltown message field and its drafts, the Terminal | Chat switch, the model picker and context gauge, the
  "Customize" popover, the separate read-only terminal window, and the ⌥⌘T and ⌥⌘L shortcuts.
- The screen rebuilt from a transcript: a session without a process here has a placard, never a copy of its log.
- The Settings › Chat pane (density) and the "Run sessions in" choice.
- The Codex approval `untrusted` (the `codex` CLI does not accept it): a stored value reads as `on-request`.

### Fixed
- **A new Codex conversation never pastes its first message too early** (#147): it counts as starting until Codex's footer is
  whole (5 s at most), so a queued message no longer lands in the placeholder prompt Codex draws before its folder-access dialog.
- **A relaunch loses no conversation** (#142): a conversation Shelltown was driving when the app quit stays in the list,
  stopped, until you archive it; it is no longer filed in the Archive a few seconds after the relaunch, whatever "List in the Claude
  app" says. A list Shelltown cannot open for a passing reason (busy, disk, rights) is kept as it is and the start fails instead of
  beginning an empty one; a damaged one is set aside untouched, and a notice says so with the way to the Archive.
- **Shift+Enter is a new line in a terminal** (#140): in a conversation's terminal, Shift+Enter now inserts a new line in the
  prompt of `claude` and of `codex` instead of sending it; Enter alone still sends.
- **Nobody stands outside a room for no reason**: a resting agent with no free spot in the break room waits inside it (it used to
  wait by the elevator), a session that arrives waiting for you or in an unknown state walks to its desk before it freezes there
  (it used to stop in the lobby), and the spot across the walkway at the bay window is gone.
- **Confirming on the notch with an Apple accessibility feature on**: with Zoom, Hover Text or another feature that uses Apple's
  AXVisualSupportAgent, every click on the notch was refused ("AXVisualSupportAgent can rewrite clicks. Quit it"), and it cannot
  be quit. That agent is now recognised by its Apple signature, never its name, and no longer blocks a click. A refusal that
  remains names every program involved and says what to do: quit it, or, for a part of macOS, turn off the feature that uses it.
- **Confirming on the notch with a key or mouse remapper installed**: when such a tool held one input device for itself, the notch
  stopped listening to every mouse and trackpad, and every click was refused ("the mouse or trackpad did not report it"). It now
  keeps listening to the others and to the tool's own virtual device. When a press is really missing, the message says to press
  until it clicks, since a tap is not enough.
- **No phone notification for every new conversation**: with Remote Control on, each conversation Shelltown started pushed a
  "new Remote Control session" notification to the Claude app on your phone, because it asked for Remote Control the way you do
  by hand. It now starts it the way Claude Code's own "Enable Remote Control for all sessions" does: the conversation is listed
  in the Claude app, quietly, as with the Claude desktop app.
- **Shelltown starts on macOS 14 and 15**: the engine called a system function that only exists since macOS 26, so on Sonoma
  and Sequoia it crashed a few milliseconds after every start and the window stayed black, saying the engine keeps stopping. It
  now uses the form every supported macOS has, and the build checks every system function the engine, the hook and the MCP helper
  use against macOS 14.
- **The demo tour's caption stays still**: on a step that frames an agent, the caption followed the agent as it walked, so its
  Next button ran away from the pointer. The ring still follows the agent; the caption now stands clear of its room and stays
  put.
- **The tools' browser and simulator show again when docked**: the panel's resizing edge, added on 14 November, lay over the
  corners of their native view, which then never showed; the edge now straddles the panel's border.
- **The notch answers again after it restarts**: macOS quits the notch helper when "Input Monitoring" is switched on, and the
  helper Shelltown started again was no longer heard, so its cards stayed on "Sending…" (Cancel included) until Shelltown was
  quit. It is heard again and gets back what was waiting. A decision that gets no answer within 10 seconds no longer holds the
  card either: Cancel closes it, Accept can be tried again.
- **Panels keep their place**: opening or closing an item in the capabilities, the project knowledge, the memories, the projects
  dashboard, the sidebar or the tools' lists no longer scrolls the list back to its top, and the keyboard stays on the item.
- **A Codex session started here is never shown a second time as started elsewhere** (#123). Codex writes its thread's file at
  the first message: typed more than ten seconds after the launch, the observer made a copy "started in another application"
  before Shelltown's session could take its thread, and "Continue in Shelltown" was then refused. A Codex thread that is
  really busy elsewhere is now tried again by itself once it has been quiet.
- **The notch's green button takes a real click while the notch is busy** (#109): the press is matched by the time it took
  place as well as the time it was delivered, so a click delivered late is no longer refused as unseen.
- **A Codex session started in a folder reached through a link** (`/tmp` is one) is bound to its thread: its messages are
  confirmed, and it is not shown a second time as a session started elsewhere.
- **The terminals' view takes the pointer**: a click, a selection or the wheel reach its terminals; they went through to the
  office underneath, which made the mouse seem dead there (#125).
- **Full screen**: the top bar is no longer hidden under a dark band; its buttons stay at the top and clickable (#105).
- **Quitting during the demo asks nothing** (#91). The demo's sessions are simulated: Quit quits at once, and leaving the demo
  never asks about work. A real session working beside the demo still asks first.
- **The demo's conversations fit the panel** (#102). The simulated CLI draws its screen for the panel's width and again when
  the width changes, wrapping between words, instead of 92 fixed columns that the terminal cut mid-word.
- **Resuming or sending to a stopped conversation, "Open elsewhere", a session in its own worktree and the New session dialog
  no longer freeze the whole interface** while `claude agents`, the signature check of `claude`, `git worktree add` or a Codex
  command runs: the request is answered when the run is done (#92). Codex's model list no longer comes back empty the first
  time.
- **A conversation whose folder was moved or deleted says so** instead of "Unknown object"; a folder that does not answer and
  a disk that is not connected each say what to do; a creation that fails after you confirmed it on the notch says why (#94).
- **A Claude Code that fails Shelltown's signature check** (an npm install, for example) shows in Settings › Claude Code as
  found but not usable, with what to do, and creating or resuming a session gives that reason instead of "The source rejected
  the request". After Claude Code or Codex updates itself, the new version is the one launched (#95).
- **A `CLAUDE.md` or `AGENTS.md` with an icon can be edited** (#99): a private-use character (an icon of a patched font, the
  Apple logo) no longer makes the file unavailable in Project notes, and an edit keeps it byte for byte; the notch still shows
  such characters escaped.
- **Hidden conversations stay out of search while the history is being indexed**: a message is found only once its conversation
  is saved and shown.
- **The notch's folder picker gives the keyboard back** to the app that was in front; **on a screen without a notch, the strip
  that opens the summary no longer takes clicks**; **Input Monitoring withdrawn while Shelltown runs** is said, with Allow…,
  and decisions work again as soon as the access is back, without a restart (#97).
- **The dock's browser shows a page's `alert`, `confirm` and `prompt`** as sheets that name the page's origin, only while you are
  using that page, and offers to stop a page that keeps opening them; a page that asks for a password, or a download it
  refused, is said under the page with "Open in Your Browser" (#98).
- **An engine that keeps stopping is said**, with "Report a Problem…"; a notch helper refused at its signature check is said,
  with what it means and how to repair it (#98).
- **Dictation ends and hands over what was heard** when the input device changes or the Mac goes to sleep, and goes on when
  headphones switch to their microphone as it starts (#98).
- **The Go menu's shortcuts are left to the dock's browser, the Settings window and sheets** when they have the keys; its
  items always work by mouse (#98).
- **A message waiting while its conversation resumes stays in the outbox** and is counted when you quit; stopping or archiving
  the conversation meanwhile cancels the resume instead of bringing it back.
- **A signature check of Claude Code that could not finish** (a busy Mac) no longer marks Claude Code unusable until restart: it
  is checked again.
- Two engine tests that failed now and then under load wait for the condition they check (#101).
- **The tools' browser says why a page did not load** (nothing answers at this address, unknown host, untrusted certificate,
  insecure connection, page stopped) and offers Reload, instead of a blank or stale pane; a page that stopped is reloaded once
  by itself. Plain http pages now load in it (a local `http://myapp.test`), as in a browser.
- **Quit.** The confirmation comes to the front even with Shelltown in the background or on another Space, replaces a link
  confirmation that was open, and no longer holds back a logout, a shutdown or a restart. Reopening Shelltown while it is
  quitting starts it again instead of doing nothing.
- **Settings** no longer stays blank when opened right after launch, and follows a change of language (its tabs, its rows and
  its title).
- **The iOS Simulator pane** finds Xcode wherever it is (even when the command line tools are the selected ones), never raises
  macOS's "install the developer tools" dialog, and stops showing a frozen screen when the simulator shuts down.
- Help › Acknowledgements opens a read-only copy (an edit of the app's own file broke its signature); a
  failed full-screen transition no longer hides the browser and simulator panes.
- **The notch no longer drops requests it could not show.** A request that arrived while the notch was closed (no screen to show
  it on, or right after a lock or a switch of user) waited unseen until it timed out; it now opens as soon as a screen can show
  it. A native confirmation is no longer turned away when eight permission requests are already waiting.
- **A simple request fits whole under a hardware notch.** On a Mac with a camera housing, the notch's panel lost the housing's
  height, so the last line of a simple request could sit below the fold; the panel now grows by that band.
- **Too many decisions in a row only pauses Allow.** After the rate limit (the notch's own or the engine's), Allow came back only
  when the request expired; it now returns by itself once the window has room, armed again.
- **Names with icons reach the notch.** A session title, project, branch or agent type containing a private-use icon (Nerd Font
  glyphs) or a rare format character made the notch refuse every request of that session, which then fell back to the terminal;
  such characters are now shown escaped, as in commands.
- **The working directory and the tool are never cut on the notch**: they wrap onto several lines, and a very long folder opens
  the scrolling text, whole. "Open the conversation" opens the request you clicked on, not the next one in the queue. The
  notch's buttons no longer overlap with long labels (the secondary ones shrink; Allow and Deny keep their width), and VoiceOver
  reads the kind of the request and its place in the queue.
- **Pull requests and deliverables.** The pull request panel no longer stays on "Reading…" (nor an image deliverable on "Loading
  image…") when it is closed and reopened during a read; withdrawing the `gh` read of a project, from the panel or from Settings,
  shows "Allow access" at once, and acts on the row you clicked even if the list changed.
- **From one conversation to the next.** The placard's button is no longer left disabled, the raw log no longer keeps a selected
  line, "Open in…" can no longer show one conversation's options and act on another, and a failed Stop of a meeting no longer
  shows its warning on the next meeting. Titles and file names containing `## [Unreleased]

Shelltown no longer has a chat of its own: every conversation is the real `claude` or `codex` CLI in a terminal Shelltown owns, and
Shelltown is what surrounds it (the office, the notch, the strip, orchestration).
- **From one conversation to the next.** The placard's button is no longer left disabled, the raw log no longer keeps a selected
  line, "Open in…" can no longer show one conversation's options and act on another, and a failed Stop of a meeting no longer
  shows its warning on the next meeting. Titles and file names containing `$&` show as written on the agent's card and in the
  Markdown export.
- **A project folder that never answers** (a sleeping disk, a share) no longer stops the memory counters of every project. The
  quota read from a hosted Claude Code's status line is checked again at each launch for a repository that sets an `ANTHROPIC_*`
  variable. The demo's handover links no longer survive the demo's end.
- The sound entry of the legend said "city ambience and office sounds": it now says what the sounds are, short cues when an
  agent needs you or finishes.
- **Without Claude Code or Codex on this Mac, nothing half-starts.** A new session, a resume, a handover or a meeting with a
  CLI that cannot be found created a conversation that stopped at once and could never be resumed, and the first message was
  lost: nothing is created now, and a message says to install the CLI or to set its path in Settings. A CLI that stops right
  after starting leaves a notice with its exit code; its terminal shows why.
- **A question in a reply is not a dialog.** A reply that ended with "Would you like to…?" or "Do you want to…?", or those words
  in your own message, read as a dialog of the CLI: the conversation showed as waiting for an answer, what Shelltown sends stayed
  queued (a meeting stalled), and a message containing them was pasted but never submitted. Only a real dialog (its key hint or
  its numbered choices) counts now, and never the text of the input box.
- **Resuming works where it failed.** A conversation stopped before its first message starts again when you write to it; one
  whose history Claude Code removed says so instead of failing in a loop; Resume on a conversation already running in Shelltown
  (a double click) no longer claims it is open in Claude Desktop or a terminal; a blank message no longer relaunches a stopped
  conversation; after a restart, Open elsewhere resumes a conversation in its own folder (a worktree included).
- **A message with the same words as an earlier unconfirmed one is sent**, instead of being silently dropped as "not sent twice".
- **A conversation that fails to start in a new worktree leaves nothing behind**: the worktree and its branch are removed.
- **The New session dialog keeps what you typed.** Choosing another folder (or a project appearing) rebuilt the dialog: the
  first message, the title, the model and the mode were lost and the agent went back to Claude Code. While the notch confirms a
  mode, Create waits (a second click could start a second session), a refusal on the notch says so, and the dialog closes once
  the session exists.
- **Ctrl+N, Ctrl+K, Ctrl+B, Ctrl+D, Ctrl+T and Ctrl+J edit text in a text field** as everywhere on a Mac, instead of opening New
  session, the search or the terminals over what you were typing; the Cmd shortcuts are unchanged. A shortcut used while the
  search is open closes the search first instead of opening its dialog under it.
- **Escape goes to what has the keys.** With a conversation open, in the tools' terminal (vim, less) and in the browser's address
  field it no longer closes the tools; in the title being renamed it cancels the rename only (and a rename left open no longer renames the next
  conversation shown); in Changes and Deliverables it goes up one level (the selection, the file, the list, then the panel);
  the terminals' wall closes on Escape wherever the focus is. The welcome card closes on Escape too. A dialog that closes gives
  the focus back to what opened it.
- **After the engine restarts, the conversation and the tools' terminal come back.** The panel kept a dead terminal that took
  no key; it now opens it again, or shows Resume when the CLI ended; the tools' terminal drops the tabs that ended with the engine.
- **The quota and "More" sheets of the sidebar open beside it**, not half under it.
- **The sidebar keeps your click and your place**: a row clicked or focused while agents changed state lost the click or the
  keyboard focus.
- **Smaller fixes.** The archives no longer list a conversation twice after a quick double click, and say when they could not
  be read; a quick message that fails is never shown under another agent; "Customize the agent" keeps the keyboard focus on the
  choice just made; a failed change of a project note shows; unsaved edits of CLAUDE.md or AGENTS.md survive the panel's redraws;
  project notes opened from a discussion say it has no project instead of showing another project's; "Try the demo" and "Leave
  the demo" say when they fail; a double click on "Start a terminal" opens one terminal; the meeting tab says meetings run with
  Claude Code only; the worktree option says why it is not offered with Codex.
- **The welcome card says what the app does today**: Claude Code and Codex, and the conversation in the panel on the right.
  The tour's last step keeps its buttons on one row.
- **The conversation panel keeps the width you give it**: dragging its edge or moving it with the arrow keys no longer snaps back
  to the width it had before.
- **`/clear` no longer reads as the end of a Claude Code session**: the session stays as it was, instead of showing as stopped
  until its next message. The engine now reads Claude Code's hooks through one decoder, the one its tests cover.
- **An archived conversation's room goes with it** as soon as its character has walked out, instead of staying empty for a
  minute.
- **The counters and the dashboard follow the agents at once** (they lagged up to half a second and a second). A session that
  just finished its turn is still "done" for 8 seconds before it counts as resting, as before.
- **A click on an assistant or its label opens its agent's conversation**, which says for a few seconds which assistant was
  clicked (an assistant has no terminal of its own).
- **The terminal draws its whole screen again when it opens.** With Claude Code's full-screen renderer (`tui: fullscreen`), a
  conversation reopened (the panel, another conversation, the window coming back) could lose the parts of the screen that never
  change, such as the input box's frame and its footer: the CLI only redraws what changes, and the engine's request to redraw
  everything (one row less, then the size back) came too fast for it to notice. The size now comes back once the CLI has drawn,
  and a view that opens after a long session is put back in the modes the kept output no longer sets (alternate screen,
  bracketed paste, mouse reporting), so a paste of several lines stays one paste.
- **The wheel and clicks reach a full-screen CLI.** With `tui: fullscreen`, Claude Code takes the mouse: the wheel now scrolls its
  transcript, and a click picks an option of its dialogs (a click there was refused). The native host counts a click and a turn
  of the wheel as an input of the person, like a key, and says which it saw: the wheel only lets scroll reports through and a
  click only mouse reports, never a key. A pointer that only moves still counts for nothing. Option + drag selects text to copy.
- **A refused click on the notch says why.** When the notch turns down a click on its accept button (it did not come from the
  mouse or the trackpad, a program can rewrite clicks, or the pointing device did not report it), its status line says so for a
  few seconds, naming the program when there is one; the button stays usable. A refused click used to look like a click that did
  nothing, for instance on "Choose the folder" when adding a project. The notch's buttons also widen to fit their label (a long
  one ran past the button's edges).
- **A notch request reads at a glance.** A gesture's message sits whole under its title instead of being cut on one line, and
  the "Native gesture" line is gone (the badge names the kind). Notes and warnings are set in the reading face and break between
  words, a wrapped bullet aligned on its text; values (commands, paths) keep the fixed-width face, exact to the character, and stay
  indented under their name when they wrap. Adding a project now says plainly what happens: the macOS folder picker opens, only
  the chosen folder is sent, and Shelltown shows what the repository would run before any session.
- **A trial that cleaned up after itself leaves the office.** A conversation in a temporary folder whose transcript has been
  deleted (a test run, a script) is no longer shown: nothing can resume it, and its folder is not one of your projects. It used
  to keep a room and characters at their desks for good. A conversation of one of your projects whose old transcript Claude Code
  removed stays in Shelltown, as before.
- **The office is centred on screen.** The fitted floor you land on, the whole office in full screen, the two rests out of the fit
  and every zoom step back onto them put the office in the middle of the space it is seen in, between the HUD's bands, with a small
  margin to the sides, and the rests out of the fit keep it there when rooms come or go. A wide, short office in a tall window used
  to sit at the top with a broad dark band under it. Closer in, the view stays where the zoom put it; nothing pins the top of the
  office to the top of the window.
- **A finished `codex exec` run leaves the floor.** Codex lists only its interactive threads (its app's sidebar, `codex resume`),
  so a `codex exec` run never shows there and can never be archived there; Shelltown kept every such run resting in the break
  room for good, with a room for its folder even once that folder was deleted. A run whose turn ended (completed, failed or
  interrupted) now goes to the archives like any ended session, its room empties and goes, and `codex exec resume` brings it back
  while it works; a run that stays quiet through a long command stays on the floor, and only one silent for six hours is taken
  for gone. A run you bring back from the archives yourself stays on the floor, across restarts too. Threads of Codex's app and
  of `codex` stay as Codex lists them.
- **Double-clicking the title bar follows the system setting, Fill included.** With "Fill" chosen in System Settings › Desktop &
  Dock, the window filled the screen edge to edge; it now fills it as the system does, with the margins of tiled windows when
  they are on.
- **The conversation's "…" menu works with the mouse.** Its rows did nothing when clicked: pressing one gave the focus to the panel
  around it (a pressed button takes none in WebKit), the menu read that as the focus leaving and closed before the click.
- **Memories: the list stays where you read it.** Opening or closing a memory drew the whole list again, which closed the index section
  opened above it: the list moved up under the reader. Only that memory is drawn again now, and an open index stays open.
- **Assistants that were over looked busy after a restart.** Subagents that ended while Shelltown was closed, or before it last
  started, sat at their desks "working" for good; Shelltown now reads Claude Code's own mark of a finished subagent, and the history
  of one that ended no longer brings it back.
- **No more ghost assistants.** Each restart of Shelltown added a second copy of every subagent whose end Claude Code does not mark
  (one that was stopped), still "working": a finished conversation ended up with a dozen assistants at their desks, one walking in
  and out of the elevator. A subagent now has one row, keeps its end across restarts, and is at work only on evidence: it ends when
  its run stops (stopped, interrupted), when it hands its report back or gives a workflow its result, when Claude Code's hook says
  so, and when its agent's process is gone. One found on disk with no recent trace says "state unknown" until it writes again.
- **Agents facing their desks.** When a room packed its agents onto its first desks, an agent moved from one side of a desk pair to
  the other kept its old facing: seen from behind at a desk that faces the camera, typing into the void, or facing the camera with
  its back to its screen. It now sits facing its new desk.
- **Claude Desktop's scratch conversations are discussions.** A conversation started in Claude Desktop without a folder got a room
  of its own, named after the folder the app made for it ("scratch-2026-11-11-5cfc63"); it now sits in the discussions, like a
  discussion started in Shelltown, and it resumes in its folder even after Shelltown started again (its own transcript says
  where; "Resume" used to answer that the session could not be resumed).
- **Agents on their break stay on it when Shelltown starts.** Every start sent each idle agent back to its desk for a minute or
  so: Shelltown now takes the time an agent came to rest from Claude Code itself, not from the moment it first looked.
- **A subagent's report is not your message.** The report a subagent hands back was recorded as if the person had typed it.
- **The counters leave archived sessions out**, like the floor and the projects' cards.
- **No more white room name over the agents.** Pointing at a room laid a white name and counter under its plate, over the heads
  of the agents sitting there, doubling the painted plate. It is gone: the plate itself is the button now.
- **Codex no longer updates itself when Shelltown starts it.** Codex opened on its "Update available" dialog, whose first choice
  runs `brew upgrade` in the terminal and then quits before the conversation exists: the first message stayed undelivered and
  there was nothing to resume. Every `codex` Shelltown starts now skips that check: update Codex the way you installed it. A
  dialog that says "Press enter to continue" in lower case is also recognised as one, so nothing is ever pasted into it.
- **A discussion stays in the Discussions room.** Once a Claude Code discussion's turn ended, Shelltown read its folder like a
  project's and moved it, with every other discussion, into a room made of Shelltown's own data folder. That folder is never a
  project now, and a discussion no longer starts if its folder was replaced with a link to another one.
- **A list's label no longer shrinks to "…".** A list as wide as its own text lost its label, cut down to "…", and the page
  reported the same resize error again and again. A label is now cut only in a list that is really narrower than it.
- A dialog is never wider than itself: a long folder name no longer pushes the New session dialog into a horizontal scroll; a
  select's labels are cut in the middle with "…" (the tooltip says the whole chosen one), in every language.
- The New session dialog keeps its height when you change tabs: the tabs, the close button and the main button stay where they
  are; Options may make it taller, and a short window scrolls the fields, never the dialog's frame.
- **The window can be dragged by its top again.** The office's canvas, focusable for keyboard navigation, was reported to
  the host as a control of the top bar, so the whole drag strip let clicks through.
- Send again on a message that was pasted but never confirmed did nothing visible: it now asks before sending it again.
- A new Codex session no longer shows twice on the floor, and its first message is no longer reported as not delivered.
- Resume right after stopping a Codex session no longer says it is still open elsewhere; Continue in Shelltown on a Codex thread
  that another Codex is writing (the Codex app, another terminal) says so.
- A message ending with a backslash is submitted: the CLI read it as a line continuation, and the message stayed unconfirmed.
- The handover note and the hand-back message no longer begin with `#`, which means something to the CLI.
- The notch's "Open the conversation" and "Terminal" buttons open the conversation; they did nothing.
- The terminal no longer shows a black strip under its last row.
- In some window sizes the office was drawn one step too small, leaving a wide dark band: the floor was laid out for a window
  rounded up to the next 16 pixels.
- **A room no longer stays open for a project nobody works on.** A conversation whose terminal closed with the app, or whose
  CLI left on its own while at rest, stayed "at rest" on the floor for ever and kept its project's room open: it now stops and
  goes to the archives like any ended conversation (a message resumes it), and an empty room is not shown at startup.
- **The Folder list of a new session holds your projects only, most recently used first.** It listed every folder a
  conversation ever ran in: temporary folders, benches and trials, Claude Desktop's scratch workspaces, the app's own
  discussion folders, folders that no longer exist. Like Claude Desktop, it now leaves those out (and the folders whose
  conversations are all hidden); "Choose another folder…" still opens any of them. The project panels list the same folders.
- A repository's Codex configuration is now reviewed: the review lists the MCP servers its `.codex/config.toml` starts and the
  name of every other setting it makes, and the approval covers everything in `.codex/` (configuration, hooks, rules, agents),
  with the same limits as the `.claude/` folders. A repository whose only configuration is Codex's no longer reads as having
  none. Until it is approved, a Codex conversation starts with the folder marked untrusted for that run only, so Codex keeps
  the folder's `.codex/` out even if you trusted it in Codex: Codex then offers, in its terminal, to open the folder restricted.
  Nothing is written to your Codex configuration.

` show as written on the agent's card and in the
  Markdown export.

### Security
- **The MCP server's reach is enforced in the engine**: only the signed helper is served, only after you connected it on the
  notch (or in the setup conversation you started), on an allow-list of comfort settings, rate-limited; who acted is read from
  the code signature, and no path, project name or conversation ever reaches it.
- **A browsed page cannot take your keys or pass for Shelltown**: its dialogs are shown only while you use that page, name its
  origin, are bounded and cleaned, and stop for good after a few; a password challenge of another server is cancelled silently.
- **The `claude` Shelltown runs is the file it verified**: the signature verdict is tied to a stronger identity of the file,
  taken before and after the check and checked again right before each run; a check that could not run is never a refusal.
- **Codex is no longer started by Shelltown at launch**, only when you use it.
- A question the CLI asks in its terminal (a Codex approval, a trust question, Claude Code's own permission dialog) is answered
  only by what you do in the window, as in any terminal app: typing (on a keyboard, with the Accessibility Keyboard or Voice
  Control), dictation, an input method, or Paste from a menu. The app tells the engine, on its own channel, that you did
  something, and the engine writes an answer only within a second of it. A script in the page can no longer answer it on its
  own. Everything you type, dictate or paste in the terminal works as before.
- A new conversation, a resume and a worktree read the repository's configuration at that moment and compare it with the
  approval, instead of trusting the last background read: a hook or a setting written just before is not loaded under the old
  approval. A folder that does not answer within 1.5 seconds starts the conversation with your own settings only.
- An image attached to a Claude Code message is written again unless the file already in its place is a plain file holding
  exactly that image: a link or another picture put under its name by an agent is replaced, never followed.
- Going back now drops a seal for good: choosing a cautious default mode again, replacing a repository's approval with a newer
  one or withdrawing the `gh` read of a project raises a counter kept beside the engine's signing key in the keychain, and a
  sealed row saved earlier and written back to Shelltown's database reads as no seal. Should the keychain refuse the new
  counter, no permissive default, repository approval or `gh` read holds until Shelltown restarts.
- The page has no capture API any more, in any frame: no `navigator.mediaDevices` (microphone, camera, screen) and no speech
  recognition. The host now holds the microphone entitlement for the CLIs' own dictation, and WebKit asks macOS before the host's
  refusal: without this, a page script could raise the microphone prompt in Shelltown's name. Once the person allows the
  microphone, any process a hosted session runs can open it without a new prompt, as in a terminal app.
- A permissive default for new conversations (Claude Code Accept edits, Auto, Bypass permissions; Codex without approval or
  outside its sandbox) can no longer be set by the page or by a row written to Shelltown's database: `settings.set` opens a
  native gesture, and the engine seals the confirmed value with its signing key, like a repository approval.
- Only image files may be dropped on a Claude Code terminal (1 to 10 local, regular files: no link, folder or package); every
  other drag is still refused, and a drop never opens or navigates. The engine checks the bytes of each image.
- The isolated frame (raw log, Changes, deliverables, pull requests) loads only the code of the panel it shows; its Markdown
  links are always plain text, and it draws no SVG.
- The notch helper's client channel only reads: it lost the right to send messages.
- What Shelltown passes to a hosted Claude Code (its hook and status line) is a private settings file of its data folder; your
  own settings are never edited, and your own status line is run as Claude Code would run it.
- A repository's approval now covers what is inside its `.claude/commands`, `.claude/agents`, `.claude/skills` and
  `.claude/hooks` folders, not only the names of their entries: a hook script or a skill that changes after the approval asks
  for it again. A repository approved before this version asks once more. These folders must be readable in whole for an
  approval to hold: more than 2,048 entries, 8 levels or 16 MB, or a link that leaves the repository or loops back up, and the
  review says so instead.
- The review of a repository now shows, and its approval covers, every git setting that names a program: the sections of
  filters (run when Shelltown checks out a worktree), diff and merge drivers, credential helpers, signing, pagers and aliases,
  and keys such as `core.gitProxy` or `remote.*.uploadpack`, in `.git/config` and in every `config.worktree`. A git
  configuration that cannot be read in whole (a link, more than 1 MB, or one that includes another file) cannot stay approved,
  and the review says so.
- A repository's Codex configuration is now reviewed: the review lists the MCP servers its `.codex/config.toml` starts and the
  name of every other setting it makes, and the approval covers everything in `.codex/` (configuration, hooks, rules, agents),
  with the same limits as the `.claude/` folders. A repository whose only configuration is Codex's no longer reads as having
  none. Until it is approved, a Codex conversation starts with the folder marked untrusted for that run only, so Codex keeps
  the folder's `.codex/` out even if you trusted it in Codex: Codex then offers, in its terminal, to open the folder restricted.
  Nothing is written to your Codex configuration.

## 0.0.1 - 2026-11-11

First tagged version: a macOS app that shows coding agents at work in a pixel-art office.

### Added
- **The office.** One floor with a room per project, a break room, a meeting room and open spaces for discussions and
  scheduled tasks. One character per session, whose state follows the real one; counters, mini-map, zoom, city levels
  above the office, search, a live toolbar of tools in use, and a customizable look for each agent.
- **Sessions.** Observe Claude Code sessions (terminal, Claude Desktop) and Codex threads; start, drive, stop, archive and
  continue sessions from Shelltown, in the agent's own terminal or in a chat. Handover of a conversation between Claude and
  Codex, goals per project, and project knowledge shared with new sessions.
- **The conversation.** Live chat with Markdown, code, diffs, tool calls and images; adjustable density; raw log;
  terminal view; changes review with comments on lines; pull requests read with `gh`; deliverables with versions and an
  inert preview; capabilities (skills, commands, connectors, plugins) with a native diff before any write.
- **Notch and permissions.** Permission requests and questions answered from the Mac's notch by a native helper, on a
  real hardware input, with Claude Code protection installed only with consent.
- **Meetings and scheduled tasks.** Meeting room between two to four sessions, discussions with no project, and signed
  scheduled tasks created by a native gesture.
- **Settings and languages.** Native settings, setup of the `claude` and `codex` tools, eight languages (en, fr, it, es, de,
  ja, zh, ko), keyboard navigation, reduced motion, and the version shown in Settings and in the About panel.
- **Demo mode.** Simulated sessions, projects and conversations, never mixed with real ones.

### Security
- Every agent is treated as a possible local attacker: decisions only come from the notch helper over an inherited channel,
  conversation content is rendered in an isolated page, and no absolute path is ever sent to a client.

[Unreleased]: https://github.com/brazillierjo/shelltown/compare/v1.2.0...HEAD
[1.2.0]: https://github.com/brazillierjo/shelltown/releases/tag/v1.2.0
