// Single source of the Shelltown protocol v1.
// `node shared/protocol/build.mjs` derives from it the JSON schema, the TypeScript types,
// the examples and the generated blocks of PROTOCOL.md. `node shared/protocol/check.mjs` checks everything.
// The texts are in English: they end up as they are in the documentation.

export const VERSION = { major: 1, minor: 0 };

// --- Builders ---------------------------------------------------------------------------------
const str = (o = {}) => ({ k: 'string', ...o });
const int = (o = {}) => ({ k: 'integer', minimum: 0, ...o });
const sint = (o = {}) => ({ k: 'integer', ...o });
const num = (o = {}) => ({ k: 'number', ...o });
const bool = { k: 'boolean' };
const any = { k: 'any' };
const ref = (name) => ({ k: 'ref', name });
const arr = (items, o = {}) => ({ k: 'array', items, ...o });
const map = (values) => ({ k: 'map', values });
const nul = (t) => ({ ...t, nullable: true });
const en = (...values) => ({ k: 'enum', values });
const lit = (value) => ({ k: 'const', value });
const or = (...of) => ({ k: 'union', of });
const obj = (fields) => ({ k: 'object', fields });

const idType = (prefix, doc) => ({
  doc,
  type: str({ pattern: `^${prefix}_[A-Za-z0-9_-]{1,64}$` }),
});

const LIMIT_TITLE = { maxLength: 200 };

// --- Named types -------------------------------------------------------------------------------
export const types = {
  SoundCue: { doc: 'Original Brass Night cue from shared/sounds.json.', type: en('request', 'success', 'failure', 'interface', 'open', 'close') },
  // Scalars
  SessionId: idType('ses', "Shelltown session. Opaque, stable, independent of the provider's identifier."),
  RoomId: idType('rom', 'Room.'),
  ProjectId: idType('prj', 'Project. Hashed with a salt specific to the database: it does not reveal the path.'),
  MessageId: idType('msg', 'Message.'),
  PermissionId: idType('prm', 'Permission request. Created by the engine, random over 128 bits, single use: it also serves as the challenge on the decision channel.'),
  QuestionId: idType('qst', "Open question from an agent."),
  ToolId: idType('tol', 'Toolbar entry.'),
  MeetingId: idType('mtg', 'Meeting: agents gathered around a topic, orchestrated by Shelltown.'),
  MediaId: idType('med', 'Media served by the engine.'),
  GestureId: idType('ges', 'Native gesture.'),
  PrincipalId: idType('prn', 'Authenticated person or entity. Only one principal exists in v1, never assumed by the protocol.'),
  ConnectionId: idType('con', 'Current connection.'),
  StreamId: idType('str', 'Event stream. Tied to the database: it changes only if the database is recreated.'),
  SubscriptionId: idType('sub', 'Subscription to the terminal screen.'),
  ShellId: idType('shl', 'A shell of the tools\' dock (`shell.open`), started on the person\'s gesture. Lives as long as the connection that opened it.'),
  PathRefId: idType('pth', 'Opaque reference to a path known to the engine.'),
  DeliverableId: idType('dlv', 'A deliverable of a session. Derived by the engine from the session and the relative path; the client only gives it back (`deliverable.open`), it never builds one.'),
  CapabilityId: idType('cap', 'Stable identifier of a capability: a digest of its provider, kind, scope and name, never a readable path.'),
  KnowledgeItemId: idType('knw', 'An instruction or reference document the person added to a project in Shelltown. Random, chosen by the engine.'),
  KnowledgeFileId: idType('kfl', 'An instruction file (CLAUDE.md, AGENTS.md…) listed for a project. A digest of where it comes from, never a readable path; the client gives it back to `knowledge.file`, it never builds one.'),
  MemoryId: idType('mem', "Stable identifier of a memory, derived from its origin (never from a readable path)."),
  RequestId: { doc: 'Chosen by the client, unique on the connection.', type: str({ minLength: 1, maxLength: 64 }) },
  Timestamp: { doc: 'Milliseconds since January 1, 1970, UTC, integer.', type: int() },
  DurationMs: { doc: 'Duration in milliseconds, integer.', type: int() },
  Seq: { doc: 'Event number. Grows without ever going backwards for a given `StreamId`. Fits in 2^53.', type: int({ maximum: 9007199254740991 }) },
  Hex64: { doc: 'SHA-256 in lowercase hexadecimal.', type: str({ pattern: '^[0-9a-f]{64}$' }) },

  // Texts
  Label: {
    doc: 'Text shown to a person. `code` is stable and is used by tests and translation; `text` is in the language negotiated at `hello`. The engine renders `text` at send time from `code` and `params`, it never stores translated text.',
    type: obj({
      code: [str({ pattern: '^[a-z0-9_.-]+$' }), 'Stable key, for example `cap.reply.peer_message`.'],
      text: [str(), 'Readable text.'],
      'params?': [map(or(str(), num())), 'Values used by the text.'],
    }),
  },

  // Actors
  Principal: {
    doc: 'Who is behind a connection. `displayName` stays null in v1.',
    type: obj({
      id: [ref('PrincipalId'), 'Stable identifier.'],
      kind: [en('local', 'remote', 'service'), '`local` in v1: the person who opened the macOS session.'],
      displayName: [nul(str()), 'Name to display, if known. Never an account address.'],
    }),
  },
  Actor: {
    doc: 'Who caused a change. No field of the protocol assumes "the user" in the singular.',
    type: obj({
      kind: [en('principal', 'engine', 'adapter', 'native_surface'), 'Origin of the action.'],
      principalId: [nul(ref('PrincipalId')), 'Set if a person acts.'],
      connectionId: [nul(ref('ConnectionId')), 'Lets a client recognise its own echo.'],
    }),
  },

  // Paths and media
  PathRef: {
    doc: 'Path as seen by a client: never absolute. `display` is relative to `scope`. For `external`, only the last two segments are given, prefixed with `…/`.',
    type: obj({
      display: [str(), 'Text to display, for example `src/main.rs`.'],
      scope: [en('project', 'session', 'home', 'temp', 'external'), 'Root of `display`.'],
      ref: [nul(ref('PathRefId')), 'To pass to `fs.reveal`. Null if the path leaves the allowed scope.'],
    }),
  },
  MediaRef: {
    doc: 'Media known to the engine. The client reads it through `media.get`, or through `welcome.media.urlTemplate` if a future transport offers one. See the Media section.',
    type: obj({
      id: [ref('MediaId'), 'Unguessable identifier.'],
      mime: [str(), 'Type imposed by the engine after checking the content, never taken from the file name.'],
      size: [int(), 'Size in bytes.'],
      sha256: [nul(ref('Hex64')), 'Digest, if computed.'],
      name: [nul(str()), 'Neutralised name, without folder.'],
      'width?': [int(), 'Width in pixels, for an image.'],
      'height?': [int(), 'Height in pixels, for an image.'],
      origin: [en('attachment', 'transcript_inline', 'tool_result', 'generated', 'simulation'), 'Where it comes from. Never a path read from a transcript.'],
      expiresAt: [nul(ref('Timestamp')), 'After this time, `media_expired`. Null: as long as the session exists.'],
    }),
  },

  // Session
  SessionSource: {
    doc: 'Where the session comes from.',
    type: en('claude-local', 'claude-spawned', 'discussion', 'codex', 'demo'),
  },
  Agent: {
    doc: 'An AI whose own CLI Shelltown runs in its terminal: `claude` is Claude Code, `codex` is Codex. A new AI is added to this list, then to how the engine launches it (`session.create`).',
    type: en('claude', 'codex'),
  },
  SessionState: {
    doc: "Actual state. See the state table for what triggers each one. `unknown` means we do not know: nothing is invented.",
    type: en('working', 'tool', 'waiting_permission', 'waiting_answer', 'idle', 'break', 'done', 'error', 'stopped', 'unknown'),
  },
  StateSource: {
    doc: 'Signal that set the state last.',
    type: en('hook', 'process', 'transcript', 'agent_list', 'adapter', 'simulation', 'none'),
  },
  Capability: {
    doc: 'What a session allows. If `allowed` is false, `modes` is empty and `reason` is filled. If `allowed` is true, `reason` may state a limit, for example "Read-only: session started in a terminal". The interface always adapts to it.',
    type: obj({
      allowed: [bool, 'Possible now, for the principal of this connection.'],
      modes: [arr(str()), 'Ways in which it is possible. Values per capability: see the capability matrix.'],
      reason: [nul(ref('Label')), 'Readable reason.'],
    }),
  },
  Capabilities: {
    doc: "Per-session capabilities, declared by the adapter. They apply to the principal of the connection.",
    type: obj({
      canRead: [ref('Capability'), 'Read the conversation. Modes: `live`, `transcript`, `state` (a Codex thread observed in `~/.codex`: its state only), `history`, `simulated`.'],
      canReply: [ref('Capability'), 'Send a message. Modes: `direct` (the CLI runs here), `resume` (a hosted session without a process: sending resumes it in a terminal, from the archives too), `takeover` (an observed session with no process: sending continues it in Shelltown and sends the message as the person), `simulated`. A session started elsewhere that still has a process has no reply mode (decision 0030: the cross-session mailbox is gone; the way is "Continue in Shelltown" once the other process has ended).'],
      canApprove: [ref('Capability'), 'A decision can be made **on the native surface**. Gives the client no right. Modes: `native_surface`, `simulated`.'],
      canStop: [ref('Capability'), 'Stop. Modes: `interrupt`, `terminate`, `simulated`.'],
      canResume: [ref('Capability'), 'Resume a session without a process. Modes: `in_place`, `takeover` (a session started in Claude Desktop or a terminal becomes a session Shelltown drives), `copy`, `simulated`. Denied with `cap.resume.elsewhere` while another application still has a process.'],
    }),
  },
  TerminalLevel: {
    doc: 'What the terminal screen can show. `live_screen`: the live screen of the interactive CLI that Shelltown hosts in a pseudo-terminal of its own engine (decision 0030), only on a hosted session that is running; writable through `terminal.input`. `none`: no screen; a session without a process here shows a placard, never a copy of its log.',
    type: en('none', 'live_screen'),
  },
  TerminalInfo: {
    doc: 'Terminal of a session.',
    type: obj({
      available: [bool, 'The live screen can be opened now (`level` is `live_screen`).'],
      level: [ref('TerminalLevel'), 'Best level available now.'],
      reason: [nul(ref('Label')), 'Why there is no screen, for example a session another application holds.'],
      commandActive: [bool, 'A command is running: icon on the character.'],
      'hosted?': [bool, 'The session runs as the provider\'s interactive CLI in a pseudo-terminal of the engine (decision 0030): the live screen is available (`live_screen`) and `terminal.input` is accepted. It stays true after the process has gone, so that the page offers to resume it in a terminal.'],
      'screen?': [nul(en('idle', 'typing', 'busy', 'dialog', 'unknown')), 'What the hosted CLI\'s screen shows, read by the engine: `idle` (empty input box), `typing` (text in the box), `busy` (a turn is running), `dialog` (a question or a permission request is open in the CLI itself: the person answers it in the terminal), `unknown`. Absent, or null in a patch, when the session is not hosted or has no process.'],
    }),
  },
  OpenTarget: {
    doc: 'Where to open a session: `terminal` (the terminal chosen in Settings, Terminal by default), `desktop` (the Claude Desktop app), `editor` (the editor chosen in Settings).',
    type: en('terminal', 'desktop', 'editor'),
  },
  OpenWay: {
    doc: 'How: `resume` resumes the same session; `copy` opens a copy under a new identifier (`--fork-session`); `folder` opens the session folder in the editor.',
    type: en('resume', 'copy', 'folder'),
  },
  OpenOption: {
    doc: 'A way to open the session elsewhere, actually possible now. The client shows only these.',
    type: obj({
      target: [ref('OpenTarget'), 'Where.'],
      way: [ref('OpenWay'), 'How.'],
      stopFirst: [bool, 'True: the session runs under Shelltown; the client stops it first (`session.stop`, `terminate`), waits for it to end, then calls `session.openIn`. False: nothing to stop.'],
    }),
  },
  JournalKind: {
    doc: 'Nature of a line in the raw journal: hook event, state change, message, tool call, fact from the life of the session.',
    type: en('hook', 'state', 'message', 'tool', 'notice'),
  },
  JournalEntry: {
    doc: 'Line of the raw journal of a session, kept in memory only. Same `id` = same line updated (a tool call goes from `running` to `done` with its duration). Text neutralised and secrets masked as in the chat; each field is cut to 2,000 characters.',
    type: obj({
      id: [int({ minimum: 1 }), 'Number within the session, increasing. An updated line keeps its own.'],
      at: [ref('Timestamp'), 'Time of the fact.'],
      kind: [ref('JournalKind'), 'Nature.'],
      title: [str({ maxLength: 200 }), 'One line: name of the event, of the tool, role of the message.'],
      status: [nul(str({ maxLength: 40 })), 'State of the line (`running`, `done`, `failed`, `streaming`, `complete`…).'],
      input: [nul(str({ maxLength: 2000 })), 'Input of a tool, or text of a message.'],
      output: [nul(str({ maxLength: 2000 })), 'Result of a tool.'],
      durationMs: [nul(ref('DurationMs')), 'Duration of a tool call.'],
    }),
  },
  ReviewHunk: {
    doc: 'Piece of the combined change of a file: the result of one tool call (one edit, one write, one patch hunk), in the order the session made them.',
    type: obj({
      edit: [int({ minimum: 1 }), 'Rank of the tool call within this file: the same value for the hunks of one call.'],
      positioned: [bool, 'The line numbers are positions in the file. False for an edit known only by its removed and added text: the numbers then count from 1 inside the piece and must not be read as file lines.'],
      oldStart: [int(), 'First line, before.'],
      oldLines: [int(), 'Number of lines, before.'],
      newStart: [int(), 'First line, after.'],
      newLines: [int(), 'Number of lines, after.'],
      lines: [arr(str()), 'Prefixed lines: a space, `+` or `-`. Neutralised, secrets masked.'],
    }),
  },
  ChangedFile: {
    doc: 'A file modified by a session, with its combined change. Built from the tool calls that succeeded (edit, write, patch), never from the disk.',
    type: obj({
      path: [ref('PathRef'), 'File, relative to the project when it is inside it.'],
      change: [en('modify', 'create', 'delete', 'rename'), 'Nature, from the first and last tool call of the file.'],
      added: [int(), 'Lines added, all calls included.'],
      removed: [int(), 'Lines removed, all calls included.'],
      edits: [int({ minimum: 1 }), 'Number of tool calls that touched this file.'],
      lastAt: [ref('Timestamp'), 'Time of the last call.'],
      language: [nul(str({ maxLength: 40 })), 'Language for highlighting.'],
      hunks: [arr(ref('ReviewHunk')), 'Pieces, in the order of the calls. Empty when `truncated` removed them.'],
      truncated: [bool, 'Lines were left out (a call was already cut, or the budget of the answer was reached): `added` and `removed` still count what was seen.'],
    }),
  },
  CheckRun: {
    doc: 'A command of the session that looks like a check (tests, lint, types, build, format), with the outcome the tool result gave. A check that did not run is not in the list: the absence of a check says nothing more.',
    type: obj({
      messageId: [ref('MessageId'), 'Message holding the tool call.'],
      command: [str({ maxLength: 400 }), 'The command as the session ran it. Neutralised, secrets masked.'],
      kind: [en('test', 'lint', 'types', 'build', 'format'), 'What it looks like, from the program and its arguments only.'],
      outcome: [en('passed', 'failed', 'interrupted', 'denied', 'no_result'), '`passed`: the tool result is not an error. `failed`: error or non-zero exit code. `denied`: the command was not run. `no_result`: the call has no result (still running, or the session ended before).'],
      exitCode: [nul(sint()), 'Exit code, when the tool result gave one.'],
      at: [nul(ref('Timestamp')), 'Start.'],
      durationMs: [nul(ref('DurationMs')), 'Duration.'],
      summary: [nul(str({ maxLength: 300 })), 'One line of the result.'],
      tail: [nul(str({ maxLength: 2400 })), 'End of the output, for a command that failed or has a long output. Text only.'],
    }),
  },
  HandoverLink: {
    doc: 'A link between two conversations of one handover (decision 0028): the person handed work from one agent to the other, in the same project. Stored by the engine, shown on both conversations. The title is the other conversation\'s title when the link was made (neutralised).',
    type: obj({
      direction: [en('to', 'from'), '`to`: this conversation was handed over to the other one. `from`: this conversation continues the other one.'],
      sessionId: [ref('SessionId'), 'The other conversation.'],
      agent: [en('claude', 'codex'), 'The agent of the other conversation.'],
      title: [nul(str(LIMIT_TITLE)), 'Its title when the link was made.'],
      at: [ref('Timestamp'), 'When the person handed over.'],
    }),
  },
  HandoverSection: {
    doc: 'One part of the handover note the person can leave out (decision 0028). The objective and the few lines about the conversation are always there.',
    type: obj({
      id: [en('files', 'checks', 'request', 'reply', 'open', 'notes'), 'Which part: the files changed, the checks and their outcome, the last request of the person, the last reply of the agent, what was left open (a question or permission waited for, unfinished to-dos), the project notes kept in Shelltown (decision 0027).'],
      available: [bool, 'Shelltown holds something for this part. A part with nothing cannot be chosen.'],
      selected: [bool, 'Written in the note.'],
    }),
  },
  HandbackItem: {
    doc: 'One point of feedback from a reviewing conversation (decision 0028): an item of the reviewer\'s last reply, or a comment the person left on lines in the Changes view. Hostile text (a model wrote it): neutralised, secrets masked, bounded, shown as inert text.',
    type: obj({
      id: [str({ minLength: 1, maxLength: 24 }), 'Stable for the same text: a state kept for it survives a new reading.'],
      text: [str({ maxLength: 700 }), 'The point, on one line.'],
      origin: [en('reply', 'comment'), '`reply`: from the reviewer\'s last reply. `comment`: written by the person on lines of a change.'],
      file: [nul(str({ maxLength: 300 })), 'The file of a comment.'],
      lines: [nul(arr(int(), { minItems: 2, maxItems: 2 })), 'First and last line of a comment.'],
      state: [en('open', 'sent', 'resolved'), '`open`: not handed back yet. `sent`: handed back (Shelltown cannot tell whether it was addressed). `resolved`: the person marked it settled.'],
    }),
  },
  CodexModel: {
    doc: 'A model Codex offers, as `codex debug models` lists it on this machine (decision 0028).',
    type: obj({
      id: [str({ minLength: 1, maxLength: 120 }), 'What `-m` takes.'],
      name: [str({ maxLength: 120 }), 'Display name, neutralised.'],
      efforts: [arr(str({ maxLength: 40 }), { maxItems: 12 }), 'The reasoning efforts this model supports.'],
      defaultEffort: [nul(str({ maxLength: 40 })), 'The effort Codex uses when none is chosen.'],
    }),
  },
  PullRequestLink: {
    doc: 'A pull request address found in a command result of the session (`gh pr create`, `git push`, `gh pr view`…), strictly validated: host `github.com` only. The address itself never reaches a client: the engine rebuilds it from these parts when asked to open it.',
    type: obj({
      kind: [en('pull', 'new'), '`pull`: an existing pull request (`number` is set). `new`: the "Create a pull request" address printed by `git push` for a branch (`branch` is set); dropped when a `pull` of the same repository was seen.'],
      owner: [str({ maxLength: 39 }), 'Owner, `[A-Za-z0-9-]`.'],
      repo: [str({ maxLength: 100 }), 'Repository, `[A-Za-z0-9._-]`.'],
      number: [nul(int({ minimum: 1 })), 'Number of the pull request, null for `new`.'],
      branch: [nul(str({ maxLength: 200 })), 'Branch of a `new` address, null for `pull`.'],
      lastAt: [ref('Timestamp'), 'When the session last printed this address.'],
    }),
  },
  PullRequestCheck: {
    doc: 'One check of a pull request, as GitHub reports it (`statusCheckRollup`). The name is hostile text: shown as text.',
    type: obj({
      name: [str({ maxLength: 200 }), 'Name of the check run or status context. Neutralised.'],
      status: [en('passed', 'failed', 'pending', 'skipped'), '`passed`: success. `failed`: failure, error, timed out, startup failure, action required. `pending`: queued, in progress, expected. `skipped`: neutral, skipped, cancelled, stale.'],
    }),
  },
  PullRequestComment: {
    doc: 'A review (with its state) or a comment of a pull request. Hostile text written by anyone who can comment on GitHub: neutralised, secrets masked, cut, shown as inert text; never HTML, never an active link.',
    type: obj({
      id: [str({ maxLength: 40 }), 'Position-based identifier, stable for one answer only (`c3`, `r1`).'],
      kind: [en('review', 'comment'), '`review`: a review with its state. `comment`: a comment of the conversation.'],
      reviewState: [nul(en('approved', 'changes_requested', 'commented', 'dismissed', 'pending')), 'State of a review, null for a comment.'],
      author: [str({ maxLength: 80 }), 'Login of the author, neutralised; empty when GitHub gave none.'],
      at: [nul(ref('Timestamp')), 'Time of the comment or submission.'],
      body: [str({ maxLength: 4000 }), 'Text, neutralised, secrets masked, cut at 4,000 characters. May be empty (an approval without text).'],
      truncated: [bool, 'The text was cut.'],
    }),
  },
  PullRequestInfo: {
    doc: 'State of a pull request read with `gh pr view` (issue #38). Everything in it comes from GitHub and is hostile text, bounded: 100 checks, 50 comments.',
    type: obj({
      state: [en('open', 'merged', 'closed'), 'State.'],
      isDraft: [bool, 'Draft pull request.'],
      title: [str({ maxLength: 300 }), 'Title. Neutralised.'],
      reviewDecision: [nul(en('approved', 'changes_requested', 'review_required')), 'Decision of the reviews; null when GitHub gives none.'],
      mergeable: [nul(en('mergeable', 'conflicting', 'unknown')), 'Whether GitHub can merge it; null when not given.'],
      checks: [arr(ref('PullRequestCheck'), { maxItems: 100 }), 'Checks, in GitHub order.'],
      checksOmitted: [int(), 'Checks beyond the 100 kept.'],
      comments: [arr(ref('PullRequestComment'), { maxItems: 50 }), 'Reviews and comments, oldest first, the most recent 50.'],
      commentsOmitted: [int(), 'Older comments and reviews not kept.'],
    }),
  },
  DeliverableVersion: {
    doc: 'One write of a deliverable, from a tool call of the session that succeeded. The first is the oldest.',
    type: obj({
      n: [int({ minimum: 1 }), 'Rank among the versions kept, 1 = the oldest kept.'],
      messageId: [ref('MessageId'), 'Message holding the tool call.'],
      at: [ref('Timestamp'), 'Time of the call.'],
      how: [en('create', 'rewrite', 'edit'), '`create`: the tool said the file was created (or Codex `add`), or the first publication of an artifact. `rewrite`: a `Write` over a file the session had already produced, or a new version of an artifact (same link). `edit`: an `Edit` of the produced file: the transcript has the change, not the whole text.'],
      content: [en('full', 'cut', 'unknown', 'budget'), '`full`: `text` is the whole content. `cut`: the transcript itself holds a cut text. `unknown`: the transcript does not have the content (an edit, a binary format, an artifact). `budget`: left out of this answer for its size.'],
      text: [nul(str()), 'Content, when `content` is `full` or `cut`. Neutralised, secrets masked, hostile: shown as text or inert Markdown, never executed. Always null in `project.deliverables`.'],
    }),
  },
  DeliverableArtifact: {
    doc: 'A Claude artifact the session published (issue #70): a page on claude.ai, private by default, that runs its own scripts. Hostile text from the transcript: shown as plain text in the isolated frame, never as a live link nor inside Shelltown; opened in the browser only through `deliverable.open`, which finds the link again in the transcript.',
    type: obj({
      url: [str({ maxLength: 128, pattern: '^https://claude\\.ai/(code/)?artifact/[A-Za-z0-9_-]{8,64}$' }), 'The link, strictly checked: `https://claude.ai/artifact/<id>` or `https://claude.ai/code/artifact/<id>`, `<id>` 8 to 64 characters of `[A-Za-z0-9_-]`. Anything else in the transcript is not an artifact.'],
      title: [nul(str(LIMIT_TITLE)), 'The `title` of the latest publication, neutralised; null when the tool call gave none (the page shows a generic name).'],
    }),
  },
  Deliverable: {
    doc: 'A file a session produced (created or rewritten with `Write`, or added by Codex) whose format is one a person reads or opens, as opposed to a source edit (those stay in `session.changes`), or a Claude artifact it published. Built from the transcript, never from the disk.',
    type: obj({
      id: [ref('DeliverableId'), 'Stable: same session and same path (or same artifact link), same id.'],
      path: [nul(ref('PathRef')), 'Relative to the project when inside it. Null for an artifact.'],
      kind: [en('document', 'web', 'image', 'artifact'), 'Class of the format: documents (md, txt, pdf, docx, xlsx, pptx, csv, json), web pages (html), images (png, jpg, gif, webp, svg), and artifacts (a page published on claude.ai with the `Artifact` tool: `artifact` is set).'],
      format: [str({ maxLength: 8 }), 'Lowercase extension; empty for an artifact.'],
      preview: [en('markdown', 'text', 'table', 'source', 'none'), 'How the page may show it: `markdown` (inert rendering), `text`, `table` (CSV), `source` (code as text: JSON, HTML, SVG, never executed), `none` (binary: open or show in Finder; an artifact: open it in the browser).'],
      artifact: [nul(ref('DeliverableArtifact')), 'The published page, for an artifact; null for a file.'],
      versions: [arr(ref('DeliverableVersion'), { maxItems: 20 }), 'Oldest first; the last one is the latest. For an artifact, one per publication of the same link.'],
      versionsOmitted: [int(), 'Versions older than the 20 kept.'],
      lastAt: [ref('Timestamp'), 'Time of the latest version.'],
      openable: [bool, 'The file can be opened or shown in Finder from Shelltown: the path is inside the project folder, which exists on this Mac. Says nothing about the file still being there. An artifact can be opened in the browser (its link passed the strict check); not in a demo, whose links are fictional.'],
    }),
  },
  ProjectDeliverable: {
    doc: 'A deliverable in the list of a project, with the session that produced it.',
    type: obj({
      sessionId: [ref('SessionId'), 'Session.'],
      sessionTitle: [nul(str({ maxLength: 200 })), 'Title of the session.'],
      deliverable: [ref('Deliverable'), 'Without texts (`content` stays, `text` is null): ask `session.deliverables` for the preview.'],
    }),
  },
  ToolIcon: {
    doc: 'Generic icon, never a logo. An unknown value is displayed as `generic`.',
    type: en('terminal', 'file-read', 'file-edit', 'file-write', 'file-search', 'web-search', 'web-fetch', 'agent', 'task-list', 'plan', 'question', 'notebook', 'schedule', 'worktree', 'message', 'skill', 'mcp', 'generic'),
  },
  ToolActivity: {
    doc: 'Tool in progress on a session.',
    type: obj({
      toolId: [ref('ToolId'), 'Toolbar entry.'],
      name: [str(), 'Name from the source, for example `Bash` or `mcp__server__tool`.'],
      label: [str(), 'Readable label.'],
      icon: [ref('ToolIcon'), 'Generic icon.'],
      mcpServer: [nul(str()), 'MCP server, if it is one.'],
      startedAt: [ref('Timestamp'), 'Start.'],
      summary: [nul(str({ maxLength: 160 })), 'Neutralised summary, secrets masked, content hostile by default.'],
      toolUseId: [nul(str()), 'Call identifier provided by the source.'],
      subagentId: [nul(str()), 'Subagent that uses it, otherwise null.'],
    }),
  },
  ContextUsage: {
    doc: 'Context used. `exact` is true only with `get_context_usage`. Otherwise, an estimate from the `usage` of the last message.',
    type: obj({
      usedTokens: [int(), 'Tokens used.'],
      maxTokens: [nul(int()), 'Size of the window, if known.'],
      percent: [nul(num({ minimum: 0, maximum: 100 })), 'Percentage, if computable.'],
      exact: [bool, 'Value given by the provider for this instant.'],
      source: [en('statusline', 'usage', 'simulation'), 'Where the value comes from.'],
      asOf: [ref('Timestamp'), 'Time of the value.'],
    }),
  },
  CostInfo: {
    doc: 'Cost if available. Always an estimate on the client side: `total_cost_usd` is a session total, not verified under a subscription. Codex: `null`, no dollar invented.',
    type: obj({
      usd: [num({ minimum: 0 }), 'Total for the session, in dollars.'],
      estimated: [bool, 'True in v1.'],
      source: [en('cost_state', 'statusline', 'simulation'), 'Where the value comes from.'],
      asOf: [ref('Timestamp'), 'Time of the value.'],
    }),
  },
  ModelInfo: {
    doc: 'Model used.',
    type: obj({
      id: [str(), 'Identifier from the source, for example `claude-haiku-4-5-20251001`.'],
      label: [nul(str()), 'Readable label.'],
    }),
  },
  PermissionMode: {
    doc: 'Observed mode. The source `default` becomes `manual`. `dontAsk` can be observed, never requested.',
    type: en('manual', 'acceptEdits', 'plan', 'auto', 'dontAsk', 'bypassPermissions', 'unknown'),
  },
  RequestablePermissionMode: {
    doc: 'Modes a client can request. Wider than `manual` or `plan` (`acceptEdits`, `auto`, `bypassPermissions`): a native gesture, unless the default of Settings, chosen with its own gesture, covers it (`session.create`). `dontAsk` is never requested.',
    type: en('manual', 'acceptEdits', 'plan', 'auto', 'bypassPermissions'),
  },
  CodexMode: {
    doc: 'Codex\'s preset, as codex-cli 0.167 names it in its permissions picker: Read Only (`read-only`: approval `on-request`, sandbox `read-only`), Default (`workspace`: `on-request`, `workspace-write`), Full Access (`full-access`: `never`, `danger-full-access`). `custom`: any other pair.',
    type: en('read-only', 'workspace', 'full-access', 'custom'),
  },
  ModeHeld: {
    doc: 'Why a conversation Shelltown launched runs in its CLI\'s cautious mode (Claude Code `manual` or `plan`; Codex with approval asked and a sandbox) although the default of Settings for that CLI is a permissive one (issue #152). `repo`: its repository\'s configuration is not approved yet, or changed since its approval (the client offers `project.requestTrust`); `elsewhere`: it resumed outside the approved root of a project\'s repository (a worktree, a subfolder, a folder of no project); `discussion`: a conversation without a folder; `handover`: work handed over from another conversation (decision 0028); `meeting`: a meeting\'s participant. Decided by the engine at each launch, from its own reading of the repository and its own records, never from the transcript.',
    type: en('repo', 'elsewhere', 'discussion', 'handover', 'meeting'),
  },
  Subagent: {
    doc: 'Subagent. Comes from `SubagentStart`, `SubagentStop` and `system/task_started`, never from `claude agents`. It often starts in the background: `PostToolUse:Agent` does not mark its end.',
    type: obj({
      id: [str(), 'Identifier from the source (`agent_id`), opaque.'],
      type: [nul(str()), 'Type, for example `general-purpose`.'],
      description: [nul(str({ maxLength: 200 })), 'Neutralised description.'],
      state: [en('running', 'done', 'failed', 'stopped', 'unknown'), 'State. `running` only on evidence (what its transcript or the hook says now); `unknown`: found on disk, or kept across a restart of the engine, with nothing saying whether it still works, until it writes again. It is over when its process (its agent\'s) is gone.'],
      background: [bool, 'Started in the background.'],
      startedAt: [ref('Timestamp'), 'Start.'],
      endedAt: [nul(ref('Timestamp')), 'End.'],
      currentTool: [nul(str()), 'Label of the tool in progress, if known.'],
      appearanceSeed: [int({ maximum: 4294967295 }), 'Seed of the little assistant.'],
    }),
  },
  SessionWaiting: {
    doc: 'What the session is waiting for. Takes priority over everything else on the world side.',
    type: obj({
      kind: [en('permission', 'question'), 'Permission or question.'],
      permissionId: [nul(ref('PermissionId')), 'If permission.'],
      questionId: [nul(ref('QuestionId')), 'If question.'],
      since: [ref('Timestamp'), 'Start of the wait.'],
      queued: [int(), 'Other requests waiting on this session (parallel subagents).'],
    }),
  },
  ProviderRef: {
    doc: 'Link with the source. Contains no path, no pid, no socket.',
    type: obj({
      kind: [en('claude', 'codex', 'simulation'), 'Provider.'],
      sessionId: [nul(str()), 'Identifier at the provider. It changes after `/clear`, `Session.id` does not.'],
      version: [nul(str()), 'Version of the source, if known.'],
      entry: [en('interactive', 'background', 'print', 'sdk', 'unknown'), 'How the session runs. `claude agents` shows `interactive` even for `-p`: the information comes from `entrypoint`.'],
      app: [nul(en('claude_desktop', 'terminal', 'vscode', 'other')), 'Application the conversation was started in, from the transcript `entrypoint` (`claude-desktop`, `cli`, `claude-vscode`, anything else). Null while unknown. It stays when Shelltown takes the session over (decision 0025): it says where the conversation began, not who drives it now (`Session.source` does).'],
    }),
  },
  SessionStats: {
    doc: 'Known counters.',
    type: obj({
      messages: [int(), 'Messages in Shelltown.'],
      turns: [nul(int()), 'Turns, if known.'],
      filesTouched: [nul(int()), 'Files touched, if known. List in `session.details`.'],
      linesAdded: [nul(int()), 'Lines added, if known.'],
      linesRemoved: [nul(int()), 'Lines removed, if known.'],
    }),
  },
  AgentStyle: {
    doc: 'Haircut of a character. Closed list: the engine rejects any other value.',
    type: en('short', 'bun', 'curly', 'long', 'bob', 'cap', 'bald'),
  },
  AgentLook: {
    doc: "Appearance chosen for an agent, in the pixel style of the mock-up. The numeric indices pick from the theme palette (`skin` 0 to 4, `hair` 0 to 5, `shirt` 0 to 6, `pants` 0 to 2, `tie` 0 to 6): never a free colour, so nothing to validate on the drawing side.",
    type: obj({
      skin: [int({ maximum: 4 }), 'Skin tone.'],
      hair: [int({ maximum: 5 }), 'Hair colour.'],
      style: [ref('AgentStyle'), 'Haircut.'],
      shirt: [int({ maximum: 6 }), 'Top.'],
      pants: [int({ maximum: 2 }), 'Bottom.'],
      accessory: [en('none', 'glasses', 'phones'), 'Glasses or headset.'],
      tie: [int({ maximum: 6 }), 'Tie (0: none); for the `cap` haircut, colour of the cap.'],
    }),
  },
  DeskItem: {
    doc: 'Object that can be placed on a desk, drawn by code. Closed list.',
    type: en('plant', 'photo', 'mug', 'lamp', 'books', 'cactus'),
  },
  Persona: {
    doc: 'What a person chose for an agent: role, appearance, desk objects. Stored in the engine with the session (the web view keeps nothing). Everything is optional: null means "the original one" (appearance and desk objects drawn from `appearanceSeed`, no badge).',
    type: obj({
      role: [nul(str({ minLength: 1, maxLength: 24 })), 'Role shown as a badge on the card and in the conversation ("Architect"…). Neutralised by the engine.'],
      look: [nul(ref('AgentLook')), 'Appearance. Null: the one drawn from the seed.'],
      desk: [nul(arr(ref('DeskItem'), { maxItems: 3 })), 'Objects on the desk, no duplicates, three at most. Null: the ones drawn from the seed (one to three, by the client, as for `look`). `[]`: a bare desk the person chose, never replaced by the draw.'],
    }),
  },
  Session: {
    doc: 'A session, hence a character. Any field can be null when the source does not provide it: the interface shows the absence, it invents nothing.',
    type: obj({
      id: [ref('SessionId'), 'Stable, even after `/clear`.'],
      source: [ref('SessionSource'), 'Origin.'],
      provider: [ref('ProviderRef'), 'Link with the source.'],
      projectId: [nul(ref('ProjectId')), 'Project. Null for a session without a project.'],
      roomId: [ref('RoomId'), 'Room.'],
      seat: [int(), 'Seat in the room, stable: all clients see the same desk.'],
      title: [nul(str(LIMIT_TITLE)), 'Neutralised title.'],
      appearanceSeed: [int({ maximum: 4294967295 }), 'Appearance seed, stable: same session, same character.'],
      persona: [nul(ref('Persona')), 'Role, appearance and desk chosen (`session.customize`). Null: nothing was chosen.'],
      state: [ref('SessionState'), 'Actual state.'],
      stateSince: [ref('Timestamp'), 'Since when.'],
      stateSource: [ref('StateSource'), 'Signal that set this state.'],
      stateReason: [nul(ref('Label')), 'Detail, mandatory for `unknown` and `error`.'],
      processAlive: [nul(bool), 'Process alive. `false` does not mean finished: an idle session loses its process after about an hour. Null if not applicable.'],
      lastSignalAt: [nul(ref('Timestamp')), 'Last signal received from the source.'],
      currentTool: [nul(ref('ToolActivity')), 'Tool in progress.'],
      activity: [nul(str({ maxLength: 160 })), 'Task in progress for the character card, neutralised and masked.'],
      waiting: [nul(ref('SessionWaiting')), 'Wait in progress.'],
      capabilities: [ref('Capabilities'), 'What is possible.'],
      branch: [nul(str({ maxLength: 200 })), 'Branch, read from the `.git` files, never by running `git`.'],
      worktree: [nul(str({ maxLength: 200 })), 'Name of the worktree, without a path.'],
      workdir: [nul(str({ maxLength: 400 })), 'Current folder relative to the project root. Never absolute.'],
      startedAt: [ref('Timestamp'), 'Start, first value seen: the source `startedAt` may change.'],
      endedAt: [nul(ref('Timestamp')), 'Known end.'],
      durationMs: [nul(ref('DurationMs')), 'Cumulative working time, if known. Elapsed time is computed with `startedAt`.'],
      context: [nul(ref('ContextUsage')), 'Context used.'],
      cost: [nul(ref('CostInfo')), 'Estimated cost.'],
      model: [nul(ref('ModelInfo')), 'Model.'],
      permissionMode: [nul(ref('PermissionMode')), 'Observed permission mode.'],
      codexMode: [nul(ref('CodexMode')), 'For Codex: the preset of the thread, from its launch when Shelltown starts it, otherwise from its rollout. Null for Claude Code, or while unknown.'],
      modeHeld: [nul(ref('ModeHeld')), 'Why the CLI was last launched in its cautious mode rather than the default of Settings (`ModeHeld`, issue #152). Null when that default applied, is cautious itself, or is not Shelltown\'s to apply (an observed session).'],
      remoteControl: [nul(bool), 'Claude Code in Shelltown\'s own terminal: `true` while its CLI runs with Remote Control (started by the setting `remoteControlAtStartup` Shelltown gives it, never `--remote-control`, which notifies the person\'s phone at every conversation: the conversation can be followed and continued from claude.ai/code and the Claude app), `false` while it runs without it (the person\'s own Claude Code setting, "Enable Remote Control for all sessions", may still connect it). Null when it does not apply: Codex, an observed session, no process, the demo. Changed with `session.remoteControl`.'],
      subagents: [arr(ref('Subagent')), 'Live or recent subagents.'],
      terminal: [ref('TerminalInfo'), 'Terminal screen.'],
      outbox: [nul(obj({
        queued: [int(), 'Waiting for an empty prompt or a resume.'],
        unconfirmed: [int(), 'Pasted, evidence awaited.'],
        failed: [int(), 'Not delivered, kept with their text.'],
      })), 'What `session.outbox` holds, counted (office, hover card, dashboard). Null when all three are zero (null rather than absent, so that a `session.updated` patch can clear it).'],
      stats: [ref('SessionStats'), 'Counters.'],
      warnings: [arr(ref('Label')), 'Alerts to show, for example two writers detected.'],
      experimental: [bool, 'Experimental source. False for Codex since decision 0017; the demo uses it to simulate Codex.'],
      archived: [bool, 'In the archive.'],
      archivedAt: [nul(ref('Timestamp')), 'Time of archiving.'],
      resumedFrom: [nul(ref('SessionId')), 'Original session if `--resume` created a copy.'],
    }),
  },
  SessionPatch: {
    doc: 'JSON Merge Patch (RFC 7396) style merge on `Session`. Only the changed fields. An array replaces the old one. `id` and `appearanceSeed` never change. `source` changes in one case: Shelltown takes over a session started in Claude Desktop or a terminal (`claude-local` becomes `claude-spawned`, decision 0025).',
    type: { k: 'partial', of: 'Session', omit: ['id', 'appearanceSeed'] },
  },
  SessionDetails: {
    doc: 'Heavy or rare data, read on demand.',
    type: obj({
      filesTouched: [arr(ref('PathRef')), 'Files touched.'],
      todos: [arr(obj({
        text: [str({ maxLength: 300 }), 'Neutralised label.'],
        state: [en('pending', 'in_progress', 'done'), 'State.'],
      })), 'Task list of the agent.'],
      notices: [arr(ref('SessionNotice'), { maxItems: 8 }), 'The most recent notices of the conversation, oldest first: 8 at most, none older than 24 h. New ones arrive through `session.notice`.'],
    }),
  },

  // World
  ThemeId: {
    doc: 'Room theme. Values from `web/src/art/decor/themes.ts`: `bois`, `studio`, `bistrot`, `asie`, `trattoria`, `loft`, `deco`, `nuit`, `pause`. Open list: an unknown theme is displayed with `bois`.',
    type: str({ pattern: '^[a-z0-9_-]{1,32}$' }),
  },
  Room: {
    doc: 'Room. The client computes its position from `row`, `order` and the size of its neighbours: a room that grows pushes the others without ever reordering them.',
    type: obj({
      id: [ref('RoomId'), 'Identifier.'],
      projectId: [nul(ref('ProjectId')), 'Project, null for a common space.'],
      kind: [en('project', 'hotdesks', 'break', 'meeting'), 'Role of the room. `hotdesks`: the Hot desks, ONE room for every session with no project (home folder, discussions, scratch chats). `meeting`: the meeting room, four seats around a table.'],
      name: [str({ maxLength: 60 }), 'Name, editable.'],
      nameIsCustom: [bool, 'Chosen by a person.'],
      theme: [ref('ThemeId'), 'Theme, assigned in a stable way, editable.'],
      themeIsCustom: [bool, 'Chosen by a person.'],
      row: [int(), 'Row. 0 against the bay window. Persisted.'],
      order: [int(), 'Order within the row. Persisted.'],
      seats: [int({ minimum: 4 }), 'Number of seats, in modules of 4.'],
      activeSessions: [int(), 'Non-archived sessions.'],
      createdAt: [ref('Timestamp'), 'Creation.'],
    }),
  },
  RepoConfig: {
    doc: 'State of the repository configuration. As long as `state` is not `approved`, sessions started by Shelltown run with `--setting-sources user`.',
    type: obj({
      state: [en('not_applicable', 'unreviewed', 'approved', 'changed'), 'Review done or not.'],
      hooks: [int(), 'Hooks declared by the repository.'],
      mcpServers: [int(), 'MCP servers declared.'],
      envKeys: [int(), 'Keys of `env` declared. The values do not pass through here.'],
      permissionRules: [int(), 'Permission rules declared.'],
      reviewedAt: [nul(ref('Timestamp')), 'Last review.'],
    }),
  },
  Project: {
    doc: 'Project: repository root deduced from the `.git` files, so several worktrees go into the same room. No absolute path: `hint` is enough to tell two projects with the same name apart.',
    type: obj({
      id: [ref('ProjectId'), 'Identifier.'],
      name: [str({ maxLength: 120 }), 'Name, last segment of the root.'],
      hint: [nul(str({ maxLength: 120 })), 'Last two segments, prefixed with `…/`.'],
      kind: [en('git', 'folder', 'virtual'), '`virtual`: no folder (discussions).'],
      roomId: [nul(ref('RoomId')), 'Its room.'],
      worktrees: [int(), 'Known worktrees.'],
      repoConfig: [ref('RepoConfig'), 'Repository review.'],
      'ghRead?': [bool, 'The person allowed Shelltown to read the pull requests of this project with their `gh` account (native gesture, issue #38). Absent or false: not allowed. Information only: the engine checks its own sealed record before every read.'],
      'listed?': [bool, 'One of the person\'s projects, offered where a folder is chosen (New session, meeting, project panels): a project with a conversation in the office, otherwise a folder that still exists, outside temporary locations and the data folders of this app, Claude and Codex (unless the person chose it in this run), whose conversations are not all hidden. Absent or false: known (its rooms, sessions and archives keep it) but not offered. Computed by the engine, never stored.'],
      'archived?': [bool, 'The person archived the project (`project.archive`): its room and sidebar section are gone, its conversations went to the archives, and it is no longer offered (`listed`). Absent or false: not archived. A conversation started in its folder brings it back by itself.'],
      'archivedAt?': [ref('Timestamp'), 'When it was archived. The conversations archived with it carry the same `archivedAt`, which is how `project.archive` with `archived: false` finds them again.'],
      lastActiveAt: [nul(ref('Timestamp')), 'Last use: the latest activity of its conversations that are not hidden, or when the person chose the folder.'],
      createdAt: [ref('Timestamp'), 'First seen.'],
    }),
  },
  MemoryEntry: {
    doc: 'A memory that Claude Code or Codex wrote over the sessions of a project. Untrusted text: it can contain anything, including injected text. The client displays it as plain text, without HTML or active links. `text` is truncated to 16,000 characters by the engine.',
    type: obj({
      id: [ref('MemoryId'), 'Identifier.'],
      provider: [en('claude', 'codex'), 'Provider that wrote the memory.'],
      title: [str({ maxLength: 200 }), 'Title (`name` of the header for Claude, `rollout_slug` for Codex).'],
      summary: [str({ maxLength: 400 }), 'One-line summary (`description` for Claude, start of `rollout_summary` for Codex).'],
      type: [nul(en('user', 'feedback', 'project', 'reference', 'other')), 'Memory type from Claude; `other` for an unknown type. Null for Codex, which has none.'],
      text: [str({ maxLength: 16000 }), 'Text, truncated.'],
      truncated: [bool, 'The text was cut.'],
      modifiedAt: [ref('Timestamp'), 'Last modification.'],
      origin: [obj({
        kind: [en('claude_file', 'codex_thread'), 'A Claude Code memory file, or a Codex thread.'],
        label: [str({ maxLength: 120 }), 'Where it comes from in the project: `.` for the root, the name of the worktree or the working subfolder, or the title of the Codex thread.'],
        path: [nul(ref('PathRef')), 'The memory file (never absolute). Null for a Codex thread.'],
        threadId: [nul(str({ maxLength: 64 })), 'Identifier of the Codex thread, null for Claude.'],
      }), 'Origin: a project can gather several memory folders (one per worktree).'],
    }),
  },
  MemoryIndex: {
    doc: 'The `MEMORY.md` index of Claude Code: one line per memory. A project with several memory folders gives one per folder.',
    type: obj({
      label: [str({ maxLength: 120 }), 'Folder it comes from, like `MemoryEntry.origin.label`.'],
      text: [str({ maxLength: 16000 }), 'Text, truncated.'],
      truncated: [bool, 'The text was cut.'],
      modifiedAt: [ref('Timestamp'), 'Last modification.'],
    }),
  },
  MemoryProvider: {
    doc: 'The memories of a provider for a project. `status` says why there may be none: provider absent, format not recognised, source unreadable. The engine never guesses.',
    type: obj({
      provider: [en('claude', 'codex'), 'Provider.'],
      status: [en('ok', 'not_installed', 'unsupported_format', 'unreadable'), '`ok`: read (the list may be empty). `not_installed`: the provider has nothing on this machine. `unsupported_format`: a file or a schema the engine does not know (new version). `unreadable`: permissions or locked file.'],
      indexes: [arr(ref('MemoryIndex')), '`MEMORY.md` indexes (Claude), empty if absent or for Codex.'],
      entries: [arr(ref('MemoryEntry')), 'From the most recent to the oldest, 200 at most.'],
      truncated: [bool, 'There are more than `entries`.'],
      skipped: [int(), 'Files or lines ignored because their format is unknown.'],
    }),
  },
  MemorySummary: {
    doc: 'What the room of a project shows on its furniture: the number of memories and the most recent one.',
    type: obj({
      projectId: [ref('ProjectId'), 'Project.'],
      count: [int(), 'Memories from all providers.'],
      latestAt: [nul(ref('Timestamp')), 'Last write or modification, null without memories.'],
    }),
  },
  CapabilityItem: {
    doc: 'A skill, command, MCP server or plugin that an agent can use, with where it comes from and whether the session really loaded it. Untrusted text: names and descriptions come from files, possibly of a repository that is not approved. The client shows them as plain text. Secrets never pass: an MCP server gives the NAMES of its environment variables and headers, never their values, and its address is cut to scheme and host.',
    type: obj({
      id: [ref('CapabilityId'), 'Identifier.'],
      provider: [en('claude', 'codex'), 'Provider the capability is for.'],
      kind: [en('skill', 'command', 'mcp_server', 'plugin'), 'Nature.'],
      name: [str({ maxLength: 120 }), 'Name as the agent sees it (`ads`, `/review`, `github`, `superpowers`).'],
      description: [nul(str({ maxLength: 400 })), 'One-line description from the file, null if it has none.'],
      scope: [en('user', 'project', 'local', 'plugin', 'session'), '`user`: the person\'s own configuration. `project`: files of the repository. `local`: the person\'s private settings for this project. `plugin`: brought by an installed plugin. `session`: reported by the running session but found in no file read (built into the agent, or a connector of the account).'],
      from: [str({ maxLength: 160 }), 'Where it is declared, display only and never absolute: relative to the home folder or to the repository (`.claude/skills/ads`, `.mcp.json`), or starting with the plugin name. Empty for `session`.'],
      state: [en('loaded', 'available', 'not_loaded', 'disabled', 'needs_approval'), '`loaded`: the live session reported it. `available`: configured and offered to new sessions (nothing known about a live session). `not_loaded`: the session reported what it loaded and this is not in it. `disabled`: switched off by the configuration. `needs_approval`: comes from a repository that is not approved (sessions started by Shelltown ignore it), or is a project MCP server that Claude Code itself has not been allowed to use yet, or a folder Codex does not trust.'],
      status: [nul(str({ maxLength: 40 })), 'For an MCP server the session loaded: the state it gave (`connected`, `failed`, `needs-auth`, `pending`…). Neutralised, shown as is when unknown.'],
      transport: [nul(en('stdio', 'http', 'sse', 'unknown')), 'MCP server: how it is reached. Null for other kinds.'],
      target: [nul(str({ maxLength: 200 })), 'MCP server: name of the program (no arguments) or scheme and host of the address (no path, query or credentials). Null for other kinds.'],
      envNames: [arr(str({ maxLength: 80 })), 'MCP server: names of the environment variables it is given, 40 at most. The values are never read into the answer.'],
      headerNames: [arr(str({ maxLength: 80 })), 'MCP server: names of the HTTP headers (or the variable holding a token), 40 at most. The values are never read into the answer.'],
    }),
  },
  KnowledgeFile: {
    doc: 'An instruction file that agents read on their own (CLAUDE.md, AGENTS.md, rules, a file imported with `@`), listed with where it comes from and who reads it. Untrusted text: it comes from a repository that may not be approved. The client shows names as plain text; the content is only available through `knowledge.file`, and is never run.',
    type: obj({
      id: [ref('KnowledgeFileId'), 'Identifier, for `knowledge.file`.'],
      name: [str({ maxLength: 120 }), 'File name (`CLAUDE.md`, `AGENTS.md`, `testing.md`).'],
      kind: [en('instructions', 'local', 'rules'), '`instructions`: CLAUDE.md or AGENTS.md (and `.claude/CLAUDE.md`, `AGENTS.override.md`). `local`: CLAUDE.local.md, the person\'s private notes for this project. `rules`: a file of a `rules` folder.'],
      agents: [arr(en('claude', 'codex')), 'Who reads it: Claude Code for CLAUDE.md, rules and what they import with `@`; Codex for AGENTS.md. A file both read (AGENTS.md imported by CLAUDE.md) lists both.'],
      scope: [en('user', 'project', 'nested', 'import'), '`user`: the person\'s own file. `project`: at the root of the project. `nested`: in a folder of the project. `import`: reached through an `@` import of another file.'],
      from: [str({ maxLength: 160 }), 'Where it is, display only and never absolute: relative to the home folder (`user`) or to the project (everything else).'],
      importedBy: [nul(str({ maxLength: 160 })), 'The file that imports it (its `from`), null if none does.'],
      state: [en('read', 'on_demand', 'needs_approval', 'missing', 'unreadable', 'too_large', 'outside', 'link_refused'), '`read`: read when a session starts. `on_demand`: a file of a sub-folder, read when the agent works there. `needs_approval`: Claude Code would read it, but sessions Shelltown starts ignore the repository\'s files until it is approved. `missing`: an `@` import that points at nothing. `unreadable`: permissions or not a regular file. `too_large`: over the read limit. `outside`: an import that leaves the project (and the home folder), not read. `link_refused`: a link, or a file with several names, in a repository.'],
      bytes: [nul(int()), 'Size on disk, null when it could not be read.'],
      modifiedAt: [nul(ref('Timestamp')), 'Last modification, null when unknown.'],
      previewable: [bool, 'True when `knowledge.file` can show it.'],
    }),
  },
  KnowledgeDelivery: {
    doc: 'Whether a new session of an agent receives an item. `sent`: yes. `off`: switched off. `not_chosen`: the person chose the other agent only. `too_large`: it did not fit in the budget of what a new session receives, so it is left out (and said so).',
    type: en('sent', 'off', 'not_chosen', 'too_large'),
  },
  KnowledgeItem: {
    doc: 'An instruction or reference document that the person added to a project in Shelltown. Kept in Shelltown\'s own data folder, not in the repository. Text typed or pasted by the person; neutralised, and secrets masked when saved.',
    type: obj({
      id: [ref('KnowledgeItemId'), 'Identifier.'],
      kind: [en('instructions', 'reference'), '`instructions`: what the agents must do in this project, sent first. `reference`: a document to use as background.'],
      title: [str({ maxLength: 120 }), 'Title, one line.'],
      text: [str({ maxLength: 40000 }), 'The text, as it is sent.'],
      bytes: [int(), 'Size of `text` in bytes.'],
      enabled: [bool, 'False: kept but not sent to anyone.'],
      agents: [en('both', 'claude', 'codex'), 'Who receives it.'],
      redactions: [int(), 'Secrets masked in `text` when it was saved.'],
      createdAt: [ref('Timestamp'), 'Creation.'],
      updatedAt: [ref('Timestamp'), 'Last change.'],
      delivery: [obj({
        claude: [ref('KnowledgeDelivery'), 'For a new Claude Code session.'],
        codex: [ref('KnowledgeDelivery'), 'For a new Codex session, through the profile while it is on (`knowledge.get` › `codexProfile`).'],
      }), 'What each agent gets.'],
    }),
  },
  ManagedTarget: {
    doc: 'Closed list of files Shelltown may manage. Repository targets require a currently approved root. Paths never come from clients. `codex_project_profile` is the Codex profile of a project\'s notes in the person\'s Codex folder (`knowledge.codexProfile`): it needs no repository approval, is only written from the notes, and cannot be restored from a backup.',
    type: en('claude_user_instructions', 'codex_user_instructions', 'claude_project_instructions', 'codex_project_instructions', 'claude_user_settings', 'claude_project_settings', 'claude_local_settings', 'claude_user_state', 'codex_user_config', 'codex_project_config', 'codex_project_profile'),
  },
  KnowledgeCodexProfile: {
    doc: 'The Codex profile that gives a project\'s notes to Codex sessions: a file Shelltown writes in the person\'s Codex folder, only after a native confirmation, and names with `-p` when it starts or resumes Codex. Its path never reaches a client.',
    type: obj({
      state: [en('off', 'current', 'older', 'changed'), '`off`: no file; Codex sessions receive nothing. `current`: the file holds the notes as they are now. `older`: it holds an earlier version Shelltown wrote; new sessions receive that one until it is updated. `changed`: something other than Shelltown changed it; Shelltown no longer names it, so new sessions receive nothing.'],
      name: [str({ pattern: '^shelltown-[a-z0-9]{1,64}$' }), 'Name of the profile, as `codex -p` takes it.'],
    }),
  },
  ManagedBackup: {
    doc: 'Previous version of a managed file, kept in Shelltown data. Restore always prepares another native confirmation.',
    type: obj({ id: [str({pattern: '^[0-9a-f]{24}$'}), 'Opaque version identifier.'], at: [ref('Timestamp'), 'Backup time.'] }),
  },
  KnowledgeSession: {
    doc: 'What a session of the project received from the person\'s items when it started (or was resumed by Shelltown).',
    type: obj({
      sessionId: [ref('SessionId'), 'Session.'],
      provider: [en('claude', 'codex'), 'Agent of the session.'],
      status: [en('current', 'older', 'none', 'not_driven', 'opted_out'), '`current`: it received the version `rev` shows now. `older`: it received an earlier version and keeps it until Shelltown resumes it. `none`: it started with nothing to send, or before the engine recorded it. `not_driven`: Shelltown did not start this session, so it cannot give it anything.'],
      rev: [nul(int()), 'Version it received, null for `none` and `not_driven`.'],
    }),
  },
  CapabilityProvider: {
    doc: 'What the engine could read for a provider. `status` says why there may be nothing: provider absent or files unreadable. The engine never guesses.',
    type: obj({
      provider: [en('claude', 'codex'), 'Provider.'],
      status: [en('ok', 'not_installed', 'unreadable'), '`ok`: read (the list may be empty). `not_installed`: nothing of this provider on this machine. `unreadable`: permissions, a file too large or a locked file.'],
      skipped: [int(), 'Entries ignored: a link, a file too large, a header that is not understood.'],
    }),
  },
  ToolStat: {
    doc: 'Toolbar entry. `kind: mcp_server` carries the connection state of a server, even if none of its tools has been used yet. Counters run from `since`.',
    type: obj({
      id: [ref('ToolId'), 'Identifier.'],
      kind: [en('builtin', 'mcp_tool', 'mcp_server', 'other'), 'Nature.'],
      name: [str(), 'Name from the source, for example `Bash`, `mcp__server__tool` or `server`.'],
      label: [str(), 'Readable label.'],
      icon: [ref('ToolIcon'), 'Original generic icon, never a logo.'],
      mcpServer: [nul(str()), 'MCP server.'],
      count: [int(), 'Number of uses.'],
      activeCount: [int(), 'Uses in progress, for the lighting.'],
      failureCount: [int(), 'Failures.'],
      deniedCount: [int(), 'Denials.'],
      lastUsedAt: [nul(ref('Timestamp')), 'Last use.'],
      since: [ref('Timestamp'), 'Start of the count: midnight, local time of the engine.'],
      outage: [nul(obj({
        since: [ref('Timestamp'), 'Since when.'],
        reason: [ref('Label'), 'Readable reason.'],
      })), 'Reported outage. Null if nothing to report.'],
    }),
  },

  MeetingParticipant: {
    doc: 'An agent of the meeting: its session, and the name under which the others see it (its role, otherwise "Agent N").',
    type: obj({
      sessionId: [ref('SessionId'), 'Session driven by Shelltown.'],
      name: [str({ maxLength: 60 }), 'Role or name, neutralised.'],
    }),
  },
  MeetingExchange: {
    doc: 'A message relayed by Shelltown from one agent to another. `to` is null for the final summary, which goes to no one.',
    type: obj({
      from: [ref('SessionId'), 'Who spoke.'],
      to: [nul(ref('SessionId')), 'To whom Shelltown relayed it.'],
      excerpt: [str({ maxLength: 240 }), 'Start of the message, neutralised and masked.'],
      at: [ref('Timestamp'), 'Time.'],
    }),
  },
  Meeting: {
    doc: "Meeting: several sessions driven by Shelltown around a common topic. Shelltown itself relays each final answer to the next agent (turn-taking); it does not use the messaging between Claude Code sessions. Each session keeps its own permissions. Meetings are not kept when the engine restarts.",
    type: obj({
      id: [ref('MeetingId'), 'Identifier.'],
      subject: [str({ maxLength: 600 }), 'Common topic, neutralised.'],
      projectId: [nul(ref('ProjectId')), 'Project: the sessions work in its folder. Null: discussions without a folder.'],
      roomId: [ref('RoomId'), 'Meeting room where the participants are seated.'],
      participants: [arr(ref('MeetingParticipant')), 'From 2 to 4 agents, in speaking order.'],
      state: [en('running', 'done', 'stopped', 'failed'), '`done`: ceiling reached or everyone agreed, summary requested. `stopped`: stopped by a person. `failed`: a session failed.'],
      reason: [nul(ref('Label')), 'Why it ended: ceiling, agreement, stop, failure. Null while it runs.'],
      turnsUsed: [int(), 'Speaking turns used. The summary turn is not counted.'],
      maxTurns: [int({ minimum: 1, maximum: 24 }), 'Ceiling of turns.'],
      speaker: [nul(ref('SessionId')), 'Agent whose answer Shelltown is waiting for. Null when the meeting is over.'],
      addressee: [nul(ref('SessionId')), 'To whom its answer will be relayed. Null during the summary.'],
      summarizing: [bool, 'Shelltown asked the first agent for the summary of decisions.'],
      exchanges: [arr(ref('MeetingExchange')), 'The latest exchanges, 24 at most, oldest first.'],
      summary: [nul(str({ maxLength: 4000 })), 'Summary of decisions, written by the first agent. Null before the end.'],
      createdAt: [ref('Timestamp'), 'Creation.'],
      endedAt: [nul(ref('Timestamp')), 'End.'],
    }),
  },

  // Conversation
  Delivery: {
    doc: 'Tracking of a message sent by a person. `queued` then `started` live. `unconfirmed`: submitted to a hosted CLI, no evidence of delivery yet (the hook or the transcript has not shown the message); it moves to `started` when the evidence arrives. `failed`: not delivered.',
    type: en('queued', 'started', 'unconfirmed', 'failed'),
  },
  OutboxItem: {
    doc: 'A message Shelltown still holds for a session (its durable send record), shown around the terminal now that no chat shows it. A delivered message leaves the outbox; a failed one stays, with its text, until the person sends it again or discards it (24 h at most). The text is the person\'s content: it goes only to the connections of the principal.',
    type: obj({
      messageId: [ref('MessageId'), 'Identifier of the send record, the one `session.send` answered.'],
      text: [str({ maxLength: 2000 }), 'What was sent, cut to 2,000 characters for display.'],
      truncated: [bool, 'The text was cut.'],
      attachments: [int(), 'How many files went with it.'],
      at: [ref('Timestamp'), 'When it was sent, or sent again.'],
      state: [en('queued', 'unconfirmed', 'failed'), '`queued`: waits for an empty prompt, or for the session to resume. `unconfirmed`: pasted, the delivery evidence is still awaited. `failed`: not delivered (the session ended, the queue gave up after 30 minutes, Shelltown quit or crashed, or no evidence came).'],
      maybeDelivered: [bool, 'Failed after a paste that was never confirmed: the CLI may have received it, so sending it again may deliver it twice. `session.retrySend` then answers `unconfirmed` unless `force` says the person chose to send it again anyway.'],
    }),
  },
  SessionNotice: {
    doc: 'What Shelltown did to or around a conversation ("Continued in Shelltown", "Brought back from the archives", a handover or a hand-back), shown around the terminal. It is also stored in the conversation as a system line, so that the export shows it.',
    type: obj({
      id: [str({ minLength: 1, maxLength: 80 }), 'Stable: the identifier of the stored line.'],
      at: [ref('Timestamp'), 'When.'],
      level: [en('info', 'warning'), 'Weight.'],
      label: [ref('Label'), 'What happened.'],
      'link?': [obj({ sessionId: [ref('SessionId'), 'The other conversation.'] }), 'The conversation the notice points to (the other side of a handover or a hand-back).'],
    }),
  },
  MessageAuthor: {
    doc: 'Author.',
    type: obj({
      kind: [en('human', 'agent', 'subagent', 'system'), 'Nature.'],
      principalId: [nul(ref('PrincipalId')), 'If sent by a principal known to Shelltown.'],
      label: [nul(str({ maxLength: 120 })), 'Name to display, if useful.'],
    }),
  },
  TokenUsage: {
    doc: 'Tokens of a message. The engine de-duplicates by `message.id`: one transcript line per block repeats the same `usage`.',
    type: obj({
      input: [int(), 'Input.'],
      output: [int(), 'Output.'],
      cacheRead: [int(), 'Read from cache.'],
      cacheWrite: [int(), 'Written to cache.'],
    }),
  },
  Message: {
    doc: 'Message of a conversation, read from the CLI\'s transcript (or rollout). One transcript line per block becomes a single message; the result of a tool joins its `tool` block.',
    type: obj({
      id: [ref('MessageId'), 'Stable.'],
      sessionId: [ref('SessionId'), 'Session.'],
      rev: [ref('Seq'), '`seq` number of its last modification, for `transcript.subscribe`.'],
      ordinal: [int(), 'Position in the session.'],
      role: [en('human', 'assistant', 'system'), 'Role.'],
      origin: [en('shelltown', 'terminal', 'peer_message', 'task_notification', 'model', 'engine', 'simulation', 'unknown'), 'How it arrived. `peer_message`: the model reads it as a message from another session, not from a person. `task_notification`: `<task-notification>`, never presented as written by a person.'],
      author: [ref('MessageAuthor'), 'Author.'],
      subagentId: [nul(str()), 'Subagent, if the message is its own.'],
      createdAt: [ref('Timestamp'), 'Creation.'],
      completedAt: [nul(ref('Timestamp')), 'End.'],
      status: [en('complete', 'interrupted', 'error'), 'State.'],
      delivery: [nul(ref('Delivery')), 'For a sent message, otherwise null.'],
      model: [nul(str()), 'Model.'],
      usage: [nul(ref('TokenUsage')), 'Tokens.'],
      redactions: [int(), 'Secrets masked in this message. The text carries a localised marker in their place (for example `[secret hidden]`).'],
      blocks: [arr(ref('Block')), 'Content.'],
    }),
  },
  Block: {
    doc: 'Content block. Everything is hostile by default: no field carries HTML, and no block triggers an action. A client that does not know `kind` displays "unsupported content".',
    type: or(ref('TextBlock'), ref('ThinkingBlock'), ref('CodeBlock'), ref('DiffBlock'), ref('ImageBlock'), ref('FileBlock'), ref('ToolBlock'), ref('PermissionBlock'), ref('NoticeBlock'), ref('UnsupportedBlock')),
  },
  ContentBlock: {
    doc: 'Block allowed in the input or the result of a tool: no nested tool, no permission.',
    type: or(ref('TextBlock'), ref('CodeBlock'), ref('DiffBlock'), ref('ImageBlock'), ref('FileBlock'), ref('UnsupportedBlock')),
  },
  TextBlock: {
    doc: 'Text. Escape sequences already removed by the engine. The Markdown is split into tokens on the client side and rendered in the DOM, never through `innerHTML`. Fenced code blocks stay in this text.',
    type: obj({
      kind: [lit('text'), 'Type.'],
      format: [en('markdown', 'plain'), 'Format.'],
      text: [str(), 'Content.'],
      truncated: [bool, 'Cut at `limits.maxMessageBytes`.'],
      fullMedia: [nul(ref('MediaRef')), 'Full version, as `text/plain`.'],
    }),
  },
  ThinkingBlock: {
    doc: 'Reasoning, hidden by default depending on the display mode.',
    type: obj({
      kind: [lit('thinking'), 'Type.'],
      text: [str(), 'Content.'],
    }),
  },
  CodeBlock: {
    doc: 'Structured code: content read or written by a tool.',
    type: obj({
      kind: [lit('code'), 'Type.'],
      language: [nul(str({ maxLength: 40 })), 'Language for highlighting, open list.'],
      text: [str(), 'Content.'],
      path: [nul(ref('PathRef')), 'File concerned.'],
      truncated: [bool, 'Cut.'],
      fullMedia: [nul(ref('MediaRef')), 'Full version.'],
    }),
  },
  DiffHunk: {
    doc: 'Piece of a diff. Each line starts with a space, `+` or `-`.',
    type: obj({
      oldStart: [int(), 'First line, before.'],
      oldLines: [int(), 'Number of lines, before.'],
      newStart: [int(), 'First line, after.'],
      newLines: [int(), 'Number of lines, after.'],
      lines: [arr(str()), 'Prefixed lines.'],
    }),
  },
  DiffBlock: {
    doc: 'File modification.',
    type: obj({
      kind: [lit('diff'), 'Type.'],
      path: [nul(ref('PathRef')), 'File.'],
      change: [en('modify', 'create', 'delete', 'rename'), 'Nature.'],
      language: [nul(str({ maxLength: 40 })), 'Language.'],
      added: [int(), 'Lines added.'],
      removed: [int(), 'Lines removed.'],
      binary: [bool, 'Binary file: no lines.'],
      hunks: [arr(ref('DiffHunk')), 'Pieces.'],
      truncated: [bool, 'Cut.'],
      fullMedia: [nul(ref('MediaRef')), 'Full diff.'],
    }),
  },
  ImageBlock: {
    doc: 'Image. A remote image is never loaded automatically. A path read from a transcript does not create a media.',
    type: obj({
      kind: [lit('image'), 'Type.'],
      state: [en('available', 'blocked_remote', 'blocked_scope', 'missing', 'refused_type'), 'Whether it can be shown.'],
      media: [nul(ref('MediaRef')), 'If `available`.'],
      alt: [nul(str({ maxLength: 300 })), 'Neutralised replacement text.'],
      remoteHost: [nul(str({ maxLength: 253 })), 'Real host, if `blocked_remote`.'],
    }),
  },
  FileBlock: {
    doc: 'Attachment or quoted file, without automatic preview.',
    type: obj({
      kind: [lit('file'), 'Type.'],
      state: [en('available', 'missing', 'refused_type'), 'Whether it can be read.'],
      name: [nul(str()), 'Neutralised name.'],
      media: [nul(ref('MediaRef')), 'If `available`.'],
      path: [nul(ref('PathRef')), 'Path, if known.'],
    }),
  },
  ToolBlock: {
    doc: 'Tool call and its result. `outputTiming` honestly says when the result arrives: transcripts have no partial output.',
    type: obj({
      kind: [lit('tool'), 'Type.'],
      toolUseId: [nul(str()), 'Call identifier.'],
      toolId: [nul(ref('ToolId')), 'Toolbar entry.'],
      name: [str(), 'Name from the source.'],
      label: [str(), 'Label.'],
      icon: [ref('ToolIcon'), 'Icon.'],
      mcpServer: [nul(str()), 'MCP server.'],
      status: [en('pending', 'running', 'done', 'failed', 'denied', 'interrupted'), 'State.'],
      startedAt: [nul(ref('Timestamp')), 'Start.'],
      endedAt: [nul(ref('Timestamp')), 'End.'],
      durationMs: [nul(ref('DurationMs')), 'Duration.'],
      outputTiming: [en('final_only', 'live'), '`final_only`: "result at the end of the command".'],
      input: [obj({
        summary: [nul(str({ maxLength: 300 })), 'One-line summary.'],
        blocks: [arr(ref('ContentBlock')), 'Detail: command, diff, instruction, plan.'],
      }), 'Input, secrets masked.'],
      result: [nul(obj({
        isError: [bool, 'Error.'],
        summary: [nul(str({ maxLength: 300 })), 'Summary.'],
        exitCode: [nul(sint()), 'Exit code, if a command.'],
        interrupted: [bool, 'Interrupted.'],
        blocks: [arr(ref('ContentBlock')), 'Detail.'],
        truncated: [bool, 'Cut: `stdout` at 30,000 characters, `<persisted-output>` beyond.'],
        fullMedia: [nul(ref('MediaRef')), 'Full output.'],
      })), 'Result, null as long as unknown.'],
    }),
  },
  PermissionBlock: {
    doc: 'Permission request visible in the chat. This block contains **no decision command**: the client can only ask for the native surface to be opened.',
    type: obj({
      kind: [lit('permission'), 'Type.'],
      permission: [ref('PermissionSummary'), 'Summary.'],
    }),
  },
  NoticeBlock: {
    doc: 'Fact from the life of the session. `label.code` is for example `notice.compact_boundary`, `notice.conversation_reset`, `notice.api_retry`, `notice.interrupted`, `notice.permission_denied`, `notice.two_writers`, `notice.continued_in_shelltown`. A compaction is not an error.',
    type: obj({
      kind: [lit('notice'), 'Type.'],
      level: [en('info', 'warning', 'error'), 'Severity.'],
      label: [ref('Label'), 'Text.'],
    }),
  },
  UnsupportedBlock: {
    doc: 'Content the tolerant reader could not interpret. The engine reports it instead of silently losing it.',
    type: obj({
      kind: [lit('unsupported'), 'Type.'],
      sourceType: [nul(str({ maxLength: 80 })), 'Type seen in the source.'],
      label: [ref('Label'), 'Text.'],
    }),
  },

  // Permissions
  PermissionState: {
    doc: '`allowed`, `denied`: known outcome. `withdrawn`: withdrawn (answered elsewhere, hook ended). `expired`: delay passed without a decision. `unknown`: settled outside Shelltown, outcome not yet known.',
    type: en('pending', 'allowed', 'denied', 'withdrawn', 'expired', 'unknown'),
  },
  PermissionSummary: {
    doc: 'Summary for clients: **neither full input, nor fingerprint, nor absolute folder**. Secrets masked. Only the native surface receives the full request, on the decision channel.',
    type: obj({
      id: [ref('PermissionId'), 'Identifier.'],
      sessionId: [ref('SessionId'), 'Session.'],
      subagentId: [nul(str()), 'Requesting subagent.'],
      state: [ref('PermissionState'), 'State.'],
      toolName: [str(), 'Name from the source.'],
      toolLabel: [str(), 'Label.'],
      icon: [ref('ToolIcon'), 'Icon.'],
      mcpServer: [nul(str()), 'MCP server.'],
      summary: [str({ maxLength: 300 }), 'Neutralised summary.'],
      risk: [en('simple', 'risky', 'unknown_shape'), 'Class given by the strict reader.'],
      requestedAt: [ref('Timestamp'), 'Start.'],
      expiresAt: [nul(ref('Timestamp')), 'End of the hook delay. After that, the normal request stands alone.'],
      resolvedAt: [nul(ref('Timestamp')), 'End.'],
      resolvedBy: [nul(en('native_surface', 'terminal', 'other_hook', 'host_rule', 'timeout', 'session_end', 'unknown')), 'Who settled the request.'],
      decidable: [ref('Capability'), 'Can a decision be made on the native surface? Gives the client no right.'],
    }),
  },
  GestureKind: {
    doc: 'Actions that require a native gesture on the trusted surface. `default_mode`: a permissive default for new conversations (`settings.set`).',
    type: en('repo_trust', 'hook_install', 'hook_uninstall', 'permission_mode', 'folder_pick', 'launch_at_login', 'setup_change', 'pr_read', 'managed_write', 'file_pick', 'default_mode', 'mcp_connect', 'mcp_disconnect', 'open_path'),
  },
  McpAgent: {
    doc: 'Who acted through Shelltown\'s MCP server. The engine knows it from the code signature of the process that started the MCP helper, never from what the client says: `claude_code` (a `claude` signed by its publisher), `codex` (a `codex` signed by its publisher), `agent` (anything else).',
    type: en('claude_code', 'codex', 'agent'),
  },
  McpCli: {
    doc: 'Shelltown\'s MCP server and one CLI. No path: the helper\'s path is shown only by the native gesture that connects it.',
    type: obj({
      enabled: [bool, 'For Codex: turned on in Settings. Always true for Claude Code.'],
      found: [bool, 'The CLI can be used: found (and, for Codex, turned on in Settings).'],
      connected: [en('yes', 'no', 'other', 'elsewhere', 'unknown'), 'What the CLI\'s configuration says, read from its own file (`.claude.json`, `.codex/config.toml`) and never by running the CLI. `yes`: its user configuration runs this copy\'s MCP helper under the name `shelltown`; `other`: an entry of that name runs something else (often this app at an earlier place); `elsewhere`: Claude Code has a `shelltown` entry only in a project\'s own settings; `unknown`: the file could not be read.'],
      reading: [bool, 'A read of the configuration is running: `connected` is the last one known.'],
      allowed: [bool, 'The person connected it with the native gesture and has not disconnected it since: only then (or while a setup session they started is alive) does the engine serve the MCP helper\'s calls. Never written by a request or by the MCP server.'],
      running: [bool, 'The command a confirmed gesture started is running.'],
      last: [nul(obj({
        action: [en('connect', 'disconnect', 'reconnect'), 'Action.'],
        ok: [bool, 'The command succeeded.'],
        reason: [nul(ref('Label')), 'Why it failed: a short text of the catalog, never the CLI\'s output.'],
        at: [ref('Timestamp'), 'When it ended.'],
      })), 'The last command a confirmed gesture ran for this CLI, since the engine started.'],
      setup: [bool, 'A setup session can start now: the CLI is found and the demo is not running.'],
    }),
  },
  McpStatus: {
    doc: 'Shelltown\'s MCP server with Claude Code and with Codex.',
    type: obj({
      claude: [ref('McpCli'), 'Claude Code.'],
      codex: [ref('McpCli'), 'Codex.'],
    }),
  },
  SetupTool: {
    doc: 'A tool the engine launches (`claude`, `codex`). No path to a client: it is shown only by the native gesture.',
    type: obj({
      found: [bool, 'Found and executable.'],
      version: [nul(str({ maxLength: 120 })), 'First line of `--version`, neutralised; null if not read.'],
      source: [en('option', 'setting', 'auto', 'absent'), 'Engine option, path chosen in Settings, automatic search, or not found.'],
      place: [en('homebrew', 'home', 'system', 'custom', 'unknown'), 'Where it is, without the path: Homebrew, home folder, system, chosen path.'],
      'problem?': [ref('Label'), 'Found, but Shelltown cannot run it: why, and what to do (a `claude` that fails the signature check, an npm install for example). Absent when it can, or when it is not checked yet.'],
    }),
  },
  SetupDir: {
    doc: 'A folder added to the `PATH` of launched sessions, or suggested. Designated by an opaque identifier and a name, never by its path.',
    type: obj({
      id: [str({ pattern: '^dir_[0-9a-f]{12}$' }), 'Identifier, stable for the same path.'],
      label: [str({ maxLength: 80 }), 'Recognised manager (`fnm`, `nvm 20.11.0`, `volta`, `asdf`, `mise`, `pnpm`, `bun`) or "chosen folder".'],
      node: [bool, 'Contains `node` or `npx`.'],
    }),
  },
  SetupEnvName: {
    doc: 'An environment variable of launched sessions. The name only: the value never leaves the engine.',
    type: obj({ name: [str({ pattern: '^[A-Za-z_][A-Za-z0-9_]{0,63}$' }), 'Name.'] }),
  },
  SetupEnvSet: {
    doc: 'A variable to add or replace. The value is masked in the native gesture and never comes back.',
    type: obj({
      name: [str({ pattern: '^[A-Za-z_][A-Za-z0-9_]{0,63}$' }), 'Name.'],
      value: [str({ minLength: 1, maxLength: 1024 }), 'Value, without control characters.'],
    }),
  },
  SetupApp: {
    doc: 'A terminal or an editor known to "Open elsewhere". A closed identifier, never a path.',
    type: obj({
      id: [str({ maxLength: 40 }), 'Identifier: `terminal`, `iterm`, `ghostty`, `warp`, `wezterm`, `kitty`; `vscode`, `cursor`, `zed`.'],
      installed: [bool, 'The application is installed.'],
    }),
  },
  SetupInfo: {
    doc: 'Installation as seen by the engine (issue #29). Read-only: changing goes through `setup.propose` and a native gesture.',
    type: obj({
      claude: [ref('SetupTool'), 'Claude Code.'],
      codex: [ref('SetupTool'), 'Codex.'],
      extraPath: [arr(ref('SetupDir')), 'Folders added to the fixed `PATH` of sessions, in order.'],
      suggested: [arr(ref('SetupDir')), 'Node folders found, not yet added.'],
      env: [arr(ref('SetupEnvName')), 'Environment variables of launched sessions: the names only.'],
      terminals: [arr(ref('SetupApp')), 'Known terminals.'],
      editors: [arr(ref('SetupApp')), 'Known editors.'],
      refusal: [nul(ref('Label')), 'Why the last confirmed change was refused (unreadable version, signature of `claude`), null otherwise.'],
    }),
  },
  GestureStatus: {
    doc: 'Client view of a native gesture. The detail displayed stays on the decision channel.',
    type: obj({
      id: [ref('GestureId'), 'Identifier.'],
      kind: [ref('GestureKind'), 'Nature.'],
      state: [en('pending', 'confirmed', 'cancelled', 'expired', 'failed'), 'State.'],
      label: [ref('Label'), 'Short text.'],
      sessionId: [nul(ref('SessionId')), 'Session concerned.'],
      projectId: [nul(ref('ProjectId')), 'Project concerned.'],
      requestedBy: [ref('Actor'), 'Requester.'],
      createdAt: [ref('Timestamp'), 'Creation.'],
      expiresAt: [nul(ref('Timestamp')), 'Expiry.'],
      resolvedAt: [nul(ref('Timestamp')), 'End.'],
      'reason?': [ref('Label'), 'Why it is `failed` although the person confirmed it: what it was to do could not be done (the project\'s folder is gone, the CLI cannot be used…). Absent otherwise.'],
    }),
  },
  NeedsGesture: {
    doc: 'Response of a request that waits for a native gesture. What follows arrives through `gesture.updated` and through the event of the change itself.',
    type: obj({
      status: [lit('needs_gesture'), 'Gesture pending.'],
      gesture: [ref('GestureStatus'), 'The gesture.'],
    }),
  },



  // Usage and general state
  Usage: {
    doc: 'Floating counters and global usage. No token, no account address. `limits` stays empty as long as no reliable source provides them.',
    type: obj({
      asOf: [ref('Timestamp'), 'Time.'],
      counters: [obj({
        sessions: [int(), 'Non-archived.'],
        working: [int(), '`working`.'],
        tool: [int(), '`tool`.'],
        waiting: [int(), '`waiting_permission` and `waiting_answer`.'],
        idle: [int(), '`idle`.'],
        onBreak: [int(), '`break`.'],
        done: [int(), '`done`.'],
        error: [int(), '`error`.'],
        stopped: [int(), '`stopped`.'],
        unknown: [int(), '`unknown`.'],
      }), 'Per state.'],
      tokens: [ref('TokenUsage'), 'Tokens since midnight, local time.'],
      cost: [nul(obj({
        usd: [num({ minimum: 0 }), 'Sum of the sessions.'],
        estimated: [bool, 'True in v1.'],
      })), 'Estimated cost.'],
      limits: [arr(obj({
        id: [str({ maxLength: 40 }), 'Identifier.'],
        label: [ref('Label'), 'Name of the limit.'],
        percentUsed: [nul(num({ minimum: 0 })), 'Percentage.'],
        resetsAt: [nul(ref('Timestamp')), 'Reset.'],
      })), 'Known limits.'],
    }),
  },
  QuotaWindow: {
    doc: 'A quota window of a provider (5-hour session, week…). `percentUsed` stays null when the source does not provide it: Shelltown never invents a figure.',
    type: obj({
      id: [str({ maxLength: 40 }), 'Name given by the source, for example `five_hour`, `seven_day`, `primary` or `secondary`.'],
      durationMinutes: [nul(int()), 'Duration of the window if the source gives it (300 for 5 hours, 10080 for a week).'],
      percentUsed: [nul(num({ minimum: 0 })), 'Share used, in percent. Null if unknown.'],
      resetsAt: [nul(ref('Timestamp')), 'Reset, if known.'],
      status: [en('ok', 'warning', 'limit_reached', 'unknown'), 'State of this window: `warning` near the limit, `limit_reached` limit reached.'],
    }),
  },
  QuotaProvider: {
    doc: 'Where a provider stands on its limits. The engine keeps the last known state, with its time. It reads neither the keychain nor any token: Claude Code comes from the status line of the sessions Shelltown hosts (`statusline`, `hook.statusline`), Codex from the rollouts it already reads (`rollout`, the `rate_limits` of `token_count` events). The driven sources (`driven_session`, `app_server`) are no longer fed. Without data: `availability: unknown` and no window.',
    type: obj({
      provider: [en('claude', 'codex'), 'Provider.'],
      availability: [en('known', 'unknown', 'not_installed'), '`known`: at least one window read. `unknown`: installed, but no reliable data for now. `not_installed`: the program is absent.'],
      state: [en('normal', 'near_limit', 'limit_reached', 'unknown'), 'The worst state of the windows; `unknown` without data.'],
      windows: [arr(ref('QuotaWindow')), 'Known windows, empty without data.'],
      updatedAt: [nul(ref('Timestamp')), 'Time of the last read, null without data.'],
      source: [en('statusline', 'rollout', 'simulation', 'none'), 'Where the figures come from: `statusline` (Claude Code\'s status line, sessions Shelltown hosts), `rollout` (a Codex rollout, hosted or observed), `simulation` only in demo mode.'],
    }),
  },
  Adapter: {
    doc: 'State of a source, for a bench or a diagnostic: the app shows only Claude Code\'s folder missing (Settings › Claude Code).',
    type: obj({
      id: [ref('SessionSource'), 'Source.'],
      state: [en('active', 'inactive', 'unavailable', 'error'), 'State.'],
      experimental: [bool, 'Experimental.'],
      testedForReal: [bool, 'Tried against the real source.'],
      reason: [nul(ref('Label')), 'For example "requires a claude.ai login". Being logged out is a normal state.'],
      version: [nul(str()), 'Version of the source.'],
    }),
  },
  Protection: {
    doc: 'State of the permissions hook. A process of the same user can modify the settings file: `tampered` is clearly displayed as "protection inactive".',
    type: obj({
      state: [en('not_installed', 'active', 'inactive', 'tampered'), 'State.'],
      reason: [nul(ref('Label')), 'Readable reason.'],
      checkedAt: [ref('Timestamp'), 'Last check.'],
    }),
  },
  DemoStatus: {
    doc: 'Demo mode: the only one allowed to simulate activity. When `active` is true, the client signals it on screen.',
    type: obj({
      active: [bool, 'Simulation in progress.'],
      scenario: [nul(str()), 'Name of the scenario.'],
      seed: [nul(int()), 'Seed: same seed, same events.'],
      speed: [nul(num({ minimum: 0 })), 'Speed.'],
      startedAt: [nul(ref('Timestamp')), 'Start.'],
    }),
  },
  Settings: {
    doc: 'Shelltown settings. List of keys in the Settings section. Never an API key, nor any setting of `~/.claude`.',
    type: map(any),
  },
  Snapshot: {
    doc: 'Complete snapshot of the world, at the `seq` number of its frame. Archived sessions are not in it: `session.list` gives them.',
    type: obj({
      rooms: [arr(ref('Room')), 'Rooms.'],
      projects: [arr(ref('Project')), 'Projects.'],
      sessions: [arr(ref('Session')), 'Non-archived sessions.'],
      archivedCount: [int(), 'Sessions in the archive.'],
      storeSetAside: [bool, 'At this start, the database could not be trusted (a damaged file, a newer version): it was set aside, untouched, and a fresh one began. The archives fill again from the CLIs\' transcripts.'],
      tools: [arr(ref('ToolStat')), 'Toolbar.'],
      meetings: [arr(ref('Meeting')), 'Meetings in progress, and the last one finished.'],
      permissions: [arr(ref('PermissionSummary')), 'Requests pending.'],
      gestures: [arr(ref('GestureStatus')), 'Gestures pending.'],
      usage: [ref('Usage'), 'Usage.'],
      adapters: [arr(ref('Adapter')), 'Sources.'],
      protection: [ref('Protection'), 'Hook.'],
      settings: [obj({
        engine: [ref('Settings'), 'Common to the engine.'],
        principal: [ref('Settings'), 'Specific to the principal.'],
      }), 'Settings.'],
      demo: [ref('DemoStatus'), 'Demo mode.'],
    }),
  },
  SearchHit: {
    doc: 'Search result. `snippet` is split into pieces: no HTML, highlighting through `match`. Secrets masked.',
    type: obj({
      kind: [en('session', 'message', 'room', 'project'), 'Nature.'],
      score: [num(), 'Relevance, relative to this response.'],
      title: [str({ maxLength: 200 }), 'Title.'],
      snippet: [arr(obj({
        text: [str(), 'Piece.'],
        match: [bool, 'Matches the query.'],
      })), 'Excerpt.'],
      at: [nul(ref('Timestamp')), 'Time of the content.'],
      sessionId: [nul(ref('SessionId')), 'Session to open.'],
      messageId: [nul(ref('MessageId')), 'Message to reach.'],
      role: [nul(en('human', 'assistant', 'system')), 'For a `message` hit: who wrote it (`Message.role`). Null for the other kinds.'],
      roomId: [nul(ref('RoomId')), 'Room.'],
      projectId: [nul(ref('ProjectId')), 'Project.'],
    }),
  },
  DiagStats: {
    doc: 'Internal performance counters. Only numbers and field names: no content, no path.',
    type: obj({
      uptimeMs: [ref('DurationMs'), 'Since launch.'],
      headSeq: [ref('Seq'), 'Last number.'],
      events: [obj({
        emitted: [int(), 'Numbered events emitted.'],
        coalesced: [int(), 'Merged before sending.'],
        resets: [int(), '`sync.reset` sent.'],
      }), 'Stream.'],
      connections: [arr(obj({
        id: [ref('ConnectionId'), 'Connection.'],
        clientKind: [str(), 'Declared type.'],
        queuedFrames: [int(), 'Frames in the queue.'],
        queuedBytes: [int(), 'Bytes in the queue.'],
        sentBytes: [int(), 'Bytes sent.'],
      })), 'Connections.'],
      hooks: [obj({
        observed: [int(), 'Observation hooks received.'],
        permissions: [int(), 'Requests received.'],
        handlingP50Us: [nul(int()), 'Engine handling, median, in microseconds.'],
        handlingP99Us: [nul(int()), 'Engine handling, 99th percentile.'],
      }), 'Hooks.'],
      transcripts: [obj({
        filesWatched: [int(), 'Files followed.'],
        bytesRead: [int(), 'Bytes read.'],
        bytesAppended: [int(), 'Bytes appended by the sources.'],
        fullRereads: [int(), 'Full re-reads: must stay at 0 outside truncation.'],
        linesParsed: [int(), 'Lines read.'],
        linesIgnored: [int(), 'Unknown types ignored.'],
        linesBroken: [int(), 'Unreadable lines counted and dropped.'],
        longestLineBytes: [int(), 'Longest line seen.'],
      }), 'Incremental reading.'],
      agentListCalls: [int(), 'Calls to `claude agents --json`.'],
      process: [obj({
        cpuTimeMs: [ref('DurationMs'), 'Cumulative CPU time.'],
        footprintBytes: [int(), 'Physical footprint.'],
      }), 'The engine itself.'],
    }),
  },

  // Decision channel
  DisplayField: {
    doc: 'A field displayed on the native surface. All the fields of `tool_input` are there, flattened. Nothing is masked or cut. Control characters and formatting Unicode made visible (`\\u{202E}`). Numbers go through as strings, so that the fingerprint does not depend on rounding.',
    type: obj({
      path: [str(), 'Path of the field, for example `edits[0].old_string`.'],
      type: [en('string', 'number', 'boolean', 'null', 'empty_object', 'empty_array'), 'Type in the source.'],
      value: [str(), 'Neutralised value.'],
      flagged: [nul(ref('Label')), 'Alert or detail: `dangerouslyDisableSandbox`, or "said by the agent" for `description`.'],
    }),
  },
  Fingerprint: {
    doc: 'Fingerprint of what is displayed. Exact definition in the Fingerprint section.',
    type: obj({
      algo: [lit('sha256-jcs-v1'), 'Algorithm.'],
      value: [ref('Hex64'), 'Value.'],
    }),
  },
  PermissionRequest: {
    doc: 'The **full** request, for the native surface only. It contains the absolute folder and the unmasked input: it never leaves this channel.',
    type: obj({
      id: [ref('PermissionId'), 'Identifier.'],
      session: [obj({
        id: [ref('SessionId'), 'Session.'],
        title: [nul(str()), 'Name of the agent.'],
        source: [ref('SessionSource'), 'Source.'],
        projectName: [nul(str()), 'Project.'],
        branch: [nul(str()), 'Branch.'],
        appearanceSeed: [int({ maximum: 4294967295 }), 'For the character that comes out of the notch.'],
      }), 'Who asks.'],
      channel: [en('hook', 'codex_hook', 'simulation', 'terminal'), 'Where the request came through. `hook`: no `tool_use_id`. `terminal`: a question the CLI asks in its own terminal, which no hook announces (a Codex approval or question): shown for the person to see and withdrawn once answered; it is answered in the terminal only, and the notch decides nothing (Accept and Refuse inactive, `analysis.action` `normal_prompt`).'],
      agent: [obj({
        subagentId: [nul(str()), '`agent_id`.'],
        subagentType: [nul(str()), '`agent_type`.'],
      }), 'Requesting subagent.'],
      tool: [obj({
        name: [str(), 'Exact name.'],
        displayName: [nul(str()), 'Name given by the source.'],
        mcpServer: [nul(str()), 'MCP server.'],
        mcpTool: [nul(str()), 'MCP tool.'],
      }), 'Tool.'],
      cwd: [str(), '**Absolute** folder. The only exception in the protocol.'],
      permissionMode: [nul(ref('PermissionMode')), 'Mode.'],
      toolUseId: [nul(str()), 'Null through the hook, present through `can_use_tool`.'],
      promptId: [nul(str()), 'To link the request to `PreToolUse`.'],
      decisionReason: [nul(str()), 'Text from the source, neutralised.'],
      fields: [arr(ref('DisplayField')), 'All of `tool_input`, flattened, in a stable order.'],
      analysis: [obj({
        class: [en('simple', 'risky', 'unknown_shape'), 'Class from the strict reader.'],
        action: [en('one_click', 'detail_view', 'normal_prompt'), '`one_click`: allowlist only. `detail_view`: detailed view mandatory. `normal_prompt`: Accept inactive, back to the normal request.'],
        reasons: [arr(ref('Label')), 'Why: interpreter, chaining, unknown MCP tool, unknown shape…'],
      }), 'Strict analysis.'],
      originVerified: [bool, 'Signed `claude` parent and known session. False: "origin not verified" badge, and `analysis.action` is never `one_click`.'],
      agentCanSynthesizeInput: [nul(bool), 'Can the agent simulate inputs? Proposal not tested in a hook.'],
      fingerprint: [ref('Fingerprint'), 'Fingerprint of this request.'],
      requestedAt: [ref('Timestamp'), 'Start.'],
      expiresAt: [nul(ref('Timestamp')), 'End of the delay. Null: `can_use_tool` waits without limit on the source side, the engine can withdraw the request.'],
      armDelayMs: [ref('DurationMs'), 'Delay before Accept is active, re-armed at each change or queue advance.'],
    }),
  },
  InputEvidence: {
    doc: 'What the surface attests. The engine records it in its decision log; `fullyDisplayed` is never required (the buttons stay in view, the person decides without scrolling).',
    type: obj({
      input: [en('hardware', 'unverified', 'test_build'), '`hardware`: input proven by the filter. `unverified`: witness absent, allowed for `deny` and `cancel` only. `test_build`: test build only, refused by the final build.'],
      armedMs: [ref('DurationMs'), 'Time elapsed since the last arming.'],
      fullyDisplayed: [bool, 'Everything was displayed.'],
    }),
  },
  GestureRequest: {
    doc: 'Full native gesture, for the native surface only.',
    type: obj({
      id: [ref('GestureId'), 'Identifier.'],
      kind: [ref('GestureKind'), 'Nature.'],
      title: [ref('Label'), 'Title.'],
      body: [nul(ref('Label')), 'Explanation.'],
      fields: [arr(ref('DisplayField')), 'Everything that will be applied: instruction, folder, tools, exact settings change.'],
      confirmLabel: [ref('Label'), 'Text of the confirmation button.'],
      cancelLabel: [ref('Label'), 'Text of the cancel button.'],
      folderPick: [bool, 'Opens a system picker: a text file for file_pick, a folder otherwise.'],
      fingerprint: [ref('Fingerprint'), 'Fingerprint.'],
      expiresAt: [nul(ref('Timestamp')), 'Expiry.'],
      armDelayMs: [ref('DurationMs'), 'Delay before activation.'],
    }),
  },
};

// --- Errors -------------------------------------------------------------------------------------
export const errorCodes = {
  bad_frame: ['Unreadable frame or invalid envelope.', false],
  bad_request: ['Invalid parameters.', false],
  method_not_found: ['Unknown method. Any attempt at a decision on the client channel ends here and is logged.', false],
  scope_denied: ['Right missing for this principal or this connection.', false],
  not_synced: ['Request sent before the `welcome`.', true],
  not_found: ['Unknown object, or not visible to this principal.', false],
  capability_denied: ['The session does not allow it. `reason` is readable and restates the capability.', false],
  two_writers: ['Resume refused: a live process is already writing to this session.', false],
  session_active: ['Action impossible while the session is running, for example archiving.', false],
  theme_unknown: ['Theme unknown to the engine.', false],
  conflict: ['Outdated state, for example a `media.put` chunk at the wrong offset.', false],
  too_large: ['Exceeds a limit of `welcome.limits`.', false],
  rate_limited: ['Too many requests. See `retryAfterMs`.', true],
  adapter_unavailable: ['Source inactive: for example `claude` absent, or not logged in.', true],
  provider_error: ['The source refused. `reason.code` classifies the error.', false],
  media_expired: ['Media expired.', false],
  media_refused: ['Type or scope refused.', false],
  not_available: ['Feature absent from this build or this transport.', false],
  timeout: ['The engine gave up waiting for the source.', true],
  cancelled: ['Cancelled by `request.cancel`.', false],
  internal: ['Internal error. No sensitive detail.', true],
};

// --- Requests -----------------------------------------------------------------------------------
const CURSOR = str({ maxLength: 512 });
const IDEM = [str({ minLength: 8, maxLength: 64 }), 'Idempotency key. Same method and same key for 24 h: same response, no new action.'];

export const requests = {
  // Sessions
  'session.list': {
    group: 'sessions', scope: 'read',
    doc: 'Paginated list of sessions, mostly for the archive.',
    params: { 'archived?': [bool, 'False by default.'], 'projectId?': [ref('ProjectId'), 'Filter.'], 'cursor?': [CURSOR, 'Next page.'], 'limit?': [int({ minimum: 1, maximum: 200 }), '50 by default.'] },
    result: { sessions: [arr(ref('Session')), 'Sessions.'], nextCursor: [nul(CURSOR), 'Null on the last page.'], total: [nul(int()), 'Total, if known at no cost.'] },
    errors: ['bad_request', 'not_found'],
  },
  'session.details': {
    group: 'sessions', scope: 'read',
    doc: 'Heavy data of a session: models, commands, MCP servers, files touched, task list.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: { session: [ref('Session'), 'Updated session.'], details: [ref('SessionDetails'), 'Details.'] },
    errors: ['not_found'],
  },
  'session.create': {
    group: 'sessions', scope: 'manage',
    doc: 'Creates a driven session or a discussion.',
    params: {
      source: [en('claude-spawned', 'discussion', 'codex'), 'Type of session.'],
      'agent?': [ref('Agent'), 'The CLI that runs a `discussion`: `claude` by default. Only with `source: discussion` (the other sources name their agent themselves): with another source it is `bad_request`.'],
      idempotencyKey: IDEM,
      'projectId?': [ref('ProjectId'), 'Mandatory for `claude-spawned` and `codex`.'],
      'prompt?': [str({ maxLength: 1048576 }), 'First message, passed through standard input.'],
      'title?': [str(LIMIT_TITLE), 'Title.'],
      'model?': [str({ maxLength: 120 }), 'Model.'],
      'effort?': [str({ maxLength: 40 }), 'Effort level.'],
      'permissionMode?': [ref('RequestablePermissionMode'), 'Claude Code. `manual` when absent (never the default of Settings: the client sends the mode it shows). Wider than `manual` or `plan`: native gesture, unless the default of Settings covers it (rules).'],
      'codexMode?': [en('read-only', 'workspace', 'full-access'), 'Codex (`source: codex`): the preset of this conversation. Absent: the default of Settings (`adapters.codex.approval` and `adapters.codex.sandbox`). `full-access`: native gesture, unless the default of Settings covers it (rules). Not for a discussion (`bad_request`).'],
      'worktree?': [bool, 'One worktree per session, approved repository only, hardened git configuration.'],
      'handover?': [obj({
        from: [ref('SessionId'), 'The conversation the work comes from. The new session is in the same project, of the other agent (`claude-spawned` or `codex`).'],
        'whileSourceRuns?': [en('stop', 'keep'), 'Mandatory when the source is working in the folder the new session will use: `stop` interrupts it first (a session Shelltown drives), `keep` leaves both running on the same folder. Not asked when `worktree` is true: the new session has a folder of its own.'],
        'goal?': [str({ maxLength: 200 }), 'What the person asked the other agent to do, in one line (their own words). Shown in the notice both conversations get ("Handed over to Codex: …").'],
      }), 'Hand work over (decision 0028). `prompt` is then mandatory: the note the person reviewed, sent as their own first message. With `source: codex`, `model` and `effort` are what `codex.models` lists. `worktree: true` starts the new session in a new git worktree of the project (refused with `capability_denied`, `handover.worktree_not_git`, when the project is not a git repository).'],
      'includeProjectNotes?': [bool, 'True by default. False starts this conversation without Shelltown project notes; remembered across resumes.'],
    },
    result: or(obj({ status: [lit('created'), 'Created.'], session: [ref('Session'), 'The session.'] }), ref('NeedsGesture')),
    rules: [
      'Handover (decision 0028): the project is the source\'s (a `projectId` that differs is `bad_request`), the agent must be the other one, the note is bounded like any message (`welcome.limits.maxSendBytes`, `too_large` with the limit in its reason), and the permission mode is never wider than the source\'s: `plan` if the source was in `plan`, otherwise `manual` (`permissionMode` is ignored). A source that is working in the project folder without `whileSourceRuns` is refused (`two_writers`, `handover.source_running`), checked again right before the launch (after a native gesture too). `stop` interrupts the source only once the new session exists, leaving the person\'s queued messages. The link is stored when the session exists (after the native gesture a permissive Codex policy needs).',
      'The default of Settings (issue #73). A conversation of a project starts without a gesture in a mode wider than `manual` or `plan` (Claude Code) or with `full-access` (Codex) only when the default of that CLI, chosen with its own native gesture and sealed by the engine, covers it: `bypassPermissions` covers every Claude Code mode, any other permissive default only itself; Full Access covers every Codex preset. Otherwise the native gesture of the conversation, as before. In a repository whose configuration is not approved (`unreviewed` or `changed`), only Claude Code\'s `auto` default covers anything, and `auto` only: the conversation still runs with `--setting-sources user`, so the repository widens nothing, and the client preselects `auto`. Any other permissive default is not covered there (the client offers the cautious mode and says why). Never covered: a handover (decision 0028), a discussion. "Allow skipping permissions" (`defaults.allowBypass`, issue #143), confirmed with its own native gesture and sealed like the defaults, also covers `bypassPermissions` and every Codex preset for a conversation of a project whose repository is approved (or has none): there, Claude Code launches with `--allow-dangerously-skip-permissions`, so the person can switch the conversation to bypass and back (the mode button, Shift+Tab) without a relaunch or another gesture; never a handover, a discussion or a meeting\'s participant. A resume never widens: Claude Code resumes in the mode of a resume (`session.resume`), Codex with approval asked (`on-request`, its sandbox kept) unless "Allow skipping permissions" applies to it there (`session.resume`).',
      'Held in the cautious mode (issue #152): a conversation launched in `manual` or `plan` (Claude Code), or with approval asked and a sandbox (Codex), while the default of Settings for its CLI is a permissive one carries why in `modeHeld`: `repo` when its repository is not approved yet (or changed since), `discussion`, `handover`, `meeting`, and on a resume `elsewhere` (outside the approved root). Null when the default applied there (the cautious mode was then the person\'s choice) or the default is cautious. It is the engine\'s own reading, at each launch; the client shows it beside the mode and offers `project.requestTrust` for `repo`. A folderless discussion keeps its own launch (the owner\'s decision for issue #152): it never takes the default, and says so.',
      'As long as the repository is not approved, launch with `--setting-sources user`. `--bare` and `--safe-mode` do not protect: the `env` block of the repository applies to them (tested).',
      '`--permission-mode` is always passed: without it, `-p` starts in `auto` if the model allows it (tested on 2.1.292).',
      '`discussion` with `agent: claude` (the default): empty folder specific to Shelltown, `--setting-sources user`, `--tools "WebSearch,WebFetch,ToolSearch"` (without `ToolSearch`, the definitions of all connectors go out in each request: "Prompt is too long"), without `--strict-mcp-config`.',
      '`discussion` with `agent: codex`: the same folder, `codex --search --disable shell_tool --disable view_image --sandbox read-only -a on-request`, never the Codex policy of the settings, so never a native gesture; `permissionMode` and `worktree` do not apply. It searches the Web and reads pages (Codex\'s own `web_search`, no approval per call) and keeps what the person set up in Codex itself: their MCP servers, which may reach files on their own (seen with a real model: a Node REPL server of the person\'s read a file). Codex itself runs no command (no shell tool), views no image file by its path, and writes a file only if the person approves it in its terminal (read-only sandbox, `on-request`). This comes from the tools `codex debug prompt-input` lists with these flags (codex-cli 0.167), not from a trial with a real model. codex-cli 0.167 refuses a feature it does not know ("Unknown feature flag"). `model` and `effort` are what `codex.models` lists (`bad_request` otherwise). No project notes. The session is `source: codex` (`provider.kind: codex`), `projectId: null`, in the Hot desks room, titled from `title` or the start of `prompt`. A resume keeps the same launch, never a wider one, and so does the resume of any Codex thread of that folder. `adapter_unavailable` when Codex is turned off in the settings (`adapters.codex.enabled`) or absent.',
      'A discussion belongs to no project, whatever its agent: `projectId` and `includeProjectNotes` do not apply to it. Shelltown\'s own discussions folder never becomes a project: what runs there sits in the Hot desks room.',
      '`codex`: experimental, not tested for real.',
    ],
    errors: ['bad_request', 'not_found', 'adapter_unavailable', 'provider_error', 'rate_limited'],
  },
  'session.retrySend': {
    group: 'sessions', scope: 'chat',
    doc: 'Sends a message of the outbox again (`OutboxItem.messageId`), with its original idempotency key, by the paths of `session.send` (a session without a process is resumed). An item that is `maybeDelivered` is answered `unconfirmed` with the warning `notice.send_unconfirmed` and is never written twice, unless `force` is true.',
    params: {
      sessionId: [ref('SessionId'), 'Conversation.'],
      messageId: [ref('MessageId'), 'Retained message.'],
      'force?': [bool, 'The person chose "it may already have been delivered, send it again anyway": the ambiguity is cleared and a new attempt is made. Only for a `failed` item; on a `queued` or `unconfirmed` one it changes nothing.'],
    },
    result: { messageId: [ref('MessageId'), 'Message.'], delivery: [ref('Delivery'), 'Tracking.'], warnings: [arr(ref('Label')), 'To show.'] },
    errors: ['not_found', 'capability_denied', 'adapter_unavailable', 'bad_request'],
  },
  'session.outbox': {
    group: 'sessions', scope: 'read',
    doc: 'What Shelltown still holds for a session: messages queued, pasted without evidence yet, or not delivered (`OutboxItem`), oldest first. Changes arrive through `outbox.updated`.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: { items: [arr(ref('OutboxItem')), 'Oldest first. Empty when nothing is held.'] },
    errors: ['not_found'],
  },
  'session.discardSend': {
    group: 'sessions', scope: 'chat',
    doc: 'Forgets a message of the outbox. A queued one is taken out of the queue and will not be pasted; a pasted one cannot be taken back from the CLI, only forgotten here.',
    params: { sessionId: [ref('SessionId'), 'Session.'], messageId: [ref('MessageId'), 'Message of the outbox.'] },
    result: {},
    errors: ['not_found'],
  },
  'session.send': {
    group: 'sessions', scope: 'chat',
    doc: 'Sends a message to a session. The path depends on `capabilities.canReply.modes`.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      clientMessageId: [str({ minLength: 8, maxLength: 64 }), 'Idempotency key: a new attempt after a disconnection sends nothing again to the agent.'],
      text: [str({ maxLength: 1048576 }), 'Text. `/…` commands go through as they are.'],
      'attachments?': [arr(ref('MediaId')), 'Media sent through `media.put`.'],
    },
    result: {
      messageId: [ref('MessageId'), 'Message created.'],
      delivery: [ref('Delivery'), 'Initial tracking.'],
      warnings: [arr(ref('Label')), 'To show.'],
    },
    rules: [
      '`direct`: the session has a process of Shelltown\'s: the message goes to it (see `hosted`).',
      "`takeover` (decision 0025): the session was started in Claude Desktop or a terminal and has no process any more. The engine continues it in a process Shelltown drives (the same code as `session.resume`: `claude --resume`, the mode of a resume, user settings only unless the folder is an approved repository root) and writes the message as a real user turn, the person's own. It refuses with `two_writers` while another application still has a process. From then on the session is `claude-spawned`.",
      "`hosted` (decision 0030): the session runs as the provider's interactive CLI in a pseudo-terminal of the engine (every session started or continued from Shelltown). The engine **queues** the text on its side and, only when the CLI shows an empty prompt with no dialog, no open permission request and (Claude Code) a state that is not busy, pastes it as one bracketed paste and presses Enter once. The result is `queued` while it waits and `started` once the pasting has been confirmed by evidence (the `UserPromptSubmit` hook, or the user line in the transcript or rollout); it is never confirmed by pressing Enter again. A message that starts with `/`, `!` or `#` is pasted as the person typed it and confirmed by the prompt emptying. While it is not confirmed the message is in the session's outbox (`session.outbox`, `outbox.updated`); one that cannot be delivered (the session ended, the CLI never became idle, Shelltown quit) stays there as `failed`, with its text; nothing is sent twice.",
      "No cross-session mailbox: a session started in Claude Desktop or a terminal that still has a process refuses `session.send` (`capability_denied`, `cap.reply.elsewhere`). The way is \"Continue in Shelltown\" (`takeover`) once nothing else has a process on it: the conversation is then resumed in Shelltown's own terminal.",
      'Attachments (images, a hosted Claude Code only): the engine copies each media into a private folder of the session and pastes its path after the text, as the CLI takes a dropped image.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'too_large', 'adapter_unavailable', 'provider_error', 'rate_limited'],
  },
  'session.stop': {
    group: 'sessions', scope: 'chat',
    doc: 'Stops the current turn or ends the session, depending on `capabilities.canStop.modes`. On a conversation held by another application (Claude Desktop, a terminal, VS Code: `canResume` says `cap.resume.elsewhere`), `terminate` ends that application\'s Claude Code, the page\'s "Continue here now" once the person confirmed it, so that the conversation can continue here; only a Claude Code of this user (its executable named `claude`, or a version of the native installer), otherwise `capability_denied` (`cap.stop.terminal`).',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      mode: [en('interrupt', 'terminate'), '`interrupt`: the turn, the session stays usable. `terminate`: the session, or the other application\'s Claude Code that holds it.'],
      'cancelQueued?': [bool, 'Also removes the queued messages (`interrupt`).'],
    },
    result: {
      status: [en('requested', 'already_stopped'), 'The actual end arrives through `session.updated`.'],
      stillQueued: [arr(ref('MessageId')), 'Messages still queued.'],
    },
    rules: [
      '`interrupt` on a hosted session: the engine writes Escape into its terminal only while a turn runs and no dialog is open (otherwise `already_stopped`: Escape would only clear the person\'s input box). The person\'s queued messages stay in the outbox.',
      '`terminate` on a hosted session: SIGTERM to the CLI, SIGKILL if it does not end. A session started elsewhere is never stopped from Shelltown.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'provider_error'],
  },
  'session.resume': {
    group: 'sessions', scope: 'manage',
    doc: 'Resumes a session without a process. A session started in Claude Desktop or a terminal (`claude-local`) is taken over: it becomes a session Shelltown drives (`claude-spawned`), "Continue in Shelltown".',
    params: { sessionId: [ref('SessionId'), 'Session.'], idempotencyKey: IDEM, 'prompt?': [str({ maxLength: 1048576 }), 'Resume message, sent as the person\'s own.'] },
    result: {
      sessionId: [ref('SessionId'), 'Session resumed, or its copy.'],
      createdCopy: [bool, 'The source created a copy under a new identifier.'],
      copiedFrom: [nul(ref('SessionId')), 'Original session.'],
    },
    rules: [
      'The engine first checks whether the process is alive: `-p --resume` on a live interactive session is not refused by the source and creates two writers (tested). Response: `two_writers`.',
      '`claude attach` is never used to resume or look at a stopped session: it restarts it.',
      'The mode of a resume (Claude Code): `plan` if the conversation was read-only; otherwise the mode Shelltown last launched it in (the engine\'s own record, never the mode read in the transcript, a file the agent can write): `manual` as it is, a wider one only when the default of Settings (`defaults.permissionMode`) covers it there: when the conversation resumes at the approved root of its project\'s repository, or, for `auto` under the `auto` default, wherever a conversation of a project Shelltown launched resumes (never a discussion). A conversation Shelltown launched before it kept that record takes the default at an approved root only (its row cannot tell a handover or one taken over from another application). A conversation taken over from another application (`claude-local`, issue #154) resumes the same way while "Allow skipping permissions" is on: with no record of a launch, in the default, at the approved root of its project\'s repository only, with `--allow-dangerously-skip-permissions` (never a handover\'s conversation or a meeting\'s participant); the mode read in its transcript never counts. `manual` in every other case: a conversation taken over while the switch is off or outside an approved root, a mode the default does not cover. So a resume never widens what the conversation was started with, nor goes beyond the default without the notch: one started in Ask stays in Ask, one started in Auto under an Auto default stays in Auto. One launched in `bypassPermissions` resumes in it while "Allow skipping permissions" applies to it (a conversation of a project Shelltown launched, at the approved root, never a handover or a meeting\'s participant), with `--allow-dangerously-skip-permissions` again; a mode the person switched to inside the terminal is not that record, so the conversation resumes in its launch mode, bypass one Shift+Tab away.',
      'The policy of a resume (Codex, `codex resume`): approval asked (`on-request`) with the sandbox of its last launch by Shelltown (the engine\'s own record, never the preset read in the rollout; Read only stays Read only), or of the settings for a thread with no record. While "Allow skipping permissions" applies to it (a thread of a project at the approved root of its repository, never a handover\'s conversation, a meeting\'s participant or a discussion), the policy of its last launch as it was, Full Access included, and for a thread taken over from Codex itself (issue #154), with no record, the Codex default of Settings, as a new conversation there would start. Codex\'s own permissions picker (`/permissions`) stays the person\'s, in its terminal.',
      'Takeover of an observed session (decision 0025): same launch as any resume, the interactive `claude --resume <uuid>` in the session folder, in a terminal of the engine, in the mode of a resume (below), `--setting-sources user` unless the folder is an approved repository root, permissions through the notch. The refusal while another application has a process is `two_writers`, from the process table, the session files and `claude agents`; if none of them can be read the answer is `adapter_unavailable`, never a guess. Shelltown never stops another application\'s process. The notice `notice.continued_in_shelltown` records the takeover (`session.notice`).',
      'Idempotent: a session Shelltown already drives with a live process answers success without launching anything, when there is no `prompt`.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'two_writers', 'adapter_unavailable', 'provider_error'],
  },
  'session.archive': {
    group: 'sessions', scope: 'manage',
    doc: 'Sends a session to the archive, or brings it back.',
    params: { sessionId: [ref('SessionId'), 'Session.'], archived: [bool, 'True to archive, false to bring back.'] },
    result: { session: [ref('Session'), 'Updated session.'] },
    rules: ['Deletes nothing: the transcript and the history stay. A session that is running: `session_active`.'],
    errors: ['not_found', 'session_active'],
  },
  'session.customize': {
    group: 'sessions', scope: 'manage',
    doc: 'Chooses the role, appearance and desk objects of an agent. Each absent field stays as it is; `null` goes back to the original (for `desk`, the objects drawn from the seed); `desk: []` leaves the desk bare, and it stays bare.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      'role?': [nul(str({ maxLength: 24 })), 'Role. Neutralised; empty or `null`: no role.'],
      'look?': [nul(ref('AgentLook')), 'Appearance. `null`: the one drawn from the seed.'],
      'desk?': [nul(arr(ref('DeskItem'), { maxItems: 3 })), 'Desk objects, no duplicates (`bad_request` otherwise). `null`: the ones drawn from the seed; `[]`: a bare desk.'],
    },
    result: { session: [ref('Session'), 'Updated session.'] },
    rules: [
      'Stored in the engine with the session, read again at the next launch. A demo session keeps its choice in memory, for the duration of the demo.',
      'The appearance indices are bounded (`bad_request` beyond) and the role is neutralised; no colour or free text becomes drawing.',
    ],
    errors: ['bad_request', 'not_found'],
  },
  'session.remoteControl': {
    group: 'sessions', scope: 'manage',
    doc: 'Turns Remote Control on or off for one Claude Code conversation Shelltown runs in its terminal: on, the conversation can be followed and continued from claude.ai/code and the Claude mobile app, as Claude Code\'s own Remote Control allows. The choice is kept for that conversation and wins over the setting `claude.remoteControl` (on by default) at every later launch or resume.',
    params: { sessionId: [ref('SessionId'), 'Session.'], on: [bool, 'Remote Control on or off for this conversation.'] },
    result: {
      session: [ref('Session'), 'Updated session: `remoteControl` says how its CLI runs now.'],
      relaunched: [bool, 'Its CLI was running and was relaunched with the new choice: the same conversation, resumed in place.'],
    },
    rules: [
      'Claude Code in Shelltown\'s terminal only (`claude-spawned`, `discussion`): Codex has no Remote Control (`capability_denied`, `cap.remote_control.codex`), an observed session is another application\'s (`cap.remote_control.observed`), and the demo refuses (`cap.remote_control.demo`).',
      'The CLI takes Remote Control only when it starts (`remoteControlAtStartup` in the settings Shelltown gives it); Shelltown never types `/remote-control`. A conversation whose CLI runs is relaunched in place, and only at rest: an empty prompt, no dialog, nothing queued in its outbox, not in a running meeting. Otherwise `capability_denied` (`cap.remote_control.busy`, `cap.remote_control.meeting`) and nothing changes. The engine ends the CLI (SIGTERM), waits for its end, then resumes the same conversation (`claude --resume`, with the checks and the mode of `session.resume`). The answer comes once that resume is done; a stop or an archive of the session meanwhile cancels it (`cancelled`), and the CLI stays ended.',
      'A conversation with no process only records the choice: its next resume uses it.',
      'Off means Shelltown does not ask for it. The person\'s own Claude Code setting ("Enable Remote Control for all sessions", `remoteControlAtStartup`) still applies inside the CLI.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'two_writers', 'adapter_unavailable', 'provider_error', 'cancelled'],
  },
  'session.rename': {
    group: 'sessions', scope: 'manage',
    doc: 'Renames a session.',
    params: { sessionId: [ref('SessionId'), 'Session.'], title: [str({ minLength: 1, maxLength: 200 }), 'Title.'] },
    result: { session: [ref('Session'), 'Updated session.'] },
    rules: ['Driven session: `rename_session`. Otherwise, the title stays specific to Shelltown.'],
    errors: ['bad_request', 'not_found'],
  },

  // Transcripts
  'transcript.page': {
    group: 'transcript', scope: 'read',
    doc: 'Reads a page of messages. Without a cursor: the end of the conversation.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      'subagentId?': [str({ maxLength: 120 }), 'Conversation of a subagent.'],
      'cursor?': [CURSOR, 'Cursor received in a page.'],
      'direction?': [en('older', 'newer'), '`older` by default.'],
      'around?': [ref('MessageId'), 'Centres the page on this message (search).'],
      'limit?': [int({ minimum: 1, maximum: 200 }), '50 by default.'],
    },
    result: {
      messages: [arr(ref('Message')), 'By increasing `ordinal`. The engine also cuts the page at `maxFrameBytes`.'],
      olderCursor: [nul(CURSOR), 'Null at the start.'],
      newerCursor: [nul(CURSOR), 'Null at the end.'],
      total: [int(), 'Messages known.'],
      headRev: [ref('Seq'), 'Last `rev` of this session.'],
    },
    rules: ['Reading comes from the engine database, never from a re-read of the transcript.'],
    errors: ['bad_request', 'not_found', 'capability_denied'],
  },
  'session.changes': {
    group: 'transcript', scope: 'read',
    doc: 'What a session changed and verified: one entry per modified file, with the combined change of its successive calls, and the commands that look like checks with their outcome.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: {
      files: [arr(ref('ChangedFile'), { maxItems: 200 }), 'In the order of the first call that touched each file.'],
      checks: [arr(ref('CheckRun'), { maxItems: 60 }), 'The most recent checks, oldest first.'],
      filesOmitted: [int(), 'Modified files beyond the 200 kept.'],
      checksOmitted: [int(), 'Checks older than the 60 kept.'],
      partial: [bool, 'The session has more tool calls than were read (the most recent 20,000): older changes and checks are not in the answer.'],
      pullRequests: [arr(ref('PullRequestLink'), { maxItems: 20 }), 'Pull request addresses the session printed, most recent first, existing pull requests before "create" addresses (issue #38, no network).'],
      headRev: [ref('Seq'), 'Last `rev` of the session when this was built: a client compares it to refresh.'],
    },
    rules: [
      'Built by the engine from the messages it already holds (tool calls that succeeded, subagents included), never from the disk and never by running `git`. Codex: its file changes, when the source gives them.',
      'Pull request addresses come from the results of `gh` and `git push` commands only (host `github.com`, owner, repository and number strictly validated), in the same bounded scan.',
      'Every path is relative (`PathRef`). The text is the one of the chat: neutralised, secrets masked, shown as text.',
      'The answer is bounded: 200 files, 60 checks, and a budget of text for the hunks (a file past the budget keeps its counts and has `truncated` set and no hunks).',
    ],
    errors: ['not_found', 'capability_denied'],
  },
  'session.deliverables': {
    group: 'transcript', scope: 'read',
    doc: 'The files a session produced that a person reads or opens (documents, web pages, images), with their successive versions and, when the transcript has it, the content of each version.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: {
      deliverables: [arr(ref('Deliverable'), { maxItems: 100 }), 'Most recently written first.'],
      omitted: [int(), 'Deliverables beyond the 100 kept.'],
      partial: [bool, 'The session has more tool calls than were read (the most recent 20,000).'],
      headRev: [ref('Seq'), 'Last `rev` of the session when this was built: a client compares it to refresh.'],
    },
    rules: [
      'Built by the engine from the messages it already holds, like `session.changes`: tool calls that succeeded (`Write`, and Codex `add`; an `Edit` of a file already produced adds a version without content), never from the disk and never by running `git`.',
      'A file is a deliverable by its extension and its place (hidden folders, `node_modules`, build outputs and package manifests are not); a file made by a shell command is not seen.',
      'An artifact is a successful `Artifact` call that publishes (no `action`, or `publish`; not an asset upload) whose result holds a link that passes the strict check, other than the links its input names (`type_url`, `from_url`, files copied from another artifact). Publishing the same link again adds a version (title of the latest); `action: delete` of that link removes it. The page is never fetched: nothing but the transcript is read.',
      'Texts: at most 20 versions per deliverable and a budget of text per answer (the latest versions first).',
    ],
    errors: ['not_found', 'capability_denied'],
  },
  'project.deliverables': {
    group: 'world', scope: 'read',
    doc: 'The deliverables of all the sessions of a project, most recently written first. A list: no text (use `session.deliverables` for the preview).',
    params: { projectId: [ref('ProjectId'), 'Project.'] },
    result: {
      items: [arr(ref('ProjectDeliverable'), { maxItems: 200 }), 'Most recently written first.'],
      omitted: [int(), 'Deliverables beyond the 200 kept.'],
      sessionsRead: [int(), 'Sessions read.'],
      sessionsOmitted: [int(), 'Older sessions of the project that were not read (the 60 most recent are).'],
    },
    errors: ['not_found'],
  },
  'transcript.subscribe': {
    group: 'transcript', scope: 'read',
    doc: 'Subscribes to the messages of a session (the feed that refreshes Changes and deliverables): `message.upserted` is sent only to subscribers. 100 sessions therefore do not flood the world.',
    params: { sessionId: [ref('SessionId'), 'Session.'], 'sinceRev?': [ref('Seq'), 'Last known `rev`, after a reconnection.'] },
    result: {
      headRev: [ref('Seq'), 'Last `rev`. Every following event has a greater `rev`.'],
      changed: [arr(ref('Message')), 'Messages modified since `sinceRev`.'],
      resyncRequired: [bool, 'Too many changes: re-read through `transcript.page`.'],
    },
    errors: ['not_found', 'capability_denied', 'too_large'],
  },
  'transcript.unsubscribe': {
    group: 'transcript', scope: 'read',
    doc: 'Ends the subscription. It also ends with the connection.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: {},
    errors: ['not_found'],
  },
  'journal.subscribe': {
    group: 'transcript', scope: 'read',
    doc: 'Opens the raw journal of a session: the latest lines, then `journal.entry` as it goes.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: {
      entries: [arr(ref('JournalEntry')), 'The lines kept, from the oldest to the most recent.'],
      dropped: [int(), 'Older lines already forgotten (the journal keeps the last 500).'],
    },
    rules: [
      'The journal lives in the memory of the engine: nothing is written to disk, it empties with the session or when the engine stops. It fills even when nobody is looking at it; only sending waits for a subscriber.',
      'A gap in the `id`s received (stream faster than the connection) is filled by calling `journal.subscribe` again.',
    ],
    errors: ['not_found', 'capability_denied'],
  },
  'journal.unsubscribe': {
    group: 'transcript', scope: 'read',
    doc: 'Closes the raw journal. It also ends with the connection.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: {},
    errors: ['not_found'],
  },
  search: {
    group: 'transcript', scope: 'read',
    doc: 'Full-text search in the history, and direct jump to an agent (⌘K).',
    params: {
      query: [str({ minLength: 1, maxLength: 500 }), 'Text searched. Never interpreted as an expression.'],
      'scope?': [obj({ 'sessionId?': [ref('SessionId'), 'Limit.'], 'projectId?': [ref('ProjectId'), 'Limit.'] }), 'Scope.'],
      'kinds?': [arr(en('session', 'message', 'room', 'project')), 'All by default.'],
      'cursor?': [CURSOR, 'Next page.'],
      'limit?': [int({ minimum: 1, maximum: 100 }), '20 by default.'],
    },
    result: {
      hits: [arr(ref('SearchHit')), 'Results.'],
      nextCursor: [nul(CURSOR), 'Next page.'],
      indexing: [bool, 'The index has not read everything yet: the result may be incomplete.'],
    },
    errors: ['bad_request', 'cancelled'],
  },

  // Terminal
  'terminal.subscribe': {
    group: 'terminal', scope: 'terminal',
    doc: 'Opens the live screen of a session Shelltown hosts (`TerminalInfo.hosted`) while its CLI runs, or of a shell of the tools\' dock (`shell.open`): `readOnly` is false and `terminal.input` is accepted. A session without a process here has no screen (`capability_denied`, `term.no_screen`): the page shows a placard instead, never a copy of the log.',
    params: {
      'sessionId?': [ref('SessionId'), 'Session. Exactly one of `sessionId` and `shellId` (`bad_request` otherwise).'],
      'shellId?': [ref('ShellId'), 'A shell this connection opened (`not_found` for any other).'],
      'sinceFrame?': [int(), 'Last `n` received, if the view reopens.'],
      'cols?': [int({ minimum: 20, maximum: 400 }), 'Size of the view, for a hosted session: the pseudo-terminal is resized to it (the CLI redraws).'],
      'rows?': [int({ minimum: 5, maximum: 200 }), 'Size of the view, for a hosted session.'],
    },
    result: {
      subscriptionId: [ref('SubscriptionId'), 'Subscription.'],
      level: [ref('TerminalLevel'), 'Level obtained.'],
      readOnly: [bool, 'False: the live screen of a hosted CLI takes `terminal.input` and `terminal.resize`.'],
      notice: [nul(ref('Label')), 'Limit to display.'],
      grid: [nul(obj({ cols: [int({ minimum: 1 }), 'Columns.'], rows: [int({ minimum: 1 }), 'Rows.'] })), 'Size of the pseudo-terminal.'],
      lastFrame: [int(), 'Number of the last frame included.'],
    },
    rules: [
      '`live_screen` (hosted session): the first frame of the subscription is a `screen` frame with the last output the engine kept (bounded, already cleaned), so a view that opens late can draw the screen. That frame starts with the private modes the kept output no longer sets (alternate screen, application cursor keys, mouse reporting, bracketed paste, focus, cursor visibility), and the engine makes the CLI draw its whole screen again by itself (the pseudo-terminal is one row shorter for a moment: a full-screen CLI only draws what changes). The page calls `terminal.resize` only when its size differs. Output frames then follow, in order, none dropped; a connection that cannot keep up is reset and resubscribes.',
      'The output is cleaned by the engine before it leaves (see `terminal.frame`). The page\'s emulator must also run with every feature that acts outside the view turned off: clipboard access, link opening, title changes, and automatic replies to queries.',
      'The pseudo-terminal belongs to the engine alone. The page types into it only through `terminal.input`, which drops everything a keyboard and a mouse do not produce. A permission request of a hosted Claude Code session is decided on the notch, not in this view; a Codex approval is shown by the CLI in this view and answered here by the person.',
      'A shell\'s screen is the same live screen, with the same first frame. Every key typed into a shell comes within a second of an input the native host saw (`terminal.input`).',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'rate_limited'],
  },
  'terminal.unsubscribe': {
    group: 'terminal', scope: 'terminal',
    doc: 'Closes the terminal screen.',
    params: { subscriptionId: [ref('SubscriptionId'), 'Subscription.'] },
    result: {},
    errors: ['not_found'],
  },

  'session.openOptions': {
    group: 'sessions', scope: 'local',
    doc: 'The ways of opening the session in another tool, only those that work now for it. Launches nothing.',
    params: { sessionId: [ref('SessionId'), 'Session.'] },
    result: { options: [arr(ref('OpenOption')), 'Empty: nothing to offer.'] },
    rules: ['Reads the known state of the engine (process, source, folder, applications present) without launching a process: the real check is redone by `session.openIn`.'],
    errors: ['not_found'],
  },
  'session.openIn': {
    group: 'sessions', scope: 'local',
    doc: 'Opens the session in Terminal or in Claude Desktop. Acts on the Mac screen: reserved for local connections, and called only on a direct gesture in the main frame, never from a conversation. The client never gives a path or a command: the engine finds the folder and builds the command.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      target: [en('terminal', 'desktop', 'editor'), 'Where. `browser` does not go through here: the client opens `provider.url` through the native links gesture.'],
      way: [en('resume', 'copy', 'folder'), '`resume`: the same session. `copy`: a copy (`terminal` only: `claude --desktop` does not accept `--fork-session`). `folder`: the session folder, in the editor (`editor` only).'],
    },
    result: { target: [en('terminal', 'desktop', 'editor'), 'What was opened.'], way: [en('resume', 'copy', 'folder'), 'How.'] },
    rules: [
      '`resume` is refused (`two_writers`) as long as a live process writes to the session: under Shelltown, the client stops it first; elsewhere (another terminal), only the copy is possible.',
      'Editor (`editor`, `folder`): `open -b <bundle identifier> <folder>`, argument array, application chosen from a closed list (VS Code, Cursor, Zed), only for an approved project (`capability_denied` otherwise: an editor can run the tasks of the folder on opening); the engine never runs `git` on this folder.',
      'Terminal: the application is chosen from a closed list (Terminal, iTerm, Ghostty, Warp, WezTerm, kitty), Terminal if it is missing. A single-use `.command` file (permissions `0700`, it deletes itself on starting) does `cd` into the session folder then runs `claude --resume <id>`; never a shell built from text coming from a conversation. Desktop: `claude --desktop --resume <id>`.',
      'Claude Code only (`claude-local` and `claude-spawned` sessions). Codex sessions and discussions have no option.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'scope_denied', 'two_writers', 'adapter_unavailable', 'provider_error'],
  },

  // World
  'room.rename': {
    group: 'world', scope: 'manage',
    doc: 'Renames a room.',
    params: { roomId: [ref('RoomId'), 'Room.'], name: [str({ minLength: 1, maxLength: 60 }), 'Name, neutralised by the engine.'] },
    result: { room: [ref('Room'), 'Updated room.'] },
    errors: ['bad_request', 'not_found'],
  },
  'room.setTheme': {
    group: 'world', scope: 'manage',
    doc: 'Changes the theme of a room.',
    params: { roomId: [ref('RoomId'), 'Room.'], theme: [ref('ThemeId'), 'Theme.'] },
    result: { room: [ref('Room'), 'Updated room.'] },
    errors: ['bad_request', 'not_found', 'theme_unknown'],
  },
  'meeting.create': {
    group: 'world', scope: 'manage',
    doc: 'Gathers 2 to 4 agents around a topic, Claude Code or Codex each. Shelltown creates the sessions (driven, never more permissive than asking: Claude Code in `manual`; Codex with approvals `on-request` in a `read-only` sandbox, or as a discussion without a project), gives the topic to the first agent and itself relays each final answer to the next agent. Each session keeps its own permissions.',
    params: {
      subject: [str({ minLength: 1, maxLength: 600 }), 'Common topic.'],
      'projectId?': [ref('ProjectId'), 'Project: `claude-spawned` sessions in its folder. Without a project: discussions, without a folder.'],
      agents: [arr(obj({ 'role?': [str({ minLength: 1, maxLength: 60 }), 'Role or name, neutralised.'], 'agent?': [ref('Agent'), 'Its CLI: `claude` by default, or `codex` (`adapter_unavailable` when Codex is turned off or absent).'] }), { minItems: 2, maxItems: 4 }), 'The agents, in speaking order.'],
      'maxTurns?': [int({ minimum: 1, maximum: 24 }), 'Ceiling of speaking turns. 12 by default.'],
      'model?': [str({ maxLength: 80 }), 'Model of the Claude Code sessions (alias or full name). Codex runs its own default.'],
      idempotencyKey: IDEM,
    },
    result: { meeting: [ref('Meeting'), 'Meeting created.'] },
    rules: ['Only one meeting at a time: as long as a meeting is running, creation is refused (`capability_denied`).', 'The ceiling costs: each turn is a full answer from a model, re-read with the whole conversation by the next one.'],
    errors: ['bad_request', 'not_found', 'too_large', 'capability_denied', 'adapter_unavailable', 'provider_error'],
  },
  'meeting.stop': {
    group: 'world', scope: 'manage',
    doc: 'Stops a meeting: interrupts the turns in progress and ends all its sessions. No effect if it is already over.',
    params: { meetingId: [ref('MeetingId'), 'Meeting.'] },
    result: { meeting: [ref('Meeting'), 'Updated meeting.'] },
    errors: ['not_found'],
  },
  'toolstat.sessions': {
    group: 'world', scope: 'read',
    doc: 'Sessions concerned by a toolbar entry.',
    params: { toolId: [ref('ToolId'), 'Entry.'] },
    result: { active: [arr(ref('SessionId')), 'Currently using it.'], recent: [arr(ref('SessionId')), 'Have used it since `since`.'] },
    errors: ['not_found'],
  },
  'project.archive': {
    group: 'world', scope: 'manage',
    doc: 'Archives a whole project, or brings it back: its room and sidebar section go, its conversations go to the archives (one `archivedAt` for all), and it leaves the pickers.',
    params: { projectId: [ref('ProjectId'), 'Project.'], archived: [bool, 'True to archive, false to bring back.'] },
    result: { project: [ref('Project'), 'Updated project.'], moved: [int(), 'Conversations archived, or brought back.'], skipped: [int(), 'Conversations left where they are because a process runs (the client stops the ones that run here first, with the person\'s confirmation; the others run in another application, which Shelltown never stops). Always 0 when bringing back.'] },
    rules: ['Deletes nothing and never writes the CLIs\' own files: archiving only moves Shelltown\'s own records.', 'Bringing back restores the conversations archived with the project and launches no CLI.', 'A demo project: `session_active`, like a demo conversation. A project without a folder (`virtual`): `bad_request`.'],
    errors: ['not_found', 'bad_request', 'session_active'],
  },
  'project.add': {
    group: 'world', scope: 'manage',
    doc: 'Adds a project through a native folder picker. The client never sees the path.',
    params: { idempotencyKey: IDEM },
    result: ref('NeedsGesture'),
    errors: ['not_available', 'rate_limited'],
  },
  'memory.summary': {
    group: 'world', scope: 'read',
    doc: 'Memory counters for all the projects with a folder, for the furniture of each room. Light: no title or text. Changes arrive through `memory.updated`.',
    params: {},
    result: { projects: [arr(ref('MemorySummary')), 'One element per project that has memories.'] },
    errors: [],
  },
  'memory.list': {
    group: 'world', scope: 'read',
    doc: "Reads the memories of a project, Claude then Codex. Read-only: the engine never writes into the Claude folders or the Codex databases. The global Codex memories (consolidation) belong to no project and are not shown.",
    params: { projectId: [ref('ProjectId'), 'Project.'] },
    result: { projectId: [ref('ProjectId'), 'Project.'], providers: [arr(ref('MemoryProvider')), 'Always Claude then Codex.'] },
    rules: ['A project gathers the memory folders of all its known worktrees and working subfolders; `origin.label` says which one.', 'A project without a folder (`virtual`) answers `not_found`.'],
    errors: ['not_found'],
  },
  'capabilities.get': {
    group: 'world', scope: 'read',
    doc: 'Lists what an agent can use: skills, commands, MCP servers and plugins of Claude Code and Codex, where each comes from, and whether the session really loaded it. Read-only: nothing is written, started or connected. Without `projectId` and `sessionId`, only the person\'s own configuration. With a project, the files of its repository too (as `needs_approval` while it is not approved). With a session driven by Shelltown, what the session reported when it started.',
    params: { 'projectId?': [ref('ProjectId'), 'Project. Absent: only the person\'s own configuration.'], 'sessionId?': [ref('SessionId'), 'Session. Absent: nothing is known about a live session. Its project is used when `projectId` is not given.'] },
    result: {
      projectId: [nul(ref('ProjectId')), 'Project actually used.'],
      sessionId: [nul(ref('SessionId')), 'Session actually used.'],
      repoState: [nul(ref('RepoConfig')), 'Review state of the project\'s repository, null without project.'],
      live: [obj({
        known: [bool, 'True when the session reported what it loaded: items are then `loaded` or `not_loaded`.'],
        reason: [nul(en('no_session', 'not_driven', 'not_reported', 'unsupported')), 'Why it is not known. `no_session`: no session was asked about. `not_driven`: Shelltown does not drive this session, so it cannot see what it loaded. `not_reported`: the session has not reported yet. `unsupported`: Codex does not report it. Null when known.'],
      }), 'What is known about the session itself.'],
      providers: [arr(ref('CapabilityProvider')), 'Always Claude then Codex.'],
      items: [arr(ref('CapabilityItem')), 'At most 600, grouped by provider and kind, alphabetical inside.'],
      truncated: [bool, 'There are more than `items`.'],
      otherCommands: [int(), 'Commands the live session reported that are in no file read (built into Claude Code). Counted, not listed.'],
    },
    rules: ['Files are read with bounded, link-refusing reads; `git` is never run and nothing is executed.', 'The files of a repository are read as text only. While the repository is not approved they are listed as `needs_approval` and nothing in them is run.', 'A project without a folder (`virtual`) answers `not_found`.'],
    errors: ['not_found', 'not_available'],
  },
  'managed.read': {
    group: 'world', scope: 'read', doc: 'Read an editable instruction file only. Refuses text requiring redaction or neutralization; configuration values never reach clients.',
    params: { target: [ref('ManagedTarget'), 'Instruction target.'], 'projectId?': [ref('ProjectId'), 'Required for repository files.'] },
    result: { text: [str({maxLength: 131072}), 'Exact editable text.'], digest: [ref('Hex64'), 'Snapshot to send with the edit; prevents overwriting a concurrent editor.'] }, errors: ['not_found', 'not_available', 'bad_request'],
  },
  'managed.propose': {
    group: 'world', scope: 'manage', doc: 'Prepare an instruction edit. Engine shows the exact unified diff on the native channel. No write until its single-use confirmation.',
    params: { target: [ref('ManagedTarget'), 'Instruction target only.'], 'projectId?': [ref('ProjectId'), 'Repository project.'], text: [str({maxLength: 131072}), 'New UTF-8 content.'], digest: [ref('Hex64'), 'Digest returned by managed.read.'] },
    result: ref('NeedsGesture'), errors: ['bad_request', 'not_available', 'not_found'],
  },
  'managed.history': {
    group: 'world', scope: 'read', doc: 'At most eight previous versions of this managed file; no file content.',
    params: { target: [ref('ManagedTarget'), 'File.'], 'projectId?': [ref('ProjectId'), 'Repository project.'] },
    result: { versions: [arr(ref('ManagedBackup')), 'Newest first.'] }, errors: ['bad_request', 'not_found', 'not_available'],
  },
  'managed.restore': {
    group: 'world', scope: 'manage', doc: 'Prepare restoring a previous version, with the same diff, backup, conflict and native confirmation rules as an edit.',
    params: { target: [ref('ManagedTarget'), 'File.'], 'projectId?': [ref('ProjectId'), 'Repository project.'], backupId: [str({pattern: '^[0-9a-f]{24}$'}), 'Version from managed.history.'] },
    result: ref('NeedsGesture'), errors: ['bad_request', 'not_found', 'not_available'],
  },
  'capabilities.set': {
    group: 'world', scope: 'manage', doc: 'Prepare enabling or disabling a listed capability for new sessions in a chosen scope, through managed writes. Unsupported provider shapes are refused.',
    params: { 'projectId?': [ref('ProjectId'), 'Project for project/local scope.'], capabilityId: [str({maxLength: 160}), 'Identifier from capabilities.get, re-resolved by the engine.'], scope: [en('user', 'project', 'local'), 'All sessions, shared project settings, or local project settings.'], enabled: [bool, 'Desired state.'] },
    result: ref('NeedsGesture'), errors: ['bad_request', 'not_found', 'not_available'],
  },
  'knowledge.import': {
    group: 'world', scope: 'manage', doc: 'Ask the native surface to choose a bounded UTF-8 text document. Its private path never comes from or returns to the page. Copy into the notes store; never follow the source.',
    params: { projectId: [ref('ProjectId'), 'Project.'] }, result: ref('NeedsGesture'), errors: ['not_found', 'not_available'],
  },
  'knowledge.get': {
    group: 'world', scope: 'read',
    doc: 'What every session of a project shares. First, the instruction files the agents read on their own (CLAUDE.md, AGENTS.md, rules, imports), with where they come from and who reads them. Then the instructions and reference documents the person added in Shelltown, and what a new Claude Code or Codex session receives of them. Last, which sessions of the project got which version. Read-only.',
    params: { projectId: [ref('ProjectId'), 'Project.'] },
    result: {
      projectId: [ref('ProjectId'), 'Project.'],
      rev: [int(), 'Version of the items: it grows with every change (`knowledge.put`, `knowledge.delete`). A session that received an earlier one is `older`.'],
      repoState: [nul(ref('RepoConfig')), 'Review state of the project\'s repository.'],
      files: [arr(ref('KnowledgeFile'), { maxItems: 120 }), 'Instruction files: the person\'s own, then the project\'s, then imports.'],
      filesTruncated: [bool, 'More files exist than `files` lists.'],
      items: [arr(ref('KnowledgeItem'), { maxItems: 16 }), 'Items of the person, instructions first, then in the order added.'],
      limits: [obj({
        maxItems: [int(), 'Items per project.'],
        maxItemBytes: [int(), 'Bytes per item.'],
        maxTotalBytes: [int(), 'Bytes a new session receives, per agent.'],
      }), 'The limits.'],
      sent: [obj({
        claude: [obj({ items: [int(), 'Items sent.'], bytes: [int(), 'Bytes sent.'] }), 'A new Claude Code session.'],
        codex: [obj({ items: [int(), 'Items sent.'], bytes: [int(), 'Bytes sent.'] }), 'A new Codex session, through the profile: nothing while it is `off` or `changed`, the earlier copy while it is `older`.'],
      }), 'What a new session receives.'],
      codexProfile: [ref('KnowledgeCodexProfile'), 'Whether Codex sessions receive the notes. An item\'s `delivery.codex` says what it adds to the profile.'],
      sessions: [arr(ref('KnowledgeSession'), { maxItems: 60 }), 'Sessions of the project that are not archived, most recent first.'],
    },
    rules: [
      'Files are read with bounded reads that refuse links; `git` is never run and nothing is executed. In a repository no link is followed at any level. The home folder\'s own files may be links that stay in the home folder.',
      'No absolute path in the answer. Imports that leave the project are listed as `outside` and not read.',
      'A project without a folder (`virtual`) answers `not_found`.',
    ],
    errors: ['not_found', 'not_available'],
  },
  'knowledge.file': {
    group: 'world', scope: 'read',
    doc: 'Shows an instruction file for reading. The client gives the id it got from `knowledge.get`, never a path. The text is neutralised and secrets are masked; it is shown as text or inert Markdown, never run.',
    params: { projectId: [ref('ProjectId'), 'Project.'], fileId: [ref('KnowledgeFileId'), 'File, as `knowledge.get` listed it.'] },
    result: {
      file: [ref('KnowledgeFile'), 'The file, as it is now.'],
      text: [str(), 'Its content, neutralised and masked, cut at 32 KiB.'],
      truncated: [bool, 'The file is longer than `text`.'],
      redactions: [int(), 'Secrets masked.'],
    },
    rules: ['The file is found again by the engine from its id; a file that changed, disappeared or turned into a link is `not_found`.'],
    errors: ['not_found', 'not_available'],
  },
  'knowledge.put': {
    group: 'world', scope: 'manage',
    doc: 'Adds an instruction or a reference document to a project, or changes one. Without `itemId` it creates (`kind`, `title` and `text` are then required). Each absent field of a change stays as it is. The text is neutralised and secrets in it are masked. It is kept in Shelltown\'s data folder, never written into the repository or into a Claude or Codex folder.',
    params: {
      projectId: [ref('ProjectId'), 'Project.'],
      'itemId?': [ref('KnowledgeItemId'), 'Absent: creation.'],
      'kind?': [en('instructions', 'reference'), 'Nature.'],
      'title?': [str({ minLength: 1, maxLength: 120 }), 'Title.'],
      'text?': [str({ minLength: 1, maxLength: 40000 }), 'Text. 32 KiB at most once saved.'],
      'enabled?': [bool, 'Send it or not.'],
      'agents?': [en('both', 'claude', 'codex'), 'Who receives it. `both` by default.'],
    },
    result: { item: [ref('KnowledgeItem'), 'The item as saved.'], rev: [int(), 'New version.'] },
    rules: [
      'Only on a direct action of the person in the main frame, never from a conversation: what is saved is given to the agents of this project.',
      'It applies to the sessions started or resumed by Shelltown afterwards. A session that is running keeps what it received when it started (`knowledge.get` says which).',
      '16 items per project, 32 KiB per item (`too_large`). An empty title or text is `bad_request`. A project without a folder answers `not_found`.',
    ],
    errors: ['bad_request', 'not_found', 'too_large'],
  },
  'knowledge.delete': {
    group: 'world', scope: 'manage',
    doc: 'Removes an item of a project from Shelltown\'s data folder. Sessions that already received it keep it until they are resumed.',
    params: { projectId: [ref('ProjectId'), 'Project.'], itemId: [ref('KnowledgeItemId'), 'Item.'] },
    result: { rev: [int(), 'New version.'] },
    errors: ['not_found'],
  },
  'knowledge.context': {
    group: 'world', scope: 'read',
    doc: 'The exact text a new session of an agent receives from the project\'s items, so the person can check it before starting one. Empty when nothing is sent. For Codex it is what the profile gives: the earlier copy while it is `older`, nothing while it is `off` or `changed`.',
    params: { projectId: [ref('ProjectId'), 'Project.'], agent: [en('claude', 'codex'), 'Agent.'] },
    result: {
      agent: [en('claude', 'codex'), 'Agent.'],
      rev: [int(), 'Version it comes from.'],
      text: [str(), 'What is sent: framing sentence, then each item. Neutralised.'],
      bytes: [int(), 'Size of `text`.'],
      items: [int(), 'Items in it.'],
      leftOut: [int(), 'Enabled items for this agent that did not fit in the budget.'],
      delivery: [en('launch', 'profile', 'none'), 'How it reaches the session. `launch`: Claude Code reads it from a file of Shelltown\'s own data folder given at launch. `profile`: Codex reads it from the profile Shelltown names at launch. `none`: nothing is sent.'],
    },
    errors: ['not_found'],
  },
  'knowledge.codexProfile': {
    group: 'world', scope: 'manage',
    doc: 'Gives the project\'s notes to Codex sessions, or stops: prepares writing, updating or removing the Codex profile file of the project in the person\'s Codex folder. The native surface shows the exact file and change; nothing is written before its single-use confirmation.',
    params: {
      projectId: [ref('ProjectId'), 'Project.'],
      enabled: [bool, '`true`: write the notes as they are now (this also updates an `older` or `changed` file). `false`: remove the file.'],
    },
    result: or(ref('NeedsGesture'), obj({
      status: [en('unchanged', 'applied'), '`unchanged`: the file is already as asked; nothing to confirm. `applied`: the demo\'s invented project, whose state changes in memory; no file is ever written for it.'],
      codexProfile: [ref('KnowledgeCodexProfile'), 'The state now.'],
    })),
    rules: [
      'Only on a direct action of the person in the main frame. The content comes from the notes only (`knowledge.context` for Codex shows it), never from the request.',
      'Codex sessions Shelltown starts or resumes afterwards are launched with `-p <name>` while the state is `current` or `older`, never while it is `off` or `changed`, and never for a conversation started without project notes. The notes never go on a command line.',
      'A project without a folder (`virtual`) answers `not_found`. Notes too large for the file answer `too_large`.',
    ],
    errors: ['not_found', 'not_available', 'too_large'],
  },
  'handover.prepare': {
    group: 'sessions', scope: 'read',
    doc: 'Prepares the handover note of a conversation for the other agent, from Shelltown\'s own data: title, project, files changed with their combined change, checks and their outcome, the last request of the person, the agent\'s last reply, what is waiting. Nothing is sent: the person reviews and edits the note first.',
    params: {
      sessionId: [ref('SessionId'), 'The conversation to hand over.'],
      target: [en('claude', 'codex'), 'The agent that continues. Must not be the source\'s own.'],
      'objective?': [str({ maxLength: 2000 }), 'What the next step is, in the person\'s words. Put first in the note, as is.'],
      'sections?': [arr(en('files', 'checks', 'request', 'reply', 'open', 'notes'), { maxItems: 6 }), 'The parts to write; by default every part Shelltown holds something for. The objective and the lines about the conversation are always written.'],
      'worktree?': [bool, 'The new session will have a git worktree of its own: the source is then not working in the same folder, and the note says the new session starts from the last commit.'],
    },
    result: {
      note: [str({ maxLength: 65536 }), 'Markdown. Text taken from the conversation (titles, paths, commands, requests, replies) is quoted in fenced blocks and bounded, never written as an instruction. This is exactly the text that would be sent.'],
      sections: [arr(ref('HandoverSection'), { maxItems: 6 }), 'The parts of the note, whether Shelltown holds anything for each, and whether it is written.'],
      content: [en('conversation', 'rollout', 'title_only'), '`conversation`: from the messages Shelltown holds. `rollout`: from the tail of the thread\'s own log (an observed or hosted Codex thread), bounded and neutralised. `title_only`: nothing could be read: the note has the title and the project only, and says so.'],
      worktreeAvailable: [bool, 'The project is a git repository, so a worktree can be made (an approved repository only; the person is told otherwise).'],
      worktreeNeedsApproval: [bool, 'The repository\'s configuration is not approved yet: a worktree is refused until it is.'],
      sourceAgent: [en('claude', 'codex'), 'Agent of the source.'],
      sourceRunning: [bool, 'The source is working now in the folder the new session will use (a source in a worktree has its own folder): two agents would write in the same folder, and the person must choose.'],
      sourceCanStop: [bool, 'Shelltown drives the source, so it can interrupt it.'],
      startsInProjectFolder: [bool, 'The source works in a worktree: the new session starts in the project folder, not in that worktree.'],
      files: [int(), 'Files changed, as `session.changes` counts them.'],
      checks: [int(), 'Checks listed.'],
      partial: [bool, 'The conversation was longer than what was read (older changes may be missing).'],
    },
    rules: [
      'Reads the messages Shelltown already holds and `session.changes`; never `git`. For a Codex thread Shelltown holds no messages of (observed, or run in a terminal of the engine) it reads only the tail (2 MiB at most) of that thread\'s own log, with a bounded read that refuses links, and says so (`content: rollout`); a thread whose log is not found gives `title_only`.',
      'Refused (`capability_denied`) for a conversation with no project, or when the target is the source\'s own agent.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied'],
  },
  'handover.links': {
    group: 'sessions', scope: 'read',
    doc: 'The handovers a conversation took part in, most recent first, both directions.',
    params: { sessionId: [ref('SessionId'), 'Conversation.'] },
    result: { links: [arr(ref('HandoverLink'), { maxItems: 50 }), 'Links.'] },
    errors: ['not_found'],
  },
  'handover.feedback': {
    group: 'sessions', scope: 'read',
    doc: 'The points of feedback a reviewing conversation left, and the message that hands the chosen ones back to the conversation the work came from (decision 0028). Items come from the reviewer\'s last reply (the items of its lists, or its paragraphs) and from the comments the person left on lines in its Changes view. Each has a state: open, sent (handed back), or resolved (marked by the person). Nothing is sent.',
    params: {
      sessionId: [ref('SessionId'), 'The reviewing conversation.'],
      'itemIds?': [arr(str({ minLength: 1, maxLength: 24 }), { maxItems: 60 }), 'The items to put in `message`; by default every open one.'],
    },
    result: {
      reviewerAgent: [en('claude', 'codex'), 'Agent of the reviewing conversation.'],
      target: [nul(obj({
        sessionId: [ref('SessionId'), 'The conversation the work came from.'],
        agent: [en('claude', 'codex'), 'Its agent.'],
        title: [nul(str(LIMIT_TITLE)), 'Its title.'],
        canTakeMessage: [bool, 'It can take a message now (it runs, or a send resumes it). If not, the person starts a new conversation with the same text.'],
      })), 'The conversation to hand back to: the one the reviewer was handed over from. Null when the reviewer was not handed over from another conversation.'],
      items: [arr(ref('HandbackItem'), { maxItems: 60 }), 'The points, most important order of the reply first, then comments.'],
      message: [str({ maxLength: 65536 }), 'The message exactly as it would be sent, for the chosen items. Quotes are fenced and bounded.'],
      content: [en('conversation', 'rollout', 'title_only'), 'Where the reply was read from, as in `handover.prepare`.'],
      partial: [bool, 'Only the tail of a long conversation was read.'],
    },
    rules: ['Reads what `handover.prepare` reads. Marks nothing.'],
    errors: ['not_found', 'capability_denied'],
  },
  'handover.handBack': {
    group: 'sessions', scope: 'chat',
    doc: 'Sends the reviewed message to the conversation the reviewer was handed over from, as the person\'s own message (to the running conversation, or by resuming it: the same paths as `session.send`), records the link both ways, marks the items `sent` and leaves a notice in both conversations.',
    params: {
      sessionId: [ref('SessionId'), 'The reviewing conversation.'],
      clientMessageId: [str({ minLength: 8, maxLength: 64 }), 'Idempotency key, as `session.send`.'],
      itemIds: [arr(str({ minLength: 1, maxLength: 24 }), { minItems: 1, maxItems: 60 }), 'The items handed back.'],
      text: [str({ maxLength: 1048576 }), 'The message the person reviewed (`handover.feedback`). Sent as is, under the one size limit of a message (`welcome.limits.maxSendBytes`).'],
    },
    result: {
      sessionId: [ref('SessionId'), 'The conversation that received it.'],
      messageId: [ref('MessageId'), 'The message.'],
    },
    rules: [
      'Refused (`capability_denied`, `handover.no_target`) when the reviewer was not handed over from another conversation, or that conversation is gone or cannot take a message: the person then hands over to a new conversation with the same text (`session.create` with `handover`).',
      'Items the person selected are marked `sent` only once the message was accepted.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'two_writers', 'too_large', 'provider_error'],
  },
  'handover.feedbackMark': {
    group: 'sessions', scope: 'chat',
    doc: 'Marks points of feedback settled (`resolved`) or open again. Only the person decides: Shelltown never marks one itself.',
    params: {
      sessionId: [ref('SessionId'), 'The reviewing conversation.'],
      itemIds: [arr(str({ minLength: 1, maxLength: 24 }), { minItems: 1, maxItems: 60 }), 'Items.'],
      state: [en('open', 'resolved'), 'The new state.'],
    },
    result: {},
    errors: ['not_found'],
  },
  'codex.models': {
    group: 'sessions', scope: 'read',
    doc: 'The models and reasoning efforts Codex offers on this machine, read from `codex debug models` (a local command; the answer is cached for a few minutes). Nothing is invented: when Codex is missing or does not answer, `available` is false and the list empty.',
    params: {},
    result: {
      available: [bool, 'Codex answered.'],
      models: [arr(ref('CodexModel'), { maxItems: 40 }), 'The models Codex lists for choosing (not the hidden ones), in its order.'],
      defaultModel: [nul(str({ minLength: 1, maxLength: 120 })), 'The model Codex runs when none is passed: the `model` of the person\'s `~/.codex/config.toml` when it is one of `models`, else the first of `models`; null when the list is empty.'],
      defaultEffort: [nul(str({ maxLength: 40 })), 'The `model_reasoning_effort` of the person\'s `~/.codex/config.toml`, which Codex uses with any model that supports it; null when the file sets none.'],
    },
    errors: [],
  },
  'claude.defaults': {
    group: 'sessions', scope: 'read',
    doc: 'What Claude Code runs when Shelltown passes no model or effort: the `model` and `effortLevel` of the person\'s `~/.claude/settings.json` (issue #113). Read-only, bounded; null for what the file does not set, or sets to a value that is not a model name or an effort Claude Code takes. Nothing is invented: without the file, both are null.',
    params: {},
    result: {
      model: [nul(str({ minLength: 1, maxLength: 120 })), 'The model alias or full name, as written (`opus[1m]`, `claude-sonnet-5-5`…).'],
      effort: [nul(en('low', 'medium', 'high', 'xhigh', 'max')), 'The effort.'],
    },
    errors: [],
  },
  'claude.desktopListing': {
    group: 'settings', scope: 'manage',
    doc: 'Lists Shelltown\'s Claude Code sessions in the Claude app, or stops (issue #103). The app lists only the sessions of its own index (`~/Library/Application Support/Claude/claude-code-sessions/<account>/<org>/local_*.json`). `on: true` asks for the person\'s consent with a native gesture that names that folder; confirmed, `claude.listInDesktop` turns on, the Claude Code sessions Shelltown runs at that moment are listed at once, and from then on each one it starts, and each one it resumes that is not listed yet, gets one new file there (created exclusively, no link followed): its CLI session, folder, title, model and mode. A CLI session already in that folder (any `local_*.json` naming its `cliSessionId`, read without following a link and within bounds) or written during this run is never listed twice. A file of the app\'s own is never changed or removed. `on: false` turns it off at once, without a gesture; the entries already written stay the app\'s.',
    params: { on: [bool, 'True to list, false to stop.'] },
    result: or(ref('NeedsGesture'), obj({ status: [lit('done'), 'Nothing to approve: already on, or turned off.'] })),
    errors: [],
  },
  'project.requestTrust': {
    group: 'world', scope: 'manage',
    doc: 'Requests the review of the configuration of a repository: hooks, `env`, MCP servers, rules. Everything is shown on the native surface.',
    params: { projectId: [ref('ProjectId'), 'Project.'], 'forFileWrites?': [bool, 'Show root approval even when there are no repository settings, to allow managed instruction/configuration writes.'] },
    result: or(ref('NeedsGesture'), obj({ status: [lit('not_needed'), 'Nothing to approve.'] })),
    rules: ['Accepting means moving this repository to `--setting-sources user,project,local`. Each change to these files puts the state back to `changed`.'],
    errors: ['not_found'],
  },
  'protection.request': {
    group: 'world', scope: 'manage',
    doc: 'Requests the installation or removal of the permissions hook. The exact change, the backup and the merge are shown on the native surface.',
    params: { action: [en('install', 'uninstall'), 'Action.'] },
    result: ref('NeedsGesture'),
    errors: ['not_available'],
  },

  // Settings
  'quota.get': {
    group: 'world', scope: 'read',
    doc: 'Reads where the quotas of Claude then Codex stand: the last known state of each provider, with its time. Changes arrive through `quota.updated`.',
    params: {},
    result: { providers: [arr(ref('QuotaProvider')), 'Always Claude then Codex.'] },
    errors: [],
  },
  'settings.get': {
    group: 'settings', scope: 'read',
    doc: 'Reads the settings.',
    params: {},
    result: {
      engine: [ref('Settings'), 'Common to the engine.'],
      principal: [ref('Settings'), 'Specific to the principal.'],
      readOnly: [arr(str()), 'Keys that are read-only here.'],
    },
    errors: [],
  },
  'settings.set': {
    group: 'settings', scope: 'settings',
    doc: 'Writes settings. Only known keys go through. Each value is validated.',
    params: { scope: [en('engine', 'principal'), 'Scope.'], values: [ref('Settings'), 'Keys to change.'] },
    result: {
      applied: [ref('Settings'), 'Values retained.'],
      rejected: [arr(obj({ key: [str(), 'Key.'], reason: [ref('Label'), 'Reason.'] })), 'Keys refused.'],
      gestures: [arr(ref('GestureStatus')), 'Keys waiting for a native gesture: a permissive default for new conversations (`default_mode`).'],
    },
    rules: [
      'A permissive default for new conversations is never applied by this request (issue #73): `defaults.permissionMode` wider than `manual` or `plan` (`acceptEdits`, `auto`, `bypassPermissions`), or a Codex pair with `adapters.codex.approval` `never` or `adapters.codex.sandbox` `danger-full-access` (the two keys are read together, the one left out keeping its value). The engine opens a native gesture instead (`default_mode`, in `gestures`) that says in one sentence what it lets the agent do; confirmed on the notch, the value is written with a seal of the engine\'s signing key and `settings.updated` follows. Without the native surface or the key, nothing is written (`rejected`, `surface.absent`). The value already in place is applied as is, without a gesture. `defaults.allowBypass` `true` ("Allow skipping permissions", issue #143) follows the same rule; `false` is applied at once and applies to the next launches only.',
      'A cautious value is applied at once and drops the seal: going back asks nothing. A permissive value read back without a valid seal (a row another process wrote in the database) counts as the cautious one: `manual`, or `on-request` and `workspace-write` (`read-only` stays), or `defaults.allowBypass` `false`. `auto` is the exception: it is the factory default of `defaults.permissionMode` (Claude Code\'s classifier lets through what it judges safe and asks for the rest, on the notch), read without a seal; a person who narrowed it widens it again with the gesture.',
    ],
    errors: ['bad_request', 'scope_denied'],
  },
  'mcp.status': {
    group: 'settings', scope: 'read',
    doc: 'Where Shelltown\'s MCP server stands with Claude Code and Codex. With `read`, the engine reads the CLIs\' configuration files (`.claude.json`, `.codex/config.toml`) off its thread and answers at once with what it knows and `reading`; `mcp.updated` brings what the files say. A read that ended less than two seconds ago is not made again (a pane that redraws on `mcp.updated` does not read in a loop). It never runs a CLI to know it: `claude mcp get` starts the command the entry names. Without `read` (the first-launch card), nothing is read.',
    params: { 'read?': [bool, 'Read the configuration files now (Settings\' Claude Code or Codex pane).'] },
    result: { status: [ref('McpStatus'), 'State.'] },
    errors: [],
  },
  'mcp.connect': {
    group: 'settings', scope: 'manage',
    doc: 'Connects Shelltown\'s MCP server to a CLI, reconnects it (an entry of that name that runs something else), or disconnects it. A native gesture shows the exact command lines and the entry they add to or remove from the CLI\'s user configuration; confirmed with a hardware input, the engine runs the verified CLI off its thread (`claude mcp add --scope user shelltown -- <helper>`, `codex mcp add shelltown -- <helper>`, their `mcp remove`, or `remove` then `add` to reconnect), with the closed environment, a time limit and a bounded output, and `mcp.updated` tells the result. Nothing is registered without the gesture. The confirmed gesture is also the person\'s consent (`McpCli.allowed`): a connection sets it once the CLI succeeds (an entry already in place needs no command), a disconnection clears it at once.',
    params: { agent: [en('claude', 'codex'), 'CLI.'], action: [en('connect', 'disconnect', 'reconnect'), 'Action.'] },
    result: ref('NeedsGesture'),
    rules: ['Disconnecting removes only the entry named `shelltown` from the CLI\'s user configuration.', 'Refused (`not_available`, `mcp.move_app`) while the app runs from a disk image or from a place macOS moved it to (App Translocation): the path registered would vanish.', 'A connection or reconnection is refused while a command of this CLI runs (`mcp.busy`). A disconnection never is: it withdraws the consent at once, no command still running gives it back, and its removal runs after that command.', 'A disconnection needs no usable CLI: with none (not found, not verified, Codex turned off) and the consent on, its gesture runs nothing and withdraws the consent alone; the entry stays. With neither, it is refused.'],
    errors: ['adapter_unavailable', 'not_available'],
  },
  'mcp.setup': {
    group: 'settings', scope: 'manage',
    doc: 'Starts a discussion (Shelltown\'s own folder, no project) where the CLI walks the person through the comfort settings with Shelltown\'s MCP server, given for this session only: `--strict-mcp-config --mcp-config` for Claude Code, `-c mcp_servers.shelltown=…` for Codex. Nothing is registered. Its first message is composed by the engine in the person\'s language and pasted at the idle prompt, as for any discussion. Shelltown\'s four tools are allowed in advance for this session only (`--allowedTools` for Claude Code; `enabled_tools` and `approval_mode = "approve"` on each of them for Codex): a change applies without a question, with its notice and Undo (seen with Claude Code 2.1.292 and Codex 0.167.1). Codex has no strict flag: the person\'s own MCP servers stay loaded in that session, and their tools ask as Codex\'s own settings say. While the session is alive, the engine serves the helper\'s calls even if the person never connected it.',
    params: { agent: [en('claude', 'codex'), 'CLI.'], idempotencyKey: [str({ minLength: 8, maxLength: 60 }), 'Same key: same session, no new launch.'] },
    result: { session: [ref('Session'), 'The discussion.'] },
    rules: ['Refused while the demo runs (a real session would start), unless the test build\'s CLI is the bench of `tools/cc-probe`.'],
    errors: ['adapter_unavailable', 'not_available', 'bad_request'],
  },

  'sound.play': {
    group: 'native', scope: 'manage',
    doc: 'Routes a cue from the main page to the native sound player. No decision, file, path or arbitrary audio. The helper applies the master switch, volume, category choices, foreground, Focus when shared, and shared rate limit. A preview is only requested on a direct Settings button action; it bypasses category and attention suppression, never master mute or system mute.',
    params: { name: [ref('SoundCue'), 'Cue.'], looking: [bool, 'The page is showing the relevant conversation.'], preview: [bool, 'Explicit preview in Settings.'] },
    result: { routed: [bool, 'Handed to the helper; not a claim that audio was audible.'] },
    errors: ['bad_request', 'scope_denied'],
  },

  // Permissions and gestures
  'permission.openSurface': {
    group: 'native', scope: 'local',
    doc: 'Asks the native surface to show a request. **That is all a client can do with a permission.** No decision request exists on this channel.',
    params: { 'permissionId?': [ref('PermissionId'), 'Request to show. Absent: the first in the queue.'] },
    result: { opened: [bool, 'The surface received the order.'], reason: [nul(ref('Label')), 'For example surface absent, or screen locked.'] },
    errors: ['not_found', 'scope_denied'],
  },
  'gesture.cancel': {
    group: 'native', scope: 'manage',
    doc: 'Cancels a pending gesture, requested by this principal.',
    params: { gestureId: [ref('GestureId'), 'Gesture.'] },
    result: { gesture: [ref('GestureStatus'), 'Final state.'] },
    errors: ['not_found'],
  },

  // Media and files
  'media.get': {
    group: 'media', scope: 'media',
    doc: 'Reads a media, in chunks. Works on all transports.',
    params: { mediaId: [ref('MediaId'), 'Media.'], 'offset?': [int(), 'Start, in bytes.'], 'length?': [int({ minimum: 1 }), 'At most `limits.mediaChunkBytes`.'] },
    result: {
      media: [ref('MediaRef'), 'Description.'],
      offset: [int(), 'Start of this chunk.'],
      data: [str(), 'Bytes in Base64 (RFC 4648).'],
      eof: [bool, 'Last chunk.'],
    },
    errors: ['not_found', 'media_expired', 'media_refused', 'too_large'],
  },
  'media.put': {
    group: 'media', scope: 'media',
    doc: 'Sends an attachment, in chunks. The client reads the file itself (drag and drop) and sends only bytes: it never designates a path.',
    params: {
      'uploadId?': [str({ maxLength: 64 }), 'Received with the first chunk.'],
      name: [str({ minLength: 1, maxLength: 255 }), 'Name, without folder. Neutralised.'],
      mime: [str({ maxLength: 100 }), 'Announced type, checked by the engine.'],
      size: [int(), 'Total size.'],
      offset: [int(), 'Position of this chunk.'],
      data: [str(), 'Bytes in Base64.'],
      final: [bool, 'Last chunk.'],
      'sha256?': [ref('Hex64'), 'Digest, verified at the end.'],
    },
    result: {
      uploadId: [str(), 'To be passed again with the next chunk.'],
      received: [int(), 'Bytes received.'],
      media: [nul(ref('MediaRef')), 'Filled after the last chunk.'],
    },
    errors: ['bad_request', 'too_large', 'media_refused', 'rate_limited'],
  },
  'fs.reveal': {
    group: 'media', scope: 'local',
    doc: '"Show in Finder". Takes a reference given by the engine, never a path.',
    params: { ref: [ref('PathRefId'), 'Reference.'] },
    result: { revealed: [bool, 'Done.'] },
    errors: ['not_found', 'scope_denied'],
  },  'deliverable.open': {
    group: 'media', scope: 'local',
    doc: 'Opens a deliverable in the application chosen by the Mac, or shows it in Finder; an artifact opens in the default browser. Acts on the Mac screen: reserved for local connections, and called only on a direct gesture in the main frame. The client never gives a path or a link: it gives a session and a deliverable id.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      deliverableId: [ref('DeliverableId'), 'Deliverable, as `session.deliverables` returned it.'],
      action: [en('open', 'reveal'), '`open`: default application (refused for formats that run code when opened: web pages and SVG), or the browser for an artifact. `reveal`: Finder, selecting the file; nothing is run (`bad_request` for an artifact).'],
    },
    result: { done: [bool, 'The Mac was asked.'] },
    rules: [
      'The engine finds the file itself: the relative path of a deliverable the transcript says the session wrote, under the project folder. Absolute paths, `..`, hidden folders, links that leave the folder, non-regular files and files over 512 MiB are refused (`not_found`). It never runs `git` there.',
      'An artifact: the engine finds its link again in the transcript and checks it again with the same strict rule (`https`, host `claude.ai` exactly, `/artifact/<id>` or `/code/artifact/<id>`), then runs `/usr/bin/open <link>` (a demo\'s artifact: `not_found`). Shelltown never shows the page itself: it runs its own scripts.',
      '`open -R` or `open` with an argument array, no shell, allow-listed environment. Not more than one open every 1.5 seconds (`rate_limited`).',
      '`open` is also refused (`capability_denied`) for a file that chooses its own application (an extended attribute outside a short allow-list: "Open with", resource fork, Finder information), and for a file with more than one name (`not_found`).',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'scope_denied', 'rate_limited', 'provider_error'],
  },
  'pullRequest.open': {
    group: 'media', scope: 'local',
    doc: 'Opens a pull request address the session printed in the browser. Acts on the Mac screen: reserved for local connections, and called only on a direct gesture in the main frame. The client never gives an address: it gives a session, an owner, a repository and a number (or a branch), which the engine finds again in the transcript.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      owner: [str({ maxLength: 39 }), 'Owner, as `session.changes` returned it.'],
      repo: [str({ maxLength: 100 }), 'Repository, as returned.'],
      'number?': [int({ minimum: 1 }), 'Number of an existing pull request. Exactly one of `number` and `branch`.'],
      'branch?': [str({ maxLength: 200 }), 'Branch of a "create a pull request" address.'],
    },
    result: { done: [bool, 'The Mac was asked.'] },
    rules: [
      'The engine validates the parts again (owner, repository, number or branch), checks that the session printed this address (`not_found` otherwise), and rebuilds `https://github.com/<owner>/<repo>/pull/<number>` (or `/pull/new/<branch>`) itself. It runs `/usr/bin/open <address>` with an argument array, no shell, allow-listed environment, not more than one open every 1.5 seconds (`rate_limited`).',
    ],
    errors: ['bad_request', 'not_found', 'scope_denied', 'rate_limited', 'provider_error'],
  },
  'pullRequest.status': {
    group: 'media', scope: 'local',
    doc: 'State of a pull request the session printed, read with the person\'s own `gh` (issue #38, option B). Local connections only. Nothing is read unless the person allowed it for the project through a native gesture (`project.requestGhAccess`). The answer is the cache; a read starts in the background when there is none or the last attempt is older than 30 seconds (opening the panel, the Refresh button), and the client asks again until `pending` is false.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      owner: [str({ maxLength: 39 }), 'Owner, as `session.changes` returned it.'],
      repo: [str({ maxLength: 100 }), 'Repository, as returned.'],
      number: [int({ minimum: 1 }), 'Number of the pull request.'],
    },
    result: {
      access: [en('granted', 'not_granted', 'unavailable'), '`granted`: the project allows it. `not_granted`: ask for the gesture. `unavailable`: no project folder on this Mac, or the session is not one that can be read.'],
      pending: [bool, 'A read is running.'],
      fetchedAt: [nul(ref('Timestamp')), 'When the answer in `pullRequest` was read; null if never.'],
      nextRefreshAt: [nul(ref('Timestamp')), 'Earliest time a new read is accepted.'],
      error: [nul(ref('Label')), 'Why the last read failed, in plain words (`gh` missing, not signed in, no network, rate limit, not found, unreadable). The last good answer, if any, stays in `pullRequest`.'],
      pullRequest: [nul(ref('PullRequestInfo')), 'The last good answer.'],
    },
    rules: [
      'The engine checks that the session printed this pull request, and that the project of the session is allowed, at every call. A demo session gets a simulated answer and runs nothing.',
      '`gh pr view <number> --repo github.com/<owner>/<repo> --json …`, argument array, `gh` found in the usual folders and validated like `claude` and `codex`, allow-listed environment (the home folder for `gh`\'s own configuration; no token is ever passed or read by Shelltown), working folder = the engine data folder (never the repository), 20-second timeout, 2 MiB of output, one read at a time. Nothing is ever written to GitHub.',
      'Everything in the answer is hostile text from GitHub: neutralised, secrets masked, cut and counted.',
    ],
    errors: ['bad_request', 'not_found', 'scope_denied'],
  },
  'project.requestGhAccess': {
    group: 'world', scope: 'manage',
    doc: 'Allows or forbids Shelltown to read the pull requests of a project with the person\'s `gh` account (issue #38). Allowing is shown on the native surface and needs the person\'s confirmation; forbidding is immediate.',
    params: {
      projectId: [ref('ProjectId'), 'Project.'],
      enabled: [bool, '`true`: ask for the permission. `false`: withdraw it.'],
    },
    result: or(ref('NeedsGesture'), obj({ status: [lit('applied'), 'Done.'], enabled: [bool, 'The state now.'] })),
    rules: [
      'The permission is a record bound to the project and sealed with the engine\'s signing key, like the approval of a repository configuration; a line written to the database by another process is not a permission. `Project.ghRead` reflects it.',
      'It only allows `gh pr view` with the fixed arguments of `pullRequest.status`: no merge, comment, approval or other call.',
    ],
    errors: ['not_found', 'not_available'],
  },
  'deliverable.read': {
    group: 'media', scope: 'media',
    doc: 'Reads an image deliverable as it is on the disk now, in chunks, so that the conversation can show it. The client never gives a path: it gives a session and a deliverable id.',
    params: {
      sessionId: [ref('SessionId'), 'Session.'],
      deliverableId: [ref('DeliverableId'), 'Deliverable, as `session.deliverables` returned it.'],
      'offset?': [int(), 'Start, in bytes.'],
    },
    result: {
      mime: [en('image/png', 'image/jpeg', 'image/gif', 'image/webp'), 'Type, from the extension, checked against the first bytes of the file.'],
      size: [int(), 'Size of the file, in bytes.'],
      offset: [int(), 'Start of this chunk.'],
      data: [str(), 'Bytes in Base64 (RFC 4648), at most `limits.mediaChunkBytes`.'],
      eof: [bool, 'Last chunk.'],
    },
    rules: [
      'Images only (PNG, JPEG, GIF, WebP; never SVG, which is text that can carry scripts). The file is found as for `deliverable.open` (same confinement) and must start with the signature of its format (`capability_denied` otherwise).',
      'At most 16 MiB (`capability_denied`, `deliverable.too_big`): a preview, not a transfer. The disk only has the latest version: older versions are not shown. An offset past the end is `bad_request` in a demo and an empty last chunk otherwise.',
      'Demo sessions: a picture drawn by the engine, never a file.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied'],
  },


  // Demo, diagnostics, connection
  'demo.start': {
    group: 'misc', scope: 'demo',
    doc: 'Starts a demo mode scenario. All its sessions have `source: demo`.',
    params: { scenario: [str({ pattern: '^[a-z0-9-]{1,64}$' }), 'Name, for example `load-100-30`.'], 'seed?': [int(), 'Seed.'], 'speed?': [num({ minimum: 0 }), '1 by default.'] },
    result: { demo: [ref('DemoStatus'), 'State.'] },
    errors: ['bad_request', 'not_found'],
  },
  'demo.stop': {
    group: 'misc', scope: 'demo',
    doc: 'Stops the simulation. Its sessions leave the world.',
    params: {},
    result: { demo: [ref('DemoStatus'), 'State.'] },
    errors: [],
  },
  'setup.get': {
    group: 'misc', scope: 'read',
    doc: 'Reads the installation: tools found and their version, `PATH` of launched sessions, Node folders spotted.',
    params: {},
    result: { setup: [ref('SetupInfo'), 'Installation.'] },
    errors: [],
  },
  'setup.propose': {
    group: 'misc', scope: 'settings',
    doc: 'Proposes to change the paths of `claude` and `codex`, or the folders added to the `PATH` of sessions. Nothing changes before the native gesture, which shows the exact paths.',
    params: {
      'claudePath?': [str({ maxLength: 1024 }), 'Path typed by the person; empty: automatic search. Absent: unchanged.'],
      'codexPath?': [str({ maxLength: 1024 }), 'Same for `codex`.'],
      'extraPath?': [arr(str({ maxLength: 1024 }), { maxItems: 8 }), 'Complete list wanted, in order: `dir_…` identifiers already known or typed paths. Absent: unchanged.'],
      'envSet?': [arr(ref('SetupEnvSet'), { maxItems: 16 }), 'Environment variables to add or replace (16 at most in all).'],
      'envRemove?': [arr(str({ maxLength: 64 }), { maxItems: 16 }), 'Names of the variables to remove.'],
    },
    result: ref('NeedsGesture'),
    rules: [
      'A tool path is absolute, an ordinary executable file, not writable by other users or by its group, owned by the user or by root.',
      'A folder added is absolute, exists, has no `:`, is not writable by others or by its group, and is owned by the user or by root.',
      'Closed list of names allowed, everything else is refused with a readable reason: `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` (any case), `NODE_EXTRA_CA_CERTS`, `CLAUDE_CODE_MAX_OUTPUT_TOKENS`, `MAX_THINKING_TOKENS`, `BASH_DEFAULT_TIMEOUT_MS`, `BASH_MAX_TIMEOUT_MS`, `MCP_TIMEOUT`, `MCP_TOOL_TIMEOUT`.',
      'After the gesture, the engine revalidates the file, binds it to the one that was shown (device, inode, date, size), then reads, outside its loop, the signature of `claude` and the version of the tool before retaining it; a refusal can be read in `setup.get` (`refusal`).',
      'Environment values are never returned or logged; the native gesture, the only surface that shows them, displays each variable added, modified or removed with its value.',
      'Sessions already launched keep their environment; the following ones take the new one.',
    ],
    errors: ['bad_request', 'not_available'],
  },
  'diag.stats': {
    group: 'misc', scope: 'diag',
    doc: 'Internal counters of the engine, for performance measurements.',
    params: {},
    result: { stats: [ref('DiagStats'), 'Counters.'] },
    errors: [],
  },
  'client.setVisibility': {
    group: 'misc', scope: 'read',
    doc: 'Tells the engine that this interface is hidden or back. Hidden: no more `event` or `stream` for this connection, only `heartbeat`. A hidden page is therefore not woken up by 100 sessions at work. Back: the engine catches up as on a resume.',
    params: { visible: [bool, 'True if the interface is visible.'] },
    result: { seq: [ref('Seq'), 'Last number sent to this connection.'] },
    rules: [
      'Back: the missing events, or `sync.reset` then `snapshot`, then `synced`. Subscriptions stay open: `transcript.subscribe` with `sinceRev` is needed only if a `sync.reset` took place.',
      'Applies only to this connection. The native helper stays served: it is the one that shows the requests when the window is closed.',
    ],
    errors: [],
  },
  'host.input': {
    group: 'misc', scope: 'local',
    doc: 'An input reached the main window\'s page through AppKit, as the native host saw it: a key (from any source: a keyboard, the Accessibility Keyboard, Voice Control, a posted event), a click, a drag with a button held or a turn of the wheel (a full-screen CLI such as Claude Code\'s `tui: fullscreen` takes the mouse: a click picks a dialog\'s option, a drag selects text, the wheel scrolls its transcript; a pointer that only moves counts for nothing), text the input system inserted (dictation, an input method, the Character Viewer), or a menu, context-menu or Services action while the page has the focus. Only accepted on the dedicated inherited host connection. Nothing about the input but its kind: no character, no key, no text, no position.',
    params: { 'kind?': [en('key', 'pointer', 'wheel'), 'What the host saw: `key` (a key, text the input system inserted, a menu or Services action; the default), `pointer` (a mouse button, pressed, held while it drags, or released) or `wheel`.'] },
    result: { applied: [bool, 'The input was counted.'] },
    rules: [
      'For 1 s after it, `terminal.input` is written where it needs one (see `terminal.input`: a dialog, a running turn, an unrecognised screen), however many messages the input produced (a paste in pieces, a dictated sentence).',
      'Each kind lets through only what it produces: after a `wheel`, only wheel reports (`CSI < 64…127 ; x ; y M`, which scroll and press nothing); after a `pointer`, only mouse reports; after a `key`, anything `terminal.input` accepts. So turning the wheel over the office never lets a key through, and a click never lets a typed answer through.',
      'What never went through AppKit, a page script on its own, opens nothing. The host cannot say which terminal or field had the input (the page draws them): a script in the page could at most use, within that second, an input of the same kind the person made anywhere in the window.',
      'The host sends at most one of each kind every 200 ms. Its test build has the test command `input-attest`, which sends one without an input.',
      'The notch is stricter: a decision there is only taken on a hardware click.',
    ],
    errors: ['scope_denied'],
  },
  'host.power': {
    group: 'misc', scope: 'local',
    doc: 'Native host sleep/wake notification. Only accepted on the dedicated inherited host connection; wake refreshes observations and synchronizes pages.',
    params: { event: [en('sleep', 'wake'), 'Workspace notification.'] },
    result: { refreshed: [bool, 'Wake was handled.'] },
    errors: ['scope_denied'],
  },
  'host.quitImpact': {
    group: 'misc', scope: 'local',
    doc: 'What closing the app now would stop: work that Shelltown itself drives and that is busy. Read-only counts, nothing else. Asked by the native host (not by the page) before it quits, to decide whether to ask for a confirmation; a session opened in a terminal or in Claude Desktop is not Shelltown\'s to stop and is never counted.',
    params: {},
    result: {
      sessions: [int(), 'Sessions driven by Shelltown (Claude, Codex, discussions) that are working, running a tool or waiting for a permission or an answer. Without the members of a meeting, counted below.'],
      meetings: [int(), 'Meetings in progress (their sessions are not counted in `sessions`).'],
      queuedMessages: [int(), 'Retained hosted sends still queued or awaiting delivery evidence.'],
    },
    rules: [
      'Idle sessions are not counted: stopping them loses nothing, and a session without a process resumes when a message is sent to it.',
      'The demo\'s simulated sessions, and a meeting of them, are never counted: they stop nothing real, so quitting in the demo asks nothing. A real session working beside the demo still counts.',
      'The host asks over its own inherited connection, independently of the page handshake and backpressure. A page asking the same read-only question learns only counts.',
    ],
    errors: [],
  },
  'host.windowScreen': {
    group: 'misc', scope: 'local',
    doc: 'Which screen holds Shelltown\'s main window. Sent by the native host (not by the page) when the window appears, moves to another screen, or the screens change; the engine hands it to the notch (`decision.settings.shelltownDisplay`) so that the notch opens where the person is looking, even when the window is on another Space or in full screen.',
    params: { display: [nul(int()), 'Display identifier (`CGDirectDisplayID`) of the window\'s screen, or null when there is no window.'] },
    result: { applied: [bool, 'The notch was told.'] },
    rules: [
      'Nothing about the window but a display number reaches the helper: no frame, no title, no content.',
      'A page asking the same question can only choose which screen the notch uses when the setting is `shelltown`: it cannot decide a permission, and the helper ignores a number that is not one of the screens.',
      'Not reported (or null): the helper falls back on the windows of Shelltown that it can see on screen, then on the main display.',
    ],
    errors: ['bad_request'],
  },
  'request.cancel': {
    group: 'misc', scope: 'read',
    doc: 'Cancels a request in progress. No guarantee: the request may already have completed.',
    params: { requestId: [ref('RequestId'), 'Request to cancel.'] },
    result: { cancelled: [bool, 'Cancellation taken into account.'] },
    errors: [],
  },
  'terminal.input': {
    group: 'terminal', scope: 'terminal',
    doc: 'Keystrokes typed by the person in the terminal view of a hosted session (decision 0030). Only for a session the engine hosts and a subscription of this connection.',
    params: {
      subscriptionId: [ref('SubscriptionId'), 'Subscription.'],
      data: [str({ maxLength: 8192 }), 'What the keyboard and the mouse produced: text, control keys, escape sequences of keys, SGR mouse reports, focus reports, a bracketed paste. UTF-8.'],
    },
    result: {
      accepted: [int({ minimum: 0 }), 'Bytes written to the pseudo-terminal.'],
      dropped: [int({ minimum: 0 }), 'Bytes removed: every reply to a terminal query (cursor position, device attributes, colours, mode reports, clipboard, title) and every other sequence a keyboard does not produce.'],
    },
    rules: [
      'This is not the way to send a message: a message goes through `session.send`, which pastes it as one block after checking that the CLI is at an empty prompt. Keystrokes are written as they come.',
      'The page\'s emulator must not forward its own automatic replies (it is created with them off), and the engine drops them anyway. A paste from the page is cleaned like a message.',
      'Refused with `capability_denied` when the session is not hosted, has no process, or the subscription is read-only. While the engine itself is writing a message (between the paste and its Enter) the keystrokes are held back and written right after.',
      'Rate limited: more than 64 KiB per second is refused with `rate_limited`.',
      'Except at a prompt the detectors read (`idle`, `typing`), keys are written only within 1 s of an input the native host saw reach the page through AppKit (`host.input`: a key from any source, text the input system inserted, a menu or Services action; a click or a drag for mouse reports only, a turn of the wheel for wheel reports only): at a `dialog` (the CLI\'s own approvals, trust questions and questions), under a running turn (a dialog may be opening) and on a screen the detectors do not recognise (a dialog they do not know). Otherwise refused with `capability_denied` (`cap.terminal.unattested`) and nothing is written. The page shows nothing: what the person types, dictates or pastes always comes with an input.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'rate_limited'],
  },
  'terminal.openPath': {
    group: 'terminal', scope: 'local',
    doc: 'Opens a file or shows a folder the CLI printed in a terminal of the page (⌘-click on a path, issue #127). Acts on the Mac screen: reserved for local connections, and called only on a real ⌘-click in the main frame. What the terminal shows is untrusted: the page sends the text it clicked, never a path the engine would take as given.',
    params: {
      subscriptionId: [ref('SubscriptionId'), 'Subscription of this connection, on a hosted session or on a shell of the tools\' dock.'],
      text: [str({ maxLength: 512 }), 'The text under the click, as the page read it: a relative or absolute path, `~/` allowed, with an optional `:line` or `:line:column` which is ignored.'],
    },
    result: or(ref('NeedsGesture'), obj({ status: [lit('opened'), 'The Mac was asked: a file opens in the application it chooses, a folder is shown in Finder.'] })),
    rules: [
      'The engine checks that the text is on the terminal\'s screen now (a path wrapped over two rows counts); text no longer on screen is `not_found`. It resolves the path itself, from the folder the session or the shell started in. The client never gives, and never receives, an absolute path.',
      'Taken only within 1 s of a click the native host saw reach the page through AppKit (`host.input`); otherwise `capability_denied` (`cap.terminal.unattested`) and nothing is resolved.',
      'Inside the project folder: a file opens in the default application, a folder is shown in Finder (`open -R`). Refused with `capability_denied` (`link.unsafe`): a link as the last component or one that leaves the folder once resolved, a file with an execute bit, an application, a script, an installer, a web page, a shortcut, and a file that chooses its own application (same check as `deliverable.open`). A file missing, not regular, with a second name, or over 512 MiB is `not_found`.',
      'Outside the project folder: nothing is resolved for the client; the answer is `NeedsGesture` (kind `open_path`) and the native notch shows the full path and what will happen. Nothing opens without that confirmation, and the same refusals apply again when it comes.',
      '`open` with an argument array, no shell, allow-listed environment; not more than one open every 1.5 seconds (`rate_limited`).',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'rate_limited', 'scope_denied'],
  },
  'terminal.attach': {
    group: 'terminal', scope: 'terminal',
    doc: 'Images the person pasted or dropped on the terminal view of a hosted Claude Code, sent first with `media.put`. The engine writes them in the session\'s private attachments folder and pastes their paths into the CLI\'s input box, where the cursor is, without pressing Enter: Claude Code shows each as `[Image #n]`, and the person adds their words and sends, as in their own terminal.',
    params: {
      subscriptionId: [ref('SubscriptionId'), 'Subscription.'],
      attachments: [arr(ref('MediaId'), { minItems: 1, maxItems: 8 }), 'Images this client sent with `media.put`.'],
    },
    result: {
      pasted: [int({ minimum: 0 }), 'Images pasted into the input box.'],
    },
    rules: [
      'Only while the input box is shown: empty, holding text, or under a running turn. At a dialog, or on a screen the engine does not recognise, nothing is written: `capability_denied` (`cap.attach.no_prompt`).',
      'Only images (PNG, JPEG, WebP, GIF) a client sent with `media.put`, never a medium read from a transcript: `media_refused` otherwise. A hosted Codex takes none (`media_refused`, `cap.attach.codex_terminal`).',
      'The paths never reach a client: the engine writes them into the pseudo-terminal itself, as one bracketed paste. While the engine is writing a message (between its paste and its Enter) the images follow right after it, like keystrokes.',
    ],
    errors: ['bad_request', 'not_found', 'capability_denied', 'media_refused', 'too_large'],
  },
  'terminal.resize': {
    group: 'terminal', scope: 'terminal',
    doc: 'Resizes the pseudo-terminal of a hosted session to the size of the view. The CLI redraws; the same size again forces a redraw (the pseudo-terminal is one row shorter for a moment, long enough for the CLI to see it).',
    params: {
      subscriptionId: [ref('SubscriptionId'), 'Subscription.'],
      cols: [int({ minimum: 20, maximum: 400 }), 'Columns.'],
      rows: [int({ minimum: 5, maximum: 200 }), 'Rows.'],
    },
    result: {},
    errors: ['bad_request', 'not_found', 'capability_denied'],
  },
  'shell.open': {
    group: 'terminal', scope: 'terminal',
    doc: 'Starts a shell for the terminal of the tools\' dock: the person\'s own login shell (the account\'s shell when `/etc/shells` lists it, otherwise `/bin/zsh`, started with `-l`), in the folder of a project, for a command that has nothing to do with an agent (a build, git, a server). Its screen is opened with `terminal.subscribe` (`shellId`) and typed into with `terminal.input`, like a hosted CLI\'s.',
    params: {
      projectId: [ref('ProjectId'), 'The project whose folder the shell starts in (never a virtual one).'],
    },
    result: {
      shellId: [ref('ShellId'), 'The shell.'],
    },
    rules: [
      'Only right after an input the native host saw reach the page (`host.input`, a key or a click, within a second): a page script alone never starts a shell. Otherwise `capability_denied` (`cap.shell.unattested`).',
      'The shell gets what an agent\'s CLI gets (the engine\'s sanitised environment and the variables of the setup), then reads the person\'s own profile as a login shell: what it runs has the person\'s rights, like a shell in their own terminal app. Every key written to it comes within a second of an input the native host saw, whatever its screen shows (there is no prompt to read in a shell).',
      'Four at most at a time (`capability_denied`, `cap.shell.limit`). Refused in the demo (`cap.shell.demo`). The path of the folder never reaches the client.',
      'A shell belongs to the connection that opened it: only that connection subscribes to it, and it ends when that connection closes, when its tab is closed (`shell.close`), when it exits or with the engine (SIGHUP to its process group, as a terminal window that closes). It is never restored. Its end is told with `shell.closed`.',
    ],
    errors: ['not_found', 'capability_denied'],
  },
  'shell.close': {
    group: 'terminal', scope: 'terminal',
    doc: 'Ends a shell of the tools\' dock (its tab was closed): SIGHUP to its process group, as a terminal window that closes. `shell.closed` follows once it has exited.',
    params: {
      shellId: [ref('ShellId'), 'The shell.'],
    },
    result: {},
    rules: ['Only the connection that opened the shell (`not_found` otherwise).'],
    errors: ['not_found'],
  },
};

// --- Numbered events ----------------------------------------------------------------------------
export const events = {
  'session.added': { group: 'world', audience: 'everyone', doc: 'New session.', data: { session: [ref('Session'), 'Full session.'] } },
  'session.updated': {
    group: 'world', audience: 'everyone',
    doc: 'Session modified. Moving to `waiting_*` never waits. The rest can be merged over a 100 ms window per session.',
    data: { sessionId: [ref('SessionId'), 'Session.'], patch: [ref('SessionPatch'), 'Fields changed.'] },
  },
  'outbox.updated': {
    group: 'world', audience: 'connections of the principal',
    doc: 'The outbox of a session changed: a message was queued, pasted, confirmed, failed, sent again or discarded. Always the full list. The texts are content: they go only to the connections of the principal.',
    data: { sessionId: [ref('SessionId'), 'Session.'], items: [arr(ref('OutboxItem')), 'The whole outbox, oldest first.'] },
  },
  'session.notice': {
    group: 'world', audience: 'everyone',
    doc: 'Shelltown did something to or around a conversation (`SessionNotice`). The same line is stored in the conversation, and `session.details` lists the recent ones.',
    data: { sessionId: [ref('SessionId'), 'Session.'], notice: [ref('SessionNotice'), 'The notice.'] },
  },
  'session.removed': {
    group: 'world', audience: 'everyone',
    doc: 'Session removed from the model: end of simulation, or erasure by the source. Archiving is not removing.',
    data: { sessionId: [ref('SessionId'), 'Session.'], reason: [ref('Label'), 'Reason.'] },
  },
  'room.added': { group: 'world', audience: 'everyone', doc: 'New room: the client builds it before the eyes of the user.', data: { room: [ref('Room'), 'Room.'] } },
  'room.updated': { group: 'world', audience: 'everyone', doc: 'Room modified (seats, name, theme, counters).', data: { room: [ref('Room'), 'Full room.'] } },
  'room.removed': { group: 'world', audience: 'everyone', doc: 'Room removed.', data: { roomId: [ref('RoomId'), 'Room.'] } },
  'project.added': { group: 'world', audience: 'everyone', doc: 'New project.', data: { project: [ref('Project'), 'Project.'] } },
  'project.updated': { group: 'world', audience: 'everyone', doc: 'Project modified.', data: { project: [ref('Project'), 'Full project.'] } },
  'project.removed': { group: 'world', audience: 'everyone', doc: 'Project removed.', data: { projectId: [ref('ProjectId'), 'Project.'] } },
  'memory.updated': { group: 'world', audience: 'everyone', doc: 'The memories of a project changed (write, addition, removal). Only the counter: the client re-reads `memory.list` if it shows this project. Merged over 2 s.', data: { summary: [ref('MemorySummary'), 'Counter up to date.'] } },
  'toolstat.updated': { group: 'world', audience: 'everyone', doc: 'Toolbar entry created or modified. Merged over a 250 ms window per entry.', data: { tool: [ref('ToolStat'), 'Full entry.'] } },
  'meeting.added': { group: 'world', audience: 'everyone', doc: 'Meeting created.', data: { meeting: [ref('Meeting'), 'Meeting.'] } },
  'meeting.updated': { group: 'world', audience: 'everyone', doc: 'Meeting modified: an exchange, a change of speaker, the end.', data: { meeting: [ref('Meeting'), 'Full meeting.'] } },
  'meeting.removed': { group: 'world', audience: 'everyone', doc: 'Meeting removed: a new meeting replaces the last finished one, or end of the simulation.', data: { meetingId: [ref('MeetingId'), 'Meeting.'] } },
  'permission.requested': {
    group: 'native', audience: 'everyone',
    doc: 'New permission request, as a summary. The full request goes out on the decision channel.',
    data: { permission: [ref('PermissionSummary'), 'Summary.'] },
  },
  'permission.resolved': {
    group: 'native', audience: 'everyone',
    doc: 'Request settled, withdrawn or expired, including outside Shelltown. The first to answer wins: a "Yes" in the terminal does not notify the hook, the engine deduces it from `status` and from what follows in the session.',
    data: { permission: [ref('PermissionSummary'), 'Final summary, or `unknown` while waiting to know.'] },
  },
  'gesture.updated': { group: 'native', audience: 'everyone', doc: 'Native gesture created or changed state.', data: { gesture: [ref('GestureStatus'), 'State.'] } },
  'usage.updated': { group: 'world', audience: 'everyone', doc: 'Usage and counters. Merged over 500 ms.', data: { usage: [ref('Usage'), 'Full usage.'] } },
  'quota.updated': { group: 'world', audience: 'everyone', doc: 'The quota of a provider changed: emitted only when its windows change.', data: { provider: [ref('QuotaProvider'), 'Full state of the provider.'] } },
  'adapter.updated': { group: 'world', audience: 'everyone', doc: 'State of a source.', data: { adapter: [ref('Adapter'), 'Source.'] } },
  'protection.updated': { group: 'native', audience: 'everyone', doc: 'State of the hook. `tampered`: to be shown clearly.', data: { protection: [ref('Protection'), 'State.'] } },
  'settings.updated': {
    group: 'settings', audience: "everyone for `engine`, the connections of the principal for `principal`",
    doc: 'Settings changed.',
    data: { scope: [en('engine', 'principal'), 'Scope.'], values: [ref('Settings'), 'Keys changed.'] },
  },
  'mcp.notice': {
    group: 'settings', audience: 'connections of the principal',
    doc: 'An agent changed a comfort setting through Shelltown\'s MCP server (its `settings.updated` follows: the page applies the value this event carries and never writes it back, so every `settings.set` of a comfort setting is the person\'s own choice), or suggests the guided tour or the demo. The page composes the notice itself from the setting\'s name, the validated value and `agent`, never from a text the agent wrote: a change offers Undo (the page\'s own settings write of `previous`), a suggestion offers a button that starts it. Nothing starts by itself.',
    data: {
      agent: [ref('McpAgent'), 'Who acted.'],
      kind: [en('changed', 'suggested'), 'What happened.'],
      key: [nul(str({ maxLength: 64 })), '`changed`: the setting, one of the comfort allow-list.'],
      value: [any, '`changed`: the new value, validated. Null otherwise.'],
      previous: [any, '`changed`: the value before the first change of this burst on this setting (agent changes no more than two minutes apart, none by the person in between), for Undo. Null otherwise.'],
      suggestion: [nul(en('tour', 'demo')), '`suggested`: what the agent suggests.'],
      at: [ref('Timestamp'), 'When.'],
    },
  },
  'mcp.updated': {
    group: 'settings', audience: 'everyone',
    doc: 'Shelltown\'s MCP server and the CLIs: a read of their configuration ended with a change, or the command a confirmed `mcp.connect` gesture ran ended.',
    data: {
      status: [ref('McpStatus'), 'State.'],
      result: [nul(obj({
        agent: [en('claude', 'codex'), 'CLI.'],
        action: [en('connect', 'disconnect', 'reconnect'), 'Action.'],
        ok: [bool, 'The CLI succeeded.'],
        reason: [nul(ref('Label')), 'Why it failed.'],
      })), 'The command a confirmed gesture ran, when this event follows one.'],
    },
  },
  'demo.updated': { group: 'misc', audience: 'everyone', doc: 'Demo mode starts or stops.', data: { demo: [ref('DemoStatus'), 'State.'] } },
  'sync.reset': {
    group: 'misc', audience: 'the connection concerned',
    doc: 'The connection is too far behind. A `snapshot` follows right away, then `synced`. The client replaces its whole model.',
    data: { reason: [ref('Label'), 'Reason.'] },
  },
  'message.upserted': {
    group: 'transcript', audience: 'subscribers of the session',
    doc: 'Message created or modified. Always the full message, and the `complete` version prevails. `Message.rev` is the `seq` of this event.',
    data: { sessionId: [ref('SessionId'), 'Session.'], message: [ref('Message'), 'Full message.'] },
  },
};

// --- Ephemeral streams --------------------------------------------------------------------------
export const streams = {
  'journal.entry': {
    audience: 'subscribers of the session journal',
    doc: 'Line of the raw journal created or updated. Ephemeral and without `seq`: a loss is recovered through `journal.subscribe`.',
    data: { sessionId: [ref('SessionId'), 'Session.'], entry: [ref('JournalEntry'), 'Full line.'] },
  },
  'terminal.frame': {
    audience: 'subscriber of the screen',
    doc: 'Frame of the terminal screen. `screen`: bytes for the emulator, base64, cleaned by the engine: colours, cursor movement, erasing, scrolling and the modes a TUI needs (alternate screen, mouse, focus, bracketed paste) are kept; OSC, DCS, APC, PM and SOS (clipboard, title, links), window operations, every query a terminal answers, and control characters other than line feed, carriage return, tab and backspace are removed. The emulator must still run with automatic replies, clipboard, link opening and title off.',
    data: {
      subscriptionId: [ref('SubscriptionId'), 'Subscription.'],
      n: [int({ minimum: 1 }), 'Number within this subscription.'],
      kind: [en('screen', 'closed', 'stale'), 'Nature. `closed`: the CLI ended or the session went away; the subscription is over. `stale`: the connection was hidden or stalled while the screen changed and nothing was sent; the view subscribes again to draw it. Sent once, when the connection is back, and only if something was withheld.'],
      'encoding?': [en('base64'), 'Encoding of `data`, for `screen`.'],
      'data?': [str(), 'Content, for `screen`.'],
      'notice?': [ref('Label'), 'For `closed`.'],
    },
  },
  'shell.closed': {
    audience: 'the connection that opened the shell',
    doc: 'A shell of the tools\' dock ended: it exited, its tab was closed (`shell.close`) or the engine stopped. Its tab goes; a screen still open on it also got its `closed` frame.',
    data: {
      shellId: [ref('ShellId'), 'The shell.'],
    },
  },
  'ui.focus': {
    audience: 'local connections',
    doc: 'Request to bring a session to the screen, coming from a button of the native surface. Ephemeral: a reconnection does not replay it. The helper activates Shelltown, then the host orders its window: `NSApp.activate()` in the host fails silently.',
    data: { sessionId: [ref('SessionId'), 'Session to open.'] },
  },
};

// --- Envelope frames ----------------------------------------------------------------------------
const PROTO = obj({ major: [int(), 'Major version.'], minor: [int(), 'Minor version.'] });
export const clientFrames = {
  hello: {
    dir: 'client → engine',
    doc: 'First frame. Nothing else is accepted before it. `client.kind` is declarative: the rights come from the transport, never from this field.',
    fields: {
      protocol: [PROTO, 'Most recent version the client understands.'],
      client: [obj({
        kind: [en('host-webview', 'native-helper', 'browser-dev', 'other'), 'Declared type.'],
        name: [str({ maxLength: 60 }), 'Name.'],
        version: [str({ maxLength: 40 }), 'Version.'],
      }), 'Client.'],
      locale: [str({ pattern: '^[a-z]{2}(-[A-Z]{2})?$' }), 'Language wanted for the `text`s.'],
      features: [arr(str()), 'Options understood.'],
      resume: [nul(obj({ streamId: [ref('StreamId'), 'Stream.'], seq: [ref('Seq'), 'Last number received.'] })), 'Resume cursor. Null on first launch.'],
      auth: [nul(obj({ scheme: [en('dev-token'), 'Only scheme in v1, development channel.'], token: [str({ maxLength: 256 }), 'Token. Never logged.'] })), 'Null on an inherited descriptor.'],
    },
  },
  welcome: {
    dir: 'engine → client',
    doc: 'Response to `hello`. Says who is speaking, what it can do, and how the synchronisation will go.',
    fields: {
      protocol: [PROTO, 'Version retained: same major, the lower minor of the two.'],
      engine: [obj({ name: [str(), 'Name.'], version: [str(), 'Version.'], instanceId: [str(), 'Changes at each launch of the engine.'] }), 'Engine.'],
      connectionId: [ref('ConnectionId'), 'This connection.'],
      principal: [ref('Principal'), 'Authenticated principal.'],
      scopes: [arr(en('read', 'chat', 'manage', 'settings', 'media', 'terminal', 'local', 'demo', 'diag')), 'Rights granted. **No right allows deciding a permission.**'],
      features: [arr(str()), 'Options active.'],
      serverTime: [ref('Timestamp'), 'Clock of the engine, to correct the "since when".'],
      stream: [obj({ id: [ref('StreamId'), 'Stream.'], headSeq: [ref('Seq'), 'Last number.'], oldestSeq: [ref('Seq'), 'Oldest replayable.'] }), 'Stream.'],
      sync: [en('snapshot', 'replay'), '`snapshot`: a snapshot follows. `replay`: the missing events follow.'],
      limits: [obj({
        maxFrameBytes: [int(), 'Maximum size of a frame received by the client.'],
        maxRequestBytes: [int(), 'Maximum size of a request: any message within `maxSendBytes` fits, however JSON escapes it.'],
        maxSendBytes: [int(), 'A message, whatever its path: `session.send` (to a running CLI or one it resumes), the `prompt` of `session.create` and `session.resume`, the `text` of `handover.handBack`. A longer one is refused with `too_large`, its reason (`error.message_too_large`) saying the limit. Raw terminal input has its own, smaller bound.'],
        maxMessageBytes: [int(), 'Size of a message before cutting and `fullMedia`.'],
        transcriptPageMax: [int(), 'Messages per page.'],
        mediaChunkBytes: [int(), 'Bytes per media chunk.'],
        mediaMaxBytes: [int(), 'Maximum size of a media.'],
        requestsPerSecond: [int(), 'Sustained rate.'],
      }), 'Limits.'],
      media: [obj({
        urlTemplate: [nul(str()), 'Optional, specific to the transport, with `{id}`. Null in v1: `media.get` only.'],
        allowedMimes: [arr(str()), 'Types served.'],
      }), 'Media.'],
      heartbeatMs: [ref('DurationMs'), 'Period of `heartbeat`.'],
      locale: [str(), 'Language retained.'],
    },
  },
  snapshot: {
    dir: 'engine → client',
    doc: 'Complete state at number `seq`. The first following event has a greater number.',
    fields: {
      seq: [ref('Seq'), 'The state includes everything up to this number.'],
      at: [ref('Timestamp'), 'Time.'],
      data: [ref('Snapshot'), 'World.'],
    },
  },
  synced: {
    dir: 'engine → client',
    doc: 'End of synchronisation: the snapshot or the replay is over, live begins.',
    fields: { seq: [ref('Seq'), 'Last number included.'] },
  },
  heartbeat: {
    dir: 'engine → client',
    doc: 'Beat every `heartbeatMs`. Lets the client see that the link is alive, and advance its cursor even if all the recent events were filtered out for it. No frame for 2.5 periods: reconnection.',
    fields: { seq: [ref('Seq'), 'Last number of the stream.'], time: [ref('Timestamp'), 'Clock of the engine.'] },
  },
  goodbye: {
    dir: 'engine → client',
    doc: 'The engine closes. `retryAfterMs` null: do not retry without a gesture. Incompatible version: `protocol_unsupported` and `supported`.',
    fields: {
      code: [en('engine_stopping', 'protocol_unsupported', 'auth_failed', 'too_many_bad_frames'), 'Reason.'],
      message: [ref('Label'), 'Text.'],
      retryAfterMs: [nul(ref('DurationMs')), 'Delay before retrying.'],
      supported: [nul(arr(PROTO)), 'Versions accepted.'],
    },
  },
  frame_error: {
    dir: 'engine → client',
    doc: 'Frame received unreadable: invalid JSON, unknown envelope, or too large. The connection continues. After 16 errors in a row: `goodbye`.',
    fields: {
      code: [en('bad_frame', 'too_large'), 'Code.'],
      message: [ref('Label'), 'Text.'],
      bytes: [nul(int()), 'Size seen. The faulty content is never repeated.'],
    },
  },
};

// --- Decision channel ---------------------------------------------------------------------------
export const decisionFrames = {
  'decision.hello': {
    dir: 'native helper → engine',
    doc: 'First frame of the decision channel. The engine accepts it only on the inherited descriptor of the native helper (`--notch-fd`).',
    fields: {
      protocol: [PROTO, 'Version.'],
      helper: [obj({
        version: [str(), 'Version.'],
        build: [en('final', 'test'), '`test`: hardware input filter disabled at compile time.'],
        hardwareWitness: [en('granted', 'denied', 'unknown'), 'IOHID witness. Without it, Accept is inactive.'],
      }), 'Native helper.'],
      locale: [str({ pattern: '^[a-z]{2}(-[A-Z]{2})?$' }), 'Language.'],
    },
  },
  'decision.welcome': {
    dir: 'engine → native helper',
    doc: 'The engine accepts. It then sends back all the pending requests and gestures: a relaunched helper loses nothing.',
    fields: {
      protocol: [PROTO, 'Version.'],
      serverTime: [ref('Timestamp'), 'Clock.'],
      pending: [int(), 'Requests and gestures that will follow.'],
      rateLimit: [obj({ perSession: [int(), 'Decisions per session.'], windowMs: [ref('DurationMs'), 'Window.'] }), 'Rate limit per session.'],
    },
  },
  'decision.settings': {
    dir: 'engine → native helper',
    doc: "User settings useful to the helper: the sound of the notch chime (off by default), the language of the notch texts and the screens the notch opens on. Sent right after `decision.welcome`, then at each change. Carries no conversation data.",
    fields: {
      sound: [obj({ enabled: [bool, 'Sound enabled.'], volume: [num({ minimum: 0, maximum: 1 }), 'Volume, from 0 to 1.'], 'needsYou?': [bool, 'Requests enabled. Missing on an older engine: true.'], 'finished?': [bool, 'Finished cues enabled. Missing on an older engine: true.'], 'interface?': [bool, 'Interface feedback enabled. Missing on an older engine: false.'] }), 'Sound.'],
      locale: [str({ pattern: '^[a-z]{2}(-[A-Z]{2})?$' }), 'Language chosen in Settings: `en`, `fr`, `it`, `es`, `de`, `ja`, `zh` or `ko`. The texts of the requests (`Label`) already arrive in this language; the helper translates its own words (buttons, titles).'],
      screen: [en('all', 'shelltown', 'main', 'builtin'), 'Screens the notch opens on (Settings › Alerts › Show the notch on): `all` (the default) = every connected screen at once, one panel each showing the same request, a decision on any of them closing them all; `shelltown` = the one that holds Shelltown\'s main window (`shelltownDisplay`; the main display when it is not known), `main` = the main display (the one with the menu bar), `builtin` = the Mac\'s built-in display (the main display when there is none). The hover summary opens at the notch of a screen the setting covers. A helper that reads a frame without it keeps `all`.'],
      shelltownDisplay: [nul(int()), 'Display identifier (`CGDirectDisplayID`) of the screen that holds Shelltown\'s main window, as the host reported it with `host.windowScreen`: wherever the window is (another Space, full screen, minimized). Null while the host has not said. The helper looks for a screen with this identifier and, finding none, reads the windows of Shelltown\'s process on screen.'],
    },
  },
  'decision.sound': {
    dir: 'engine → native helper',
    doc: 'A sound cue from the main page, through sound.play. Audio only: it never enters the decision or gesture state machine. The helper is the sole native player and applies its sound policy. Nothing is queued for later.',
    fields: { name: [ref('SoundCue'), 'Cue.'], looking: [bool, 'The relevant conversation is being viewed.'], preview: [bool, 'Explicit Settings preview.'] },
  },
  'decision.request': {
    dir: 'engine → native helper',
    doc: 'Full request to show. The helper answers `decision.ack` as soon as it has it queued or on screen.',
    fields: { request: [ref('PermissionRequest'), 'Full request.'] },
  },
  'decision.ack': {
    dir: 'native helper → engine',
    doc: 'Acknowledgement of receipt, queuing included. Without it within about 500 ms, the hook exits without a decision and the normal request stands alone. Screen locked, queue full or rate exceeded: no acknowledgement.',
    fields: {
      permissionId: [ref('PermissionId'), 'Request.'],
      fingerprint: [ref('Fingerprint'), 'Recomputed by the helper on what it is about to display. If it differs, Accept stays inactive and the engine logs it.'],
      queued: [bool, 'Queued behind another.'],
    },
  },
  'decision.submit': {
    dir: 'native helper → engine',
    doc: '**The decision.** This frame exists only on this channel. It carries only `behavior`: never `updatedInput`, `updatedPermissions`, `interrupt` or free text. Any unknown field gets the frame refused.',
    fields: {
      permissionId: [ref('PermissionId'), 'Identifier of the request.'],
      fingerprint: [ref('Fingerprint'), 'Fingerprint of what is displayed.'],
      behavior: [en('allow', 'deny'), 'Decision.'],
      evidence: [ref('InputEvidence'), 'What the surface attests.'],
    },
  },
  'decision.result': {
    dir: 'engine → native helper',
    doc: 'The engine accepted or refused the decision. The helper plays the reaction of the character only after this frame.',
    fields: {
      permissionId: [ref('PermissionId'), 'Request.'],
      accepted: [bool, 'Decision retained and transmitted.'],
      state: [ref('PermissionState'), 'State of the request.'],
      refusal: [nul(en('unknown_request', 'already_resolved', 'expired', 'fingerprint_mismatch', 'rate_limited', 'accept_blocked', 'input_unverified', 'test_input_refused')), 'Why, if refused.'],
    },
  },
  'decision.withdrawn': {
    dir: 'engine → native helper',
    doc: 'Request withdrawn: the notch closes or moves to the next one. A late click is refused, so as not to lie.',
    fields: {
      permissionId: [ref('PermissionId'), 'Request.'],
      reason: [en('answered_elsewhere', 'hook_ended', 'hook_timeout', 'session_ended', 'host_cancelled', 'engine_stopping'), 'Reason.'],
      state: [ref('PermissionState'), 'Final state known.'],
    },
  },
  'surface.show': {
    dir: 'engine → native helper',
    doc: 'A client asked to show a request (`permission.openSurface`). This frame decides nothing. If the request displayed changes, the arming delay restarts.',
    fields: { permissionId: [nul(ref('PermissionId')), 'Request, or the first in the queue.'] },
  },
  'surface.openSession': {
    dir: 'native helper → engine',
    doc: '"Open the conversation" button. The engine emits `ui.focus` to the local connections.',
    fields: { sessionId: [ref('SessionId'), 'Session.'] },
  },
  'surface.openTerminal': {
    dir: 'native helper → engine',
    doc: '"Open the terminal" button, always available, even when Accept is inactive. The conversation window is the session\'s terminal: same effect as `surface.openSession`.',
    fields: { sessionId: [ref('SessionId'), 'Session.'] },
  },
  'gesture.request': {
    dir: 'engine → native helper',
    doc: 'Native gesture to show in full.',
    fields: { gesture: [ref('GestureRequest'), 'Gesture.'] },
  },
  'gesture.submit': {
    dir: 'native helper → engine',
    doc: 'Answer to a gesture, after the same proof of hardware input as a decision.',
    fields: {
      gestureId: [ref('GestureId'), 'Gesture.'],
      fingerprint: [ref('Fingerprint'), 'Fingerprint of what is displayed.'],
      action: [en('confirm', 'cancel'), 'Action.'],
      evidence: [ref('InputEvidence'), 'Attestation.'],
      folderPath: [nul(str()), 'For `folder_pick`: absolute path chosen. Never leaves this channel.'],
    },
  },
  'gesture.result': {
    dir: 'engine → native helper',
    doc: 'Answer of the engine to `gesture.submit`.',
    fields: {
      gestureId: [ref('GestureId'), 'Gesture.'],
      accepted: [bool, 'Retained.'],
      refusal: [nul(en('unknown_gesture', 'already_resolved', 'expired', 'fingerprint_mismatch', 'invalid_folder', 'input_unverified', 'test_input_refused')), 'Why.'],
    },
  },
  'gesture.withdrawn': {
    dir: 'engine → native helper',
    doc: 'Gesture cancelled by the client, expired, or made pointless.',
    fields: { gestureId: [ref('GestureId'), 'Gesture.'], reason: [en('cancelled', 'expired', 'obsolete', 'engine_stopping'), 'Reason.'] },
  },
};

// --- Hook channel -------------------------------------------------------------------------------
export const hookFrames = {
  'hook.observe': {
    dir: 'shelltown-hook → engine',
    doc: 'Observation event. No reply. The hook exits right away, silent.',
    fields: {
      v: [lit(1), 'Version.'],
      event: [str({ maxLength: 64 }), '`hook_event_name`.'],
      sentAt: [ref('Timestamp'), 'Time.'],
      payload: [any, 'Standard input received, as is. Read by the tolerant reader.'],
    },
  },
  'hook.permission': {
    dir: 'shelltown-hook → engine',
    doc: 'Submits a request and waits for its own answer, which returns only to this connection. That is all this channel allows: no reading, no decision.',
    fields: {
      v: [lit(1), 'Version.'],
      requestId: [str({ minLength: 8, maxLength: 64 }), 'Drawn at random by the hook.'],
      challenge: [ref('Hex64'), 'Random 32-byte challenge, drawn after the first check of the peer. Every answer must repeat it.'],
      inputSha256: [ref('Hex64'), '`H`, SHA-256 of the standard input, 1 MiB at most. Every answer must repeat it: the decision is bound to this payload.'],
      parentVerified: [nul(bool), 'The parent is a `claude` signed by the expected team. False or null: origin not verified, never with a single click.'],
      sentAt: [ref('Timestamp'), 'Time.'],
      deadlineMs: [ref('DurationMs'), 'Explicit delay of the hook, 120,000 by default.'],
      inputTrust: [obj({
        accessibility: [nul(bool), '`AXIsProcessTrusted()` in the context of the hook.'],
        postEvents: [nul(bool), '`CGPreflightPostEventAccess()`.'],
      }), 'Proposal not tested in a hook.'],
      payload: [any, 'Standard input received, as is. Read by the **strict** reader.'],
    },
  },
  'hook.statusline': {
    dir: 'shelltown-hook → engine',
    doc: 'What Claude Code gave the status line command of a session Shelltown hosts (`shelltown-hook statusline`, set by the `--settings` file of the launch). The hook extracts numbers and short identifiers only; the engine checks them again and accepts the frame only for a session it hosts; a frame that changes nothing sends nothing, and `quota.updated` goes out at most once a second. No reply: the hook then prints the person\'s own status line, if their user settings have one.',
    fields: {
      v: [lit(1), 'Version.'],
      sentAt: [ref('Timestamp'), 'Time.'],
      sessionId: [str({ pattern: '^[0-9a-fA-F-]{36}$' }), '`session_id` of the CLI.'],
      model: [nul(obj({
        id: [str({ pattern: '^[A-Za-z0-9._:\\[\\]-]{1,120}$' }), '`model.id`.'],
        displayName: [nul(str({ maxLength: 60 })), '`model.display_name`, printable characters only.'],
      })), 'Model in use.'],
      context: [nul(obj({
        usedPercentage: [num({ minimum: 0, maximum: 100 }), '`context_window.used_percentage`.'],
        windowSize: [nul(int({ minimum: 1, maximum: 100000000 })), '`context_window.context_window_size`.'],
      })), 'Context window.'],
      costUsd: [nul(num({ minimum: 0, maximum: 1000000 })), '`cost.total_cost_usd`.'],
      rateLimits: [arr(obj({
        id: [str({ pattern: '^[a-z0-9_]{1,40}$' }), 'Name of the window (`five_hour`, `seven_day`…).'],
        usedPercentage: [nul(num({ minimum: 0, maximum: 1000 })), '`used_percentage`.'],
        resetsAt: [nul(ref('Timestamp')), '`resets_at` (Unix seconds in the source), in milliseconds.'],
      }), { maxItems: 8 }), '`rate_limits`: the subscription windows, empty when the CLI gave none.'],
    },
  },
  'hook.ack': {
    dir: 'engine → shelltown-hook',
    doc: 'The panel acknowledged receipt. The hook waits up to its explicit delay. Without this frame within about 500 ms, or if the challenge or `H` differ, it exits without a decision.',
    fields: { requestId: [str(), 'Request.'], challenge: [ref('Hex64'), 'Challenge received, repeated as is.'], inputSha256: [ref('Hex64'), '`H` received, repeated as is.'], permissionId: [ref('PermissionId'), 'Engine identifier.'] },
  },
  'hook.verdict': {
    dir: 'engine → shelltown-hook',
    doc: 'Final answer. `allow` and `deny` are translated word for word into `hookSpecificOutput.decision.behavior`, and `deny` receives a fixed text from the binary. `none`: exit code 0, nothing on the output.',
    fields: { requestId: [str(), 'Request.'], challenge: [ref('Hex64'), 'Challenge received, repeated as is. Wrong or absent: the hook exits without a decision.'], inputSha256: [ref('Hex64'), '`H` received, repeated as is. Wrong or absent: the hook exits without a decision.'], decision: [en('allow', 'deny', 'none'), 'Decision.'] },
  },
  'hook.withdraw': {
    dir: 'shelltown-hook → engine',
    doc: 'The hook received SIGTERM: "No" in the terminal, or delay exceeded. It announces it then exits with code 0 without writing anything.',
    fields: { v: [lit(1), 'Version.'], requestId: [str(), 'Request.'], signal: [lit('SIGTERM'), 'Signal received.'] },
  },
};

// --- MCP helper channel ---------------------------------------------------------------------------
export const mcpFrames = {
  'mcp.call': {
    dir: 'shelltown-mcp → engine',
    doc: 'One tool call of an agent, relayed by Shelltown\'s MCP helper on `mcp.sock` (0600, in the engine\'s `run` folder). One call per connection: the whole line within a few seconds, then the reply, then the engine closes it. The engine serves the connection only if its peer is the signed helper (identifier, and team when the build has one), checked again after the read, and knows who started the helper from the signature of its parent process. It answers only while the person has connected the server (`McpCli.allowed`) or a setup session they started is alive; otherwise every tool gets `not_connected`. The frame is read strictly, its nesting is bounded before it is parsed, and `value` must be a text, a number, a boolean or null. What it can do is closed and decided by the engine: list and change the settings of its comfort allow-list (through the same validation as `settings.set`; never a setting the person changed themselves in the last ten minutes), read how many agents work, wait or rest, and suggest the guided tour or the demo. Changes and suggestions share a rate limit.',
    fields: {
      v: [lit(1), 'Version.'],
      id: [int({ maximum: 2147483647 }), 'Chosen by the helper; the reply repeats it.'],
      tool: [en('list_settings', 'change_setting', 'office_status', 'suggest_tour'), 'The tool.'],
      key: [nul(str({ maxLength: 64 })), '`change_setting`: the setting, as the agent gave it.'],
      value: [any, '`change_setting`: the value, as the agent gave it. Null otherwise.'],
      what: [nul(str({ maxLength: 16 })), '`suggest_tour`: `tour` or `demo`, as the agent gave it.'],
    },
  },
  'mcp.reply': {
    dir: 'engine → shelltown-mcp',
    doc: 'The answer to one `mcp.call`: a short English text the agent reads, composed by the engine. Never a path, a conversation, or a project or session name.',
    fields: {
      id: [int({ maximum: 2147483647 }), 'The call\'s `id`.'],
      ok: [bool, 'False: the tool\'s result is an error.'],
      code: [nul(en('unknown_key', 'not_allowed', 'invalid_value', 'rate_limited', 'bad_call', 'busy', 'not_connected', 'person_chose')), 'Why, when refused. `not_connected`: the person has not connected the server (and no setup session they started is alive); `person_chose`: the person set this setting themselves less than ten minutes ago.'],
      text: [str({ maxLength: 16384 }), 'What the agent reads.'],
    },
  },
};

export const scopesDoc = {
  read: 'Read the world, the transcripts, search.',
  chat: 'Send, send again or discard a message, stop, hand back review feedback.',
  manage: 'Create, resume, archive, rename.',
  settings: 'Write the settings.',
  media: 'Read and send media.',
  terminal: 'Open the live screen of a hosted CLI and type into it.',
  local: 'Act on the Mac screen: Finder, terminal, native surface.',
  demo: 'Drive the demo mode.',
  diag: 'Read the internal counters.',
};
