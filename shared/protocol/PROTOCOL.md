# Shelltown Protocol v1

Date: November 7, 2026. Status: reference specification of milestone 2.
The protocol is the source of truth: edit `model.mjs`, never the generated files.

## Read this first

- **No code implements this protocol yet.** Nothing has run end to end. Only the examples and the schema are verified, by `node shared/protocol/check.mjs`.
- **There are three channels, and one rule that matters: no permission decision goes through the interface channel.** A web interface can see a summary of the request and ask for the native surface to be opened. Nothing more. The decision lives on a separate channel, which exists only for the native helper (section 13).
- The text of the sections and the examples speak of facts observed on `claude` 2.1.292 with a simulated model. These formats are internal to the source and may change: the engine translates them, the protocol does not expose them.

**How this document is made.** `model.mjs` is the single source of the types and messages. `build.mjs` derives from it `schema/protocol.schema.json`, `protocol.d.ts`, `examples/*.json` and the blocks of this document placed between two `gen` comments. To change the protocol: edit `model.mjs` or `examples.mjs`, run `node shared/protocol/build.mjs`, then `node shared/protocol/check.mjs`. The rest of the text is written here, by hand.

**Contents.** [1. Principles](#1-principles) · [2. Channels and trust](#2-channels-and-trust) · [3. Framing](#3-framing) · [4. Conventions](#4-conventions) · [5. Connection](#5-connection) · [6. Events and resume](#6-numbered-events-and-resume) · [7. Requests and responses](#7-requests-and-responses) · [8. The model](#8-the-model) · [9. Requests](#9-request-reference) · [10. Events](#10-event-reference) · [11. Ephemeral streams](#11-ephemeral-streams) · [12. Media](#12-media) · [13. Decision channel](#13-decision-channel-native-helper) · [14. Hook channel](#14-hook-channel) · [15. Preparing for sharing](#15-preparing-for-sharing) · [16. Real-world facts](#16-real-world-facts-taken-into-account) · [17. Compatibility](#17-versions-and-compatibility) · [18. Not tested](#18-what-is-not-tested) · [19. Sources](#19-sources)

The top-level headings can be found with `grep -n '^## ' PROTOCOL.md`, those of the messages with `grep -n '^#### ' PROTOCOL.md`.

## 1. Principles

1. **The engine owns everything.** A client never touches a file or a process. It reads the model and asks for actions.
2. **Independent of the transport.** Inherited socket today, secure network tomorrow. No message depends on the transport, except an optional media URL.
3. **Made for reconnection.** Initial state, then numbered events, then a resume cursor.
4. **Rule of truth.** Any field can be null or `unknown`. The protocol never forces anyone to invent an activity. Only the demo mode simulates, and it says so (`source: demo`, `stateSource: simulation`).
5. **Declared capabilities.** Each session says what is possible, with a readable reason. The interface adapts to it, with no special case per source.
6. **No "single human" assumption.** A connection has a principal, rights and its settings. In v1 there is only one principal, but nothing hard-codes it.
7. **No absolute path to a client.** Relative paths and opaque references. Only the decision channel carries an absolute path.
8. **Hostile content by default.** Any text coming from a conversation, a tool or a file name is data. No field carries HTML, and no content triggers an action.

## 2. Channels and trust

| Channel | Peers | Transport in v1 | Content | Who can connect |
|---|---|---|---|---|
| **client** | engine and interfaces: Swift host (web view), native helper, development tab | Inherited `socketpair` (`--client-fd`). In development only: WebSocket on `127.0.0.1` | Sections 5 to 12 | The descriptor does not exist on disk. The WebSocket requires a token, a check of `Host` and `Origin`, and exists only in the test build |
| **decision** | engine and native helper, alone | Inherited `socketpair` (`--notch-fd` on the engine side, `--engine-fd` on the helper side) | Section 13 | The native helper, and only it, because it inherits the descriptor |
| **hook** | engine and `shelltown-hook` | Unix socket `0600` | Section 14 | Any process of the same user can try: it can only submit and wait for its own answer. It can even steal the socket path: the hook therefore judges its peer, and does not trust it on the sole strength of the path |
| **mcp** | engine and `shelltown-mcp` | Unix socket `0600` (`mcp.sock`) | Section 14b | The signed MCP helper only (identifier, and team when the build has one), checked again after each read. Anything can start the helper and speak MCP to it, so what it can ask is closed by the engine: comfort settings, counts, a suggestion |

**The native helper has only one descriptor, which carries two logical channels.** The `decision.*`, `gesture.*` and `surface.*` frames form the decision channel, read strictly. The `hello`, `request` and other frames form its client channel, for the summary of the agents, with reduced rights (it reads; it sends no request there). The engine refuses any decision-channel frame on any other descriptor, whatever its content: the descriptor is what counts. The rights of a connection come from the transport, never from what it declares in `hello`.

Untrusted content (the raw log, changes, deliverables, pull requests) lives on the web side in a `sandbox` iframe, the panel frame. The attribute alone does not isolate it from the bridge: a named world and a native check of `frameInfo.isMainFrame` are needed (decision 0004). The main frame passes it data and keeps the channel for itself. The conversation is the CLI's own terminal, drawn in the main frame from the screen bytes the engine cleaned (`terminal.frame`): only the main frame may type into it (`terminal.input`).

## 3. Framing

The protocol follows NDJSON: one JSON value per line.

- **UTF-8 without BOM.** Each frame is a JSON object followed by `\n` (0x0A). No raw line break inside a frame, which JSON guarantees. A `\r` before `\n` is tolerated when reading, never written. An empty line is ignored.
- **On a message-based transport** (WebSocket, `WKScriptMessage`): one message carries a single frame. The final `\n` is optional.
- **Lines can be long.** Plan for a buffer without a short limit: a transcript line has already reached 156 KB, and a snapshot exceeds that size. Limits announced by `welcome.limits`.
- **Frame unreadable, too large or of unknown type, received by the engine:** `frame_error`, the connection continues. After 16 errors in a row: `goodbye`. The engine never repeats the faulty content.
- **Unreadable frame received by a client:** it is counted and dropped. If it could contain a numbered event, the client reconnects with its cursor.

A frame is always an object with a `type` field.

<!-- gen:index -->
| Direction | Frame | Role |
|---|---|---|
| client → engine | `hello` | First frame. |
| engine → client | `welcome` | Response to `hello`. |
| engine → client | `snapshot` | Complete state at number `seq`. |
| engine → client | `synced` | End of synchronisation: the snapshot or the replay is over, live begins. |
| engine → client | `heartbeat` | Beat every `heartbeatMs`. |
| engine → client | `goodbye` | The engine closes. |
| engine → client | `frame_error` | Frame received unreadable: invalid JSON, unknown envelope, or too large. |
| client → engine | `request` | Request correlated by `id`. |
| engine → client | `response` | Response to a request. |
| engine → client | `event` | Numbered event. |
| engine → client | `stream` | Ephemeral stream, without a number. |
<!-- /gen -->

Plus the frames of the decision channel (section 13) and of the hook channel (section 14), refused everywhere else.

## 4. Conventions

- **Names:** `camelCase` for fields. Enumeration values reuse the requested words (`claude-local`, `waiting_permission`).
- **Identifiers:** prefixed opaque strings (`ses_`, `rom_`, `prj_`, `msg_`…). A client does not parse them. A client never supplies an identifier of the source: `--resume` also accepts a path, and only the engine does the mapping to a validated UUID.
- **Time:** UTC milliseconds, integers. `welcome.serverTime` gives the clock of the engine, to display "since when" without depending on the clock of the client.
- **Numbers:** integers below 2^53, IEEE 754 floats (I-JSON, RFC 7493).
- **Null or absent:** a `?` field can be missing, and that is worth its default value. A `T | null` field is always present in a complete object: `null` means "not known" or "not applicable". In a patch, see below.
- **Patch:** `session.updated` uses JSON Merge Patch (RFC 7396). Only the changed fields are present. `null` sets the field to null. An array replaces the old one.
- **Texts shown:** `Label` gives a stable `code` and a `text` in the language negotiated at `hello`. A client can translate by itself from the `code`. The engine renders the texts at send time, connection by connection, and never stores translated text: the same replay works in French and in English.
- **Neutralisation:** the engine removes escape sequences and control characters from the texts it transmits, and replaces the prefix of the home folder with `~` in summaries. It masks detected secrets with a localised marker (for example `[secret hidden]`). **Except on the decision channel**, where nothing is masked or cut, because a mask could hide the host of an attacker.
- **Tolerance:** a reader of the client channel ignores any unknown field and event. An unknown enumeration value follows the rule of the type concerned (unknown `state`: `unknown`; unknown block: "unsupported content"; unknown icon: `generic`). The decision channel and the hook channel are the opposite: **anything not foreseen gets the frame refused**.

## 5. Connection

```
client                                   engine
  │── hello (version, language, cursor) ──▶│
  │◀─ welcome (rights, limits, sync) ──────│
  │                                        │  sync = snapshot:
  │◀─ snapshot (seq = N) ──────────────────│    complete state at N
  │                                        │  sync = replay:
  │◀─ event N+1, N+2 … ────────────────────│    what is missing
  │◀─ synced (seq) ────────────────────────│  live begins
  │◀─ event, stream, heartbeat ────────────│
  │── request ────────────────────────────▶│
  │◀─ event (effect), then response ───────│
```

**Negotiation.** The client announces the most recent version it understands. Same major: the engine answers with the lower minor of the two. Different major: `goodbye` with `protocol_unsupported` and the `supported` list, then closing.

**Choice of synchronisation.** `replay` if `resume.streamId` equals `stream.id` and if `resume.seq` is between `stream.oldestSeq` and `stream.headSeq`. Otherwise `snapshot`. A restarted engine starts again with `oldestSeq = headSeq`: a client that is behind receives a snapshot.

**After `snapshot` or `sync.reset`:** the client replaces its whole model, then applies the following events.

**After `replay`:** the events replayed are the original ones, with their `seq`. The subscriptions died with the old connection: the client reopens `transcript.subscribe` with `sinceRev`, and `terminal.subscribe` with `sinceFrame`.

**Requests before `welcome`:** `not_synced`. Between `welcome` and `synced`, requests are accepted.

<!-- gen:client-frames hello welcome snapshot synced heartbeat goodbye frame_error -->
#### `hello`

First frame. Nothing else is accepted before it. `client.kind` is declarative: the rights come from the transport, never from this field.

Direction: client → engine.

```ts
type Frame = {
  // Frame type.
  type: "hello";
  // Most recent version the client understands.
  protocol: {
    // Major version.
    major: number;
    // Minor version.
    minor: number;
  };
  // Client.
  client: {
    // Declared type.
    kind: "host-webview" | "native-helper" | "browser-dev" | "other";
    // Name.
    name: string;
    // Version.
    version: string;
  };
  // Language wanted for the `text`s.
  locale: string;
  // Options understood.
  features: string[];
  // Resume cursor. Null on first launch.
  resume: {
    // Stream.
    streamId: StreamId;
    // Last number received.
    seq: Seq;
  } | null;
  // Null on an inherited descriptor.
  auth: {
    // Only scheme in v1, development channel.
    scheme: "dev-token";
    // Token. Never logged.
    token: string;
  } | null;
};
```

Example:

```json
{
  "type": "hello",
  "protocol": {"major":1,"minor":0},
  "client": {"kind":"host-webview","name":"shelltown-web","version":"0.1.0"},
  "locale": "fr",
  "features": ["transcript.follow"],
  "resume": null,
  "auth": null
}
```

```json
{
  "type": "hello",
  "protocol": {"major":1,"minor":0},
  "client": {"kind":"browser-dev","name":"shelltown-web","version":"0.1.0"},
  "locale": "en",
  "features": ["transcript.follow"],
  "resume": {"streamId":"str_01JC8A","seq":40100},
  "auth": {"scheme":"dev-token","token":"jeton-de-developpement-aleatoire"}
}
```

#### `welcome`

Response to `hello`. Says who is speaking, what it can do, and how the synchronisation will go.

Direction: engine → client.

```ts
type Frame = {
  // Frame type.
  type: "welcome";
  // Version retained: same major, the lower minor of the two.
  protocol: {
    // Major version.
    major: number;
    // Minor version.
    minor: number;
  };
  // Engine.
  engine: {
    // Name.
    name: string;
    // Version.
    version: string;
    // Changes at each launch of the engine.
    instanceId: string;
  };
  // This connection.
  connectionId: ConnectionId;
  // Authenticated principal.
  principal: Principal;
  // Rights granted. **No right allows deciding a permission.**
  scopes: ("read" | "chat" | "manage" | "settings" | "media" | "terminal" | "local" | "demo" | "diag")[];
  // Options active.
  features: string[];
  // Clock of the engine, to correct the "since when".
  serverTime: Timestamp;
  // Stream.
  stream: {
    // Stream.
    id: StreamId;
    // Last number.
    headSeq: Seq;
    // Oldest replayable.
    oldestSeq: Seq;
  };
  // `snapshot`: a snapshot follows. `replay`: the missing events follow.
  sync: "snapshot" | "replay";
  // Limits.
  limits: {
    // Maximum size of a frame received by the client.
    maxFrameBytes: number;
    // Maximum size of a request: any message within `maxSendBytes` fits, however JSON escapes it.
    maxRequestBytes: number;
    // A message, whatever its path: `session.send` (to a running CLI or one it resumes), the `prompt` of `session.create` and `session.resume`, the `text` of `handover.handBack`. A longer one is refused with `too_large`, its reason (`error.message_too_large`) saying the limit. Raw terminal input has its own, smaller bound.
    maxSendBytes: number;
    // Size of a message before cutting and `fullMedia`.
    maxMessageBytes: number;
    // Messages per page.
    transcriptPageMax: number;
    // Bytes per media chunk.
    mediaChunkBytes: number;
    // Maximum size of a media.
    mediaMaxBytes: number;
    // Sustained rate.
    requestsPerSecond: number;
  };
  // Media.
  media: {
    // Optional, specific to the transport, with `{id}`. Null in v1: `media.get` only.
    urlTemplate: string | null;
    // Types served.
    allowedMimes: string[];
  };
  // Period of `heartbeat`.
  heartbeatMs: DurationMs;
  // Language retained.
  locale: string;
};
```

Example:

```json
{
  "type": "welcome",
  "protocol": {"major":1,"minor":0},
  "engine": {"name":"shelltown-engine","version":"0.1.0","instanceId":"eng_01JC8Z"},
  "connectionId": "con_01JC8ZHOST",
  "principal": {"id":"prn_local","kind":"local","displayName":null},
  "scopes": ["read","chat","manage","settings","media","terminal","local","demo","diag"],
  "features": ["transcript.follow"],
  "serverTime": 1794020000000,
  "stream": {"id":"str_01JC8A","headSeq":40140,"oldestSeq":30000},
  "sync": "snapshot",
  "limits": {
              "maxFrameBytes": 8388608,
              "maxRequestBytes": 7340032,
              "maxSendBytes": 1048576,
              "maxMessageBytes": 262144,
              "transcriptPageMax": 200,
              "mediaChunkBytes": 524288,
              "mediaMaxBytes": 67108864,
              "requestsPerSecond": 200
            },
  "media": {
             "urlTemplate": null,
             "allowedMimes": [
                               "image/png",
                               "image/jpeg",
                               "image/webp",
                               "image/gif",
                               "application/pdf",
                               "text/plain"
                             ]
           },
  "heartbeatMs": 15000,
  "locale": "fr"
}
```

```json
{
  "type": "welcome",
  "protocol": {"major":1,"minor":0},
  "engine": {"name":"shelltown-engine","version":"0.1.0","instanceId":"eng_01JC8Z"},
  "connectionId": "con_01JC8ZDEV1",
  "principal": {"id":"prn_local","kind":"local","displayName":null},
  "scopes": ["read","chat","manage","settings","media","terminal","demo","diag"],
  "features": ["transcript.follow"],
  "serverTime": 1794020000000,
  "stream": {"id":"str_01JC8A","headSeq":40140,"oldestSeq":30000},
  "sync": "replay",
  "limits": {
              "maxFrameBytes": 8388608,
              "maxRequestBytes": 7340032,
              "maxSendBytes": 1048576,
              "maxMessageBytes": 262144,
              "transcriptPageMax": 200,
              "mediaChunkBytes": 524288,
              "mediaMaxBytes": 67108864,
              "requestsPerSecond": 200
            },
  "media": {
             "urlTemplate": null,
             "allowedMimes": [
                               "image/png",
                               "image/jpeg",
                               "image/webp",
                               "image/gif",
                               "application/pdf",
                               "text/plain"
                             ]
           },
  "heartbeatMs": 15000,
  "locale": "en"
}
```

#### `snapshot`

Complete state at number `seq`. The first following event has a greater number.

Direction: engine → client.

```ts
type Frame = {
  // Frame type.
  type: "snapshot";
  // The state includes everything up to this number.
  seq: Seq;
  // Time.
  at: Timestamp;
  // World.
  data: Snapshot;
};
```

Example:

<details><summary>`examples/client.snapshot.json` : 844 lines</summary>

```json
{
  "type": "snapshot",
  "seq": 40140,
  "at": 1794020000000,
  "data": {
            "rooms": [
                       {
                         "id": "rom_pause",
                         "projectId": null,
                         "kind": "break",
                         "name": "Salle de pause",
                         "nameIsCustom": false,
                         "theme": "pause",
                         "themeIsCustom": false,
                         "row": 0,
                         "order": 0,
                         "seats": 4,
                         "activeSessions": 0,
                         "createdAt": 1793156000000
                       },
                       {
                         "id": "rom_atlas",
                         "projectId": "prj_7f3a91c2",
                         "kind": "project",
                         "name": "atlas",
                         "nameIsCustom": false,
                         "theme": "loft",
                         "themeIsCustom": false,
                         "row": 0,
                         "order": 1,
                         "seats": 8,
                         "activeSessions": 5,
                         "createdAt": 1793156000000
                       },
                       {
                         "id": "rom_quai",
                         "projectId": "prj_b20e44d1",
                         "kind": "project",
                         "name": "Quai Nord",
                         "nameIsCustom": true,
                         "theme": "bistrot",
                         "themeIsCustom": true,
                         "row": 0,
                         "order": 2,
                         "seats": 4,
                         "activeSessions": 1,
                         "createdAt": 1794016400000
                       },
                       {
                         "id": "rom_hotdesks",
                         "projectId": null,
                         "kind": "hotdesks",
                         "name": "Hot desks",
                         "nameIsCustom": false,
                         "theme": "deco",
                         "themeIsCustom": false,
                         "row": 0,
                         "order": 3,
                         "seats": 4,
                         "activeSessions": 1,
                         "createdAt": 1793933600000
                       }
                     ],
            "projects": [
                          {
                            "id": "prj_7f3a91c2",
                            "name": "atlas",
                            "hint": "…/projets/atlas",
                            "kind": "git",
                            "roomId": "rom_atlas",
                            "worktrees": 2,
                            "repoConfig": {
                                            "state": "approved",
                                            "hooks": 1,
                                            "mcpServers": 0,
                                            "envKeys": 0,
                                            "permissionRules": 2,
                                            "reviewedAt": 1793933600000
                                          },
                            "lastActiveAt": 1794019999000,
                            "createdAt": 1793156000000
                          },
                          {
                            "id": "prj_b20e44d1",
                            "name": "quai-nord",
                            "hint": "…/clients/quai-nord",
                            "kind": "git",
                            "roomId": "rom_quai",
                            "worktrees": 1,
                            "repoConfig": {
                                            "state": "unreviewed",
                                            "hooks": 2,
                                            "mcpServers": 1,
                                            "envKeys": 1,
                                            "permissionRules": 0,
                                            "reviewedAt": null
                                          },
                            "lastActiveAt": 1794019940000,
                            "createdAt": 1794016400000
                          }
                        ],
            "sessions": [
                          {
                            "id": "ses_01JC8Z3KAT",
                            "source": "claude-spawned",
                            "provider": {
                                          "kind": "claude",
                                          "sessionId": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
                                          "version": "2.1.292",
                                          "entry": "sdk",
                                          "app": null
                                        },
                            "projectId": "prj_7f3a91c2",
                            "roomId": "rom_atlas",
                            "seat": 2,
                            "title": "Refonte du cache",
                            "appearanceSeed": 3180226561,
                            "persona": {
                                         "role": "Architecte",
                                         "look": {
                                                   "skin": 2,
                                                   "hair": 5,
                                                   "style": "bun",
                                                   "shirt": 6,
                                                   "pants": 1,
                                                   "accessory": "glasses",
                                                   "tie": 3
                                                 },
                                         "desk": ["plant","mug"]
                                       },
                            "state": "tool",
                            "stateSince": 1794019995800,
                            "stateSource": "hook",
                            "stateReason": null,
                            "processAlive": true,
                            "lastSignalAt": 1794019999700,
                            "currentTool": {
                                             "toolId": "tol_bash",
                                             "name": "Bash",
                                             "label": "Terminal",
                                             "icon": "terminal",
                                             "mcpServer": null,
                                             "startedAt": 1794019995800,
                                             "summary": "npm test",
                                             "toolUseId": "toolu_01ABCDEF",
                                             "subagentId": null
                                           },
                            "activity": "Lance les tests du cache",
                            "waiting": null,
                            "capabilities": {
                                              "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                              "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                              "canApprove": {
                                                              "allowed": true,
                                                              "modes": ["native_surface"],
                                                              "reason": null
                                                            },
                                              "canStop": {
                                                           "allowed": true,
                                                           "modes": ["interrupt","terminate"],
                                                           "reason": null
                                                         },
                                              "canResume": {
                                                             "allowed": false,
                                                             "modes": [],
                                                             "reason": {
                                                                         "code": "cap.resume.alive",
                                                                         "text": "Déjà en cours"
                                                                       }
                                                           }
                                            },
                            "branch": "refonte-cache",
                            "worktree": "cache",
                            "workdir": "moteur",
                            "startedAt": 1794018200000,
                            "endedAt": null,
                            "durationMs": 742000,
                            "context": {
                                         "usedTokens": 48210,
                                         "maxTokens": 200000,
                                         "percent": 24.1,
                                         "exact": true,
                                         "source": "statusline",
                                         "asOf": 1794019995000
                                       },
                            "cost": {"usd":0.42,"estimated":true,"source":"statusline","asOf":1794019910000},
                            "model": {"id":"claude-haiku-4-5-20251001","label":"Haiku 4.5"},
                            "permissionMode": "manual",
                            "codexMode": null,
                            "modeHeld": null,
                            "remoteControl": true,
                            "subagents": [
                                           {
                                             "id": "afd7a61606add9259",
                                             "type": "general-purpose",
                                             "description": "Relit la couche de cache",
                                             "state": "running",
                                             "background": true,
                                             "startedAt": 1794019970000,
                                             "endedAt": null,
                                             "currentTool": "Lecture de fichier",
                                             "appearanceSeed": 2719402
                                           }
                                         ],
                            "terminal": {
                                          "available": true,
                                          "level": "live_screen",
                                          "reason": null,
                                          "commandActive": true,
                                          "hosted": true,
                                          "screen": "busy"
                                        },
                            "outbox": {"queued":1,"unconfirmed":0,"failed":1},
                            "stats": {
                                       "messages": 84,
                                       "turns": 12,
                                       "filesTouched": 7,
                                       "linesAdded": 84,
                                       "linesRemoved": 21
                                     },
                            "warnings": [],
                            "experimental": false,
                            "archived": false,
                            "archivedAt": null,
                            "resumedFrom": null
                          },
                          {
                            "id": "ses_01JC8Z9LOC",
                            "source": "claude-local",
                            "provider": {
                                          "kind": "claude",
                                          "sessionId": "0606b045-8167-4a08-be8c-9177ab39be04",
                                          "version": "2.1.292",
                                          "entry": "interactive",
                                          "app": "terminal"
                                        },
                            "projectId": "prj_7f3a91c2",
                            "roomId": "rom_atlas",
                            "seat": 0,
                            "title": "Corrige le fil de connexion",
                            "appearanceSeed": 1049782211,
                            "persona": null,
                            "state": "waiting_permission",
                            "stateSince": 1794019988000,
                            "stateSource": "process",
                            "stateReason": null,
                            "processAlive": true,
                            "lastSignalAt": 1794019988000,
                            "currentTool": null,
                            "activity": "Veut lancer une commande",
                            "waiting": {
                                         "kind": "permission",
                                         "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                                         "questionId": null,
                                         "since": 1794019988000,
                                         "queued": 0
                                       },
                            "capabilities": {
                                              "canRead": {
                                                           "allowed": true,
                                                           "modes": ["transcript"],
                                                           "reason": {
                                                                       "code": "cap.read.terminal",
                                                                       "text": "Lecture à chaque ligne de transcription, pas de texte en direct"
                                                                     }
                                                         },
                                              "canReply": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.reply.elsewhere",
                                                                        "text": "Encore ouverte dans Claude Desktop ou un terminal. Ferme-la là-bas, puis continue-la dans Shelltown."
                                                                      }
                                                          },
                                              "canApprove": {
                                                              "allowed": false,
                                                              "modes": [],
                                                              "reason": {
                                                                          "code": "cap.approve.hook_missing",
                                                                          "text": "Hook non installé : réponds dans le terminal"
                                                                        }
                                                            },
                                              "canStop": {
                                                           "allowed": false,
                                                           "modes": [],
                                                           "reason": {
                                                                       "code": "cap.stop.terminal",
                                                                       "text": "Lancée dans un terminal : arrête-la depuis ce terminal"
                                                                     }
                                                         },
                                              "canResume": {
                                                             "allowed": false,
                                                             "modes": [],
                                                             "reason": {
                                                                         "code": "cap.resume.elsewhere",
                                                                         "text": "Encore ouverte dans Claude Desktop ou un terminal : ferme-la là-bas, puis continue-la dans Shelltown"
                                                                       }
                                                           }
                                            },
                            "branch": "main",
                            "worktree": null,
                            "workdir": "",
                            "startedAt": 1794014600000,
                            "endedAt": null,
                            "durationMs": null,
                            "context": {
                                         "usedTokens": 90312,
                                         "maxTokens": 200000,
                                         "percent": 45.2,
                                         "exact": false,
                                         "source": "usage",
                                         "asOf": 1794019960000
                                       },
                            "cost": null,
                            "model": {"id":"claude-opus-5-5","label":null},
                            "permissionMode": "manual",
                            "codexMode": null,
                            "modeHeld": null,
                            "remoteControl": null,
                            "subagents": [],
                            "terminal": {
                                          "available": false,
                                          "level": "none",
                                          "reason": null,
                                          "commandActive": false
                                        },
                            "outbox": null,
                            "stats": {
                                       "messages": 312,
                                       "turns": null,
                                       "filesTouched": null,
                                       "linesAdded": null,
                                       "linesRemoved": null
                                     },
                            "warnings": [],
                            "experimental": false,
                            "archived": false,
                            "archivedAt": null,
                            "resumedFrom": null
                          },
                          {
                            "id": "ses_01JC8ZCHAT",
                            "source": "discussion",
                            "provider": {
                                          "kind": "claude",
                                          "sessionId": "e88afb77-e6a7-4add-8ed0-dc38208d04f7",
                                          "version": "2.1.292",
                                          "entry": "sdk",
                                          "app": null
                                        },
                            "projectId": null,
                            "roomId": "rom_hotdesks",
                            "seat": 1,
                            "title": "Vacances à Porto",
                            "appearanceSeed": 44119023,
                            "persona": null,
                            "state": "break",
                            "stateSince": 1794019700000,
                            "stateSource": "hook",
                            "stateReason": null,
                            "processAlive": true,
                            "lastSignalAt": 1794019610000,
                            "currentTool": null,
                            "activity": null,
                            "waiting": null,
                            "capabilities": {
                                              "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                              "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                              "canApprove": {
                                                              "allowed": true,
                                                              "modes": ["native_surface"],
                                                              "reason": null
                                                            },
                                              "canStop": {
                                                           "allowed": true,
                                                           "modes": ["interrupt","terminate"],
                                                           "reason": null
                                                         },
                                              "canResume": {
                                                             "allowed": false,
                                                             "modes": [],
                                                             "reason": {
                                                                         "code": "cap.resume.alive",
                                                                         "text": "Déjà en cours"
                                                                       }
                                                           }
                                            },
                            "branch": null,
                            "worktree": null,
                            "workdir": null,
                            "startedAt": 1794019100000,
                            "endedAt": null,
                            "durationMs": 34000,
                            "context": {
                                         "usedTokens": 6120,
                                         "maxTokens": 200000,
                                         "percent": 3.1,
                                         "exact": true,
                                         "source": "statusline",
                                         "asOf": 1794019610000
                                       },
                            "cost": {"usd":0.01,"estimated":true,"source":"statusline","asOf":1794019610000},
                            "model": {"id":"claude-sonnet-5-5","label":"Sonnet 5.5"},
                            "permissionMode": "manual",
                            "codexMode": null,
                            "modeHeld": null,
                            "remoteControl": false,
                            "subagents": [],
                            "terminal": {
                                          "available": true,
                                          "level": "live_screen",
                                          "reason": null,
                                          "commandActive": false,
                                          "hosted": true,
                                          "screen": "idle"
                                        },
                            "outbox": null,
                            "stats": {
                                       "messages": 6,
                                       "turns": 3,
                                       "filesTouched": 0,
                                       "linesAdded": 0,
                                       "linesRemoved": 0
                                     },
                            "warnings": [],
                            "experimental": false,
                            "archived": false,
                            "archivedAt": null,
                            "resumedFrom": null
                          },
                          {
                            "id": "ses_01JC8ZCODX",
                            "source": "codex",
                            "provider": {
                                          "kind": "codex",
                                          "sessionId": "thr_123",
                                          "version": null,
                                          "entry": "unknown",
                                          "app": null
                                        },
                            "projectId": "prj_7f3a91c2",
                            "roomId": "rom_atlas",
                            "seat": 3,
                            "title": "Migration du schéma",
                            "appearanceSeed": 7711023,
                            "persona": null,
                            "state": "working",
                            "stateSince": 1794019992000,
                            "stateSource": "adapter",
                            "stateReason": null,
                            "processAlive": true,
                            "lastSignalAt": 1794019999500,
                            "currentTool": null,
                            "activity": null,
                            "waiting": null,
                            "capabilities": {
                                              "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                              "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                              "canApprove": {
                                                              "allowed": true,
                                                              "modes": ["native_surface"],
                                                              "reason": null
                                                            },
                                              "canStop": {
                                                           "allowed": true,
                                                           "modes": ["interrupt"],
                                                           "reason": null
                                                         },
                                              "canResume": {
                                                             "allowed": false,
                                                             "modes": [],
                                                             "reason": {
                                                                         "code": "cap.resume.alive",
                                                                         "text": "Déjà en cours"
                                                                       }
                                                           }
                                            },
                            "branch": "schema-v2",
                            "worktree": null,
                            "workdir": "",
                            "startedAt": 1794019880000,
                            "endedAt": null,
                            "durationMs": null,
                            "context": null,
                            "cost": null,
                            "model": {"id":"gpt-6.1-sol","label":null},
                            "permissionMode": "unknown",
                            "codexMode": "workspace",
                            "modeHeld": null,
                            "remoteControl": null,
                            "subagents": [],
                            "terminal": {
                                          "available": true,
                                          "level": "live_screen",
                                          "reason": null,
                                          "commandActive": false,
                                          "hosted": true,
                                          "screen": "busy"
                                        },
                            "outbox": null,
                            "stats": {
                                       "messages": 2,
                                       "turns": null,
                                       "filesTouched": null,
                                       "linesAdded": null,
                                       "linesRemoved": null
                                     },
                            "warnings": [],
                            "experimental": false,
                            "archived": false,
                            "archivedAt": null,
                            "resumedFrom": null
                          },
                          {
                            "id": "ses_demo0042",
                            "source": "demo",
                            "provider": {
                                          "kind": "simulation",
                                          "sessionId": null,
                                          "version": null,
                                          "entry": "unknown",
                                          "app": null
                                        },
                            "projectId": "prj_b20e44d1",
                            "roomId": "rom_quai",
                            "seat": 1,
                            "title": "Agent de démonstration",
                            "appearanceSeed": 42,
                            "persona": null,
                            "state": "working",
                            "stateSince": 1794019997000,
                            "stateSource": "simulation",
                            "stateReason": null,
                            "processAlive": null,
                            "lastSignalAt": 1794019999900,
                            "currentTool": null,
                            "activity": "Simulation",
                            "waiting": null,
                            "capabilities": {
                                              "canRead": {
                                                           "allowed": true,
                                                           "modes": ["simulated"],
                                                           "reason": null
                                                         },
                                              "canReply": {
                                                            "allowed": true,
                                                            "modes": ["simulated"],
                                                            "reason": null
                                                          },
                                              "canApprove": {
                                                              "allowed": true,
                                                              "modes": ["simulated"],
                                                              "reason": null
                                                            },
                                              "canStop": {
                                                           "allowed": true,
                                                           "modes": ["simulated"],
                                                           "reason": null
                                                         },
                                              "canResume": {
                                                             "allowed": false,
                                                             "modes": [],
                                                             "reason": {
                                                                         "code": "cap.resume.alive",
                                                                         "text": "Déjà en cours"
                                                                       }
                                                           }
                                            },
                            "branch": "demo",
                            "worktree": null,
                            "workdir": null,
                            "startedAt": 1794019940000,
                            "endedAt": null,
                            "durationMs": null,
                            "context": {
                                         "usedTokens": 1000,
                                         "maxTokens": 200000,
                                         "percent": 0.5,
                                         "exact": true,
                                         "source": "simulation",
                                         "asOf": 1794019999900
                                       },
                            "cost": null,
                            "model": {"id":"demo","label":"Démo"},
                            "permissionMode": "manual",
                            "codexMode": null,
                            "modeHeld": null,
                            "remoteControl": null,
                            "subagents": [],
                            "terminal": {
                                          "available": true,
                                          "level": "live_screen",
                                          "reason": null,
                                          "commandActive": false,
                                          "hosted": true,
                                          "screen": "busy"
                                        },
                            "outbox": null,
                            "stats": {
                                       "messages": 4,
                                       "turns": null,
                                       "filesTouched": null,
                                       "linesAdded": null,
                                       "linesRemoved": null
                                     },
                            "warnings": [],
                            "experimental": false,
                            "archived": false,
                            "archivedAt": null,
                            "resumedFrom": null
                          }
                        ],
            "archivedCount": 128,
            "storeSetAside": false,
            "tools": [
                       {
                         "id": "tol_bash",
                         "kind": "builtin",
                         "name": "Bash",
                         "label": "Terminal",
                         "icon": "terminal",
                         "mcpServer": null,
                         "count": 214,
                         "activeCount": 2,
                         "failureCount": 9,
                         "deniedCount": 1,
                         "lastUsedAt": 1794019999700,
                         "since": 1794005600000,
                         "outage": null
                       },
                       {
                         "id": "tol_edit",
                         "kind": "builtin",
                         "name": "Edit",
                         "label": "Modification de fichier",
                         "icon": "file-edit",
                         "mcpServer": null,
                         "count": 57,
                         "activeCount": 0,
                         "failureCount": 0,
                         "deniedCount": 0,
                         "lastUsedAt": 1794019960000,
                         "since": 1794005600000,
                         "outage": null
                       },
                       {
                         "id": "tol_mcp_tickets_list",
                         "kind": "mcp_tool",
                         "name": "mcp__tickets__list",
                         "label": "tickets : list",
                         "icon": "mcp",
                         "mcpServer": "tickets",
                         "count": 12,
                         "activeCount": 0,
                         "failureCount": 3,
                         "deniedCount": 0,
                         "lastUsedAt": 1794019500000,
                         "since": 1794005600000,
                         "outage": null
                       },
                       {
                         "id": "tol_srv_tickets",
                         "kind": "mcp_server",
                         "name": "tickets",
                         "label": "tickets",
                         "icon": "mcp",
                         "mcpServer": "tickets",
                         "count": 12,
                         "activeCount": 0,
                         "failureCount": 3,
                         "deniedCount": 0,
                         "lastUsedAt": 1794019500000,
                         "since": 1794005600000,
                         "outage": {
                                     "since": 1794019880000,
                                     "reason": {"code":"tool.mcp.failed","text":"Connexion en panne"}
                                   }
                       }
                     ],
            "meetings": [
                          {
                            "id": "mtg_01JC95MEET",
                            "subject": "Faut-il découper le module de synchronisation ?",
                            "projectId": "prj_a41f90c2",
                            "roomId": "rom_reunion",
                            "participants": [
                                              {"sessionId":"ses_01JC8Z3KAT","name":"Architecte"},
                                              {"sessionId":"ses_01JC8Z9LOC","name":"Relecteur"}
                                            ],
                            "state": "running",
                            "reason": null,
                            "turnsUsed": 3,
                            "maxTurns": 12,
                            "speaker": "ses_01JC8Z3KAT",
                            "addressee": "ses_01JC8Z9LOC",
                            "summarizing": false,
                            "exchanges": [
                                           {
                                             "from": "ses_01JC8Z3KAT",
                                             "to": "ses_01JC8Z9LOC",
                                             "excerpt": "Je propose de séparer la file d’envoi du reste, pour la tester seule.",
                                             "at": 1794019910000
                                           },
                                           {
                                             "from": "ses_01JC8Z9LOC",
                                             "to": "ses_01JC8Z3KAT",
                                             "excerpt": "D’accord sur le principe, mais gardons une seule interface publique.",
                                             "at": 1794019955000
                                           },
                                           {
                                             "from": "ses_01JC8Z3KAT",
                                             "to": "ses_01JC8Z9LOC",
                                             "excerpt": "Une interface publique, deux modules internes : c’est noté.",
                                             "at": 1794019995000
                                           }
                                         ],
                            "summary": null,
                            "createdAt": 1794019880000,
                            "endedAt": null
                          }
                        ],
            "permissions": [
                             {
                               "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                               "sessionId": "ses_01JC8Z9LOC",
                               "subagentId": null,
                               "state": "pending",
                               "toolName": "Bash",
                               "toolLabel": "Terminal",
                               "icon": "terminal",
                               "mcpServer": null,
                               "summary": "npm run build",
                               "risk": "risky",
                               "requestedAt": 1794019988000,
                               "expiresAt": 1794020108000,
                               "resolvedAt": null,
                               "resolvedBy": null,
                               "decidable": {
                                              "allowed": true,
                                              "modes": ["native_surface"],
                                              "reason": {
                                                          "code": "cap.approve.surface",
                                                          "text": "La décision se prend sur la surface native. La demande normale reste active dans le terminal : la première réponse gagne."
                                                        }
                                            }
                             }
                           ],
            "gestures": [],
            "usage": {
                       "asOf": 1794020000000,
                       "counters": {
                                     "sessions": 6,
                                     "working": 3,
                                     "tool": 1,
                                     "waiting": 1,
                                     "idle": 0,
                                     "onBreak": 1,
                                     "done": 0,
                                     "error": 0,
                                     "stopped": 0,
                                     "unknown": 1
                                   },
                       "tokens": {"input":412000,"output":58120,"cacheRead":2100000,"cacheWrite":90000},
                       "cost": {"usd":3.87,"estimated":true},
                       "limits": []
                     },
            "adapters": [
                          {
                            "id": "claude-local",
                            "state": "active",
                            "experimental": false,
                            "testedForReal": false,
                            "reason": {
                                        "code": "adapter.not_tested",
                                        "text": "Essayé avec un modèle simulé seulement"
                                      },
                            "version": "2.1.292"
                          },
                          {
                            "id": "claude-spawned",
                            "state": "active",
                            "experimental": false,
                            "testedForReal": false,
                            "reason": {
                                        "code": "adapter.not_tested",
                                        "text": "Essayé avec un modèle simulé seulement"
                                      },
                            "version": "2.1.292"
                          },
                          {
                            "id": "discussion",
                            "state": "active",
                            "experimental": false,
                            "testedForReal": false,
                            "reason": {"code":"adapter.connectors_untested","text":"Connecteurs non testés"},
                            "version": null
                          },
                          {
                            "id": "codex",
                            "state": "unavailable",
                            "experimental": false,
                            "testedForReal": true,
                            "reason": {"code":"adapter.codex_absent","text":"Codex absent"},
                            "version": null
                          },
                          {
                            "id": "demo",
                            "state": "active",
                            "experimental": false,
                            "testedForReal": true,
                            "reason": null,
                            "version": null
                          }
                        ],
            "protection": {
                            "state": "not_installed",
                            "reason": {
                                        "code": "protection.not_installed",
                                        "text": "Hook non installé : les demandes restent dans le terminal"
                                      },
                            "checkedAt": 1794019995000
                          },
            "settings": {
                          "engine": {
                                      "breakAfterMs": 90000,
                                      "doneHoldMs": 8000,
                                      "adapters.codex.enabled": true,
                                      "adapters.codex.approval": "on-request",
                                      "adapters.codex.sandbox": "workspace-write",
                                      "launchAtLogin": false
                                    },
                          "principal": {
                                         "locale": "fr",
                                         "sound.enabled": false,
                                         "sound.volume": 0.4,
                                         "motion.mode": "system",
                                         "render.maxFps": 60,
                                         "notify.notch": true,
                                         "notify.system": true
                                       }
                        },
            "demo": {"active":false,"scenario":null,"seed":null,"speed":null,"startedAt":null}
          }
}
```

</details>

#### `synced`

End of synchronisation: the snapshot or the replay is over, live begins.

Direction: engine → client.

```ts
type Frame = {
  // Frame type.
  type: "synced";
  // Last number included.
  seq: Seq;
};
```

Example:

```json
{"type":"synced","seq":40140}
```

#### `heartbeat`

Beat every `heartbeatMs`. Lets the client see that the link is alive, and advance its cursor even if all the recent events were filtered out for it. No frame for 2.5 periods: reconnection.

Direction: engine → client.

```ts
type Frame = {
  // Frame type.
  type: "heartbeat";
  // Last number of the stream.
  seq: Seq;
  // Clock of the engine.
  time: Timestamp;
};
```

Example:

```json
{"type":"heartbeat","seq":40140,"time":1794020000000}
```

#### `goodbye`

The engine closes. `retryAfterMs` null: do not retry without a gesture. Incompatible version: `protocol_unsupported` and `supported`.

Direction: engine → client.

```ts
type Frame = {
  // Frame type.
  type: "goodbye";
  // Reason.
  code: "engine_stopping" | "protocol_unsupported" | "auth_failed" | "too_many_bad_frames";
  // Text.
  message: Label;
  // Delay before retrying.
  retryAfterMs: DurationMs | null;
  // Versions accepted.
  supported: {
    // Major version.
    major: number;
    // Minor version.
    minor: number;
  }[] | null;
};
```

Example:

```json
{
  "type": "goodbye",
  "code": "protocol_unsupported",
  "message": {"code":"goodbye.protocol","text":"Version du protocole non prise en charge"},
  "retryAfterMs": null,
  "supported": [{"major":1,"minor":0}]
}
```

#### `frame_error`

Frame received unreadable: invalid JSON, unknown envelope, or too large. The connection continues. After 16 errors in a row: `goodbye`.

Direction: engine → client.

```ts
type Frame = {
  // Frame type.
  type: "frame_error";
  // Code.
  code: "bad_frame" | "too_large";
  // Text.
  message: Label;
  // Size seen. The faulty content is never repeated.
  bytes: number | null;
};
```

Example:

```json
{
  "type": "frame_error",
  "code": "bad_frame",
  "message": {"code":"frame.bad","text":"Trame illisible"},
  "bytes": 312
}
```
<!-- /gen -->

## 6. Numbered events and resume

- **`seq` is unique and increasing for a `stream.id`.** `stream.id` is tied to the database: it changes only if the database is recreated. `seq` is therefore kept from one launch to the next, and never goes backwards.
- **Resume cursor:** the last `seq` received, in an `event`, a `snapshot`, a `synced` or a `heartbeat`. The client keeps it in memory, and loses it without harm: it then receives a snapshot.
- **Normal gaps:** the numbers received by a connection can skip. Transcript events go only to subscribers, and outbox events only to the connections of the principal. A gap therefore does not mean a loss. On an ordered and reliable transport, there is a loss only at a disconnection, and the resume settles it.
- **Retention:** the engine keeps at least the last 10,000 events in memory. It does not have to persist them.
- **Order:** the engine sends the events of a change **before** the response of the request that caused it. When the response arrives, the model of the client is already up to date.

**Merging.** To handle 100 sessions, the engine merges before numbering. The first change of a window goes out right away. The following ones are merged and go out at its end. An isolated session therefore suffers no delay:

| Event | Window | Exception |
|---|---|---|
| `session.updated` | 100 ms per session | Moving to `waiting_permission` or `waiting_answer` always goes out right away |
| `toolstat.updated` | 250 ms per entry | |
| `usage.updated` | 500 ms | |

**Backpressure.** A connection has a bounded queue (8 MiB or 5 s of traffic). When it fills up, the engine first drops the droppable ephemeral frames (`journal.entry`, recovered through `journal.subscribe`), then merges the events of the same object. If it stays behind: `sync.reset`, followed by a `snapshot`. A slow client never slows down the others, nor the hooks. These figures are proposals to be measured.

**Hidden interface.** `client.setVisibility` suspends the events of the connection, so as not to wake a hidden page. On return, the engine catches up as on a resume.

## 7. Requests and responses

```json
{"type":"request","id":"c-1042","method":"session.stop","params":{"sessionId":"ses_01JC8Z3KAT","mode":"interrupt"}}
{"type":"response","id":"c-1042","ok":true,"result":{"status":"requested","stillQueued":[]}}
```

- **Correlation:** `id` is chosen by the client, unique on the connection, and repeated as is. Responses can arrive in any order.
- **Every request gets a response**, including `timeout` if the source does not answer. The client also sets itself a delay.
- **No batch, no notification from the client.** Every action waits for a response.
- **Idempotency:** `session.send` (`clientMessageId`), `session.create`, `session.resume` and `project.add` (`idempotencyKey`) can be sent again after a disconnection. For 24 h, the same method with the same key returns the same response, without redoing the action. This is essential: two sends cost subscription usage, and the source has no idempotency key.
- **Cancellation:** `request.cancel`, with no guarantee.

**Native gestures.** Some actions must never be able to start from a display bug: approving the configuration of a repository, installing the hook, moving to a more permissive permission mode or making one the default of new conversations, choosing a folder, launching at login. For them, the response is `{"status":"needs_gesture", …}`. The native helper shows everything, a person confirms through a hardware input, and the effect arrives afterwards through `gesture.updated` and through the event of the change. The client never has a way to confirm. See section 13.

### Scopes

<!-- gen:scopes -->
| Scope | Allows |
|---|---|
| `read` | Read the world, the transcripts, search. |
| `chat` | Send, send again or discard a message, stop, hand back review feedback. |
| `manage` | Create, resume, archive, rename. |
| `settings` | Write the settings. |
| `media` | Read and send media. |
| `terminal` | Open the live screen of a hosted CLI and type into it. |
| `local` | Act on the Mac screen: Finder, terminal, native surface. |
| `demo` | Drive the demo mode. |
| `diag` | Read the internal counters. |
<!-- /gen -->

In v1: all the scopes on the descriptor of the host, all except `local` on the development WebSocket, and `read`, `local` for the native helper on the client channel. A future remote client will not have `local`, and its rights may depend on the session: `capabilities` applies to the principal of the connection, and `not_found` also answers for what it has no right to see.

### Errors

Form: `{"type":"response","id":…,"ok":false,"error":{…}}`.

<!-- gen:types ProtocolError -->
```ts
// Error of a request. `message` contains neither a path nor a secret, and never repeats the content received.
interface ProtocolError {
  // Stable code.
  code: "bad_frame" | "bad_request" | "method_not_found" | "scope_denied" | "not_synced" | "not_found" | "capability_denied" | "two_writers" | "session_active" | "theme_unknown" | "conflict" | "too_large" | "rate_limited" | "adapter_unavailable" | "provider_error" | "media_expired" | "media_refused" | "not_available" | "timeout" | "cancelled" | "internal";
  // Short text, in the negotiated language.
  message: string;
  // Retrying may succeed.
  retryable: boolean;
  // Suggested delay.
  retryAfterMs?: DurationMs;
  // Readable reason, taken from the capability concerned.
  reason?: Label;
}
```
<!-- /gen -->

<!-- gen:errors -->
| Code | Meaning | Retry |
|---|---|---|
| `bad_frame` | Unreadable frame or invalid envelope. | no |
| `bad_request` | Invalid parameters. | no |
| `method_not_found` | Unknown method. Any attempt at a decision on the client channel ends here and is logged. | no |
| `scope_denied` | Right missing for this principal or this connection. | no |
| `not_synced` | Request sent before the `welcome`. | yes |
| `not_found` | Unknown object, or not visible to this principal. | no |
| `capability_denied` | The session does not allow it. `reason` is readable and restates the capability. | no |
| `two_writers` | Resume refused: a live process is already writing to this session. | no |
| `session_active` | Action impossible while the session is running, for example archiving. | no |
| `theme_unknown` | Theme unknown to the engine. | no |
| `conflict` | Outdated state, for example a `media.put` chunk at the wrong offset. | no |
| `too_large` | Exceeds a limit of `welcome.limits`. | no |
| `rate_limited` | Too many requests. See `retryAfterMs`. | yes |
| `adapter_unavailable` | Source inactive: for example `claude` absent, or not logged in. | yes |
| `provider_error` | The source refused. `reason.code` classifies the error. | no |
| `media_expired` | Media expired. | no |
| `media_refused` | Type or scope refused. | no |
| `not_available` | Feature absent from this build or this transport. | no |
| `timeout` | The engine gave up waiting for the source. | yes |
| `cancelled` | Cancelled by `request.cancel`. | no |
| `internal` | Internal error. No sensitive detail. | yes |
<!-- /gen -->

<!-- gen:example client.res.error.capability_denied client.res.error.two_writers client.res.error.rate_limited client.res.error.method_not_found -->
```json
{
  "type": "response",
  "id": "c-1093",
  "ok": false,
  "error": {
             "code": "capability_denied",
             "message": "Lancée dans un terminal : arrête-la depuis ce terminal",
             "retryable": false,
             "reason": {
                         "code": "cap.stop.terminal",
                         "text": "Lancée dans un terminal : arrête-la depuis ce terminal"
                       }
           }
}
```

```json
{
  "type": "response",
  "id": "c-1094",
  "ok": false,
  "error": {
             "code": "two_writers",
             "message": "Un processus vivant écrit déjà dans cette session",
             "retryable": false,
             "reason": {
                         "code": "error.two_writers",
                         "text": "Un processus vivant écrit déjà dans cette session"
                       }
           }
}
```

```json
{
  "type": "response",
  "id": "c-1095",
  "ok": false,
  "error": {"code":"rate_limited","message":"Trop de requêtes","retryable":true,"retryAfterMs":1500}
}
```

```json
{
  "type": "response",
  "id": "c-1096",
  "ok": false,
  "error": {"code":"method_not_found","message":"Méthode inconnue","retryable":false}
}
```
<!-- /gen -->

## 8. The model

### Scalars and texts

<!-- gen:types SessionId RoomId ProjectId MessageId PermissionId QuestionId ToolId MediaId GestureId PrincipalId ConnectionId StreamId SubscriptionId PathRefId RequestId Timestamp DurationMs Seq Hex64 Label Principal Actor PathRef MediaRef -->
```ts
// Shelltown session. Opaque, stable, independent of the provider's identifier.
type SessionId = string;

// Room.
type RoomId = string;

// Project. Hashed with a salt specific to the database: it does not reveal the path.
type ProjectId = string;

// Message.
type MessageId = string;

// Permission request. Created by the engine, random over 128 bits, single use: it also serves as the challenge on the decision channel.
type PermissionId = string;

// Open question from an agent.
type QuestionId = string;

// Toolbar entry.
type ToolId = string;

// Media served by the engine.
type MediaId = string;

// Native gesture.
type GestureId = string;

// Authenticated person or entity. Only one principal exists in v1, never assumed by the protocol.
type PrincipalId = string;

// Current connection.
type ConnectionId = string;

// Event stream. Tied to the database: it changes only if the database is recreated.
type StreamId = string;

// Subscription to the terminal screen.
type SubscriptionId = string;

// Opaque reference to a path known to the engine.
type PathRefId = string;

// Chosen by the client, unique on the connection.
type RequestId = string;

// Milliseconds since January 1, 1970, UTC, integer.
type Timestamp = number;

// Duration in milliseconds, integer.
type DurationMs = number;

// Event number. Grows without ever going backwards for a given `StreamId`. Fits in 2^53.
type Seq = number;

// SHA-256 in lowercase hexadecimal.
type Hex64 = string;

// Text shown to a person. `code` is stable and is used by tests and translation; `text` is in the language negotiated at `hello`. The engine renders `text` at send time from `code` and `params`, it never stores translated text.
interface Label {
  // Stable key, for example `cap.reply.peer_message`.
  code: string;
  // Readable text.
  text: string;
  // Values used by the text.
  params?: Record<string, string | number>;
}

// Who is behind a connection. `displayName` stays null in v1.
interface Principal {
  // Stable identifier.
  id: PrincipalId;
  // `local` in v1: the person who opened the macOS session.
  kind: "local" | "remote" | "service";
  // Name to display, if known. Never an account address.
  displayName: string | null;
}

// Who caused a change. No field of the protocol assumes "the user" in the singular.
interface Actor {
  // Origin of the action.
  kind: "principal" | "engine" | "adapter" | "native_surface";
  // Set if a person acts.
  principalId: PrincipalId | null;
  // Lets a client recognise its own echo.
  connectionId: ConnectionId | null;
}

// Path as seen by a client: never absolute. `display` is relative to `scope`. For `external`, only the last two segments are given, prefixed with `…/`.
interface PathRef {
  // Text to display, for example `src/main.rs`.
  display: string;
  // Root of `display`.
  scope: "project" | "session" | "home" | "temp" | "external";
  // To pass to `fs.reveal`. Null if the path leaves the allowed scope.
  ref: PathRefId | null;
}

// Media known to the engine. The client reads it through `media.get`, or through `welcome.media.urlTemplate` if a future transport offers one. See the Media section.
interface MediaRef {
  // Unguessable identifier.
  id: MediaId;
  // Type imposed by the engine after checking the content, never taken from the file name.
  mime: string;
  // Size in bytes.
  size: number;
  // Digest, if computed.
  sha256: Hex64 | null;
  // Neutralised name, without folder.
  name: string | null;
  // Width in pixels, for an image.
  width?: number;
  // Height in pixels, for an image.
  height?: number;
  // Where it comes from. Never a path read from a transcript.
  origin: "attachment" | "transcript_inline" | "tool_result" | "generated" | "simulation";
  // After this time, `media_expired`. Null: as long as the session exists.
  expiresAt: Timestamp | null;
}
```
<!-- /gen -->

### Session

<!-- gen:types SessionSource Agent SessionState StateSource Capability Capabilities TerminalLevel TerminalInfo ToolIcon ToolActivity ContextUsage CostInfo ModelInfo PermissionMode RequestablePermissionMode CodexMode Subagent SessionWaiting ProviderRef SessionStats AgentStyle AgentLook DeskItem Persona Session SessionPatch SessionDetails -->
```ts
// Where the session comes from.
type SessionSource = "claude-local" | "claude-spawned" | "discussion" | "codex" | "demo";

// An AI whose own CLI Shelltown runs in its terminal: `claude` is Claude Code, `codex` is Codex. A new AI is added to this list, then to how the engine launches it (`session.create`).
type Agent = "claude" | "codex";

// Actual state. See the state table for what triggers each one. `unknown` means we do not know: nothing is invented.
type SessionState = "working" | "tool" | "waiting_permission" | "waiting_answer" | "idle" | "break" | "done" | "error" | "stopped" | "unknown";

// Signal that set the state last.
type StateSource = "hook" | "process" | "transcript" | "agent_list" | "adapter" | "simulation" | "none";

// What a session allows. If `allowed` is false, `modes` is empty and `reason` is filled. If `allowed` is true, `reason` may state a limit, for example "Read-only: session started in a terminal". The interface always adapts to it.
interface Capability {
  // Possible now, for the principal of this connection.
  allowed: boolean;
  // Ways in which it is possible. Values per capability: see the capability matrix.
  modes: string[];
  // Readable reason.
  reason: Label | null;
}

// Per-session capabilities, declared by the adapter. They apply to the principal of the connection.
interface Capabilities {
  // Read the conversation. Modes: `live`, `transcript`, `state` (a Codex thread observed in `~/.codex`: its state only), `history`, `simulated`.
  canRead: Capability;
  // Send a message. Modes: `direct` (the CLI runs here), `resume` (a hosted session without a process: sending resumes it in a terminal, from the archives too), `takeover` (an observed session with no process: sending continues it in Shelltown and sends the message as the person), `simulated`. A session started elsewhere that still has a process has no reply mode (decision 0030: the cross-session mailbox is gone; the way is "Continue in Shelltown" once the other process has ended).
  canReply: Capability;
  // A decision can be made **on the native surface**. Gives the client no right. Modes: `native_surface`, `simulated`.
  canApprove: Capability;
  // Stop. Modes: `interrupt`, `terminate`, `simulated`.
  canStop: Capability;
  // Resume a session without a process. Modes: `in_place`, `takeover` (a session started in Claude Desktop or a terminal becomes a session Shelltown drives), `copy`, `simulated`. Denied with `cap.resume.elsewhere` while another application still has a process.
  canResume: Capability;
}

// What the terminal screen can show. `live_screen`: the live screen of the interactive CLI that Shelltown hosts in a pseudo-terminal of its own engine (decision 0030), only on a hosted session that is running; writable through `terminal.input`. `none`: no screen; a session without a process here shows a placard, never a copy of its log.
type TerminalLevel = "none" | "live_screen";

// Terminal of a session.
interface TerminalInfo {
  // The live screen can be opened now (`level` is `live_screen`).
  available: boolean;
  // Best level available now.
  level: TerminalLevel;
  // Why there is no screen, for example a session another application holds.
  reason: Label | null;
  // A command is running: icon on the character.
  commandActive: boolean;
  // The session runs as the provider's interactive CLI in a pseudo-terminal of the engine (decision 0030): the live screen is available (`live_screen`) and `terminal.input` is accepted. It stays true after the process has gone, so that the page offers to resume it in a terminal.
  hosted?: boolean;
  // What the hosted CLI's screen shows, read by the engine: `idle` (empty input box), `typing` (text in the box), `busy` (a turn is running), `dialog` (a question or a permission request is open in the CLI itself: the person answers it in the terminal), `unknown`. Absent, or null in a patch, when the session is not hosted or has no process.
  screen?: "idle" | "typing" | "busy" | "dialog" | "unknown" | null;
}

// Generic icon, never a logo. An unknown value is displayed as `generic`.
type ToolIcon = "terminal" | "file-read" | "file-edit" | "file-write" | "file-search" | "web-search" | "web-fetch" | "agent" | "task-list" | "plan" | "question" | "notebook" | "schedule" | "worktree" | "message" | "skill" | "mcp" | "generic";

// Tool in progress on a session.
interface ToolActivity {
  // Toolbar entry.
  toolId: ToolId;
  // Name from the source, for example `Bash` or `mcp__server__tool`.
  name: string;
  // Readable label.
  label: string;
  // Generic icon.
  icon: ToolIcon;
  // MCP server, if it is one.
  mcpServer: string | null;
  // Start.
  startedAt: Timestamp;
  // Neutralised summary, secrets masked, content hostile by default.
  summary: string | null;
  // Call identifier provided by the source.
  toolUseId: string | null;
  // Subagent that uses it, otherwise null.
  subagentId: string | null;
}

// Context used. `exact` is true only with `get_context_usage`. Otherwise, an estimate from the `usage` of the last message.
interface ContextUsage {
  // Tokens used.
  usedTokens: number;
  // Size of the window, if known.
  maxTokens: number | null;
  // Percentage, if computable.
  percent: number | null;
  // Value given by the provider for this instant.
  exact: boolean;
  // Where the value comes from.
  source: "statusline" | "usage" | "simulation";
  // Time of the value.
  asOf: Timestamp;
}

// Cost if available. Always an estimate on the client side: `total_cost_usd` is a session total, not verified under a subscription. Codex: `null`, no dollar invented.
interface CostInfo {
  // Total for the session, in dollars.
  usd: number;
  // True in v1.
  estimated: boolean;
  // Where the value comes from.
  source: "cost_state" | "statusline" | "simulation";
  // Time of the value.
  asOf: Timestamp;
}

// Model used.
interface ModelInfo {
  // Identifier from the source, for example `claude-haiku-4-5-20251001`.
  id: string;
  // Readable label.
  label: string | null;
}

// Observed mode. The source `default` becomes `manual`. `dontAsk` can be observed, never requested.
type PermissionMode = "manual" | "acceptEdits" | "plan" | "auto" | "dontAsk" | "bypassPermissions" | "unknown";

// Modes a client can request. Wider than `manual` or `plan` (`acceptEdits`, `auto`, `bypassPermissions`): a native gesture, unless the default of Settings, chosen with its own gesture, covers it (`session.create`). `dontAsk` is never requested.
type RequestablePermissionMode = "manual" | "acceptEdits" | "plan" | "auto" | "bypassPermissions";

// Codex's preset, as codex-cli 0.167 names it in its permissions picker: Read Only (`read-only`: approval `on-request`, sandbox `read-only`), Default (`workspace`: `on-request`, `workspace-write`), Full Access (`full-access`: `never`, `danger-full-access`). `custom`: any other pair.
type CodexMode = "read-only" | "workspace" | "full-access" | "custom";

// Subagent. Comes from `SubagentStart`, `SubagentStop` and `system/task_started`, never from `claude agents`. It often starts in the background: `PostToolUse:Agent` does not mark its end.
interface Subagent {
  // Identifier from the source (`agent_id`), opaque.
  id: string;
  // Type, for example `general-purpose`.
  type: string | null;
  // Neutralised description.
  description: string | null;
  // State. `running` only on evidence (what its transcript or the hook says now); `unknown`: found on disk, or kept across a restart of the engine, with nothing saying whether it still works, until it writes again. It is over when its process (its agent's) is gone.
  state: "running" | "done" | "failed" | "stopped" | "unknown";
  // Started in the background.
  background: boolean;
  // Start.
  startedAt: Timestamp;
  // End.
  endedAt: Timestamp | null;
  // Label of the tool in progress, if known.
  currentTool: string | null;
  // Seed of the little assistant.
  appearanceSeed: number;
}

// What the session is waiting for. Takes priority over everything else on the world side.
interface SessionWaiting {
  // Permission or question.
  kind: "permission" | "question";
  // If permission.
  permissionId: PermissionId | null;
  // If question.
  questionId: QuestionId | null;
  // Start of the wait.
  since: Timestamp;
  // Other requests waiting on this session (parallel subagents).
  queued: number;
}

// Link with the source. Contains no path, no pid, no socket.
interface ProviderRef {
  // Provider.
  kind: "claude" | "codex" | "simulation";
  // Identifier at the provider. It changes after `/clear`, `Session.id` does not.
  sessionId: string | null;
  // Version of the source, if known.
  version: string | null;
  // How the session runs. `claude agents` shows `interactive` even for `-p`: the information comes from `entrypoint`.
  entry: "interactive" | "background" | "print" | "sdk" | "unknown";
  // Application the conversation was started in, from the transcript `entrypoint` (`claude-desktop`, `cli`, `claude-vscode`, anything else). Null while unknown. It stays when Shelltown takes the session over (decision 0025): it says where the conversation began, not who drives it now (`Session.source` does).
  app: "claude_desktop" | "terminal" | "vscode" | "other" | null;
}

// Known counters.
interface SessionStats {
  // Messages in Shelltown.
  messages: number;
  // Turns, if known.
  turns: number | null;
  // Files touched, if known. List in `session.details`.
  filesTouched: number | null;
  // Lines added, if known.
  linesAdded: number | null;
  // Lines removed, if known.
  linesRemoved: number | null;
}

// Haircut of a character. Closed list: the engine rejects any other value.
type AgentStyle = "short" | "bun" | "curly" | "long" | "bob" | "cap" | "bald";

// Appearance chosen for an agent, in the pixel style of the mock-up. The numeric indices pick from the theme palette (`skin` 0 to 4, `hair` 0 to 5, `shirt` 0 to 6, `pants` 0 to 2, `tie` 0 to 6): never a free colour, so nothing to validate on the drawing side.
interface AgentLook {
  // Skin tone.
  skin: number;
  // Hair colour.
  hair: number;
  // Haircut.
  style: AgentStyle;
  // Top.
  shirt: number;
  // Bottom.
  pants: number;
  // Glasses or headset.
  accessory: "none" | "glasses" | "phones";
  // Tie (0: none); for the `cap` haircut, colour of the cap.
  tie: number;
}

// Object that can be placed on a desk, drawn by code. Closed list.
type DeskItem = "plant" | "photo" | "mug" | "lamp" | "books" | "cactus";

// What a person chose for an agent: role, appearance, desk objects. Stored in the engine with the session (the web view keeps nothing). Everything is optional: null means "the original one" (appearance and desk objects drawn from `appearanceSeed`, no badge).
interface Persona {
  // Role shown as a badge on the card and in the conversation ("Architect"…). Neutralised by the engine.
  role: string | null;
  // Appearance. Null: the one drawn from the seed.
  look: AgentLook | null;
  // Objects on the desk, no duplicates, three at most. Null: the ones drawn from the seed (one to three, by the client, as for `look`). `[]`: a bare desk the person chose, never replaced by the draw.
  desk: DeskItem[] | null;
}

// A session, hence a character. Any field can be null when the source does not provide it: the interface shows the absence, it invents nothing.
interface Session {
  // Stable, even after `/clear`.
  id: SessionId;
  // Origin.
  source: SessionSource;
  // Link with the source.
  provider: ProviderRef;
  // Project. Null for a session without a project.
  projectId: ProjectId | null;
  // Room.
  roomId: RoomId;
  // Seat in the room, stable: all clients see the same desk.
  seat: number;
  // Neutralised title.
  title: string | null;
  // Appearance seed, stable: same session, same character.
  appearanceSeed: number;
  // Role, appearance and desk chosen (`session.customize`). Null: nothing was chosen.
  persona: Persona | null;
  // Actual state.
  state: SessionState;
  // Since when.
  stateSince: Timestamp;
  // Signal that set this state.
  stateSource: StateSource;
  // Detail, mandatory for `unknown` and `error`.
  stateReason: Label | null;
  // Process alive. `false` does not mean finished: an idle session loses its process after about an hour. Null if not applicable.
  processAlive: boolean | null;
  // Last signal received from the source.
  lastSignalAt: Timestamp | null;
  // Tool in progress.
  currentTool: ToolActivity | null;
  // Task in progress for the character card, neutralised and masked.
  activity: string | null;
  // Wait in progress.
  waiting: SessionWaiting | null;
  // What is possible.
  capabilities: Capabilities;
  // Branch, read from the `.git` files, never by running `git`.
  branch: string | null;
  // Name of the worktree, without a path.
  worktree: string | null;
  // Current folder relative to the project root. Never absolute.
  workdir: string | null;
  // Start, first value seen: the source `startedAt` may change.
  startedAt: Timestamp;
  // Known end.
  endedAt: Timestamp | null;
  // Cumulative working time, if known. Elapsed time is computed with `startedAt`.
  durationMs: DurationMs | null;
  // Context used.
  context: ContextUsage | null;
  // Estimated cost.
  cost: CostInfo | null;
  // Model.
  model: ModelInfo | null;
  // Observed permission mode.
  permissionMode: PermissionMode | null;
  // For Codex: the preset of the thread, from its launch when Shelltown starts it, otherwise from its rollout. Null for Claude Code, or while unknown.
  codexMode: CodexMode | null;
  // Why the CLI was last launched in its cautious mode rather than the default of Settings (`ModeHeld`, issue #152). Null when that default applied, is cautious itself, or is not Shelltown's to apply (an observed session).
  modeHeld: ModeHeld | null;
  // Claude Code in Shelltown's own terminal: `true` while its CLI runs with Remote Control (started by the setting `remoteControlAtStartup` Shelltown gives it, never `--remote-control`, which notifies the person's phone at every conversation: the conversation can be followed and continued from claude.ai/code and the Claude app), `false` while it runs without it (the person's own Claude Code setting, "Enable Remote Control for all sessions", may still connect it). Null when it does not apply: Codex, an observed session, no process, the demo. Changed with `session.remoteControl`.
  remoteControl: boolean | null;
  // Live or recent subagents.
  subagents: Subagent[];
  // Terminal screen.
  terminal: TerminalInfo;
  // What `session.outbox` holds, counted (office, hover card, dashboard). Null when all three are zero (null rather than absent, so that a `session.updated` patch can clear it).
  outbox: {
    // Waiting for an empty prompt or a resume.
    queued: number;
    // Pasted, evidence awaited.
    unconfirmed: number;
    // Not delivered, kept with their text.
    failed: number;
  } | null;
  // Counters.
  stats: SessionStats;
  // Alerts to show, for example two writers detected.
  warnings: Label[];
  // Experimental source. False for Codex since decision 0017; the demo uses it to simulate Codex.
  experimental: boolean;
  // In the archive.
  archived: boolean;
  // Time of archiving.
  archivedAt: Timestamp | null;
  // Original session if `--resume` created a copy.
  resumedFrom: SessionId | null;
}

// JSON Merge Patch (RFC 7396) style merge on `Session`. Only the changed fields. An array replaces the old one. `id` and `appearanceSeed` never change. `source` changes in one case: Shelltown takes over a session started in Claude Desktop or a terminal (`claude-local` becomes `claude-spawned`, decision 0025).
type SessionPatch = Partial<Omit<Session, "id" | "appearanceSeed">>;

// Heavy or rare data, read on demand.
interface SessionDetails {
  // Files touched.
  filesTouched: PathRef[];
  // Task list of the agent.
  todos: {
    // Neutralised label.
    text: string;
    // State.
    state: "pending" | "in_progress" | "done";
  }[];
  // The most recent notices of the conversation, oldest first: 8 at most, none older than 24 h. New ones arrive through `session.notice`.
  notices: SessionNotice[];
}
```
<!-- /gen -->

#### What sets the state

The engine computes the state, so that all clients see the same thing. It starts from `status`, the hooks, the screen of a hosted CLI and the transcript, **never from the `state` field alone of `claude agents`**: that one comes from a request to a model at the end of a turn. `status` comes from the process.

| State | Hosted session (`claude-spawned`, `discussion`, `codex` started in Shelltown) | Observed session (`claude-local`) | On screen |
|---|---|---|---|
| `working` | `UserPromptSubmit`, a busy screen, or the person's line in the transcript or rollout | `UserPromptSubmit`, or `status: busy` without an open tool | Typing, the screen scrolls |
| `tool` | `PreToolUse` until `PostToolUse` or `PostToolUseFailure`, or a `tool_use` without a result in the transcript | `PreToolUse` until `PostToolUse` or `PostToolUseFailure`. Without hooks: `tool_use` without a result in the transcript | Bubble and gesture |
| `waiting_permission` | `PermissionRequest` (Claude Code, decided on the notch), or a dialog on the CLI's screen (`state.terminal_dialog`: a Codex approval, a trust question, an `AskUserQuestion`), answered in the terminal | `PermissionRequest`, or `status: waiting` with `waitingFor: permission prompt` | Hand raised, takes priority over everything |
| `waiting_answer` | Not used: a question in the CLI is a dialog of its screen (`waiting_permission`) | `PermissionRequest` of `AskUserQuestion`, or `waitingFor: input needed` | Hand raised, takes priority over everything |
| `done` | `Stop`, or the end of the turn in the transcript with an idle screen, during `doneHoldMs` | `Stop`, confirmed by `status: idle`, during `doneHoldMs` | Small celebration |
| `idle` | After `done`. Or an interrupted turn: not an error | `status: idle` | Waits at the desk |
| `break` | `idle` since `breakAfterMs` | Same, including without a process | Break, coffee, sofa |
| `error` | API error in the transcript, or exit with a failure code | API error seen in the transcript | Scratches the head |
| `stopped` | The CLI ended, or a stop was requested | `SessionEnd`, or `state: stopped` without a process | Tidies up and leaves |
| `unknown` | No signal anymore | Process gone without `SessionEnd` (SIGKILL) | Uncertainty visual, `stateReason` mandatory |

Rules that avoid lying:

- **`processAlive: false` is not an end.** An idle session loses its process after about an hour (documentation, not observed in tests). It stays `idle` or `break`. Only an end signal gives `stopped`.
- **`Stop` is not reliable.** It is not sent after a "No" or an interruption. `done` also relies on `status` and on `result`.
- **The source `startedAt` may change** after a stop. `Session.startedAt` keeps the first value seen.
- **`UserPromptSubmit` with `<task-notification>`** starts a turn, but it is not a message from a person: `origin: task_notification`.
- **`/clear` changes the identifier of the source** (`conversation_reset`). `Session.id`, the character and the room do not move. Only `provider.sessionId` changes, and a `notice` block marks the spot.
- **`break` starts after a delay set by the engine** (`breakAfterMs`, 90 s by default), so that all clients agree. If a request arrives, `waiting_*` takes over right away.

#### Capability matrix

A session Shelltown starts or continues is hosted (decision 0030): the provider's interactive CLI in a pseudo-terminal of the
engine. That covers `claude-spawned`, `discussion` and a `codex` session started or continued in Shelltown.

| Source | `canRead` | `canReply` | `canApprove` | `canStop` | `canResume` |
|---|---|---|---|---|---|
| Hosted, CLI running | `live`, `transcript` | `direct` | `native_surface` for Claude Code; refused for Codex (`cap.approve.codex_terminal`: its approvals are answered in its terminal) | `interrupt`, `terminate` | refused (`cap.resume.alive`) |
| Hosted, no process | `live`, `transcript` | `resume`: a message resumes it, from the archives too | refused | refused | `in_place` |
| `claude-local`, a process elsewhere | `transcript` | refused (`cap.reply.elsewhere`) | `native_surface` if the hook is active, otherwise refused | refused | refused (`cap.resume.elsewhere`) |
| `claude-local`, no process | `transcript` | `takeover` ("Continue in Shelltown") | refused | refused | `takeover` |
| `codex`, observed in `~/.codex` | `state` | `takeover` | refused | refused | `takeover` |
| `demo` | `simulated` | `simulated` | `simulated` | `simulated` | refused |

Any `canApprove` becomes a refusal with a reason if the native helper is not running. Questions (`AskUserQuestion`, Codex
approvals, trust questions) and the model are answered and changed in the CLI itself: no capability covers them.

#### Terminal screen, per source

| Source | Level | What the page shows |
|---|---|---|
| Hosted, CLI running | `live_screen` | The CLI's own screen, through `terminal.subscribe`; the person types into it (`terminal.input`) |
| Hosted, no process | `none` | A placard with its action (Resume) |
| `claude-local`, `codex` observed | `none` | A placard: its state, and "Continue in Shelltown" once nothing else has a process on it |

No session shows a copy of its log in place of a terminal.

### World

<!-- gen:types ThemeId Room RepoConfig Project ToolStat -->
```ts
// Room theme. Values from `web/src/art/decor/themes.ts`: `bois`, `studio`, `bistrot`, `asie`, `trattoria`, `loft`, `deco`, `nuit`, `pause`. Open list: an unknown theme is displayed with `bois`.
type ThemeId = string;

// Room. The client computes its position from `row`, `order` and the size of its neighbours: a room that grows pushes the others without ever reordering them.
interface Room {
  // Identifier.
  id: RoomId;
  // Project, null for a common space.
  projectId: ProjectId | null;
  // Role of the room. `hotdesks`: the Hot desks, ONE room for every session with no project (home folder, discussions, scratch chats). `meeting`: the meeting room, four seats around a table.
  kind: "project" | "hotdesks" | "break" | "meeting";
  // Name, editable.
  name: string;
  // Chosen by a person.
  nameIsCustom: boolean;
  // Theme, assigned in a stable way, editable.
  theme: ThemeId;
  // Chosen by a person.
  themeIsCustom: boolean;
  // Row. 0 against the bay window. Persisted.
  row: number;
  // Order within the row. Persisted.
  order: number;
  // Number of seats, in modules of 4.
  seats: number;
  // Non-archived sessions.
  activeSessions: number;
  // Creation.
  createdAt: Timestamp;
}

// State of the repository configuration. As long as `state` is not `approved`, sessions started by Shelltown run with `--setting-sources user`.
interface RepoConfig {
  // Review done or not.
  state: "not_applicable" | "unreviewed" | "approved" | "changed";
  // Hooks declared by the repository.
  hooks: number;
  // MCP servers declared.
  mcpServers: number;
  // Keys of `env` declared. The values do not pass through here.
  envKeys: number;
  // Permission rules declared.
  permissionRules: number;
  // Last review.
  reviewedAt: Timestamp | null;
}

// Project: repository root deduced from the `.git` files, so several worktrees go into the same room. No absolute path: `hint` is enough to tell two projects with the same name apart.
interface Project {
  // Identifier.
  id: ProjectId;
  // Name, last segment of the root.
  name: string;
  // Last two segments, prefixed with `…/`.
  hint: string | null;
  // `virtual`: no folder (discussions).
  kind: "git" | "folder" | "virtual";
  // Its room.
  roomId: RoomId | null;
  // Known worktrees.
  worktrees: number;
  // Repository review.
  repoConfig: RepoConfig;
  // The person allowed Shelltown to read the pull requests of this project with their `gh` account (native gesture, issue #38). Absent or false: not allowed. Information only: the engine checks its own sealed record before every read.
  ghRead?: boolean;
  // One of the person's projects, offered where a folder is chosen (New session, meeting, project panels): a project with a conversation in the office, otherwise a folder that still exists, outside temporary locations and the data folders of this app, Claude and Codex (unless the person chose it in this run), whose conversations are not all hidden. Absent or false: known (its rooms, sessions and archives keep it) but not offered. Computed by the engine, never stored.
  listed?: boolean;
  // The person archived the project (`project.archive`): its room and sidebar section are gone, its conversations went to the archives, and it is no longer offered (`listed`). Absent or false: not archived. A conversation started in its folder brings it back by itself.
  archived?: boolean;
  // When it was archived. The conversations archived with it carry the same `archivedAt`, which is how `project.archive` with `archived: false` finds them again.
  archivedAt?: Timestamp;
  // Last use: the latest activity of its conversations that are not hidden, or when the person chose the folder.
  lastActiveAt: Timestamp | null;
  // First seen.
  createdAt: Timestamp;
}

// Toolbar entry. `kind: mcp_server` carries the connection state of a server, even if none of its tools has been used yet. Counters run from `since`.
interface ToolStat {
  // Identifier.
  id: ToolId;
  // Nature.
  kind: "builtin" | "mcp_tool" | "mcp_server" | "other";
  // Name from the source, for example `Bash`, `mcp__server__tool` or `server`.
  name: string;
  // Readable label.
  label: string;
  // Original generic icon, never a logo.
  icon: ToolIcon;
  // MCP server.
  mcpServer: string | null;
  // Number of uses.
  count: number;
  // Uses in progress, for the lighting.
  activeCount: number;
  // Failures.
  failureCount: number;
  // Denials.
  deniedCount: number;
  // Last use.
  lastUsedAt: Timestamp | null;
  // Start of the count: midnight, local time of the engine.
  since: Timestamp;
  // Reported outage. Null if nothing to report.
  outage: {
    // Since when.
    since: Timestamp;
    // Readable reason.
    reason: Label;
  } | null;
}
```
<!-- /gen -->

### Conversation

<!-- gen:types Delivery OutboxItem SessionNotice MessageAuthor TokenUsage Message Block ContentBlock TextBlock ThinkingBlock CodeBlock DiffHunk DiffBlock ImageBlock FileBlock ToolBlock PermissionBlock NoticeBlock UnsupportedBlock SearchHit -->
```ts
// Tracking of a message sent by a person. `queued` then `started` live. `unconfirmed`: submitted to a hosted CLI, no evidence of delivery yet (the hook or the transcript has not shown the message); it moves to `started` when the evidence arrives. `failed`: not delivered.
type Delivery = "queued" | "started" | "unconfirmed" | "failed";

// A message Shelltown still holds for a session (its durable send record), shown around the terminal now that no chat shows it. A delivered message leaves the outbox; a failed one stays, with its text, until the person sends it again or discards it (24 h at most). The text is the person's content: it goes only to the connections of the principal.
interface OutboxItem {
  // Identifier of the send record, the one `session.send` answered.
  messageId: MessageId;
  // What was sent, cut to 2,000 characters for display.
  text: string;
  // The text was cut.
  truncated: boolean;
  // How many files went with it.
  attachments: number;
  // When it was sent, or sent again.
  at: Timestamp;
  // `queued`: waits for an empty prompt, or for the session to resume. `unconfirmed`: pasted, the delivery evidence is still awaited. `failed`: not delivered (the session ended, the queue gave up after 30 minutes, Shelltown quit or crashed, or no evidence came).
  state: "queued" | "unconfirmed" | "failed";
  // Failed after a paste that was never confirmed: the CLI may have received it, so sending it again may deliver it twice. `session.retrySend` then answers `unconfirmed` unless `force` says the person chose to send it again anyway.
  maybeDelivered: boolean;
}

// What Shelltown did to or around a conversation ("Continued in Shelltown", "Brought back from the archives", a handover or a hand-back), shown around the terminal. It is also stored in the conversation as a system line, so that the export shows it.
interface SessionNotice {
  // Stable: the identifier of the stored line.
  id: string;
  // When.
  at: Timestamp;
  // Weight.
  level: "info" | "warning";
  // What happened.
  label: Label;
  // The conversation the notice points to (the other side of a handover or a hand-back).
  link?: {
    // The other conversation.
    sessionId: SessionId;
  };
}

// Author.
interface MessageAuthor {
  // Nature.
  kind: "human" | "agent" | "subagent" | "system";
  // If sent by a principal known to Shelltown.
  principalId: PrincipalId | null;
  // Name to display, if useful.
  label: string | null;
}

// Tokens of a message. The engine de-duplicates by `message.id`: one transcript line per block repeats the same `usage`.
interface TokenUsage {
  // Input.
  input: number;
  // Output.
  output: number;
  // Read from cache.
  cacheRead: number;
  // Written to cache.
  cacheWrite: number;
}

// Message of a conversation, read from the CLI's transcript (or rollout). One transcript line per block becomes a single message; the result of a tool joins its `tool` block.
interface Message {
  // Stable.
  id: MessageId;
  // Session.
  sessionId: SessionId;
  // `seq` number of its last modification, for `transcript.subscribe`.
  rev: Seq;
  // Position in the session.
  ordinal: number;
  // Role.
  role: "human" | "assistant" | "system";
  // How it arrived. `peer_message`: the model reads it as a message from another session, not from a person. `task_notification`: `<task-notification>`, never presented as written by a person.
  origin: "shelltown" | "terminal" | "peer_message" | "task_notification" | "model" | "engine" | "simulation" | "unknown";
  // Author.
  author: MessageAuthor;
  // Subagent, if the message is its own.
  subagentId: string | null;
  // Creation.
  createdAt: Timestamp;
  // End.
  completedAt: Timestamp | null;
  // State.
  status: "complete" | "interrupted" | "error";
  // For a sent message, otherwise null.
  delivery: Delivery | null;
  // Model.
  model: string | null;
  // Tokens.
  usage: TokenUsage | null;
  // Secrets masked in this message. The text carries a localised marker in their place (for example `[secret hidden]`).
  redactions: number;
  // Content.
  blocks: Block[];
}

// Content block. Everything is hostile by default: no field carries HTML, and no block triggers an action. A client that does not know `kind` displays "unsupported content".
type Block = TextBlock | ThinkingBlock | CodeBlock | DiffBlock | ImageBlock | FileBlock | ToolBlock | PermissionBlock | NoticeBlock | UnsupportedBlock;

// Block allowed in the input or the result of a tool: no nested tool, no permission.
type ContentBlock = TextBlock | CodeBlock | DiffBlock | ImageBlock | FileBlock | UnsupportedBlock;

// Text. Escape sequences already removed by the engine. The Markdown is split into tokens on the client side and rendered in the DOM, never through `innerHTML`. Fenced code blocks stay in this text.
interface TextBlock {
  // Type.
  kind: "text";
  // Format.
  format: "markdown" | "plain";
  // Content.
  text: string;
  // Cut at `limits.maxMessageBytes`.
  truncated: boolean;
  // Full version, as `text/plain`.
  fullMedia: MediaRef | null;
}

// Reasoning, hidden by default depending on the display mode.
interface ThinkingBlock {
  // Type.
  kind: "thinking";
  // Content.
  text: string;
}

// Structured code: content read or written by a tool.
interface CodeBlock {
  // Type.
  kind: "code";
  // Language for highlighting, open list.
  language: string | null;
  // Content.
  text: string;
  // File concerned.
  path: PathRef | null;
  // Cut.
  truncated: boolean;
  // Full version.
  fullMedia: MediaRef | null;
}

// Piece of a diff. Each line starts with a space, `+` or `-`.
interface DiffHunk {
  // First line, before.
  oldStart: number;
  // Number of lines, before.
  oldLines: number;
  // First line, after.
  newStart: number;
  // Number of lines, after.
  newLines: number;
  // Prefixed lines.
  lines: string[];
}

// File modification.
interface DiffBlock {
  // Type.
  kind: "diff";
  // File.
  path: PathRef | null;
  // Nature.
  change: "modify" | "create" | "delete" | "rename";
  // Language.
  language: string | null;
  // Lines added.
  added: number;
  // Lines removed.
  removed: number;
  // Binary file: no lines.
  binary: boolean;
  // Pieces.
  hunks: DiffHunk[];
  // Cut.
  truncated: boolean;
  // Full diff.
  fullMedia: MediaRef | null;
}

// Image. A remote image is never loaded automatically. A path read from a transcript does not create a media.
interface ImageBlock {
  // Type.
  kind: "image";
  // Whether it can be shown.
  state: "available" | "blocked_remote" | "blocked_scope" | "missing" | "refused_type";
  // If `available`.
  media: MediaRef | null;
  // Neutralised replacement text.
  alt: string | null;
  // Real host, if `blocked_remote`.
  remoteHost: string | null;
}

// Attachment or quoted file, without automatic preview.
interface FileBlock {
  // Type.
  kind: "file";
  // Whether it can be read.
  state: "available" | "missing" | "refused_type";
  // Neutralised name.
  name: string | null;
  // If `available`.
  media: MediaRef | null;
  // Path, if known.
  path: PathRef | null;
}

// Tool call and its result. `outputTiming` honestly says when the result arrives: transcripts have no partial output.
interface ToolBlock {
  // Type.
  kind: "tool";
  // Call identifier.
  toolUseId: string | null;
  // Toolbar entry.
  toolId: ToolId | null;
  // Name from the source.
  name: string;
  // Label.
  label: string;
  // Icon.
  icon: ToolIcon;
  // MCP server.
  mcpServer: string | null;
  // State.
  status: "pending" | "running" | "done" | "failed" | "denied" | "interrupted";
  // Start.
  startedAt: Timestamp | null;
  // End.
  endedAt: Timestamp | null;
  // Duration.
  durationMs: DurationMs | null;
  // `final_only`: "result at the end of the command".
  outputTiming: "final_only" | "live";
  // Input, secrets masked.
  input: {
    // One-line summary.
    summary: string | null;
    // Detail: command, diff, instruction, plan.
    blocks: ContentBlock[];
  };
  // Result, null as long as unknown.
  result: {
    // Error.
    isError: boolean;
    // Summary.
    summary: string | null;
    // Exit code, if a command.
    exitCode: number | null;
    // Interrupted.
    interrupted: boolean;
    // Detail.
    blocks: ContentBlock[];
    // Cut: `stdout` at 30,000 characters, `<persisted-output>` beyond.
    truncated: boolean;
    // Full output.
    fullMedia: MediaRef | null;
  } | null;
}

// Permission request visible in the chat. This block contains **no decision command**: the client can only ask for the native surface to be opened.
interface PermissionBlock {
  // Type.
  kind: "permission";
  // Summary.
  permission: PermissionSummary;
}

// Fact from the life of the session. `label.code` is for example `notice.compact_boundary`, `notice.conversation_reset`, `notice.api_retry`, `notice.interrupted`, `notice.permission_denied`, `notice.two_writers`, `notice.continued_in_shelltown`. A compaction is not an error.
interface NoticeBlock {
  // Type.
  kind: "notice";
  // Severity.
  level: "info" | "warning" | "error";
  // Text.
  label: Label;
}

// Content the tolerant reader could not interpret. The engine reports it instead of silently losing it.
interface UnsupportedBlock {
  // Type.
  kind: "unsupported";
  // Type seen in the source.
  sourceType: string | null;
  // Text.
  label: Label;
}

// Search result. `snippet` is split into pieces: no HTML, highlighting through `match`. Secrets masked.
interface SearchHit {
  // Nature.
  kind: "session" | "message" | "room" | "project";
  // Relevance, relative to this response.
  score: number;
  // Title.
  title: string;
  // Excerpt.
  snippet: {
    // Piece.
    text: string;
    // Matches the query.
    match: boolean;
  }[];
  // Time of the content.
  at: Timestamp | null;
  // Session to open.
  sessionId: SessionId | null;
  // Message to reach.
  messageId: MessageId | null;
  // For a `message` hit: who wrote it (`Message.role`). Null for the other kinds.
  role: "human" | "assistant" | "system" | null;
  // Room.
  roomId: RoomId | null;
  // Project.
  projectId: ProjectId | null;
}
```
<!-- /gen -->

### Permissions and gestures, as seen by a client

<!-- gen:types PermissionState PermissionSummary GestureKind GestureStatus NeedsGesture McpAgent McpCli McpStatus -->
```ts
// `allowed`, `denied`: known outcome. `withdrawn`: withdrawn (answered elsewhere, hook ended). `expired`: delay passed without a decision. `unknown`: settled outside Shelltown, outcome not yet known.
type PermissionState = "pending" | "allowed" | "denied" | "withdrawn" | "expired" | "unknown";

// Summary for clients: **neither full input, nor fingerprint, nor absolute folder**. Secrets masked. Only the native surface receives the full request, on the decision channel.
interface PermissionSummary {
  // Identifier.
  id: PermissionId;
  // Session.
  sessionId: SessionId;
  // Requesting subagent.
  subagentId: string | null;
  // State.
  state: PermissionState;
  // Name from the source.
  toolName: string;
  // Label.
  toolLabel: string;
  // Icon.
  icon: ToolIcon;
  // MCP server.
  mcpServer: string | null;
  // Neutralised summary.
  summary: string;
  // Class given by the strict reader.
  risk: "simple" | "risky" | "unknown_shape";
  // Start.
  requestedAt: Timestamp;
  // End of the hook delay. After that, the normal request stands alone.
  expiresAt: Timestamp | null;
  // End.
  resolvedAt: Timestamp | null;
  // Who settled the request.
  resolvedBy: "native_surface" | "terminal" | "other_hook" | "host_rule" | "timeout" | "session_end" | "unknown" | null;
  // Can a decision be made on the native surface? Gives the client no right.
  decidable: Capability;
}

// Actions that require a native gesture on the trusted surface. `default_mode`: a permissive default for new conversations (`settings.set`).
type GestureKind = "repo_trust" | "hook_install" | "hook_uninstall" | "permission_mode" | "folder_pick" | "launch_at_login" | "setup_change" | "pr_read" | "managed_write" | "file_pick" | "default_mode" | "mcp_connect" | "mcp_disconnect" | "open_path";

// Client view of a native gesture. The detail displayed stays on the decision channel.
interface GestureStatus {
  // Identifier.
  id: GestureId;
  // Nature.
  kind: GestureKind;
  // State.
  state: "pending" | "confirmed" | "cancelled" | "expired" | "failed";
  // Short text.
  label: Label;
  // Session concerned.
  sessionId: SessionId | null;
  // Project concerned.
  projectId: ProjectId | null;
  // Requester.
  requestedBy: Actor;
  // Creation.
  createdAt: Timestamp;
  // Expiry.
  expiresAt: Timestamp | null;
  // End.
  resolvedAt: Timestamp | null;
  // Why it is `failed` although the person confirmed it: what it was to do could not be done (the project's folder is gone, the CLI cannot be used…). Absent otherwise.
  reason?: Label;
}

// Response of a request that waits for a native gesture. What follows arrives through `gesture.updated` and through the event of the change itself.
interface NeedsGesture {
  // Gesture pending.
  status: "needs_gesture";
  // The gesture.
  gesture: GestureStatus;
}

// Who acted through Shelltown's MCP server. The engine knows it from the code signature of the process that started the MCP helper, never from what the client says: `claude_code` (a `claude` signed by its publisher), `codex` (a `codex` signed by its publisher), `agent` (anything else).
type McpAgent = "claude_code" | "codex" | "agent";

// Shelltown's MCP server and one CLI. No path: the helper's path is shown only by the native gesture that connects it.
interface McpCli {
  // For Codex: turned on in Settings. Always true for Claude Code.
  enabled: boolean;
  // The CLI can be used: found (and, for Codex, turned on in Settings).
  found: boolean;
  // What the CLI's configuration says, read from its own file (`.claude.json`, `.codex/config.toml`) and never by running the CLI. `yes`: its user configuration runs this copy's MCP helper under the name `shelltown`; `other`: an entry of that name runs something else (often this app at an earlier place); `elsewhere`: Claude Code has a `shelltown` entry only in a project's own settings; `unknown`: the file could not be read.
  connected: "yes" | "no" | "other" | "elsewhere" | "unknown";
  // A read of the configuration is running: `connected` is the last one known.
  reading: boolean;
  // The person connected it with the native gesture and has not disconnected it since: only then (or while a setup session they started is alive) does the engine serve the MCP helper's calls. Never written by a request or by the MCP server.
  allowed: boolean;
  // The command a confirmed gesture started is running.
  running: boolean;
  // The last command a confirmed gesture ran for this CLI, since the engine started.
  last: {
    // Action.
    action: "connect" | "disconnect" | "reconnect";
    // The command succeeded.
    ok: boolean;
    // Why it failed: a short text of the catalog, never the CLI's output.
    reason: Label | null;
    // When it ended.
    at: Timestamp;
  } | null;
  // A setup session can start now: the CLI is found and the demo is not running.
  setup: boolean;
}

// Shelltown's MCP server with Claude Code and with Codex.
interface McpStatus {
  // Claude Code.
  claude: McpCli;
  // Codex.
  codex: McpCli;
}
```
<!-- /gen -->

### Usage and general state

<!-- gen:types Usage Adapter Protection DemoStatus Settings Snapshot DiagStats -->
```ts
// Floating counters and global usage. No token, no account address. `limits` stays empty as long as no reliable source provides them.
interface Usage {
  // Time.
  asOf: Timestamp;
  // Per state.
  counters: {
    // Non-archived.
    sessions: number;
    // `working`.
    working: number;
    // `tool`.
    tool: number;
    // `waiting_permission` and `waiting_answer`.
    waiting: number;
    // `idle`.
    idle: number;
    // `break`.
    onBreak: number;
    // `done`.
    done: number;
    // `error`.
    error: number;
    // `stopped`.
    stopped: number;
    // `unknown`.
    unknown: number;
  };
  // Tokens since midnight, local time.
  tokens: TokenUsage;
  // Estimated cost.
  cost: {
    // Sum of the sessions.
    usd: number;
    // True in v1.
    estimated: boolean;
  } | null;
  // Known limits.
  limits: {
    // Identifier.
    id: string;
    // Name of the limit.
    label: Label;
    // Percentage.
    percentUsed: number | null;
    // Reset.
    resetsAt: Timestamp | null;
  }[];
}

// State of a source, for a bench or a diagnostic: the app shows only Claude Code's folder missing (Settings › Claude Code).
interface Adapter {
  // Source.
  id: SessionSource;
  // State.
  state: "active" | "inactive" | "unavailable" | "error";
  // Experimental.
  experimental: boolean;
  // Tried against the real source.
  testedForReal: boolean;
  // For example "requires a claude.ai login". Being logged out is a normal state.
  reason: Label | null;
  // Version of the source.
  version: string | null;
}

// State of the permissions hook. A process of the same user can modify the settings file: `tampered` is clearly displayed as "protection inactive".
interface Protection {
  // State.
  state: "not_installed" | "active" | "inactive" | "tampered";
  // Readable reason.
  reason: Label | null;
  // Last check.
  checkedAt: Timestamp;
}

// Demo mode: the only one allowed to simulate activity. When `active` is true, the client signals it on screen.
interface DemoStatus {
  // Simulation in progress.
  active: boolean;
  // Name of the scenario.
  scenario: string | null;
  // Seed: same seed, same events.
  seed: number | null;
  // Speed.
  speed: number | null;
  // Start.
  startedAt: Timestamp | null;
}

// Shelltown settings. List of keys in the Settings section. Never an API key, nor any setting of `~/.claude`.
type Settings = Record<string, unknown>;

// Complete snapshot of the world, at the `seq` number of its frame. Archived sessions are not in it: `session.list` gives them.
interface Snapshot {
  // Rooms.
  rooms: Room[];
  // Projects.
  projects: Project[];
  // Non-archived sessions.
  sessions: Session[];
  // Sessions in the archive.
  archivedCount: number;
  // At this start, the database could not be trusted (a damaged file, a newer version): it was set aside, untouched, and a fresh one began. The archives fill again from the CLIs' transcripts.
  storeSetAside: boolean;
  // Toolbar.
  tools: ToolStat[];
  // Meetings in progress, and the last one finished.
  meetings: Meeting[];
  // Requests pending.
  permissions: PermissionSummary[];
  // Gestures pending.
  gestures: GestureStatus[];
  // Usage.
  usage: Usage;
  // Sources.
  adapters: Adapter[];
  // Hook.
  protection: Protection;
  // Settings.
  settings: {
    // Common to the engine.
    engine: Settings;
    // Specific to the principal.
    principal: Settings;
  };
  // Demo mode.
  demo: DemoStatus;
}

// Internal performance counters. Only numbers and field names: no content, no path.
interface DiagStats {
  // Since launch.
  uptimeMs: DurationMs;
  // Last number.
  headSeq: Seq;
  // Stream.
  events: {
    // Numbered events emitted.
    emitted: number;
    // Merged before sending.
    coalesced: number;
    // `sync.reset` sent.
    resets: number;
  };
  // Connections.
  connections: {
    // Connection.
    id: ConnectionId;
    // Declared type.
    clientKind: string;
    // Frames in the queue.
    queuedFrames: number;
    // Bytes in the queue.
    queuedBytes: number;
    // Bytes sent.
    sentBytes: number;
  }[];
  // Hooks.
  hooks: {
    // Observation hooks received.
    observed: number;
    // Requests received.
    permissions: number;
    // Engine handling, median, in microseconds.
    handlingP50Us: number | null;
    // Engine handling, 99th percentile.
    handlingP99Us: number | null;
  };
  // Incremental reading.
  transcripts: {
    // Files followed.
    filesWatched: number;
    // Bytes read.
    bytesRead: number;
    // Bytes appended by the sources.
    bytesAppended: number;
    // Full re-reads: must stay at 0 outside truncation.
    fullRereads: number;
    // Lines read.
    linesParsed: number;
    // Unknown types ignored.
    linesIgnored: number;
    // Unreadable lines counted and dropped.
    linesBroken: number;
    // Longest line seen.
    longestLineBytes: number;
  };
  // Calls to `claude agents --json`.
  agentListCalls: number;
  // The engine itself.
  process: {
    // Cumulative CPU time.
    cpuTimeMs: DurationMs;
    // Physical footprint.
    footprintBytes: number;
  };
}
```
<!-- /gen -->

### Settings

`settings` only touches the settings of Shelltown. Never an API key, which stays in the keychain, and never a setting of `~/.claude`.

| Key | Scope | Value | Default |
|---|---|---|---|
| `breakAfterMs` | `engine` | Delay before the break | 90,000 |
| `doneHoldMs` | `engine` | Duration of `done` | 8,000 |
| `adapters.codex.enabled` | `engine` | Codex source: threads observed in `~/.codex` and sessions started by Shelltown | true |
| `adapters.codex.approval` | `engine` | Approval of the Codex threads that Shelltown starts: `on-request`, `never` (`untrusted`, which `codex -a` does not take, reads as `on-request`). Read with the sandbox as one of Codex's presets: Read Only (`on-request`, `read-only`), Default (`on-request`, `workspace-write`), Full Access (`never`, `danger-full-access`). A pair with `never` or `danger-full-access` is written by its native gesture only (`settings.set`) | `on-request` |
| `adapters.codex.sandbox` | `engine` | Sandbox of these threads: `read-only`, `workspace-write`, `danger-full-access` | `workspace-write` |
| `defaults.permissionMode` | `engine` | The mode new Claude Code conversations start in, and the widest one a conversation resumes in (the client preselects it, `session.create` covers it, `session.resume` keeps the mode a conversation was launched in when it covers it): `manual`, `plan`, `auto` (the factory default, read without a seal), or, written by its native gesture only, `acceptEdits`, `bypassPermissions`, and `auto` again once narrowed | `auto` |
| `launchAtLogin` | `engine` | Launch at login. Native gesture | false |
| `locale` | `principal` | `fr` or `en` | system language |
| `sound.enabled`, `sound.volume` | `principal` | Ambient sound | false, 0.4 |
| `motion.mode` | `principal` | `system`, `reduced`, `full` (decision 0003) | `system` |
| `render.maxFps` | `principal` | 60 or 120 | 60  |
| `notify.notch`, `notify.system` | `principal` | Notch, macOS notification | true |

## 9. Request reference

<!-- gen:request-table -->
| Method | Scope | Role |
|---|---|---|
| [`session.list`](#sessionlist) | `read` | Paginated list of sessions, mostly for the archive. |
| [`session.details`](#sessiondetails) | `read` | Heavy data of a session: models, commands, MCP servers, files touched, task list. |
| [`session.create`](#sessioncreate) | `manage` | Creates a driven session or a discussion. |
| [`session.retrySend`](#sessionretrysend) | `chat` | Sends a message of the outbox again (`OutboxItem.messageId`), with its original idempotency key, by the paths of `session.send` (a session without a process is resumed). |
| [`session.outbox`](#sessionoutbox) | `read` | What Shelltown still holds for a session: messages queued, pasted without evidence yet, or not delivered (`OutboxItem`), oldest first. |
| [`session.discardSend`](#sessiondiscardsend) | `chat` | Forgets a message of the outbox. |
| [`session.send`](#sessionsend) | `chat` | Sends a message to a session. |
| [`session.stop`](#sessionstop) | `chat` | Stops the current turn or ends the session, depending on `capabilities.canStop.modes`. |
| [`session.resume`](#sessionresume) | `manage` | Resumes a session without a process. |
| [`session.archive`](#sessionarchive) | `manage` | Sends a session to the archive, or brings it back. |
| [`session.customize`](#sessioncustomize) | `manage` | Chooses the role, appearance and desk objects of an agent. |
| [`session.remoteControl`](#sessionremotecontrol) | `manage` | Turns Remote Control on or off for one Claude Code conversation Shelltown runs in its terminal: on, the conversation can be followed and continued from claude.ai/code and the Claude mobile app, as Claude Code's own Remote Control allows. |
| [`session.rename`](#sessionrename) | `manage` | Renames a session. |
| [`transcript.page`](#transcriptpage) | `read` | Reads a page of messages. |
| [`session.changes`](#sessionchanges) | `read` | What a session changed and verified: one entry per modified file, with the combined change of its successive calls, and the commands that look like checks with their outcome. |
| [`session.deliverables`](#sessiondeliverables) | `read` | The files a session produced that a person reads or opens (documents, web pages, images), with their successive versions and, when the transcript has it, the content of each version. |
| [`project.deliverables`](#projectdeliverables) | `read` | The deliverables of all the sessions of a project, most recently written first. |
| [`transcript.subscribe`](#transcriptsubscribe) | `read` | Subscribes to the messages of a session (the feed that refreshes Changes and deliverables): `message.upserted` is sent only to subscribers. |
| [`transcript.unsubscribe`](#transcriptunsubscribe) | `read` | Ends the subscription. |
| [`journal.subscribe`](#journalsubscribe) | `read` | Opens the raw journal of a session: the latest lines, then `journal.entry` as it goes. |
| [`journal.unsubscribe`](#journalunsubscribe) | `read` | Closes the raw journal. |
| [`search`](#search) | `read` | Full-text search in the history, and direct jump to an agent (⌘K). |
| [`terminal.subscribe`](#terminalsubscribe) | `terminal` | Opens the live screen of a session Shelltown hosts (`TerminalInfo.hosted`) while its CLI runs, or of a shell of the tools' dock (`shell.open`): `readOnly` is false and `terminal.input` is accepted. |
| [`terminal.unsubscribe`](#terminalunsubscribe) | `terminal` | Closes the terminal screen. |
| [`session.openOptions`](#sessionopenoptions) | `local` | The ways of opening the session in another tool, only those that work now for it. |
| [`session.openIn`](#sessionopenin) | `local` | Opens the session in Terminal or in Claude Desktop. |
| [`room.rename`](#roomrename) | `manage` | Renames a room. |
| [`room.setTheme`](#roomsettheme) | `manage` | Changes the theme of a room. |
| [`meeting.create`](#meetingcreate) | `manage` | Gathers 2 to 4 agents around a topic, Claude Code or Codex each. |
| [`meeting.stop`](#meetingstop) | `manage` | Stops a meeting: interrupts the turns in progress and ends all its sessions. |
| [`toolstat.sessions`](#toolstatsessions) | `read` | Sessions concerned by a toolbar entry. |
| [`project.archive`](#projectarchive) | `manage` | Archives a whole project, or brings it back: its room and sidebar section go, its conversations go to the archives (one `archivedAt` for all), and it leaves the pickers. |
| [`project.add`](#projectadd) | `manage` | Adds a project through a native folder picker. |
| [`memory.summary`](#memorysummary) | `read` | Memory counters for all the projects with a folder, for the furniture of each room. |
| [`memory.list`](#memorylist) | `read` | Reads the memories of a project, Claude then Codex. |
| [`capabilities.get`](#capabilitiesget) | `read` | Lists what an agent can use: skills, commands, MCP servers and plugins of Claude Code and Codex, where each comes from, and whether the session really loaded it. |
| [`managed.read`](#managedread) | `read` | Read an editable instruction file only. |
| [`managed.propose`](#managedpropose) | `manage` | Prepare an instruction edit. |
| [`managed.history`](#managedhistory) | `read` | At most eight previous versions of this managed file; no file content. |
| [`managed.restore`](#managedrestore) | `manage` | Prepare restoring a previous version, with the same diff, backup, conflict and native confirmation rules as an edit. |
| [`capabilities.set`](#capabilitiesset) | `manage` | Prepare enabling or disabling a listed capability for new sessions in a chosen scope, through managed writes. |
| [`knowledge.import`](#knowledgeimport) | `manage` | Ask the native surface to choose a bounded UTF-8 text document. |
| [`knowledge.get`](#knowledgeget) | `read` | What every session of a project shares. |
| [`knowledge.file`](#knowledgefile) | `read` | Shows an instruction file for reading. |
| [`knowledge.put`](#knowledgeput) | `manage` | Adds an instruction or a reference document to a project, or changes one. |
| [`knowledge.delete`](#knowledgedelete) | `manage` | Removes an item of a project from Shelltown's data folder. |
| [`knowledge.context`](#knowledgecontext) | `read` | The exact text a new session of an agent receives from the project's items, so the person can check it before starting one. |
| [`knowledge.codexProfile`](#knowledgecodexprofile) | `manage` | Gives the project's notes to Codex sessions, or stops: prepares writing, updating or removing the Codex profile file of the project in the person's Codex folder. |
| [`handover.prepare`](#handoverprepare) | `read` | Prepares the handover note of a conversation for the other agent, from Shelltown's own data: title, project, files changed with their combined change, checks and their outcome, the last request of the person, the agent's last reply, what is waiting. |
| [`handover.links`](#handoverlinks) | `read` | The handovers a conversation took part in, most recent first, both directions. |
| [`handover.feedback`](#handoverfeedback) | `read` | The points of feedback a reviewing conversation left, and the message that hands the chosen ones back to the conversation the work came from (decision 0028). |
| [`handover.handBack`](#handoverhandback) | `chat` | Sends the reviewed message to the conversation the reviewer was handed over from, as the person's own message (to the running conversation, or by resuming it: the same paths as `session.send`), records the link both ways, marks the items `sent` and leaves a notice in both conversations. |
| [`handover.feedbackMark`](#handoverfeedbackmark) | `chat` | Marks points of feedback settled (`resolved`) or open again. |
| [`codex.models`](#codexmodels) | `read` | The models and reasoning efforts Codex offers on this machine, read from `codex debug models` (a local command; the answer is cached for a few minutes). |
| [`claude.defaults`](#claudedefaults) | `read` | What Claude Code runs when Shelltown passes no model or effort: the `model` and `effortLevel` of the person's `~/.claude/settings.json` (issue #113). |
| [`claude.desktopListing`](#claudedesktoplisting) | `manage` | Lists Shelltown's Claude Code sessions in the Claude app, or stops (issue #103). |
| [`project.requestTrust`](#projectrequesttrust) | `manage` | Requests the review of the configuration of a repository: hooks, `env`, MCP servers, rules. |
| [`protection.request`](#protectionrequest) | `manage` | Requests the installation or removal of the permissions hook. |
| [`quota.get`](#quotaget) | `read` | Reads where the quotas of Claude then Codex stand: the last known state of each provider, with its time. |
| [`settings.get`](#settingsget) | `read` | Reads the settings. |
| [`settings.set`](#settingsset) | `settings` | Writes settings. |
| [`mcp.status`](#mcpstatus) | `read` | Where Shelltown's MCP server stands with Claude Code and Codex. |
| [`mcp.connect`](#mcpconnect) | `manage` | Connects Shelltown's MCP server to a CLI, reconnects it (an entry of that name that runs something else), or disconnects it. |
| [`mcp.setup`](#mcpsetup) | `manage` | Starts a discussion (Shelltown's own folder, no project) where the CLI walks the person through the comfort settings with Shelltown's MCP server, given for this session only: `--strict-mcp-config --mcp-config` for Claude Code, `-c mcp_servers.shelltown=…` for Codex. |
| [`sound.play`](#soundplay) | `manage` | Routes a cue from the main page to the native sound player. |
| [`permission.openSurface`](#permissionopensurface) | `local` | Asks the native surface to show a request. |
| [`gesture.cancel`](#gesturecancel) | `manage` | Cancels a pending gesture, requested by this principal. |
| [`media.get`](#mediaget) | `media` | Reads a media, in chunks. |
| [`media.put`](#mediaput) | `media` | Sends an attachment, in chunks. |
| [`fs.reveal`](#fsreveal) | `local` | "Show in Finder". |
| [`deliverable.open`](#deliverableopen) | `local` | Opens a deliverable in the application chosen by the Mac, or shows it in Finder; an artifact opens in the default browser. |
| [`pullRequest.open`](#pullrequestopen) | `local` | Opens a pull request address the session printed in the browser. |
| [`pullRequest.status`](#pullrequeststatus) | `local` | State of a pull request the session printed, read with the person's own `gh` (issue #38, option B). |
| [`project.requestGhAccess`](#projectrequestghaccess) | `manage` | Allows or forbids Shelltown to read the pull requests of a project with the person's `gh` account (issue #38). |
| [`deliverable.read`](#deliverableread) | `media` | Reads an image deliverable as it is on the disk now, in chunks, so that the conversation can show it. |
| [`demo.start`](#demostart) | `demo` | Starts a demo mode scenario. |
| [`demo.stop`](#demostop) | `demo` | Stops the simulation. |
| [`setup.get`](#setupget) | `read` | Reads the installation: tools found and their version, `PATH` of launched sessions, Node folders spotted. |
| [`setup.propose`](#setuppropose) | `settings` | Proposes to change the paths of `claude` and `codex`, or the folders added to the `PATH` of sessions. |
| [`diag.stats`](#diagstats) | `diag` | Internal counters of the engine, for performance measurements. |
| [`client.setVisibility`](#clientsetvisibility) | `read` | Tells the engine that this interface is hidden or back. |
| [`host.input`](#hostinput) | `local` | An input reached the main window's page through AppKit, as the native host saw it: a key (from any source: a keyboard, the Accessibility Keyboard, Voice Control, a posted event), a click, a drag with a button held or a turn of the wheel (a full-screen CLI such as Claude Code's `tui: fullscreen` takes the mouse: a click picks a dialog's option, a drag selects text, the wheel scrolls its transcript; a pointer that only moves counts for nothing), text the input system inserted (dictation, an input method, the Character Viewer), or a menu, context-menu or Services action while the page has the focus. |
| [`host.power`](#hostpower) | `local` | Native host sleep/wake notification. |
| [`host.quitImpact`](#hostquitimpact) | `local` | What closing the app now would stop: work that Shelltown itself drives and that is busy. |
| [`host.windowScreen`](#hostwindowscreen) | `local` | Which screen holds Shelltown's main window. |
| [`request.cancel`](#requestcancel) | `read` | Cancels a request in progress. |
| [`terminal.input`](#terminalinput) | `terminal` | Keystrokes typed by the person in the terminal view of a hosted session (decision 0030). |
| [`terminal.openPath`](#terminalopenpath) | `local` | Opens a file or shows a folder the CLI printed in a terminal of the page (⌘-click on a path, issue #127). |
| [`terminal.attach`](#terminalattach) | `terminal` | Images the person pasted or dropped on the terminal view of a hosted Claude Code, sent first with `media.put`. |
| [`terminal.resize`](#terminalresize) | `terminal` | Resizes the pseudo-terminal of a hosted session to the size of the view. |
| [`shell.open`](#shellopen) | `terminal` | Starts a shell for the terminal of the tools' dock: the person's own login shell (the account's shell when `/etc/shells` lists it, otherwise `/bin/zsh`, started with `-l`), in the folder of a project, for a command that has nothing to do with an agent (a build, git, a server). |
| [`shell.close`](#shellclose) | `terminal` | Ends a shell of the tools' dock (its tab was closed): SIGHUP to its process group, as a terminal window that closes. |
<!-- /gen -->

### Sessions

<!-- gen:requests sessions -->
#### `session.list`

Paginated list of sessions, mostly for the archive.

Scope: `read`.

```ts
// Parameters
type Params = {
  // False by default.
  archived?: boolean;
  // Filter.
  projectId?: ProjectId;
  // Next page.
  cursor?: string;
  // 50 by default.
  limit?: number;
};

// Result
type Result = {
  // Sessions.
  sessions: Session[];
  // Null on the last page.
  nextCursor: string | null;
  // Total, if known at no cost.
  total: number | null;
};
```

Specific errors: `bad_request`, `not_found`.

Example:

```json
{"type":"request","id":"c-1001","method":"session.list","params":{"archived":true,"limit":50}}
```

<details><summary>`examples/client.res.session.list.json` : 110 lines</summary>

```json
{
  "type": "response",
  "id": "c-1001",
  "ok": true,
  "result": {
              "sessions": [
                            {
                              "id": "ses_01JC8ZCHAT",
                              "source": "discussion",
                              "provider": {
                                            "kind": "claude",
                                            "sessionId": "e88afb77-e6a7-4add-8ed0-dc38208d04f7",
                                            "version": "2.1.292",
                                            "entry": "sdk",
                                            "app": null
                                          },
                              "projectId": null,
                              "roomId": "rom_hotdesks",
                              "seat": 1,
                              "title": "Vacances à Porto",
                              "appearanceSeed": 44119023,
                              "persona": null,
                              "state": "stopped",
                              "stateSince": 1793933600000,
                              "stateSource": "hook",
                              "stateReason": null,
                              "processAlive": false,
                              "lastSignalAt": 1794019610000,
                              "currentTool": null,
                              "activity": null,
                              "waiting": null,
                              "capabilities": {
                                                "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                                "canReply": {
                                                              "allowed": true,
                                                              "modes": ["direct"],
                                                              "reason": null
                                                            },
                                                "canApprove": {
                                                                "allowed": true,
                                                                "modes": ["native_surface"],
                                                                "reason": null
                                                              },
                                                "canStop": {
                                                             "allowed": true,
                                                             "modes": ["interrupt","terminate"],
                                                             "reason": null
                                                           },
                                                "canResume": {
                                                               "allowed": false,
                                                               "modes": [],
                                                               "reason": {
                                                                           "code": "cap.resume.alive",
                                                                           "text": "Déjà en cours"
                                                                         }
                                                             }
                                              },
                              "branch": null,
                              "worktree": null,
                              "workdir": null,
                              "startedAt": 1794019100000,
                              "endedAt": 1793933600000,
                              "durationMs": 34000,
                              "context": {
                                           "usedTokens": 6120,
                                           "maxTokens": 200000,
                                           "percent": 3.1,
                                           "exact": true,
                                           "source": "statusline",
                                           "asOf": 1794019610000
                                         },
                              "cost": {
                                        "usd": 0.01,
                                        "estimated": true,
                                        "source": "statusline",
                                        "asOf": 1794019610000
                                      },
                              "model": {"id":"claude-sonnet-5-5","label":"Sonnet 5.5"},
                              "permissionMode": "manual",
                              "codexMode": null,
                              "modeHeld": null,
                              "remoteControl": false,
                              "subagents": [],
                              "terminal": {
                                            "available": true,
                                            "level": "live_screen",
                                            "reason": null,
                                            "commandActive": false,
                                            "hosted": true,
                                            "screen": "idle"
                                          },
                              "outbox": null,
                              "stats": {
                                         "messages": 6,
                                         "turns": 3,
                                         "filesTouched": 0,
                                         "linesAdded": 0,
                                         "linesRemoved": 0
                                       },
                              "warnings": [],
                              "experimental": false,
                              "archived": true,
                              "archivedAt": 1793934000000,
                              "resumedFrom": null
                            }
                          ],
              "nextCursor": "c2Vz",
              "total": 128
            }
}
```

</details>

#### `session.details`

Heavy data of a session: models, commands, MCP servers, files touched, task list.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = {
  // Updated session.
  session: Session;
  // Details.
  details: SessionDetails;
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1002","method":"session.details","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

<details><summary>`examples/client.res.session.details.json` : 171 lines</summary>

```json
{
  "type": "response",
  "id": "c-1002",
  "ok": true,
  "result": {
              "session": {
                           "id": "ses_01JC8Z3KAT",
                           "source": "claude-spawned",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": "prj_7f3a91c2",
                           "roomId": "rom_atlas",
                           "seat": 2,
                           "title": "Refonte du cache",
                           "appearanceSeed": 3180226561,
                           "persona": {
                                        "role": "Architecte",
                                        "look": {
                                                  "skin": 2,
                                                  "hair": 5,
                                                  "style": "bun",
                                                  "shirt": 6,
                                                  "pants": 1,
                                                  "accessory": "glasses",
                                                  "tie": 3
                                                },
                                        "desk": ["plant","mug"]
                                      },
                           "state": "tool",
                           "stateSince": 1794019995800,
                           "stateSource": "hook",
                           "stateReason": null,
                           "processAlive": true,
                           "lastSignalAt": 1794019999700,
                           "currentTool": {
                                            "toolId": "tol_bash",
                                            "name": "Bash",
                                            "label": "Terminal",
                                            "icon": "terminal",
                                            "mcpServer": null,
                                            "startedAt": 1794019995800,
                                            "summary": "npm test",
                                            "toolUseId": "toolu_01ABCDEF",
                                            "subagentId": null
                                          },
                           "activity": "Lance les tests du cache",
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": "refonte-cache",
                           "worktree": "cache",
                           "workdir": "moteur",
                           "startedAt": 1794018200000,
                           "endedAt": null,
                           "durationMs": 742000,
                           "context": {
                                        "usedTokens": 48210,
                                        "maxTokens": 200000,
                                        "percent": 24.1,
                                        "exact": true,
                                        "source": "statusline",
                                        "asOf": 1794019995000
                                      },
                           "cost": {"usd":0.42,"estimated":true,"source":"statusline","asOf":1794019910000},
                           "model": {"id":"claude-haiku-4-5-20251001","label":"Haiku 4.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": true,
                           "subagents": [
                                          {
                                            "id": "afd7a61606add9259",
                                            "type": "general-purpose",
                                            "description": "Relit la couche de cache",
                                            "state": "running",
                                            "background": true,
                                            "startedAt": 1794019970000,
                                            "endedAt": null,
                                            "currentTool": "Lecture de fichier",
                                            "appearanceSeed": 2719402
                                          }
                                        ],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": true,
                                         "hosted": true,
                                         "screen": "busy"
                                       },
                           "outbox": {"queued":1,"unconfirmed":0,"failed":1},
                           "stats": {
                                      "messages": 84,
                                      "turns": 12,
                                      "filesTouched": 7,
                                      "linesAdded": 84,
                                      "linesRemoved": 21
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": false,
                           "archivedAt": null,
                           "resumedFrom": null
                         },
              "details": {
                           "filesTouched": [
                                             {
                                               "display": "moteur/src/cache.rs",
                                               "scope": "project",
                                               "ref": "pth_01ABC"
                                             },
                                             {
                                               "display": "moteur/tests/cache.rs",
                                               "scope": "project",
                                               "ref": "pth_01ABD"
                                             }
                                           ],
                           "todos": [
                                      {"text":"Écrire le test","state":"done"},
                                      {"text":"Lancer les tests","state":"in_progress"}
                                    ],
                           "notices": [
                                        {
                                          "id": "msg_01JC93N001",
                                          "at": 1794018800000,
                                          "level": "info",
                                          "label": {
                                                     "code": "notice.continued_in_shelltown",
                                                     "text": "Continuée dans Shelltown"
                                                   }
                                        },
                                        {
                                          "id": "msg_01JC93N002",
                                          "at": 1794019700000,
                                          "level": "info",
                                          "label": {
                                                     "code": "notice.handover_to",
                                                     "text": "Transmis à Codex",
                                                     "params": {"agent":"Codex"}
                                                   },
                                          "link": {"sessionId":"ses_01JC8Z9LOC"}
                                        }
                                      ]
                         }
            }
}
```

</details>

#### `session.create`

Creates a driven session or a discussion.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Type of session.
  source: "claude-spawned" | "discussion" | "codex";
  // The CLI that runs a `discussion`: `claude` by default. Only with `source: discussion` (the other sources name their agent themselves): with another source it is `bad_request`.
  agent?: Agent;
  // Idempotency key. Same method and same key for 24 h: same response, no new action.
  idempotencyKey: string;
  // Mandatory for `claude-spawned` and `codex`.
  projectId?: ProjectId;
  // First message, passed through standard input.
  prompt?: string;
  // Title.
  title?: string;
  // Model.
  model?: string;
  // Effort level.
  effort?: string;
  // Claude Code. `manual` when absent (never the default of Settings: the client sends the mode it shows). Wider than `manual` or `plan`: native gesture, unless the default of Settings covers it (rules).
  permissionMode?: RequestablePermissionMode;
  // Codex (`source: codex`): the preset of this conversation. Absent: the default of Settings (`adapters.codex.approval` and `adapters.codex.sandbox`). `full-access`: native gesture, unless the default of Settings covers it (rules). Not for a discussion (`bad_request`).
  codexMode?: "read-only" | "workspace" | "full-access";
  // One worktree per session, approved repository only, hardened git configuration.
  worktree?: boolean;
  // Hand work over (decision 0028). `prompt` is then mandatory: the note the person reviewed, sent as their own first message. With `source: codex`, `model` and `effort` are what `codex.models` lists. `worktree: true` starts the new session in a new git worktree of the project (refused with `capability_denied`, `handover.worktree_not_git`, when the project is not a git repository).
  handover?: {
    // The conversation the work comes from. The new session is in the same project, of the other agent (`claude-spawned` or `codex`).
    from: SessionId;
    // Mandatory when the source is working in the folder the new session will use: `stop` interrupts it first (a session Shelltown drives), `keep` leaves both running on the same folder. Not asked when `worktree` is true: the new session has a folder of its own.
    whileSourceRuns?: "stop" | "keep";
    // What the person asked the other agent to do, in one line (their own words). Shown in the notice both conversations get ("Handed over to Codex: …").
    goal?: string;
  };
  // True by default. False starts this conversation without Shelltown project notes; remembered across resumes.
  includeProjectNotes?: boolean;
};

// Result
type Result = {
  // Created.
  status: "created";
  // The session.
  session: Session;
} | NeedsGesture;
```

Rules:

- Handover (decision 0028): the project is the source's (a `projectId` that differs is `bad_request`), the agent must be the other one, the note is bounded like any message (`welcome.limits.maxSendBytes`, `too_large` with the limit in its reason), and the permission mode is never wider than the source's: `plan` if the source was in `plan`, otherwise `manual` (`permissionMode` is ignored). A source that is working in the project folder without `whileSourceRuns` is refused (`two_writers`, `handover.source_running`), checked again right before the launch (after a native gesture too). `stop` interrupts the source only once the new session exists, leaving the person's queued messages. The link is stored when the session exists (after the native gesture a permissive Codex policy needs).
- The default of Settings (issue #73). A conversation of a project starts without a gesture in a mode wider than `manual` or `plan` (Claude Code) or with `full-access` (Codex) only when the default of that CLI, chosen with its own native gesture and sealed by the engine, covers it: `bypassPermissions` covers every Claude Code mode, any other permissive default only itself; Full Access covers every Codex preset. Otherwise the native gesture of the conversation, as before. In a repository whose configuration is not approved (`unreviewed` or `changed`), only Claude Code's `auto` default covers anything, and `auto` only: the conversation still runs with `--setting-sources user`, so the repository widens nothing, and the client preselects `auto`. Any other permissive default is not covered there (the client offers the cautious mode and says why). Never covered: a handover (decision 0028), a discussion. "Allow skipping permissions" (`defaults.allowBypass`, issue #143), confirmed with its own native gesture and sealed like the defaults, also covers `bypassPermissions` and every Codex preset for a conversation of a project whose repository is approved (or has none): there, Claude Code launches with `--allow-dangerously-skip-permissions`, so the person can switch the conversation to bypass and back (the mode button, Shift+Tab) without a relaunch or another gesture; never a handover, a discussion or a meeting's participant. A resume never widens: Claude Code resumes in the mode of a resume (`session.resume`), Codex with approval asked (`on-request`, its sandbox kept) unless "Allow skipping permissions" applies to it there (`session.resume`).
- Held in the cautious mode (issue #152): a conversation launched in `manual` or `plan` (Claude Code), or with approval asked and a sandbox (Codex), while the default of Settings for its CLI is a permissive one carries why in `modeHeld`: `repo` when its repository is not approved yet (or changed since), `discussion`, `handover`, `meeting`, and on a resume `elsewhere` (outside the approved root). Null when the default applied there (the cautious mode was then the person's choice) or the default is cautious. It is the engine's own reading, at each launch; the client shows it beside the mode and offers `project.requestTrust` for `repo`. A folderless discussion keeps its own launch (the owner's decision for issue #152): it never takes the default, and says so.
- As long as the repository is not approved, launch with `--setting-sources user`. `--bare` and `--safe-mode` do not protect: the `env` block of the repository applies to them (tested).
- `--permission-mode` is always passed: without it, `-p` starts in `auto` if the model allows it (tested on 2.1.292).
- `discussion` with `agent: claude` (the default): empty folder specific to Shelltown, `--setting-sources user`, `--tools "WebSearch,WebFetch,ToolSearch"` (without `ToolSearch`, the definitions of all connectors go out in each request: "Prompt is too long"), without `--strict-mcp-config`.
- `discussion` with `agent: codex`: the same folder, `codex --search --disable shell_tool --disable view_image --sandbox read-only -a on-request`, never the Codex policy of the settings, so never a native gesture; `permissionMode` and `worktree` do not apply. It searches the Web and reads pages (Codex's own `web_search`, no approval per call) and keeps what the person set up in Codex itself: their MCP servers, which may reach files on their own (seen with a real model: a Node REPL server of the person's read a file). Codex itself runs no command (no shell tool), views no image file by its path, and writes a file only if the person approves it in its terminal (read-only sandbox, `on-request`). This comes from the tools `codex debug prompt-input` lists with these flags (codex-cli 0.167), not from a trial with a real model. codex-cli 0.167 refuses a feature it does not know ("Unknown feature flag"). `model` and `effort` are what `codex.models` lists (`bad_request` otherwise). No project notes. The session is `source: codex` (`provider.kind: codex`), `projectId: null`, in the Hot desks room, titled from `title` or the start of `prompt`. A resume keeps the same launch, never a wider one, and so does the resume of any Codex thread of that folder. `adapter_unavailable` when Codex is turned off in the settings (`adapters.codex.enabled`) or absent.
- A discussion belongs to no project, whatever its agent: `projectId` and `includeProjectNotes` do not apply to it. Shelltown's own discussions folder never becomes a project: what runs there sits in the Hot desks room.
- `codex`: experimental, not tested for real.

Specific errors: `bad_request`, `not_found`, `adapter_unavailable`, `provider_error`, `rate_limited`.

Example:

```json
{
  "type": "request",
  "id": "c-1003",
  "method": "session.create",
  "params": {
              "source": "claude-spawned",
              "idempotencyKey": "cr-01JC94A7Q2",
              "projectId": "prj_7f3a91c2",
              "prompt": "Relis le module de cache.",
              "title": "Relecture du cache",
              "model": "haiku",
              "permissionMode": "manual",
              "worktree": false
            }
}
```

<details><summary>`examples/client.res.session.create.json` : 103 lines</summary>

```json
{
  "type": "response",
  "id": "c-1003",
  "ok": true,
  "result": {
              "status": "created",
              "session": {
                           "id": "ses_01JC8Z3KAT",
                           "source": "claude-spawned",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": "prj_7f3a91c2",
                           "roomId": "rom_atlas",
                           "seat": 2,
                           "title": "Relecture du cache",
                           "appearanceSeed": 3180226561,
                           "persona": {
                                        "role": "Architecte",
                                        "look": {
                                                  "skin": 2,
                                                  "hair": 5,
                                                  "style": "bun",
                                                  "shirt": 6,
                                                  "pants": 1,
                                                  "accessory": "glasses",
                                                  "tie": 3
                                                },
                                        "desk": ["plant","mug"]
                                      },
                           "state": "working",
                           "stateSince": 1794020000000,
                           "stateSource": "process",
                           "stateReason": null,
                           "processAlive": true,
                           "lastSignalAt": 1794019999700,
                           "currentTool": null,
                           "activity": "Lance les tests du cache",
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": "refonte-cache",
                           "worktree": "cache",
                           "workdir": "moteur",
                           "startedAt": 1794020000000,
                           "endedAt": null,
                           "durationMs": 0,
                           "context": null,
                           "cost": null,
                           "model": {"id":"claude-haiku-4-5-20251001","label":"Haiku 4.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": true,
                           "subagents": [],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": false,
                                         "hosted": true,
                                         "screen": "busy"
                                       },
                           "outbox": null,
                           "stats": {
                                      "messages": 1,
                                      "turns": 0,
                                      "filesTouched": 0,
                                      "linesAdded": 0,
                                      "linesRemoved": 0
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": false,
                           "archivedAt": null,
                           "resumedFrom": null
                         }
            }
}
```

</details>

#### `session.retrySend`

Sends a message of the outbox again (`OutboxItem.messageId`), with its original idempotency key, by the paths of `session.send` (a session without a process is resumed). An item that is `maybeDelivered` is answered `unconfirmed` with the warning `notice.send_unconfirmed` and is never written twice, unless `force` is true.

Scope: `chat`.

```ts
// Parameters
type Params = {
  // Conversation.
  sessionId: SessionId;
  // Retained message.
  messageId: MessageId;
  // The person chose "it may already have been delivered, send it again anyway": the ambiguity is cleared and a new attempt is made. Only for a `failed` item; on a `queued` or `unconfirmed` one it changes nothing.
  force?: boolean;
};

// Result
type Result = {
  // Message.
  messageId: MessageId;
  // Tracking.
  delivery: Delivery;
  // To show.
  warnings: Label[];
};
```

Specific errors: `not_found`, `capability_denied`, `adapter_unavailable`, `bad_request`.

Example:

```json
{
  "type": "request",
  "id": "c-1084",
  "method": "session.retrySend",
  "params": {"sessionId":"ses_01JC8Z3KAT","messageId":"msg_01JC93H003","force":true}
}
```

```json
{
  "type": "response",
  "id": "c-1084",
  "ok": true,
  "result": {"messageId":"msg_01JC93H003","delivery":"queued","warnings":[]}
}
```

#### `session.outbox`

What Shelltown still holds for a session: messages queued, pasted without evidence yet, or not delivered (`OutboxItem`), oldest first. Changes arrive through `outbox.updated`.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = {
  // Oldest first. Empty when nothing is held.
  items: OutboxItem[];
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1085","method":"session.outbox","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

```json
{
  "type": "response",
  "id": "c-1085",
  "ok": true,
  "result": {
              "items": [
                         {
                           "messageId": "msg_01JC93H003",
                           "text": "Ajoute un test pour le cas limite du cache vide",
                           "truncated": false,
                           "attachments": 1,
                           "at": 1794019400000,
                           "state": "failed",
                           "maybeDelivered": true
                         },
                         {
                           "messageId": "msg_01JC93H004",
                           "text": "Lance aussi les tests du module de paiement",
                           "truncated": false,
                           "attachments": 0,
                           "at": 1794019980000,
                           "state": "queued",
                           "maybeDelivered": false
                         }
                       ]
            }
}
```

#### `session.discardSend`

Forgets a message of the outbox. A queued one is taken out of the queue and will not be pasted; a pasted one cannot be taken back from the CLI, only forgotten here.

Scope: `chat`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Message of the outbox.
  messageId: MessageId;
};

// Result
type Result = Record<string, never>;
```

Specific errors: `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1086",
  "method": "session.discardSend",
  "params": {"sessionId":"ses_01JC8Z3KAT","messageId":"msg_01JC93H003"}
}
```

```json
{"type":"response","id":"c-1086","ok":true,"result":{}}
```

#### `session.send`

Sends a message to a session. The path depends on `capabilities.canReply.modes`.

Scope: `chat`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Idempotency key: a new attempt after a disconnection sends nothing again to the agent.
  clientMessageId: string;
  // Text. `/…` commands go through as they are.
  text: string;
  // Media sent through `media.put`.
  attachments?: MediaId[];
};

// Result
type Result = {
  // Message created.
  messageId: MessageId;
  // Initial tracking.
  delivery: Delivery;
  // To show.
  warnings: Label[];
};
```

Rules:

- `direct`: the session has a process of Shelltown's: the message goes to it (see `hosted`).
- `takeover` (decision 0025): the session was started in Claude Desktop or a terminal and has no process any more. The engine continues it in a process Shelltown drives (the same code as `session.resume`: `claude --resume`, the mode of a resume, user settings only unless the folder is an approved repository root) and writes the message as a real user turn, the person's own. It refuses with `two_writers` while another application still has a process. From then on the session is `claude-spawned`.
- `hosted` (decision 0030): the session runs as the provider's interactive CLI in a pseudo-terminal of the engine (every session started or continued from Shelltown). The engine **queues** the text on its side and, only when the CLI shows an empty prompt with no dialog, no open permission request and (Claude Code) a state that is not busy, pastes it as one bracketed paste and presses Enter once. The result is `queued` while it waits and `started` once the pasting has been confirmed by evidence (the `UserPromptSubmit` hook, or the user line in the transcript or rollout); it is never confirmed by pressing Enter again. A message that starts with `/`, `!` or `#` is pasted as the person typed it and confirmed by the prompt emptying. While it is not confirmed the message is in the session's outbox (`session.outbox`, `outbox.updated`); one that cannot be delivered (the session ended, the CLI never became idle, Shelltown quit) stays there as `failed`, with its text; nothing is sent twice.
- No cross-session mailbox: a session started in Claude Desktop or a terminal that still has a process refuses `session.send` (`capability_denied`, `cap.reply.elsewhere`). The way is "Continue in Shelltown" (`takeover`) once nothing else has a process on it: the conversation is then resumed in Shelltown's own terminal.
- Attachments (images, a hosted Claude Code only): the engine copies each media into a private folder of the session and pastes its path after the text, as the CLI takes a dropped image.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `too_large`, `adapter_unavailable`, `provider_error`, `rate_limited`.

Example:

```json
{
  "type": "request",
  "id": "c-1004",
  "method": "session.send",
  "params": {
              "sessionId": "ses_01JC8Z3KAT",
              "clientMessageId": "cm-01JC94B8R3",
              "text": "Ajoute aussi un test pour le cas vide.",
              "attachments": ["med_01JC92PUT0"]
            }
}
```

```json
{
  "type": "response",
  "id": "c-1004",
  "ok": true,
  "result": {"messageId":"msg_01JC93H004","delivery":"queued","warnings":[]}
}
```

#### `session.stop`

Stops the current turn or ends the session, depending on `capabilities.canStop.modes`. On a conversation held by another application (Claude Desktop, a terminal, VS Code: `canResume` says `cap.resume.elsewhere`), `terminate` ends that application's Claude Code, the page's "Continue here now" once the person confirmed it, so that the conversation can continue here; only a Claude Code of this user (its executable named `claude`, or a version of the native installer), otherwise `capability_denied` (`cap.stop.terminal`).

Scope: `chat`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // `interrupt`: the turn, the session stays usable. `terminate`: the session, or the other application's Claude Code that holds it.
  mode: "interrupt" | "terminate";
  // Also removes the queued messages (`interrupt`).
  cancelQueued?: boolean;
};

// Result
type Result = {
  // The actual end arrives through `session.updated`.
  status: "requested" | "already_stopped";
  // Messages still queued.
  stillQueued: MessageId[];
};
```

Rules:

- `interrupt` on a hosted session: the engine writes Escape into its terminal only while a turn runs and no dialog is open (otherwise `already_stopped`: Escape would only clear the person's input box). The person's queued messages stay in the outbox.
- `terminate` on a hosted session: SIGTERM to the CLI, SIGKILL if it does not end. A session started elsewhere is never stopped from Shelltown.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1005",
  "method": "session.stop",
  "params": {"sessionId":"ses_01JC8Z3KAT","mode":"interrupt","cancelQueued":false}
}
```

```json
{"type":"response","id":"c-1005","ok":true,"result":{"status":"requested","stillQueued":["msg_01JC93H004"]}}
```

#### `session.resume`

Resumes a session without a process. A session started in Claude Desktop or a terminal (`claude-local`) is taken over: it becomes a session Shelltown drives (`claude-spawned`), "Continue in Shelltown".

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Idempotency key. Same method and same key for 24 h: same response, no new action.
  idempotencyKey: string;
  // Resume message, sent as the person's own.
  prompt?: string;
};

// Result
type Result = {
  // Session resumed, or its copy.
  sessionId: SessionId;
  // The source created a copy under a new identifier.
  createdCopy: boolean;
  // Original session.
  copiedFrom: SessionId | null;
};
```

Rules:

- The engine first checks whether the process is alive: `-p --resume` on a live interactive session is not refused by the source and creates two writers (tested). Response: `two_writers`.
- `claude attach` is never used to resume or look at a stopped session: it restarts it.
- The mode of a resume (Claude Code): `plan` if the conversation was read-only; otherwise the mode Shelltown last launched it in (the engine's own record, never the mode read in the transcript, a file the agent can write): `manual` as it is, a wider one only when the default of Settings (`defaults.permissionMode`) covers it there: when the conversation resumes at the approved root of its project's repository, or, for `auto` under the `auto` default, wherever a conversation of a project Shelltown launched resumes (never a discussion). A conversation Shelltown launched before it kept that record takes the default at an approved root only (its row cannot tell a handover or one taken over from another application). A conversation taken over from another application (`claude-local`, issue #154) resumes the same way while "Allow skipping permissions" is on: with no record of a launch, in the default, at the approved root of its project's repository only, with `--allow-dangerously-skip-permissions` (never a handover's conversation or a meeting's participant); the mode read in its transcript never counts. `manual` in every other case: a conversation taken over while the switch is off or outside an approved root, a mode the default does not cover. So a resume never widens what the conversation was started with, nor goes beyond the default without the notch: one started in Ask stays in Ask, one started in Auto under an Auto default stays in Auto. One launched in `bypassPermissions` resumes in it while "Allow skipping permissions" applies to it (a conversation of a project Shelltown launched, at the approved root, never a handover or a meeting's participant), with `--allow-dangerously-skip-permissions` again; a mode the person switched to inside the terminal is not that record, so the conversation resumes in its launch mode, bypass one Shift+Tab away.
- The policy of a resume (Codex, `codex resume`): approval asked (`on-request`) with the sandbox of its last launch by Shelltown (the engine's own record, never the preset read in the rollout; Read only stays Read only), or of the settings for a thread with no record. While "Allow skipping permissions" applies to it (a thread of a project at the approved root of its repository, never a handover's conversation, a meeting's participant or a discussion), the policy of its last launch as it was, Full Access included, and for a thread taken over from Codex itself (issue #154), with no record, the Codex default of Settings, as a new conversation there would start. Codex's own permissions picker (`/permissions`) stays the person's, in its terminal.
- Takeover of an observed session (decision 0025): same launch as any resume, the interactive `claude --resume <uuid>` in the session folder, in a terminal of the engine, in the mode of a resume (below), `--setting-sources user` unless the folder is an approved repository root, permissions through the notch. The refusal while another application has a process is `two_writers`, from the process table, the session files and `claude agents`; if none of them can be read the answer is `adapter_unavailable`, never a guess. Shelltown never stops another application's process. The notice `notice.continued_in_shelltown` records the takeover (`session.notice`).
- Idempotent: a session Shelltown already drives with a live process answers success without launching anything, when there is no `prompt`.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `two_writers`, `adapter_unavailable`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1006",
  "method": "session.resume",
  "params": {"sessionId":"ses_01JC8ZCHAT","idempotencyKey":"rs-01JC94C9S4","prompt":"Reprenons."}
}
```

```json
{
  "type": "response",
  "id": "c-1006",
  "ok": true,
  "result": {"sessionId":"ses_01JC8ZCHAT","createdCopy":false,"copiedFrom":null}
}
```

#### `session.archive`

Sends a session to the archive, or brings it back.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // True to archive, false to bring back.
  archived: boolean;
};

// Result
type Result = {
  // Updated session.
  session: Session;
};
```

Rules:

- Deletes nothing: the transcript and the history stay. A session that is running: `session_active`.

Specific errors: `not_found`, `session_active`.

Example:

```json
{
  "type": "request",
  "id": "c-1007",
  "method": "session.archive",
  "params": {"sessionId":"ses_01JC8ZCHAT","archived":true}
}
```

<details><summary>`examples/client.res.session.archive.json` : 97 lines</summary>

```json
{
  "type": "response",
  "id": "c-1007",
  "ok": true,
  "result": {
              "session": {
                           "id": "ses_01JC8ZCHAT",
                           "source": "discussion",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "e88afb77-e6a7-4add-8ed0-dc38208d04f7",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": null,
                           "roomId": "rom_hotdesks",
                           "seat": 1,
                           "title": "Vacances à Porto",
                           "appearanceSeed": 44119023,
                           "persona": null,
                           "state": "stopped",
                           "stateSince": 1794020000000,
                           "stateSource": "hook",
                           "stateReason": null,
                           "processAlive": false,
                           "lastSignalAt": 1794019610000,
                           "currentTool": null,
                           "activity": null,
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": null,
                           "worktree": null,
                           "workdir": null,
                           "startedAt": 1794019100000,
                           "endedAt": 1794020000000,
                           "durationMs": 34000,
                           "context": {
                                        "usedTokens": 6120,
                                        "maxTokens": 200000,
                                        "percent": 3.1,
                                        "exact": true,
                                        "source": "statusline",
                                        "asOf": 1794019610000
                                      },
                           "cost": {"usd":0.01,"estimated":true,"source":"statusline","asOf":1794019610000},
                           "model": {"id":"claude-sonnet-5-5","label":"Sonnet 5.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": false,
                           "subagents": [],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": false,
                                         "hosted": true,
                                         "screen": "idle"
                                       },
                           "outbox": null,
                           "stats": {
                                      "messages": 6,
                                      "turns": 3,
                                      "filesTouched": 0,
                                      "linesAdded": 0,
                                      "linesRemoved": 0
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": true,
                           "archivedAt": 1794020000000,
                           "resumedFrom": null
                         }
            }
}
```

</details>

#### `session.customize`

Chooses the role, appearance and desk objects of an agent. Each absent field stays as it is; `null` goes back to the original (for `desk`, the objects drawn from the seed); `desk: []` leaves the desk bare, and it stays bare.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Role. Neutralised; empty or `null`: no role.
  role?: string | null;
  // Appearance. `null`: the one drawn from the seed.
  look?: AgentLook | null;
  // Desk objects, no duplicates (`bad_request` otherwise). `null`: the ones drawn from the seed; `[]`: a bare desk.
  desk?: DeskItem[] | null;
};

// Result
type Result = {
  // Updated session.
  session: Session;
};
```

Rules:

- Stored in the engine with the session, read again at the next launch. A demo session keeps its choice in memory, for the duration of the demo.
- The appearance indices are bounded (`bad_request` beyond) and the role is neutralised; no colour or free text becomes drawing.

Specific errors: `bad_request`, `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1008",
  "method": "session.customize",
  "params": {
              "sessionId": "ses_01JC8Z3KAT",
              "role": "Architecte",
              "look": {"skin":2,"hair":5,"style":"bun","shirt":6,"pants":1,"accessory":"glasses","tie":3},
              "desk": ["plant","mug"]
            }
}
```

<details><summary>`examples/client.res.session.customize.json` : 131 lines</summary>

```json
{
  "type": "response",
  "id": "c-1008",
  "ok": true,
  "result": {
              "session": {
                           "id": "ses_01JC8Z3KAT",
                           "source": "claude-spawned",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": "prj_7f3a91c2",
                           "roomId": "rom_atlas",
                           "seat": 2,
                           "title": "Refonte du cache",
                           "appearanceSeed": 3180226561,
                           "persona": {
                                        "role": "Architecte",
                                        "look": {
                                                  "skin": 2,
                                                  "hair": 5,
                                                  "style": "bun",
                                                  "shirt": 6,
                                                  "pants": 1,
                                                  "accessory": "glasses",
                                                  "tie": 3
                                                },
                                        "desk": ["plant","mug"]
                                      },
                           "state": "tool",
                           "stateSince": 1794019995800,
                           "stateSource": "hook",
                           "stateReason": null,
                           "processAlive": true,
                           "lastSignalAt": 1794019999700,
                           "currentTool": {
                                            "toolId": "tol_bash",
                                            "name": "Bash",
                                            "label": "Terminal",
                                            "icon": "terminal",
                                            "mcpServer": null,
                                            "startedAt": 1794019995800,
                                            "summary": "npm test",
                                            "toolUseId": "toolu_01ABCDEF",
                                            "subagentId": null
                                          },
                           "activity": "Lance les tests du cache",
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": "refonte-cache",
                           "worktree": "cache",
                           "workdir": "moteur",
                           "startedAt": 1794018200000,
                           "endedAt": null,
                           "durationMs": 742000,
                           "context": {
                                        "usedTokens": 48210,
                                        "maxTokens": 200000,
                                        "percent": 24.1,
                                        "exact": true,
                                        "source": "statusline",
                                        "asOf": 1794019995000
                                      },
                           "cost": {"usd":0.42,"estimated":true,"source":"statusline","asOf":1794019910000},
                           "model": {"id":"claude-haiku-4-5-20251001","label":"Haiku 4.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": true,
                           "subagents": [
                                          {
                                            "id": "afd7a61606add9259",
                                            "type": "general-purpose",
                                            "description": "Relit la couche de cache",
                                            "state": "running",
                                            "background": true,
                                            "startedAt": 1794019970000,
                                            "endedAt": null,
                                            "currentTool": "Lecture de fichier",
                                            "appearanceSeed": 2719402
                                          }
                                        ],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": true,
                                         "hosted": true,
                                         "screen": "busy"
                                       },
                           "outbox": {"queued":1,"unconfirmed":0,"failed":1},
                           "stats": {
                                      "messages": 84,
                                      "turns": 12,
                                      "filesTouched": 7,
                                      "linesAdded": 84,
                                      "linesRemoved": 21
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": false,
                           "archivedAt": null,
                           "resumedFrom": null
                         }
            }
}
```

</details>

#### `session.remoteControl`

Turns Remote Control on or off for one Claude Code conversation Shelltown runs in its terminal: on, the conversation can be followed and continued from claude.ai/code and the Claude mobile app, as Claude Code's own Remote Control allows. The choice is kept for that conversation and wins over the setting `claude.remoteControl` (on by default) at every later launch or resume.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Remote Control on or off for this conversation.
  on: boolean;
};

// Result
type Result = {
  // Updated session: `remoteControl` says how its CLI runs now.
  session: Session;
  // Its CLI was running and was relaunched with the new choice: the same conversation, resumed in place.
  relaunched: boolean;
};
```

Rules:

- Claude Code in Shelltown's terminal only (`claude-spawned`, `discussion`): Codex has no Remote Control (`capability_denied`, `cap.remote_control.codex`), an observed session is another application's (`cap.remote_control.observed`), and the demo refuses (`cap.remote_control.demo`).
- The CLI takes Remote Control only when it starts (`remoteControlAtStartup` in the settings Shelltown gives it); Shelltown never types `/remote-control`. A conversation whose CLI runs is relaunched in place, and only at rest: an empty prompt, no dialog, nothing queued in its outbox, not in a running meeting. Otherwise `capability_denied` (`cap.remote_control.busy`, `cap.remote_control.meeting`) and nothing changes. The engine ends the CLI (SIGTERM), waits for its end, then resumes the same conversation (`claude --resume`, with the checks and the mode of `session.resume`). The answer comes once that resume is done; a stop or an archive of the session meanwhile cancels it (`cancelled`), and the CLI stays ended.
- A conversation with no process only records the choice: its next resume uses it.
- Off means Shelltown does not ask for it. The person's own Claude Code setting ("Enable Remote Control for all sessions", `remoteControlAtStartup`) still applies inside the CLI.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `two_writers`, `adapter_unavailable`, `provider_error`, `cancelled`.

Example:

```json
{
  "type": "request",
  "id": "c-1010",
  "method": "session.remoteControl",
  "params": {"sessionId":"ses_01JC8ZCHAT","on":true}
}
```

<details><summary>`examples/client.res.session.remoteControl.json` : 98 lines</summary>

```json
{
  "type": "response",
  "id": "c-1010",
  "ok": true,
  "result": {
              "session": {
                           "id": "ses_01JC8ZCHAT",
                           "source": "discussion",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "e88afb77-e6a7-4add-8ed0-dc38208d04f7",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": null,
                           "roomId": "rom_hotdesks",
                           "seat": 1,
                           "title": "Vacances à Porto",
                           "appearanceSeed": 44119023,
                           "persona": null,
                           "state": "break",
                           "stateSince": 1794019700000,
                           "stateSource": "hook",
                           "stateReason": null,
                           "processAlive": true,
                           "lastSignalAt": 1794019610000,
                           "currentTool": null,
                           "activity": null,
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": null,
                           "worktree": null,
                           "workdir": null,
                           "startedAt": 1794019100000,
                           "endedAt": null,
                           "durationMs": 34000,
                           "context": {
                                        "usedTokens": 6120,
                                        "maxTokens": 200000,
                                        "percent": 3.1,
                                        "exact": true,
                                        "source": "statusline",
                                        "asOf": 1794019610000
                                      },
                           "cost": {"usd":0.01,"estimated":true,"source":"statusline","asOf":1794019610000},
                           "model": {"id":"claude-sonnet-5-5","label":"Sonnet 5.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": true,
                           "subagents": [],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": false,
                                         "hosted": true,
                                         "screen": "idle"
                                       },
                           "outbox": null,
                           "stats": {
                                      "messages": 6,
                                      "turns": 3,
                                      "filesTouched": 0,
                                      "linesAdded": 0,
                                      "linesRemoved": 0
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": false,
                           "archivedAt": null,
                           "resumedFrom": null
                         },
              "relaunched": true
            }
}
```

</details>

#### `session.rename`

Renames a session.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Title.
  title: string;
};

// Result
type Result = {
  // Updated session.
  session: Session;
};
```

Rules:

- Driven session: `rename_session`. Otherwise, the title stays specific to Shelltown.

Specific errors: `bad_request`, `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1009",
  "method": "session.rename",
  "params": {"sessionId":"ses_01JC8Z3KAT","title":"Cache, seconde passe"}
}
```

<details><summary>`examples/client.res.session.rename.json` : 131 lines</summary>

```json
{
  "type": "response",
  "id": "c-1009",
  "ok": true,
  "result": {
              "session": {
                           "id": "ses_01JC8Z3KAT",
                           "source": "claude-spawned",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": "prj_7f3a91c2",
                           "roomId": "rom_atlas",
                           "seat": 2,
                           "title": "Cache, seconde passe",
                           "appearanceSeed": 3180226561,
                           "persona": {
                                        "role": "Architecte",
                                        "look": {
                                                  "skin": 2,
                                                  "hair": 5,
                                                  "style": "bun",
                                                  "shirt": 6,
                                                  "pants": 1,
                                                  "accessory": "glasses",
                                                  "tie": 3
                                                },
                                        "desk": ["plant","mug"]
                                      },
                           "state": "tool",
                           "stateSince": 1794019995800,
                           "stateSource": "hook",
                           "stateReason": null,
                           "processAlive": true,
                           "lastSignalAt": 1794019999700,
                           "currentTool": {
                                            "toolId": "tol_bash",
                                            "name": "Bash",
                                            "label": "Terminal",
                                            "icon": "terminal",
                                            "mcpServer": null,
                                            "startedAt": 1794019995800,
                                            "summary": "npm test",
                                            "toolUseId": "toolu_01ABCDEF",
                                            "subagentId": null
                                          },
                           "activity": "Lance les tests du cache",
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": "refonte-cache",
                           "worktree": "cache",
                           "workdir": "moteur",
                           "startedAt": 1794018200000,
                           "endedAt": null,
                           "durationMs": 742000,
                           "context": {
                                        "usedTokens": 48210,
                                        "maxTokens": 200000,
                                        "percent": 24.1,
                                        "exact": true,
                                        "source": "statusline",
                                        "asOf": 1794019995000
                                      },
                           "cost": {"usd":0.42,"estimated":true,"source":"statusline","asOf":1794019910000},
                           "model": {"id":"claude-haiku-4-5-20251001","label":"Haiku 4.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": true,
                           "subagents": [
                                          {
                                            "id": "afd7a61606add9259",
                                            "type": "general-purpose",
                                            "description": "Relit la couche de cache",
                                            "state": "running",
                                            "background": true,
                                            "startedAt": 1794019970000,
                                            "endedAt": null,
                                            "currentTool": "Lecture de fichier",
                                            "appearanceSeed": 2719402
                                          }
                                        ],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": true,
                                         "hosted": true,
                                         "screen": "busy"
                                       },
                           "outbox": {"queued":1,"unconfirmed":0,"failed":1},
                           "stats": {
                                      "messages": 84,
                                      "turns": 12,
                                      "filesTouched": 7,
                                      "linesAdded": 84,
                                      "linesRemoved": 21
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": false,
                           "archivedAt": null,
                           "resumedFrom": null
                         }
            }
}
```

</details>

#### `session.openOptions`

The ways of opening the session in another tool, only those that work now for it. Launches nothing.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = {
  // Empty: nothing to offer.
  options: OpenOption[];
};
```

Rules:

- Reads the known state of the engine (process, source, folder, applications present) without launching a process: the real check is redone by `session.openIn`.

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1027","method":"session.openOptions","params":{"sessionId":"ses_01JC8Z9LOC"}}
```

```json
{
  "type": "response",
  "id": "c-1027",
  "ok": true,
  "result": {
              "options": [
                           {"target":"terminal","way":"resume","stopFirst":false},
                           {"target":"desktop","way":"resume","stopFirst":false}
                         ]
            }
}
```

#### `session.openIn`

Opens the session in Terminal or in Claude Desktop. Acts on the Mac screen: reserved for local connections, and called only on a direct gesture in the main frame, never from a conversation. The client never gives a path or a command: the engine finds the folder and builds the command.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Where. `browser` does not go through here: the client opens `provider.url` through the native links gesture.
  target: "terminal" | "desktop" | "editor";
  // `resume`: the same session. `copy`: a copy (`terminal` only: `claude --desktop` does not accept `--fork-session`). `folder`: the session folder, in the editor (`editor` only).
  way: "resume" | "copy" | "folder";
};

// Result
type Result = {
  // What was opened.
  target: "terminal" | "desktop" | "editor";
  // How.
  way: "resume" | "copy" | "folder";
};
```

Rules:

- `resume` is refused (`two_writers`) as long as a live process writes to the session: under Shelltown, the client stops it first; elsewhere (another terminal), only the copy is possible.
- Editor (`editor`, `folder`): `open -b <bundle identifier> <folder>`, argument array, application chosen from a closed list (VS Code, Cursor, Zed), only for an approved project (`capability_denied` otherwise: an editor can run the tasks of the folder on opening); the engine never runs `git` on this folder.
- Terminal: the application is chosen from a closed list (Terminal, iTerm, Ghostty, Warp, WezTerm, kitty), Terminal if it is missing. A single-use `.command` file (permissions `0700`, it deletes itself on starting) does `cd` into the session folder then runs `claude --resume <id>`; never a shell built from text coming from a conversation. Desktop: `claude --desktop --resume <id>`.
- Claude Code only (`claude-local` and `claude-spawned` sessions). Codex sessions and discussions have no option.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `scope_denied`, `two_writers`, `adapter_unavailable`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1028",
  "method": "session.openIn",
  "params": {"sessionId":"ses_01JC8Z9LOC","target":"terminal","way":"copy"}
}
```

```json
{"type":"response","id":"c-1028","ok":true,"result":{"target":"terminal","way":"copy"}}
```

#### `handover.prepare`

Prepares the handover note of a conversation for the other agent, from Shelltown's own data: title, project, files changed with their combined change, checks and their outcome, the last request of the person, the agent's last reply, what is waiting. Nothing is sent: the person reviews and edits the note first.

Scope: `read`.

```ts
// Parameters
type Params = {
  // The conversation to hand over.
  sessionId: SessionId;
  // The agent that continues. Must not be the source's own.
  target: "claude" | "codex";
  // What the next step is, in the person's words. Put first in the note, as is.
  objective?: string;
  // The parts to write; by default every part Shelltown holds something for. The objective and the lines about the conversation are always written.
  sections?: ("files" | "checks" | "request" | "reply" | "open" | "notes")[];
  // The new session will have a git worktree of its own: the source is then not working in the same folder, and the note says the new session starts from the last commit.
  worktree?: boolean;
};

// Result
type Result = {
  // Markdown. Text taken from the conversation (titles, paths, commands, requests, replies) is quoted in fenced blocks and bounded, never written as an instruction. This is exactly the text that would be sent.
  note: string;
  // The parts of the note, whether Shelltown holds anything for each, and whether it is written.
  sections: HandoverSection[];
  // `conversation`: from the messages Shelltown holds. `rollout`: from the tail of the thread's own log (an observed or hosted Codex thread), bounded and neutralised. `title_only`: nothing could be read: the note has the title and the project only, and says so.
  content: "conversation" | "rollout" | "title_only";
  // The project is a git repository, so a worktree can be made (an approved repository only; the person is told otherwise).
  worktreeAvailable: boolean;
  // The repository's configuration is not approved yet: a worktree is refused until it is.
  worktreeNeedsApproval: boolean;
  // Agent of the source.
  sourceAgent: "claude" | "codex";
  // The source is working now in the folder the new session will use (a source in a worktree has its own folder): two agents would write in the same folder, and the person must choose.
  sourceRunning: boolean;
  // Shelltown drives the source, so it can interrupt it.
  sourceCanStop: boolean;
  // The source works in a worktree: the new session starts in the project folder, not in that worktree.
  startsInProjectFolder: boolean;
  // Files changed, as `session.changes` counts them.
  files: number;
  // Checks listed.
  checks: number;
  // The conversation was longer than what was read (older changes may be missing).
  partial: boolean;
};
```

Rules:

- Reads the messages Shelltown already holds and `session.changes`; never `git`. For a Codex thread Shelltown holds no messages of (observed, or run in a terminal of the engine) it reads only the tail (2 MiB at most) of that thread's own log, with a bounded read that refuses links, and says so (`content: rollout`); a thread whose log is not found gives `title_only`.
- Refused (`capability_denied`) for a conversation with no project, or when the target is the source's own agent.

Specific errors: `bad_request`, `not_found`, `capability_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1050",
  "method": "handover.prepare",
  "params": {
              "sessionId": "ses_01JC8Z3KAT",
              "target": "codex",
              "objective": "Review this change and list what is wrong before anyone edits."
            }
}
```

```json
{
  "type": "response",
  "id": "c-1050",
  "ok": true,
  "result": {
              "note": "# Handover from Claude Code\n\n## Next step\n\nReview this change and list what is wrong before anyone edits.\n\n## Files changed (2)\n\n- `src/cache.ts` modify +14 -3\n- `src/cache.test.ts` create +40 -0\n",
              "sourceAgent": "claude",
              "sourceRunning": false,
              "sourceCanStop": true,
              "startsInProjectFolder": false,
              "files": 2,
              "checks": 1,
              "partial": false,
              "sections": [
                            {"id":"files","available":true,"selected":true},
                            {"id":"checks","available":true,"selected":true},
                            {"id":"request","available":true,"selected":true},
                            {"id":"reply","available":true,"selected":false},
                            {"id":"open","available":false,"selected":false},
                            {"id":"notes","available":false,"selected":false}
                          ],
              "content": "conversation",
              "worktreeAvailable": true,
              "worktreeNeedsApproval": false
            }
}
```

#### `handover.links`

The handovers a conversation took part in, most recent first, both directions.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Conversation.
  sessionId: SessionId;
};

// Result
type Result = {
  // Links.
  links: HandoverLink[];
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1057","method":"handover.links","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

```json
{
  "type": "response",
  "id": "c-1057",
  "ok": true,
  "result": {
              "links": [
                         {
                           "direction": "to",
                           "sessionId": "ses_01JC8ZCODX",
                           "agent": "codex",
                           "title": "Cache, review",
                           "at": 1794020000000
                         }
                       ]
            }
}
```

#### `handover.feedback`

The points of feedback a reviewing conversation left, and the message that hands the chosen ones back to the conversation the work came from (decision 0028). Items come from the reviewer's last reply (the items of its lists, or its paragraphs) and from the comments the person left on lines in its Changes view. Each has a state: open, sent (handed back), or resolved (marked by the person). Nothing is sent.

Scope: `read`.

```ts
// Parameters
type Params = {
  // The reviewing conversation.
  sessionId: SessionId;
  // The items to put in `message`; by default every open one.
  itemIds?: string[];
};

// Result
type Result = {
  // Agent of the reviewing conversation.
  reviewerAgent: "claude" | "codex";
  // The conversation to hand back to: the one the reviewer was handed over from. Null when the reviewer was not handed over from another conversation.
  target: {
    // The conversation the work came from.
    sessionId: SessionId;
    // Its agent.
    agent: "claude" | "codex";
    // Its title.
    title: string | null;
    // It can take a message now (it runs, or a send resumes it). If not, the person starts a new conversation with the same text.
    canTakeMessage: boolean;
  } | null;
  // The points, most important order of the reply first, then comments.
  items: HandbackItem[];
  // The message exactly as it would be sent, for the chosen items. Quotes are fenced and bounded.
  message: string;
  // Where the reply was read from, as in `handover.prepare`.
  content: "conversation" | "rollout" | "title_only";
  // Only the tail of a long conversation was read.
  partial: boolean;
};
```

Rules:

- Reads what `handover.prepare` reads. Marks nothing.

Specific errors: `not_found`, `capability_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1051",
  "method": "handover.feedback",
  "params": {"sessionId":"ses_01JC8ZCODX","itemIds":["9f3a1c0b2d44"]}
}
```

```json
{
  "type": "response",
  "id": "c-1051",
  "ok": true,
  "result": {
              "reviewerAgent": "codex",
              "target": {
                          "sessionId": "ses_01JC8Z3KAT",
                          "agent": "claude",
                          "title": "Cache",
                          "canTakeMessage": true
                        },
              "items": [
                         {
                           "id": "9f3a1c0b2d44",
                           "text": "The cache never expires, so a stale price is served.",
                           "origin": "reply",
                           "file": null,
                           "lines": null,
                           "state": "open"
                         },
                         {
                           "id": "41be07aa9c10",
                           "text": "Use a TTL here.",
                           "origin": "comment",
                           "file": "src/cache.ts",
                           "lines": [3,5],
                           "state": "sent"
                         }
                       ],
              "message": "# Feedback from Codex\n\n## Findings (1)\n\n```text\n1. The cache never expires, so a stale price is served.\n```\n",
              "content": "rollout",
              "partial": false
            }
}
```

#### `handover.handBack`

Sends the reviewed message to the conversation the reviewer was handed over from, as the person's own message (to the running conversation, or by resuming it: the same paths as `session.send`), records the link both ways, marks the items `sent` and leaves a notice in both conversations.

Scope: `chat`.

```ts
// Parameters
type Params = {
  // The reviewing conversation.
  sessionId: SessionId;
  // Idempotency key, as `session.send`.
  clientMessageId: string;
  // The items handed back.
  itemIds: string[];
  // The message the person reviewed (`handover.feedback`). Sent as is, under the one size limit of a message (`welcome.limits.maxSendBytes`).
  text: string;
};

// Result
type Result = {
  // The conversation that received it.
  sessionId: SessionId;
  // The message.
  messageId: MessageId;
};
```

Rules:

- Refused (`capability_denied`, `handover.no_target`) when the reviewer was not handed over from another conversation, or that conversation is gone or cannot take a message: the person then hands over to a new conversation with the same text (`session.create` with `handover`).
- Items the person selected are marked `sent` only once the message was accepted.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `two_writers`, `too_large`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1052",
  "method": "handover.handBack",
  "params": {
              "sessionId": "ses_01JC8ZCODX",
              "clientMessageId": "hand-back-0001",
              "itemIds": ["9f3a1c0b2d44"],
              "text": "# Feedback from Codex\n\n## Findings (1)\n\n```text\n1. The cache never expires, so a stale price is served.\n```\n"
            }
}
```

```json
{
  "type": "response",
  "id": "c-1052",
  "ok": true,
  "result": {"sessionId":"ses_01JC8Z3KAT","messageId":"msg_01JC9HB4CK"}
}
```

#### `handover.feedbackMark`

Marks points of feedback settled (`resolved`) or open again. Only the person decides: Shelltown never marks one itself.

Scope: `chat`.

```ts
// Parameters
type Params = {
  // The reviewing conversation.
  sessionId: SessionId;
  // Items.
  itemIds: string[];
  // The new state.
  state: "open" | "resolved";
};

// Result
type Result = Record<string, never>;
```

Specific errors: `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1053",
  "method": "handover.feedbackMark",
  "params": {"sessionId":"ses_01JC8ZCODX","itemIds":["9f3a1c0b2d44"],"state":"resolved"}
}
```

```json
{"type":"response","id":"c-1053","ok":true,"result":{}}
```

#### `codex.models`

The models and reasoning efforts Codex offers on this machine, read from `codex debug models` (a local command; the answer is cached for a few minutes). Nothing is invented: when Codex is missing or does not answer, `available` is false and the list empty.

Scope: `read`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // Codex answered.
  available: boolean;
  // The models Codex lists for choosing (not the hidden ones), in its order.
  models: CodexModel[];
  // The model Codex runs when none is passed: the `model` of the person's `~/.codex/config.toml` when it is one of `models`, else the first of `models`; null when the list is empty.
  defaultModel: string | null;
  // The `model_reasoning_effort` of the person's `~/.codex/config.toml`, which Codex uses with any model that supports it; null when the file sets none.
  defaultEffort: string | null;
};
```

Example:

```json
{"type":"request","id":"c-1054","method":"codex.models","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1054",
  "ok": true,
  "result": {
              "available": true,
              "models": [
                          {
                            "id": "gpt-6.1-sol",
                            "name": "GPT-6.1-Sol",
                            "efforts": ["low","medium","high","xhigh"],
                            "defaultEffort": "low"
                          }
                        ],
              "defaultModel": "gpt-6.1-sol",
              "defaultEffort": "high"
            }
}
```

#### `claude.defaults`

What Claude Code runs when Shelltown passes no model or effort: the `model` and `effortLevel` of the person's `~/.claude/settings.json` (issue #113). Read-only, bounded; null for what the file does not set, or sets to a value that is not a model name or an effort Claude Code takes. Nothing is invented: without the file, both are null.

Scope: `read`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // The model alias or full name, as written (`opus[1m]`, `claude-sonnet-5-5`…).
  model: string | null;
  // The effort.
  effort: "low" | "medium" | "high" | "xhigh" | "max" | null;
};
```

Example:

```json
{"type":"request","id":"c-1055","method":"claude.defaults","params":{}}
```

```json
{"type":"response","id":"c-1055","ok":true,"result":{"model":"opus[1m]","effort":"high"}}
```
<!-- /gen -->

### Transcripts and search

<!-- gen:requests transcript -->
#### `transcript.page`

Reads a page of messages. Without a cursor: the end of the conversation.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Conversation of a subagent.
  subagentId?: string;
  // Cursor received in a page.
  cursor?: string;
  // `older` by default.
  direction?: "older" | "newer";
  // Centres the page on this message (search).
  around?: MessageId;
  // 50 by default.
  limit?: number;
};

// Result
type Result = {
  // By increasing `ordinal`. The engine also cuts the page at `maxFrameBytes`.
  messages: Message[];
  // Null at the start.
  olderCursor: string | null;
  // Null at the end.
  newerCursor: string | null;
  // Messages known.
  total: number;
  // Last `rev` of this session.
  headRev: Seq;
};
```

Rules:

- Reading comes from the engine database, never from a re-read of the transcript.

Specific errors: `bad_request`, `not_found`, `capability_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1011",
  "method": "transcript.page",
  "params": {"sessionId":"ses_01JC8Z3KAT","limit":2}
}
```

<details><summary>`examples/client.res.transcript.page.json` : 270 lines</summary>

```json
{
  "type": "response",
  "id": "c-1011",
  "ok": true,
  "result": {
              "messages": [
                            {
                              "id": "msg_01JC93H001",
                              "sessionId": "ses_01JC8Z3KAT",
                              "rev": 40115,
                              "ordinal": 83,
                              "role": "human",
                              "origin": "shelltown",
                              "author": {"kind":"human","principalId":"prn_local","label":null},
                              "subagentId": null,
                              "createdAt": 1794019940000,
                              "completedAt": 1794019940000,
                              "status": "complete",
                              "delivery": "started",
                              "model": null,
                              "usage": null,
                              "redactions": 0,
                              "blocks": [
                                          {
                                            "kind": "text",
                                            "format": "plain",
                                            "text": "Lance les tests puis montre-moi le diff.",
                                            "truncated": false,
                                            "fullMedia": null
                                          }
                                        ]
                            },
                            {
                              "id": "msg_01JC93A002",
                              "sessionId": "ses_01JC8Z3KAT",
                              "rev": 40120,
                              "ordinal": 84,
                              "role": "assistant",
                              "origin": "model",
                              "author": {"kind":"agent","principalId":null,"label":null},
                              "subagentId": null,
                              "createdAt": 1794019942000,
                              "completedAt": 1794019960000,
                              "status": "complete",
                              "delivery": null,
                              "model": "claude-haiku-4-5-20251001",
                              "usage": {"input":3101,"output":280,"cacheRead":44000,"cacheWrite":0},
                              "redactions": 1,
                              "blocks": [
                                          {
                                            "kind": "thinking",
                                            "text": "The tests have to run before the diff is shown."
                                          },
                                          {
                                            "kind": "text",
                                            "format": "markdown",
                                            "text": "The tests pass. Here is the **diff**:\n\n```rust\nlet cache = Cache::new();\n```\n\nThe key `[secret masked]` was not modified.",
                                            "truncated": false,
                                            "fullMedia": null
                                          },
                                          {
                                            "kind": "tool",
                                            "toolUseId": "toolu_01ABCDEF",
                                            "toolId": "tol_bash",
                                            "name": "Bash",
                                            "label": "Terminal",
                                            "icon": "terminal",
                                            "mcpServer": null,
                                            "status": "done",
                                            "startedAt": 1794019948000,
                                            "endedAt": 1794019956000,
                                            "durationMs": 8000,
                                            "outputTiming": "live",
                                            "input": {
                                                       "summary": "Lance les tests",
                                                       "blocks": [
                                                                   {
                                                                     "kind": "code",
                                                                     "language": "shell",
                                                                     "text": "npm test",
                                                                     "path": null,
                                                                     "truncated": false,
                                                                     "fullMedia": null
                                                                   }
                                                                 ]
                                                     },
                                            "result": {
                                                        "isError": false,
                                                        "summary": "42 tests réussis",
                                                        "exitCode": 0,
                                                        "interrupted": false,
                                                        "blocks": [
                                                                    {
                                                                      "kind": "code",
                                                                      "language": null,
                                                                      "text": "PASS cache.test.ts\nTests: 42 passed",
                                                                      "path": null,
                                                                      "truncated": true,
                                                                      "fullMedia": {
                                                                                     "id": "med_01JC92OUT0",
                                                                                     "mime": "text/plain",
                                                                                     "size": 268114,
                                                                                     "sha256": null,
                                                                                     "name": "sortie.txt",
                                                                                     "origin": "tool_result",
                                                                                     "expiresAt": null
                                                                                   }
                                                                    }
                                                                  ],
                                                        "truncated": true,
                                                        "fullMedia": {
                                                                       "id": "med_01JC92OUT0",
                                                                       "mime": "text/plain",
                                                                       "size": 268114,
                                                                       "sha256": null,
                                                                       "name": "sortie.txt",
                                                                       "origin": "tool_result",
                                                                       "expiresAt": null
                                                                     }
                                                      }
                                          },
                                          {
                                            "kind": "tool",
                                            "toolUseId": "toolu_01GHIJKL",
                                            "toolId": "tol_edit",
                                            "name": "Edit",
                                            "label": "Modification de fichier",
                                            "icon": "file-edit",
                                            "mcpServer": null,
                                            "status": "done",
                                            "startedAt": 1794019957000,
                                            "endedAt": 1794019957100,
                                            "durationMs": 100,
                                            "outputTiming": "final_only",
                                            "input": {
                                                       "summary": "moteur/src/cache.rs",
                                                       "blocks": [
                                                                   {
                                                                     "kind": "diff",
                                                                     "path": {
                                                                               "display": "moteur/src/cache.rs",
                                                                               "scope": "project",
                                                                               "ref": "pth_01ABC"
                                                                             },
                                                                     "change": "modify",
                                                                     "language": "rust",
                                                                     "added": 1,
                                                                     "removed": 1,
                                                                     "binary": false,
                                                                     "hunks": [
                                                                                {
                                                                                  "oldStart": 12,
                                                                                  "oldLines": 3,
                                                                                  "newStart": 12,
                                                                                  "newLines": 3,
                                                                                  "lines": [
                                                                                             " fn taille() -> usize {",
                                                                                             "-    64",
                                                                                             "+    128",
                                                                                             " }"
                                                                                           ]
                                                                                }
                                                                              ],
                                                                     "truncated": false,
                                                                     "fullMedia": null
                                                                   }
                                                                 ]
                                                     },
                                            "result": {
                                                        "isError": false,
                                                        "summary": null,
                                                        "exitCode": null,
                                                        "interrupted": false,
                                                        "blocks": [],
                                                        "truncated": false,
                                                        "fullMedia": null
                                                      }
                                          },
                                          {
                                            "kind": "image",
                                            "state": "available",
                                            "media": {
                                                       "id": "med_01JC92IMG0",
                                                       "mime": "image/png",
                                                       "size": 48213,
                                                       "sha256": null,
                                                       "name": "capture.png",
                                                       "width": 1280,
                                                       "height": 720,
                                                       "origin": "transcript_inline",
                                                       "expiresAt": null
                                                     },
                                            "alt": "Capture du résultat",
                                            "remoteHost": null
                                          },
                                          {
                                            "kind": "image",
                                            "state": "blocked_remote",
                                            "media": null,
                                            "alt": "Schéma",
                                            "remoteHost": "images.example.com"
                                          },
                                          {
                                            "kind": "file",
                                            "state": "available",
                                            "name": "sortie.txt",
                                            "media": {
                                                       "id": "med_01JC92OUT0",
                                                       "mime": "text/plain",
                                                       "size": 268114,
                                                       "sha256": null,
                                                       "name": "sortie.txt",
                                                       "origin": "tool_result",
                                                       "expiresAt": null
                                                     },
                                            "path": null
                                          },
                                          {
                                            "kind": "permission",
                                            "permission": {
                                                            "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                                                            "sessionId": "ses_01JC8Z9LOC",
                                                            "subagentId": null,
                                                            "state": "pending",
                                                            "toolName": "Bash",
                                                            "toolLabel": "Terminal",
                                                            "icon": "terminal",
                                                            "mcpServer": null,
                                                            "summary": "npm run build",
                                                            "risk": "risky",
                                                            "requestedAt": 1794019988000,
                                                            "expiresAt": 1794020108000,
                                                            "resolvedAt": null,
                                                            "resolvedBy": null,
                                                            "decidable": {
                                                                           "allowed": true,
                                                                           "modes": ["native_surface"],
                                                                           "reason": {
                                                                                       "code": "cap.approve.surface",
                                                                                       "text": "La décision se prend sur la surface native. La demande normale reste active dans le terminal : la première réponse gagne."
                                                                                     }
                                                                         }
                                                          }
                                          },
                                          {
                                            "kind": "notice",
                                            "level": "info",
                                            "label": {
                                                       "code": "notice.compact_boundary",
                                                       "text": "Conversation résumée : 6 107 jetons ramenés à 1 330",
                                                       "params": {"pre":6107,"post":1330}
                                                     }
                                          },
                                          {
                                            "kind": "unsupported",
                                            "sourceType": "server_tool_use",
                                            "label": {
                                                       "code": "block.unsupported",
                                                       "text": "Contenu non pris en charge"
                                                     }
                                          }
                                        ]
                            }
                          ],
              "olderCursor": "bXNn",
              "newerCursor": null,
              "total": 86,
              "headRev": 40140
            }
}
```

</details>

#### `session.changes`

What a session changed and verified: one entry per modified file, with the combined change of its successive calls, and the commands that look like checks with their outcome.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = {
  // In the order of the first call that touched each file.
  files: ChangedFile[];
  // The most recent checks, oldest first.
  checks: CheckRun[];
  // Modified files beyond the 200 kept.
  filesOmitted: number;
  // Checks older than the 60 kept.
  checksOmitted: number;
  // The session has more tool calls than were read (the most recent 20,000): older changes and checks are not in the answer.
  partial: boolean;
  // Pull request addresses the session printed, most recent first, existing pull requests before "create" addresses (issue #38, no network).
  pullRequests: PullRequestLink[];
  // Last `rev` of the session when this was built: a client compares it to refresh.
  headRev: Seq;
};
```

Rules:

- Built by the engine from the messages it already holds (tool calls that succeeded, subagents included), never from the disk and never by running `git`. Codex: its file changes, when the source gives them.
- Pull request addresses come from the results of `gh` and `git push` commands only (host `github.com`, owner, repository and number strictly validated), in the same bounded scan.
- Every path is relative (`PathRef`). The text is the one of the chat: neutralised, secrets masked, shown as text.
- The answer is bounded: 200 files, 60 checks, and a budget of text for the hunks (a file past the budget keeps its counts and has `truncated` set and no hunks).

Specific errors: `not_found`, `capability_denied`.

Example:

```json
{"type":"request","id":"c-1016","method":"session.changes","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

<details><summary>`examples/client.res.session.changes.json` : 69 lines</summary>

```json
{
  "type": "response",
  "id": "c-1016",
  "ok": true,
  "result": {
              "files": [
                         {
                           "path": {"display":"src/session/store.ts","scope":"project","ref":null},
                           "change": "modify",
                           "added": 2,
                           "removed": 1,
                           "edits": 1,
                           "lastAt": 1794020000000,
                           "language": "typescript",
                           "hunks": [
                                      {
                                        "edit": 1,
                                        "positioned": false,
                                        "oldStart": 1,
                                        "oldLines": 1,
                                        "newStart": 1,
                                        "newLines": 2,
                                        "lines": [
                                                   "-const TTL = 1800;",
                                                   "+// Thirty minutes, in seconds.",
                                                   "+const TTL = 30 * 60;"
                                                 ]
                                      }
                                    ],
                           "truncated": false
                         }
                       ],
              "checks": [
                          {
                            "messageId": "msg_01JC95A",
                            "command": "npm test",
                            "kind": "test",
                            "outcome": "failed",
                            "exitCode": 1,
                            "at": 1794020000000,
                            "durationMs": 4120,
                            "summary": "Exit code 1",
                            "tail": "1 failing\n  expected 1800, got 1799"
                          }
                        ],
              "filesOmitted": 0,
              "checksOmitted": 0,
              "partial": false,
              "headRev": 42,
              "pullRequests": [
                                {
                                  "kind": "pull",
                                  "owner": "acme",
                                  "repo": "widgets",
                                  "number": 128,
                                  "branch": null,
                                  "lastAt": 1794020000000
                                },
                                {
                                  "kind": "new",
                                  "owner": "acme",
                                  "repo": "tools",
                                  "number": null,
                                  "branch": "feat/cache",
                                  "lastAt": 1794016400000
                                }
                              ]
            }
}
```

</details>

#### `session.deliverables`

The files a session produced that a person reads or opens (documents, web pages, images), with their successive versions and, when the transcript has it, the content of each version.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = {
  // Most recently written first.
  deliverables: Deliverable[];
  // Deliverables beyond the 100 kept.
  omitted: number;
  // The session has more tool calls than were read (the most recent 20,000).
  partial: boolean;
  // Last `rev` of the session when this was built: a client compares it to refresh.
  headRev: Seq;
};
```

Rules:

- Built by the engine from the messages it already holds, like `session.changes`: tool calls that succeeded (`Write`, and Codex `add`; an `Edit` of a file already produced adds a version without content), never from the disk and never by running `git`.
- A file is a deliverable by its extension and its place (hidden folders, `node_modules`, build outputs and package manifests are not); a file made by a shell command is not seen.
- An artifact is a successful `Artifact` call that publishes (no `action`, or `publish`; not an asset upload) whose result holds a link that passes the strict check, other than the links its input names (`type_url`, `from_url`, files copied from another artifact). Publishing the same link again adds a version (title of the latest); `action: delete` of that link removes it. The page is never fetched: nothing but the transcript is read.
- Texts: at most 20 versions per deliverable and a budget of text per answer (the latest versions first).

Specific errors: `not_found`, `capability_denied`.

Example:

```json
{"type":"request","id":"c-1017","method":"session.deliverables","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

<details><summary>`examples/client.res.session.deliverables.json` : 65 lines</summary>

```json
{
  "type": "response",
  "id": "c-1017",
  "ok": true,
  "result": {
              "deliverables": [
                                {
                                  "id": "dlv_3f9a1c0e22b7d4a8",
                                  "path": {"display":"reports/summary.md","scope":"project","ref":null},
                                  "kind": "document",
                                  "format": "md",
                                  "preview": "markdown",
                                  "artifact": null,
                                  "versions": [
                                                {
                                                  "n": 1,
                                                  "messageId": "msg_01JC95A",
                                                  "at": 1794019400000,
                                                  "how": "create",
                                                  "content": "full",
                                                  "text": "# Summary\n\nFirst draft."
                                                },
                                                {
                                                  "n": 2,
                                                  "messageId": "msg_01JC95C",
                                                  "at": 1794020000000,
                                                  "how": "rewrite",
                                                  "content": "full",
                                                  "text": "# Summary\n\nShorter, with the figures."
                                                }
                                              ],
                                  "versionsOmitted": 0,
                                  "lastAt": 1794020000000,
                                  "openable": true
                                },
                                {
                                  "id": "dlv_8b1d4e6f02a9c375",
                                  "path": null,
                                  "kind": "artifact",
                                  "format": "",
                                  "preview": "none",
                                  "artifact": {
                                                "url": "https://claude.ai/artifact/Q3DashBoard0Example1",
                                                "title": "Quarter dashboard"
                                              },
                                  "versions": [
                                                {
                                                  "n": 1,
                                                  "messageId": "msg_01JC95B",
                                                  "at": 1794019700000,
                                                  "how": "create",
                                                  "content": "unknown",
                                                  "text": null
                                                }
                                              ],
                                  "versionsOmitted": 0,
                                  "lastAt": 1794019700000,
                                  "openable": true
                                }
                              ],
              "omitted": 0,
              "partial": false,
              "headRev": 42
            }
}
```

</details>

#### `transcript.subscribe`

Subscribes to the messages of a session (the feed that refreshes Changes and deliverables): `message.upserted` is sent only to subscribers. 100 sessions therefore do not flood the world.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Last known `rev`, after a reconnection.
  sinceRev?: Seq;
};

// Result
type Result = {
  // Last `rev`. Every following event has a greater `rev`.
  headRev: Seq;
  // Messages modified since `sinceRev`.
  changed: Message[];
  // Too many changes: re-read through `transcript.page`.
  resyncRequired: boolean;
};
```

Specific errors: `not_found`, `capability_denied`, `too_large`.

Example:

```json
{
  "type": "request",
  "id": "c-1012",
  "method": "transcript.subscribe",
  "params": {"sessionId":"ses_01JC8Z3KAT","sinceRev":40119}
}
```

<details><summary>`examples/client.res.transcript.subscribe.json` : 268 lines</summary>

```json
{
  "type": "response",
  "id": "c-1012",
  "ok": true,
  "result": {
              "headRev": 40140,
              "changed": [
                           {
                             "id": "msg_01JC93A002",
                             "sessionId": "ses_01JC8Z3KAT",
                             "rev": 40120,
                             "ordinal": 84,
                             "role": "assistant",
                             "origin": "model",
                             "author": {"kind":"agent","principalId":null,"label":null},
                             "subagentId": null,
                             "createdAt": 1794019942000,
                             "completedAt": 1794019960000,
                             "status": "complete",
                             "delivery": null,
                             "model": "claude-haiku-4-5-20251001",
                             "usage": {"input":3101,"output":280,"cacheRead":44000,"cacheWrite":0},
                             "redactions": 1,
                             "blocks": [
                                         {
                                           "kind": "thinking",
                                           "text": "The tests have to run before the diff is shown."
                                         },
                                         {
                                           "kind": "text",
                                           "format": "markdown",
                                           "text": "The tests pass. Here is the **diff**:\n\n```rust\nlet cache = Cache::new();\n```\n\nThe key `[secret masked]` was not modified.",
                                           "truncated": false,
                                           "fullMedia": null
                                         },
                                         {
                                           "kind": "tool",
                                           "toolUseId": "toolu_01ABCDEF",
                                           "toolId": "tol_bash",
                                           "name": "Bash",
                                           "label": "Terminal",
                                           "icon": "terminal",
                                           "mcpServer": null,
                                           "status": "done",
                                           "startedAt": 1794019948000,
                                           "endedAt": 1794019956000,
                                           "durationMs": 8000,
                                           "outputTiming": "live",
                                           "input": {
                                                      "summary": "Lance les tests",
                                                      "blocks": [
                                                                  {
                                                                    "kind": "code",
                                                                    "language": "shell",
                                                                    "text": "npm test",
                                                                    "path": null,
                                                                    "truncated": false,
                                                                    "fullMedia": null
                                                                  }
                                                                ]
                                                    },
                                           "result": {
                                                       "isError": false,
                                                       "summary": "42 tests réussis",
                                                       "exitCode": 0,
                                                       "interrupted": false,
                                                       "blocks": [
                                                                   {
                                                                     "kind": "code",
                                                                     "language": null,
                                                                     "text": "PASS cache.test.ts\nTests: 42 passed",
                                                                     "path": null,
                                                                     "truncated": true,
                                                                     "fullMedia": {
                                                                                    "id": "med_01JC92OUT0",
                                                                                    "mime": "text/plain",
                                                                                    "size": 268114,
                                                                                    "sha256": null,
                                                                                    "name": "sortie.txt",
                                                                                    "origin": "tool_result",
                                                                                    "expiresAt": null
                                                                                  }
                                                                   }
                                                                 ],
                                                       "truncated": true,
                                                       "fullMedia": {
                                                                      "id": "med_01JC92OUT0",
                                                                      "mime": "text/plain",
                                                                      "size": 268114,
                                                                      "sha256": null,
                                                                      "name": "sortie.txt",
                                                                      "origin": "tool_result",
                                                                      "expiresAt": null
                                                                    }
                                                     }
                                         },
                                         {
                                           "kind": "tool",
                                           "toolUseId": "toolu_01GHIJKL",
                                           "toolId": "tol_edit",
                                           "name": "Edit",
                                           "label": "Modification de fichier",
                                           "icon": "file-edit",
                                           "mcpServer": null,
                                           "status": "done",
                                           "startedAt": 1794019957000,
                                           "endedAt": 1794019957100,
                                           "durationMs": 100,
                                           "outputTiming": "final_only",
                                           "input": {
                                                      "summary": "moteur/src/cache.rs",
                                                      "blocks": [
                                                                  {
                                                                    "kind": "diff",
                                                                    "path": {
                                                                              "display": "moteur/src/cache.rs",
                                                                              "scope": "project",
                                                                              "ref": "pth_01ABC"
                                                                            },
                                                                    "change": "modify",
                                                                    "language": "rust",
                                                                    "added": 1,
                                                                    "removed": 1,
                                                                    "binary": false,
                                                                    "hunks": [
                                                                               {
                                                                                 "oldStart": 12,
                                                                                 "oldLines": 3,
                                                                                 "newStart": 12,
                                                                                 "newLines": 3,
                                                                                 "lines": [
                                                                                            " fn taille() -> usize {",
                                                                                            "-    64",
                                                                                            "+    128",
                                                                                            " }"
                                                                                          ]
                                                                               }
                                                                             ],
                                                                    "truncated": false,
                                                                    "fullMedia": null
                                                                  }
                                                                ]
                                                    },
                                           "result": {
                                                       "isError": false,
                                                       "summary": null,
                                                       "exitCode": null,
                                                       "interrupted": false,
                                                       "blocks": [],
                                                       "truncated": false,
                                                       "fullMedia": null
                                                     }
                                         },
                                         {
                                           "kind": "image",
                                           "state": "available",
                                           "media": {
                                                      "id": "med_01JC92IMG0",
                                                      "mime": "image/png",
                                                      "size": 48213,
                                                      "sha256": null,
                                                      "name": "capture.png",
                                                      "width": 1280,
                                                      "height": 720,
                                                      "origin": "transcript_inline",
                                                      "expiresAt": null
                                                    },
                                           "alt": "Capture du résultat",
                                           "remoteHost": null
                                         },
                                         {
                                           "kind": "image",
                                           "state": "blocked_remote",
                                           "media": null,
                                           "alt": "Schéma",
                                           "remoteHost": "images.example.com"
                                         },
                                         {
                                           "kind": "file",
                                           "state": "available",
                                           "name": "sortie.txt",
                                           "media": {
                                                      "id": "med_01JC92OUT0",
                                                      "mime": "text/plain",
                                                      "size": 268114,
                                                      "sha256": null,
                                                      "name": "sortie.txt",
                                                      "origin": "tool_result",
                                                      "expiresAt": null
                                                    },
                                           "path": null
                                         },
                                         {
                                           "kind": "permission",
                                           "permission": {
                                                           "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                                                           "sessionId": "ses_01JC8Z9LOC",
                                                           "subagentId": null,
                                                           "state": "pending",
                                                           "toolName": "Bash",
                                                           "toolLabel": "Terminal",
                                                           "icon": "terminal",
                                                           "mcpServer": null,
                                                           "summary": "npm run build",
                                                           "risk": "risky",
                                                           "requestedAt": 1794019988000,
                                                           "expiresAt": 1794020108000,
                                                           "resolvedAt": null,
                                                           "resolvedBy": null,
                                                           "decidable": {
                                                                          "allowed": true,
                                                                          "modes": ["native_surface"],
                                                                          "reason": {
                                                                                      "code": "cap.approve.surface",
                                                                                      "text": "La décision se prend sur la surface native. La demande normale reste active dans le terminal : la première réponse gagne."
                                                                                    }
                                                                        }
                                                         }
                                         },
                                         {
                                           "kind": "notice",
                                           "level": "info",
                                           "label": {
                                                      "code": "notice.compact_boundary",
                                                      "text": "Conversation résumée : 6 107 jetons ramenés à 1 330",
                                                      "params": {"pre":6107,"post":1330}
                                                    }
                                         },
                                         {
                                           "kind": "unsupported",
                                           "sourceType": "server_tool_use",
                                           "label": {
                                                      "code": "block.unsupported",
                                                      "text": "Contenu non pris en charge"
                                                    }
                                         }
                                       ]
                           },
                           {
                             "id": "msg_01JC93H004",
                             "sessionId": "ses_01JC8Z3KAT",
                             "rev": 40140,
                             "ordinal": 86,
                             "role": "human",
                             "origin": "shelltown",
                             "author": {"kind":"human","principalId":"prn_local","label":null},
                             "subagentId": null,
                             "createdAt": 1794020000000,
                             "completedAt": 1794020000000,
                             "status": "complete",
                             "delivery": "queued",
                             "model": null,
                             "usage": null,
                             "redactions": 0,
                             "blocks": [
                                         {
                                           "kind": "text",
                                           "format": "plain",
                                           "text": "Ajoute aussi un test pour le cas vide.",
                                           "truncated": false,
                                           "fullMedia": null
                                         }
                                       ]
                           }
                         ],
              "resyncRequired": false
            }
}
```

</details>

#### `transcript.unsubscribe`

Ends the subscription. It also ends with the connection.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = Record<string, never>;
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1013","method":"transcript.unsubscribe","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

```json
{"type":"response","id":"c-1013","ok":true,"result":{}}
```

#### `journal.subscribe`

Opens the raw journal of a session: the latest lines, then `journal.entry` as it goes.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = {
  // The lines kept, from the oldest to the most recent.
  entries: JournalEntry[];
  // Older lines already forgotten (the journal keeps the last 500).
  dropped: number;
};
```

Rules:

- The journal lives in the memory of the engine: nothing is written to disk, it empties with the session or when the engine stops. It fills even when nobody is looking at it; only sending waits for a subscriber.
- A gap in the `id`s received (stream faster than the connection) is filled by calling `journal.subscribe` again.

Specific errors: `not_found`, `capability_denied`.

Example:

```json
{"type":"request","id":"c-1024","method":"journal.subscribe","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

```json
{
  "type": "response",
  "id": "c-1024",
  "ok": true,
  "result": {
              "entries": [
                           {
                             "id": 1,
                             "at": 1794020000000,
                             "kind": "hook",
                             "title": "PreToolUse",
                             "status": null,
                             "input": "Bash",
                             "output": null,
                             "durationMs": null
                           },
                           {
                             "id": 2,
                             "at": 1794020000000,
                             "kind": "tool",
                             "title": "Bash",
                             "status": "done",
                             "input": "npm test",
                             "output": "Tests: 42 passed",
                             "durationMs": 4120
                           }
                         ],
              "dropped": 0
            }
}
```

#### `journal.unsubscribe`

Closes the raw journal. It also ends with the connection.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
};

// Result
type Result = Record<string, never>;
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1025","method":"journal.unsubscribe","params":{"sessionId":"ses_01JC8Z3KAT"}}
```

```json
{"type":"response","id":"c-1025","ok":true,"result":{}}
```

#### `search`

Full-text search in the history, and direct jump to an agent (⌘K).

Scope: `read`.

```ts
// Parameters
type Params = {
  // Text searched. Never interpreted as an expression.
  query: string;
  // Scope.
  scope?: {
    // Limit.
    sessionId?: SessionId;
    // Limit.
    projectId?: ProjectId;
  };
  // All by default.
  kinds?: ("session" | "message" | "room" | "project")[];
  // Next page.
  cursor?: string;
  // 20 by default.
  limit?: number;
};

// Result
type Result = {
  // Results.
  hits: SearchHit[];
  // Next page.
  nextCursor: string | null;
  // The index has not read everything yet: the result may be incomplete.
  indexing: boolean;
};
```

Specific errors: `bad_request`, `cancelled`.

Example:

```json
{
  "type": "request",
  "id": "c-1014",
  "method": "search",
  "params": {"query":"cache","scope":{"projectId":"prj_7f3a91c2"},"kinds":["session","message"],"limit":20}
}
```

```json
{
  "type": "response",
  "id": "c-1014",
  "ok": true,
  "result": {
              "hits": [
                        {
                          "kind": "message",
                          "score": 8.2,
                          "title": "Refonte du cache",
                          "snippet": [
                                       {"text":"Les tests du ","match":false},
                                       {"text":"cache","match":true},
                                       {"text":" passent.","match":false}
                                     ],
                          "at": 1794019958000,
                          "sessionId": "ses_01JC8Z3KAT",
                          "messageId": "msg_01JC93A002",
                          "role": "assistant",
                          "roomId": "rom_atlas",
                          "projectId": "prj_7f3a91c2"
                        },
                        {
                          "kind": "session",
                          "score": 5.1,
                          "title": "Refonte du cache",
                          "snippet": [{"text":"Refonte du ","match":false},{"text":"cache","match":true}],
                          "at": 1794018200000,
                          "sessionId": "ses_01JC8Z3KAT",
                          "messageId": null,
                          "role": null,
                          "roomId": "rom_atlas",
                          "projectId": "prj_7f3a91c2"
                        }
                      ],
              "nextCursor": null,
              "indexing": false
            }
}
```
<!-- /gen -->

### Terminal

The terminal is the conversation (decision 0030): the live screen of the CLI Shelltown hosts, the only screen there is. The person types into it through `terminal.input`, which only carries what a keyboard and a mouse produce. Shelltown never writes into a terminal it does not own: writing into the pseudo-terminal of `claude attach` can answer a permission request (tested), and would bypass the decision channel.

<!-- gen:requests terminal -->
#### `terminal.subscribe`

Opens the live screen of a session Shelltown hosts (`TerminalInfo.hosted`) while its CLI runs, or of a shell of the tools' dock (`shell.open`): `readOnly` is false and `terminal.input` is accepted. A session without a process here has no screen (`capability_denied`, `term.no_screen`): the page shows a placard instead, never a copy of the log.

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // Session. Exactly one of `sessionId` and `shellId` (`bad_request` otherwise).
  sessionId?: SessionId;
  // A shell this connection opened (`not_found` for any other).
  shellId?: ShellId;
  // Last `n` received, if the view reopens.
  sinceFrame?: number;
  // Size of the view, for a hosted session: the pseudo-terminal is resized to it (the CLI redraws).
  cols?: number;
  // Size of the view, for a hosted session.
  rows?: number;
};

// Result
type Result = {
  // Subscription.
  subscriptionId: SubscriptionId;
  // Level obtained.
  level: TerminalLevel;
  // False: the live screen of a hosted CLI takes `terminal.input` and `terminal.resize`.
  readOnly: boolean;
  // Limit to display.
  notice: Label | null;
  // Size of the pseudo-terminal.
  grid: {
    // Columns.
    cols: number;
    // Rows.
    rows: number;
  } | null;
  // Number of the last frame included.
  lastFrame: number;
};
```

Rules:

- `live_screen` (hosted session): the first frame of the subscription is a `screen` frame with the last output the engine kept (bounded, already cleaned), so a view that opens late can draw the screen. That frame starts with the private modes the kept output no longer sets (alternate screen, application cursor keys, mouse reporting, bracketed paste, focus, cursor visibility), and the engine makes the CLI draw its whole screen again by itself (the pseudo-terminal is one row shorter for a moment: a full-screen CLI only draws what changes). The page calls `terminal.resize` only when its size differs. Output frames then follow, in order, none dropped; a connection that cannot keep up is reset and resubscribes.
- The output is cleaned by the engine before it leaves (see `terminal.frame`). The page's emulator must also run with every feature that acts outside the view turned off: clipboard access, link opening, title changes, and automatic replies to queries.
- The pseudo-terminal belongs to the engine alone. The page types into it only through `terminal.input`, which drops everything a keyboard and a mouse do not produce. A permission request of a hosted Claude Code session is decided on the notch, not in this view; a Codex approval is shown by the CLI in this view and answered here by the person.
- A shell's screen is the same live screen, with the same first frame. Every key typed into a shell comes within a second of an input the native host saw (`terminal.input`).

Specific errors: `bad_request`, `not_found`, `capability_denied`, `rate_limited`.

Example:

```json
{
  "type": "request",
  "id": "c-1015",
  "method": "terminal.subscribe",
  "params": {"sessionId":"ses_01JC8Z3KAT","cols":120,"rows":36}
}
```

```json
{
  "type": "response",
  "id": "c-1015",
  "ok": true,
  "result": {
              "subscriptionId": "sub_01JC95TERM",
              "level": "live_screen",
              "readOnly": false,
              "notice": null,
              "grid": {"cols":120,"rows":36},
              "lastFrame": 0
            }
}
```

#### `terminal.unsubscribe`

Closes the terminal screen.

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // Subscription.
  subscriptionId: SubscriptionId;
};

// Result
type Result = Record<string, never>;
```

Specific errors: `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1026",
  "method": "terminal.unsubscribe",
  "params": {"subscriptionId":"sub_01JC95TERM"}
}
```

```json
{"type":"response","id":"c-1026","ok":true,"result":{}}
```

#### `terminal.input`

Keystrokes typed by the person in the terminal view of a hosted session (decision 0030). Only for a session the engine hosts and a subscription of this connection.

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // Subscription.
  subscriptionId: SubscriptionId;
  // What the keyboard and the mouse produced: text, control keys, escape sequences of keys, SGR mouse reports, focus reports, a bracketed paste. UTF-8.
  data: string;
};

// Result
type Result = {
  // Bytes written to the pseudo-terminal.
  accepted: number;
  // Bytes removed: every reply to a terminal query (cursor position, device attributes, colours, mode reports, clipboard, title) and every other sequence a keyboard does not produce.
  dropped: number;
};
```

Rules:

- This is not the way to send a message: a message goes through `session.send`, which pastes it as one block after checking that the CLI is at an empty prompt. Keystrokes are written as they come.
- The page's emulator must not forward its own automatic replies (it is created with them off), and the engine drops them anyway. A paste from the page is cleaned like a message.
- Refused with `capability_denied` when the session is not hosted, has no process, or the subscription is read-only. While the engine itself is writing a message (between the paste and its Enter) the keystrokes are held back and written right after.
- Rate limited: more than 64 KiB per second is refused with `rate_limited`.
- Except at a prompt the detectors read (`idle`, `typing`), keys are written only within 1 s of an input the native host saw reach the page through AppKit (`host.input`: a key from any source, text the input system inserted, a menu or Services action; a click or a drag for mouse reports only, a turn of the wheel for wheel reports only): at a `dialog` (the CLI's own approvals, trust questions and questions), under a running turn (a dialog may be opening) and on a screen the detectors do not recognise (a dialog they do not know). Otherwise refused with `capability_denied` (`cap.terminal.unattested`) and nothing is written. The page shows nothing: what the person types, dictates or pastes always comes with an input.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `rate_limited`.

Example:

```json
{
  "type": "request",
  "id": "c-1077",
  "method": "terminal.input",
  "params": {"subscriptionId":"sub_01JC95TERM","data":"\u001b[A"}
}
```

```json
{"type":"response","id":"c-1077","ok":true,"result":{"accepted":3,"dropped":0}}
```

#### `terminal.openPath`

Opens a file or shows a folder the CLI printed in a terminal of the page (⌘-click on a path, issue #127). Acts on the Mac screen: reserved for local connections, and called only on a real ⌘-click in the main frame. What the terminal shows is untrusted: the page sends the text it clicked, never a path the engine would take as given.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Subscription of this connection, on a hosted session or on a shell of the tools' dock.
  subscriptionId: SubscriptionId;
  // The text under the click, as the page read it: a relative or absolute path, `~/` allowed, with an optional `:line` or `:line:column` which is ignored.
  text: string;
};

// Result
type Result = NeedsGesture | {
  // The Mac was asked: a file opens in the application it chooses, a folder is shown in Finder.
  status: "opened";
};
```

Rules:

- The engine checks that the text is on the terminal's screen now (a path wrapped over two rows counts); text no longer on screen is `not_found`. It resolves the path itself, from the folder the session or the shell started in. The client never gives, and never receives, an absolute path.
- Taken only within 1 s of a click the native host saw reach the page through AppKit (`host.input`); otherwise `capability_denied` (`cap.terminal.unattested`) and nothing is resolved.
- Inside the project folder: a file opens in the default application, a folder is shown in Finder (`open -R`). Refused with `capability_denied` (`link.unsafe`): a link as the last component or one that leaves the folder once resolved, a file with an execute bit, an application, a script, an installer, a web page, a shortcut, and a file that chooses its own application (same check as `deliverable.open`). A file missing, not regular, with a second name, or over 512 MiB is `not_found`.
- Outside the project folder: nothing is resolved for the client; the answer is `NeedsGesture` (kind `open_path`) and the native notch shows the full path and what will happen. Nothing opens without that confirmation, and the same refusals apply again when it comes.
- `open` with an argument array, no shell, allow-listed environment; not more than one open every 1.5 seconds (`rate_limited`).

Specific errors: `bad_request`, `not_found`, `capability_denied`, `rate_limited`, `scope_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1078",
  "method": "terminal.openPath",
  "params": {"subscriptionId":"sub_01JC95TERM","text":"src/main.rs:42"}
}
```

```json
{"type":"response","id":"c-1078","ok":true,"result":{"status":"opened"}}
```

#### `terminal.attach`

Images the person pasted or dropped on the terminal view of a hosted Claude Code, sent first with `media.put`. The engine writes them in the session's private attachments folder and pastes their paths into the CLI's input box, where the cursor is, without pressing Enter: Claude Code shows each as `[Image #n]`, and the person adds their words and sends, as in their own terminal.

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // Subscription.
  subscriptionId: SubscriptionId;
  // Images this client sent with `media.put`.
  attachments: MediaId[];
};

// Result
type Result = {
  // Images pasted into the input box.
  pasted: number;
};
```

Rules:

- Only while the input box is shown: empty, holding text, or under a running turn. At a dialog, or on a screen the engine does not recognise, nothing is written: `capability_denied` (`cap.attach.no_prompt`).
- Only images (PNG, JPEG, WebP, GIF) a client sent with `media.put`, never a medium read from a transcript: `media_refused` otherwise. A hosted Codex takes none (`media_refused`, `cap.attach.codex_terminal`).
- The paths never reach a client: the engine writes them into the pseudo-terminal itself, as one bracketed paste. While the engine is writing a message (between its paste and its Enter) the images follow right after it, like keystrokes.

Specific errors: `bad_request`, `not_found`, `capability_denied`, `media_refused`, `too_large`.

Example:

```json
{
  "type": "request",
  "id": "c-1079",
  "method": "terminal.attach",
  "params": {"subscriptionId":"sub_01JC95TERM","attachments":["med_01JC92IMG0"]}
}
```

```json
{"type":"response","id":"c-1079","ok":true,"result":{"pasted":1}}
```

#### `terminal.resize`

Resizes the pseudo-terminal of a hosted session to the size of the view. The CLI redraws; the same size again forces a redraw (the pseudo-terminal is one row shorter for a moment, long enough for the CLI to see it).

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // Subscription.
  subscriptionId: SubscriptionId;
  // Columns.
  cols: number;
  // Rows.
  rows: number;
};

// Result
type Result = Record<string, never>;
```

Specific errors: `bad_request`, `not_found`, `capability_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1080",
  "method": "terminal.resize",
  "params": {"subscriptionId":"sub_01JC95TERM","cols":120,"rows":32}
}
```

```json
{"type":"response","id":"c-1080","ok":true,"result":{}}
```

#### `shell.open`

Starts a shell for the terminal of the tools' dock: the person's own login shell (the account's shell when `/etc/shells` lists it, otherwise `/bin/zsh`, started with `-l`), in the folder of a project, for a command that has nothing to do with an agent (a build, git, a server). Its screen is opened with `terminal.subscribe` (`shellId`) and typed into with `terminal.input`, like a hosted CLI's.

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // The project whose folder the shell starts in (never a virtual one).
  projectId: ProjectId;
};

// Result
type Result = {
  // The shell.
  shellId: ShellId;
};
```

Rules:

- Only right after an input the native host saw reach the page (`host.input`, a key or a click, within a second): a page script alone never starts a shell. Otherwise `capability_denied` (`cap.shell.unattested`).
- The shell gets what an agent's CLI gets (the engine's sanitised environment and the variables of the setup), then reads the person's own profile as a login shell: what it runs has the person's rights, like a shell in their own terminal app. Every key written to it comes within a second of an input the native host saw, whatever its screen shows (there is no prompt to read in a shell).
- Four at most at a time (`capability_denied`, `cap.shell.limit`). Refused in the demo (`cap.shell.demo`). The path of the folder never reaches the client.
- A shell belongs to the connection that opened it: only that connection subscribes to it, and it ends when that connection closes, when its tab is closed (`shell.close`), when it exits or with the engine (SIGHUP to its process group, as a terminal window that closes). It is never restored. Its end is told with `shell.closed`.

Specific errors: `not_found`, `capability_denied`.

Example:

```json
{"type":"request","id":"c-1081","method":"shell.open","params":{"projectId":"prj_7f3a91c2"}}
```

```json
{"type":"response","id":"c-1081","ok":true,"result":{"shellId":"shl_01JC96SHEL"}}
```

#### `shell.close`

Ends a shell of the tools' dock (its tab was closed): SIGHUP to its process group, as a terminal window that closes. `shell.closed` follows once it has exited.

Scope: `terminal`.

```ts
// Parameters
type Params = {
  // The shell.
  shellId: ShellId;
};

// Result
type Result = Record<string, never>;
```

Rules:

- Only the connection that opened the shell (`not_found` otherwise).

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1082","method":"shell.close","params":{"shellId":"shl_01JC96SHEL"}}
```

```json
{"type":"response","id":"c-1082","ok":true,"result":{}}
```
<!-- /gen -->

### World

<!-- gen:requests world -->
#### `project.deliverables`

The deliverables of all the sessions of a project, most recently written first. A list: no text (use `session.deliverables` for the preview).

Scope: `read`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
};

// Result
type Result = {
  // Most recently written first.
  items: ProjectDeliverable[];
  // Deliverables beyond the 200 kept.
  omitted: number;
  // Sessions read.
  sessionsRead: number;
  // Older sessions of the project that were not read (the 60 most recent are).
  sessionsOmitted: number;
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1018","method":"project.deliverables","params":{"projectId":"prj_7f3a91c2"}}
```

```json
{
  "type": "response",
  "id": "c-1018",
  "ok": true,
  "result": {
              "items": [
                         {
                           "sessionId": "ses_01JC8Z3KAT",
                           "sessionTitle": "Write the summary",
                           "deliverable": {
                                            "id": "dlv_3f9a1c0e22b7d4a8",
                                            "path": {
                                                      "display": "reports/summary.md",
                                                      "scope": "project",
                                                      "ref": null
                                                    },
                                            "kind": "document",
                                            "format": "md",
                                            "preview": "markdown",
                                            "artifact": null,
                                            "versions": [
                                                          {
                                                            "n": 1,
                                                            "messageId": "msg_01JC95C",
                                                            "at": 1794020000000,
                                                            "how": "rewrite",
                                                            "content": "full",
                                                            "text": null
                                                          }
                                                        ],
                                            "versionsOmitted": 0,
                                            "lastAt": 1794020000000,
                                            "openable": true
                                          }
                         }
                       ],
              "omitted": 0,
              "sessionsRead": 1,
              "sessionsOmitted": 0
            }
}
```

#### `room.rename`

Renames a room.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Room.
  roomId: RoomId;
  // Name, neutralised by the engine.
  name: string;
};

// Result
type Result = {
  // Updated room.
  room: Room;
};
```

Specific errors: `bad_request`, `not_found`.

Example:

```json
{"type":"request","id":"c-1029","method":"room.rename","params":{"roomId":"rom_quai","name":"Quai Nord"}}
```

```json
{
  "type": "response",
  "id": "c-1029",
  "ok": true,
  "result": {
              "room": {
                        "id": "rom_quai",
                        "projectId": "prj_b20e44d1",
                        "kind": "project",
                        "name": "Quai Nord",
                        "nameIsCustom": true,
                        "theme": "bistrot",
                        "themeIsCustom": true,
                        "row": 0,
                        "order": 2,
                        "seats": 4,
                        "activeSessions": 1,
                        "createdAt": 1794016400000
                      }
            }
}
```

#### `room.setTheme`

Changes the theme of a room.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Room.
  roomId: RoomId;
  // Theme.
  theme: ThemeId;
};

// Result
type Result = {
  // Updated room.
  room: Room;
};
```

Specific errors: `bad_request`, `not_found`, `theme_unknown`.

Example:

```json
{"type":"request","id":"c-1030","method":"room.setTheme","params":{"roomId":"rom_quai","theme":"bistrot"}}
```

```json
{
  "type": "response",
  "id": "c-1030",
  "ok": true,
  "result": {
              "room": {
                        "id": "rom_quai",
                        "projectId": "prj_b20e44d1",
                        "kind": "project",
                        "name": "Quai Nord",
                        "nameIsCustom": true,
                        "theme": "bistrot",
                        "themeIsCustom": true,
                        "row": 0,
                        "order": 2,
                        "seats": 4,
                        "activeSessions": 1,
                        "createdAt": 1794016400000
                      }
            }
}
```

#### `meeting.create`

Gathers 2 to 4 agents around a topic, Claude Code or Codex each. Shelltown creates the sessions (driven, never more permissive than asking: Claude Code in `manual`; Codex with approvals `on-request` in a `read-only` sandbox, or as a discussion without a project), gives the topic to the first agent and itself relays each final answer to the next agent. Each session keeps its own permissions.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Common topic.
  subject: string;
  // Project: `claude-spawned` sessions in its folder. Without a project: discussions, without a folder.
  projectId?: ProjectId;
  // The agents, in speaking order.
  agents: {
    // Role or name, neutralised.
    role?: string;
    // Its CLI: `claude` by default, or `codex` (`adapter_unavailable` when Codex is turned off or absent).
    agent?: Agent;
  }[];
  // Ceiling of speaking turns. 12 by default.
  maxTurns?: number;
  // Model of the Claude Code sessions (alias or full name). Codex runs its own default.
  model?: string;
  // Idempotency key. Same method and same key for 24 h: same response, no new action.
  idempotencyKey: string;
};

// Result
type Result = {
  // Meeting created.
  meeting: Meeting;
};
```

Rules:

- Only one meeting at a time: as long as a meeting is running, creation is refused (`capability_denied`).
- The ceiling costs: each turn is a full answer from a model, re-read with the whole conversation by the next one.

Specific errors: `bad_request`, `not_found`, `too_large`, `capability_denied`, `adapter_unavailable`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1031",
  "method": "meeting.create",
  "params": {
              "subject": "Faut-il découper le module de synchronisation ?",
              "projectId": "prj_a41f90c2",
              "agents": [{"role":"Architecte"},{"role":"Relecteur"}],
              "maxTurns": 12,
              "model": "haiku",
              "idempotencyKey": "mt-01JC95E2U6"
            }
}
```

<details><summary>`examples/client.res.meeting.create.json` : 47 lines</summary>

```json
{
  "type": "response",
  "id": "c-1031",
  "ok": true,
  "result": {
              "meeting": {
                           "id": "mtg_01JC95MEET",
                           "subject": "Faut-il découper le module de synchronisation ?",
                           "projectId": "prj_a41f90c2",
                           "roomId": "rom_reunion",
                           "participants": [
                                             {"sessionId":"ses_01JC8Z3KAT","name":"Architecte"},
                                             {"sessionId":"ses_01JC8Z9LOC","name":"Relecteur"}
                                           ],
                           "state": "running",
                           "reason": null,
                           "turnsUsed": 3,
                           "maxTurns": 12,
                           "speaker": "ses_01JC8Z3KAT",
                           "addressee": "ses_01JC8Z9LOC",
                           "summarizing": false,
                           "exchanges": [
                                          {
                                            "from": "ses_01JC8Z3KAT",
                                            "to": "ses_01JC8Z9LOC",
                                            "excerpt": "Je propose de séparer la file d’envoi du reste, pour la tester seule.",
                                            "at": 1794019910000
                                          },
                                          {
                                            "from": "ses_01JC8Z9LOC",
                                            "to": "ses_01JC8Z3KAT",
                                            "excerpt": "D’accord sur le principe, mais gardons une seule interface publique.",
                                            "at": 1794019955000
                                          },
                                          {
                                            "from": "ses_01JC8Z3KAT",
                                            "to": "ses_01JC8Z9LOC",
                                            "excerpt": "Une interface publique, deux modules internes : c’est noté.",
                                            "at": 1794019995000
                                          }
                                        ],
                           "summary": null,
                           "createdAt": 1794019880000,
                           "endedAt": null
                         }
            }
}
```

</details>

#### `meeting.stop`

Stops a meeting: interrupts the turns in progress and ends all its sessions. No effect if it is already over.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Meeting.
  meetingId: MeetingId;
};

// Result
type Result = {
  // Updated meeting.
  meeting: Meeting;
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1032","method":"meeting.stop","params":{"meetingId":"mtg_01JC95MEET"}}
```

<details><summary>`examples/client.res.meeting.stop.json` : 47 lines</summary>

```json
{
  "type": "response",
  "id": "c-1032",
  "ok": true,
  "result": {
              "meeting": {
                           "id": "mtg_01JC95MEET",
                           "subject": "Faut-il découper le module de synchronisation ?",
                           "projectId": "prj_a41f90c2",
                           "roomId": "rom_reunion",
                           "participants": [
                                             {"sessionId":"ses_01JC8Z3KAT","name":"Architecte"},
                                             {"sessionId":"ses_01JC8Z9LOC","name":"Relecteur"}
                                           ],
                           "state": "stopped",
                           "reason": {"code":"meeting.reason.stopped","text":"Arrêtée par une personne"},
                           "turnsUsed": 3,
                           "maxTurns": 12,
                           "speaker": null,
                           "addressee": null,
                           "summarizing": false,
                           "exchanges": [
                                          {
                                            "from": "ses_01JC8Z3KAT",
                                            "to": "ses_01JC8Z9LOC",
                                            "excerpt": "Je propose de séparer la file d’envoi du reste, pour la tester seule.",
                                            "at": 1794019910000
                                          },
                                          {
                                            "from": "ses_01JC8Z9LOC",
                                            "to": "ses_01JC8Z3KAT",
                                            "excerpt": "D’accord sur le principe, mais gardons une seule interface publique.",
                                            "at": 1794019955000
                                          },
                                          {
                                            "from": "ses_01JC8Z3KAT",
                                            "to": "ses_01JC8Z9LOC",
                                            "excerpt": "Une interface publique, deux modules internes : c’est noté.",
                                            "at": 1794019995000
                                          }
                                        ],
                           "summary": null,
                           "createdAt": 1794019880000,
                           "endedAt": 1794020000000
                         }
            }
}
```

</details>

#### `toolstat.sessions`

Sessions concerned by a toolbar entry.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Entry.
  toolId: ToolId;
};

// Result
type Result = {
  // Currently using it.
  active: SessionId[];
  // Have used it since `since`.
  recent: SessionId[];
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1033","method":"toolstat.sessions","params":{"toolId":"tol_bash"}}
```

```json
{
  "type": "response",
  "id": "c-1033",
  "ok": true,
  "result": {"active":["ses_01JC8Z3KAT"],"recent":["ses_01JC8Z3KAT","ses_01JC8Z9LOC"]}
}
```

#### `project.archive`

Archives a whole project, or brings it back: its room and sidebar section go, its conversations go to the archives (one `archivedAt` for all), and it leaves the pickers.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // True to archive, false to bring back.
  archived: boolean;
};

// Result
type Result = {
  // Updated project.
  project: Project;
  // Conversations archived, or brought back.
  moved: number;
  // Conversations left where they are because a process runs (the client stops the ones that run here first, with the person's confirmation; the others run in another application, which Shelltown never stops). Always 0 when bringing back.
  skipped: number;
};
```

Rules:

- Deletes nothing and never writes the CLIs' own files: archiving only moves Shelltown's own records.
- Bringing back restores the conversations archived with the project and launches no CLI.
- A demo project: `session_active`, like a demo conversation. A project without a folder (`virtual`): `bad_request`.

Specific errors: `not_found`, `bad_request`, `session_active`.

Example:

```json
{
  "type": "request",
  "id": "c-1034",
  "method": "project.archive",
  "params": {"projectId":"prj_b20e44d1","archived":true}
}
```

```json
{
  "type": "response",
  "id": "c-1034",
  "ok": true,
  "result": {
              "project": {
                           "id": "prj_b20e44d1",
                           "name": "quai-nord",
                           "hint": "…/clients/quai-nord",
                           "kind": "git",
                           "roomId": "rom_quai",
                           "worktrees": 1,
                           "repoConfig": {
                                           "state": "unreviewed",
                                           "hooks": 2,
                                           "mcpServers": 1,
                                           "envKeys": 1,
                                           "permissionRules": 0,
                                           "reviewedAt": null
                                         },
                           "lastActiveAt": 1794019940000,
                           "createdAt": 1794016400000,
                           "archived": true,
                           "archivedAt": 1767225600000
                         },
              "moved": 3,
              "skipped": 0
            }
}
```

#### `project.add`

Adds a project through a native folder picker. The client never sees the path.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Idempotency key. Same method and same key for 24 h: same response, no new action.
  idempotencyKey: string;
};

// Result
type Result = NeedsGesture;
```

Specific errors: `not_available`, `rate_limited`.

Example:

```json
{"type":"request","id":"c-1035","method":"project.add","params":{"idempotencyKey":"pa-01JC94D1T5"}}
```

```json
{
  "type": "response",
  "id": "c-1035",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "folder_pick",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `memory.summary`

Memory counters for all the projects with a folder, for the furniture of each room. Light: no title or text. Changes arrive through `memory.updated`.

Scope: `read`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // One element per project that has memories.
  projects: MemorySummary[];
};
```

Example:

```json
{"type":"request","id":"c-1036","method":"memory.summary","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1036",
  "ok": true,
  "result": {"projects":[{"projectId":"prj_7f3a91c2","count":2,"latestAt":1794016400000}]}
}
```

#### `memory.list`

Reads the memories of a project, Claude then Codex. Read-only: the engine never writes into the Claude folders or the Codex databases. The global Codex memories (consolidation) belong to no project and are not shown.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
};

// Result
type Result = {
  // Project.
  projectId: ProjectId;
  // Always Claude then Codex.
  providers: MemoryProvider[];
};
```

Rules:

- A project gathers the memory folders of all its known worktrees and working subfolders; `origin.label` says which one.
- A project without a folder (`virtual`) answers `not_found`.

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1037","method":"memory.list","params":{"projectId":"prj_7f3a91c2"}}
```

<details><summary>`examples/client.res.memory.list.json` : 71 lines</summary>

```json
{
  "type": "response",
  "id": "c-1037",
  "ok": true,
  "result": {
              "projectId": "prj_7f3a91c2",
              "providers": [
                             {
                               "provider": "claude",
                               "status": "ok",
                               "indexes": [
                                            {
                                              "label": ".",
                                              "text": "- [tests-avant-poussee](tests-avant-poussee.md) : lancer la suite avant chaque push",
                                              "truncated": false,
                                              "modifiedAt": 1794016400000
                                            }
                                          ],
                               "entries": [
                                            {
                                              "id": "mem_01CL0001",
                                              "provider": "claude",
                                              "title": "tests-avant-poussee",
                                              "summary": "Lancer la suite complète avant chaque push.",
                                              "type": "feedback",
                                              "text": "Lancer la suite complète avant chaque push.\n\nPourquoi : une régression est passée en relecture.",
                                              "truncated": false,
                                              "modifiedAt": 1794016400000,
                                              "origin": {
                                                          "kind": "claude_file",
                                                          "label": ".",
                                                          "path": {
                                                                    "display": "memory/tests-avant-poussee.md",
                                                                    "scope": "external",
                                                                    "ref": null
                                                                  },
                                                          "threadId": null
                                                        }
                                            }
                                          ],
                               "truncated": false,
                               "skipped": 0
                             },
                             {
                               "provider": "codex",
                               "status": "ok",
                               "indexes": [],
                               "entries": [
                                            {
                                              "id": "mem_01CX0001",
                                              "provider": "codex",
                                              "title": "cache-invalidation",
                                              "summary": "Le cache se vide à chaque changement de schéma.",
                                              "type": null,
                                              "text": "Le cache se vide à chaque changement de schéma.\nAjouter la version au nom de clé.",
                                              "truncated": false,
                                              "modifiedAt": 1793933600000,
                                              "origin": {
                                                          "kind": "codex_thread",
                                                          "label": "Corriger le cache",
                                                          "path": null,
                                                          "threadId": "0198a7c0-3d11-7a5e-9c10-1f2e3d4c5b6a"
                                                        }
                                            }
                                          ],
                               "truncated": false,
                               "skipped": 0
                             }
                           ]
            }
}
```

</details>

#### `capabilities.get`

Lists what an agent can use: skills, commands, MCP servers and plugins of Claude Code and Codex, where each comes from, and whether the session really loaded it. Read-only: nothing is written, started or connected. Without `projectId` and `sessionId`, only the person's own configuration. With a project, the files of its repository too (as `needs_approval` while it is not approved). With a session driven by Shelltown, what the session reported when it started.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Project. Absent: only the person's own configuration.
  projectId?: ProjectId;
  // Session. Absent: nothing is known about a live session. Its project is used when `projectId` is not given.
  sessionId?: SessionId;
};

// Result
type Result = {
  // Project actually used.
  projectId: ProjectId | null;
  // Session actually used.
  sessionId: SessionId | null;
  // Review state of the project's repository, null without project.
  repoState: RepoConfig | null;
  // What is known about the session itself.
  live: {
    // True when the session reported what it loaded: items are then `loaded` or `not_loaded`.
    known: boolean;
    // Why it is not known. `no_session`: no session was asked about. `not_driven`: Shelltown does not drive this session, so it cannot see what it loaded. `not_reported`: the session has not reported yet. `unsupported`: Codex does not report it. Null when known.
    reason: "no_session" | "not_driven" | "not_reported" | "unsupported" | null;
  };
  // Always Claude then Codex.
  providers: CapabilityProvider[];
  // At most 600, grouped by provider and kind, alphabetical inside.
  items: CapabilityItem[];
  // There are more than `items`.
  truncated: boolean;
  // Commands the live session reported that are in no file read (built into Claude Code). Counted, not listed.
  otherCommands: number;
};
```

Rules:

- Files are read with bounded, link-refusing reads; `git` is never run and nothing is executed.
- The files of a repository are read as text only. While the repository is not approved they are listed as `needs_approval` and nothing in them is run.
- A project without a folder (`virtual`) answers `not_found`.

Specific errors: `not_found`, `not_available`.

Example:

```json
{
  "type": "request",
  "id": "c-1038",
  "method": "capabilities.get",
  "params": {"projectId":"prj_7f3a91c2","sessionId":"ses_01JC8Z3KAT"}
}
```

<details><summary>`examples/client.res.capabilities.get.json` : 71 lines</summary>

```json
{
  "type": "response",
  "id": "c-1038",
  "ok": true,
  "result": {
              "projectId": "prj_7f3a91c2",
              "sessionId": "ses_01JC8Z3KAT",
              "repoState": {
                             "state": "unreviewed",
                             "hooks": 0,
                             "mcpServers": 1,
                             "envKeys": 0,
                             "permissionRules": 0,
                             "reviewedAt": null
                           },
              "live": {"known":true,"reason":null},
              "providers": [
                             {"provider":"claude","status":"ok","skipped":0},
                             {"provider":"codex","status":"ok","skipped":0}
                           ],
              "items": [
                         {
                           "id": "cap_01SKILLADS0",
                           "provider": "claude",
                           "kind": "skill",
                           "name": "review-checklist",
                           "description": "Walk through the review checklist before a pull request.",
                           "scope": "user",
                           "from": ".claude/skills/review-checklist",
                           "state": "loaded",
                           "status": null,
                           "transport": null,
                           "target": null,
                           "envNames": [],
                           "headerNames": []
                         },
                         {
                           "id": "cap_01MCPTRACKR0",
                           "provider": "claude",
                           "kind": "mcp_server",
                           "name": "tracker",
                           "description": null,
                           "scope": "project",
                           "from": ".mcp.json",
                           "state": "needs_approval",
                           "status": null,
                           "transport": "http",
                           "target": "https://tracker.example.com",
                           "envNames": [],
                           "headerNames": ["Authorization"]
                         },
                         {
                           "id": "cap_01CODEXMCP00",
                           "provider": "codex",
                           "kind": "mcp_server",
                           "name": "docs",
                           "description": null,
                           "scope": "user",
                           "from": ".codex/config.toml",
                           "state": "available",
                           "status": null,
                           "transport": "stdio",
                           "target": "docs-server",
                           "envNames": ["DOCS_TOKEN"],
                           "headerNames": []
                         }
                       ],
              "truncated": false,
              "otherCommands": 42
            }
}
```

</details>

#### `managed.read`

Read an editable instruction file only. Refuses text requiring redaction or neutralization; configuration values never reach clients.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Instruction target.
  target: ManagedTarget;
  // Required for repository files.
  projectId?: ProjectId;
};

// Result
type Result = {
  // Exact editable text.
  text: string;
  // Snapshot to send with the edit; prevents overwriting a concurrent editor.
  digest: Hex64;
};
```

Specific errors: `not_found`, `not_available`, `bad_request`.

Example:

```json
{"type":"request","id":"c-1039","method":"managed.read","params":{"target":"claude_user_instructions"}}
```

```json
{
  "type": "response",
  "id": "c-1039",
  "ok": true,
  "result": {
              "text": "Run checks.\n",
              "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }
}
```

#### `managed.propose`

Prepare an instruction edit. Engine shows the exact unified diff on the native channel. No write until its single-use confirmation.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Instruction target only.
  target: ManagedTarget;
  // Repository project.
  projectId?: ProjectId;
  // New UTF-8 content.
  text: string;
  // Digest returned by managed.read.
  digest: Hex64;
};

// Result
type Result = NeedsGesture;
```

Specific errors: `bad_request`, `not_available`, `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1040",
  "method": "managed.propose",
  "params": {
              "target": "claude_user_instructions",
              "text": "Run all checks.\n",
              "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }
}
```

```json
{
  "type": "response",
  "id": "c-1040",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "managed_write",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `managed.history`

At most eight previous versions of this managed file; no file content.

Scope: `read`.

```ts
// Parameters
type Params = {
  // File.
  target: ManagedTarget;
  // Repository project.
  projectId?: ProjectId;
};

// Result
type Result = {
  // Newest first.
  versions: ManagedBackup[];
};
```

Specific errors: `bad_request`, `not_found`, `not_available`.

Example:

```json
{"type":"request","id":"c-1041","method":"managed.history","params":{"target":"claude_user_instructions"}}
```

```json
{
  "type": "response",
  "id": "c-1041",
  "ok": true,
  "result": {"versions":[{"id":"aaaaaaaaaaaaaaaaaaaaaaaa","at":1794020000000}]}
}
```

#### `managed.restore`

Prepare restoring a previous version, with the same diff, backup, conflict and native confirmation rules as an edit.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // File.
  target: ManagedTarget;
  // Repository project.
  projectId?: ProjectId;
  // Version from managed.history.
  backupId: string;
};

// Result
type Result = NeedsGesture;
```

Specific errors: `bad_request`, `not_found`, `not_available`.

Example:

```json
{
  "type": "request",
  "id": "c-1042",
  "method": "managed.restore",
  "params": {"target":"claude_user_instructions","backupId":"aaaaaaaaaaaaaaaaaaaaaaaa"}
}
```

```json
{
  "type": "response",
  "id": "c-1042",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "managed_write",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `capabilities.set`

Prepare enabling or disabling a listed capability for new sessions in a chosen scope, through managed writes. Unsupported provider shapes are refused.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project for project/local scope.
  projectId?: ProjectId;
  // Identifier from capabilities.get, re-resolved by the engine.
  capabilityId: string;
  // All sessions, shared project settings, or local project settings.
  scope: "user" | "project" | "local";
  // Desired state.
  enabled: boolean;
};

// Result
type Result = NeedsGesture;
```

Specific errors: `bad_request`, `not_found`, `not_available`.

Example:

```json
{
  "type": "request",
  "id": "c-1043",
  "method": "capabilities.set",
  "params": {"projectId":"prj_7f3a91c2","capabilityId":"cap_01SKILLADS0","scope":"user","enabled":false}
}
```

```json
{
  "type": "response",
  "id": "c-1043",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "managed_write",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `knowledge.import`

Ask the native surface to choose a bounded UTF-8 text document. Its private path never comes from or returns to the page. Copy into the notes store; never follow the source.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
};

// Result
type Result = NeedsGesture;
```

Specific errors: `not_found`, `not_available`.

Example:

```json
{"type":"request","id":"c-1044","method":"knowledge.import","params":{"projectId":"prj_7f3a91c2"}}
```

```json
{
  "type": "response",
  "id": "c-1044",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "file_pick",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `knowledge.get`

What every session of a project shares. First, the instruction files the agents read on their own (CLAUDE.md, AGENTS.md, rules, imports), with where they come from and who reads them. Then the instructions and reference documents the person added in Shelltown, and what a new Claude Code or Codex session receives of them. Last, which sessions of the project got which version. Read-only.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
};

// Result
type Result = {
  // Project.
  projectId: ProjectId;
  // Version of the items: it grows with every change (`knowledge.put`, `knowledge.delete`). A session that received an earlier one is `older`.
  rev: number;
  // Review state of the project's repository.
  repoState: RepoConfig | null;
  // Instruction files: the person's own, then the project's, then imports.
  files: KnowledgeFile[];
  // More files exist than `files` lists.
  filesTruncated: boolean;
  // Items of the person, instructions first, then in the order added.
  items: KnowledgeItem[];
  // The limits.
  limits: {
    // Items per project.
    maxItems: number;
    // Bytes per item.
    maxItemBytes: number;
    // Bytes a new session receives, per agent.
    maxTotalBytes: number;
  };
  // What a new session receives.
  sent: {
    // A new Claude Code session.
    claude: {
      // Items sent.
      items: number;
      // Bytes sent.
      bytes: number;
    };
    // A new Codex session, through the profile: nothing while it is `off` or `changed`, the earlier copy while it is `older`.
    codex: {
      // Items sent.
      items: number;
      // Bytes sent.
      bytes: number;
    };
  };
  // Whether Codex sessions receive the notes. An item's `delivery.codex` says what it adds to the profile.
  codexProfile: KnowledgeCodexProfile;
  // Sessions of the project that are not archived, most recent first.
  sessions: KnowledgeSession[];
};
```

Rules:

- Files are read with bounded reads that refuse links; `git` is never run and nothing is executed. In a repository no link is followed at any level. The home folder's own files may be links that stay in the home folder.
- No absolute path in the answer. Imports that leave the project are listed as `outside` and not read.
- A project without a folder (`virtual`) answers `not_found`.

Specific errors: `not_found`, `not_available`.

Example:

```json
{"type":"request","id":"c-1045","method":"knowledge.get","params":{"projectId":"prj_7f3a91c2"}}
```

<details><summary>`examples/client.res.knowledge.get.json` : 65 lines</summary>

```json
{
  "type": "response",
  "id": "c-1045",
  "ok": true,
  "result": {
              "projectId": "prj_7f3a91c2",
              "rev": 3,
              "repoState": {
                             "state": "unreviewed",
                             "hooks": 0,
                             "mcpServers": 1,
                             "envKeys": 0,
                             "permissionRules": 0,
                             "reviewedAt": null
                           },
              "files": [
                         {
                           "id": "kfl_5b1c9d0e7a3f4c21",
                           "name": "CLAUDE.md",
                           "kind": "instructions",
                           "agents": ["claude"],
                           "scope": "project",
                           "from": "CLAUDE.md",
                           "importedBy": null,
                           "state": "needs_approval",
                           "bytes": 1840,
                           "modifiedAt": 1793933600000,
                           "previewable": true
                         },
                         {
                           "id": "kfl_8e2a6f4b19c07d35",
                           "name": "AGENTS.md",
                           "kind": "instructions",
                           "agents": ["codex"],
                           "scope": "project",
                           "from": "AGENTS.md",
                           "importedBy": null,
                           "state": "read",
                           "bytes": 920,
                           "modifiedAt": 1793847200000,
                           "previewable": true
                         }
                       ],
              "filesTruncated": false,
              "items": [
                         {
                           "id": "knw_01JC9KNOW0",
                           "kind": "instructions",
                           "title": "House style",
                           "text": "Answer in French. Keep commit messages in English.",
                           "bytes": 51,
                           "enabled": true,
                           "agents": "both",
                           "redactions": 0,
                           "createdAt": 1794016400000,
                           "updatedAt": 1794016400000,
                           "delivery": {"claude":"sent","codex":"sent"}
                         }
                       ],
              "limits": {"maxItems":16,"maxItemBytes":32768,"maxTotalBytes":98304},
              "sent": {"claude":{"items":1,"bytes":51},"codex":{"items":1,"bytes":51}},
              "codexProfile": {"state":"current","name":"shelltown-7f3a91c2"},
              "sessions": [{"sessionId":"ses_01JC8Z3KAT","provider":"claude","status":"current","rev":3}]
            }
}
```

</details>

#### `knowledge.file`

Shows an instruction file for reading. The client gives the id it got from `knowledge.get`, never a path. The text is neutralised and secrets are masked; it is shown as text or inert Markdown, never run.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // File, as `knowledge.get` listed it.
  fileId: KnowledgeFileId;
};

// Result
type Result = {
  // The file, as it is now.
  file: KnowledgeFile;
  // Its content, neutralised and masked, cut at 32 KiB.
  text: string;
  // The file is longer than `text`.
  truncated: boolean;
  // Secrets masked.
  redactions: number;
};
```

Rules:

- The file is found again by the engine from its id; a file that changed, disappeared or turned into a link is `not_found`.

Specific errors: `not_found`, `not_available`.

Example:

```json
{
  "type": "request",
  "id": "c-1046",
  "method": "knowledge.file",
  "params": {"projectId":"prj_7f3a91c2","fileId":"kfl_5b1c9d0e7a3f4c21"}
}
```

```json
{
  "type": "response",
  "id": "c-1046",
  "ok": true,
  "result": {
              "file": {
                        "id": "kfl_5b1c9d0e7a3f4c21",
                        "name": "CLAUDE.md",
                        "kind": "instructions",
                        "agents": ["claude"],
                        "scope": "project",
                        "from": "CLAUDE.md",
                        "importedBy": null,
                        "state": "needs_approval",
                        "bytes": 1840,
                        "modifiedAt": 1793933600000,
                        "previewable": true
                      },
              "text": "# Project notes\n\nRun `npm test` before every push.",
              "truncated": false,
              "redactions": 0
            }
}
```

#### `knowledge.put`

Adds an instruction or a reference document to a project, or changes one. Without `itemId` it creates (`kind`, `title` and `text` are then required). Each absent field of a change stays as it is. The text is neutralised and secrets in it are masked. It is kept in Shelltown's data folder, never written into the repository or into a Claude or Codex folder.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // Absent: creation.
  itemId?: KnowledgeItemId;
  // Nature.
  kind?: "instructions" | "reference";
  // Title.
  title?: string;
  // Text. 32 KiB at most once saved.
  text?: string;
  // Send it or not.
  enabled?: boolean;
  // Who receives it. `both` by default.
  agents?: "both" | "claude" | "codex";
};

// Result
type Result = {
  // The item as saved.
  item: KnowledgeItem;
  // New version.
  rev: number;
};
```

Rules:

- Only on a direct action of the person in the main frame, never from a conversation: what is saved is given to the agents of this project.
- It applies to the sessions started or resumed by Shelltown afterwards. A session that is running keeps what it received when it started (`knowledge.get` says which).
- 16 items per project, 32 KiB per item (`too_large`). An empty title or text is `bad_request`. A project without a folder answers `not_found`.

Specific errors: `bad_request`, `not_found`, `too_large`.

Example:

```json
{
  "type": "request",
  "id": "c-1047",
  "method": "knowledge.put",
  "params": {
              "projectId": "prj_7f3a91c2",
              "kind": "instructions",
              "title": "House style",
              "text": "Answer in French. Keep commit messages in English.",
              "agents": "both"
            }
}
```

```json
{
  "type": "response",
  "id": "c-1047",
  "ok": true,
  "result": {
              "item": {
                        "id": "knw_01JC9KNOW0",
                        "kind": "instructions",
                        "title": "House style",
                        "text": "Answer in French. Keep commit messages in English.",
                        "bytes": 51,
                        "enabled": true,
                        "agents": "both",
                        "redactions": 0,
                        "createdAt": 1794016400000,
                        "updatedAt": 1794016400000,
                        "delivery": {"claude":"sent","codex":"sent"}
                      },
              "rev": 3
            }
}
```

#### `knowledge.delete`

Removes an item of a project from Shelltown's data folder. Sessions that already received it keep it until they are resumed.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // Item.
  itemId: KnowledgeItemId;
};

// Result
type Result = {
  // New version.
  rev: number;
};
```

Specific errors: `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1048",
  "method": "knowledge.delete",
  "params": {"projectId":"prj_7f3a91c2","itemId":"knw_01JC9KNOW0"}
}
```

```json
{"type":"response","id":"c-1048","ok":true,"result":{"rev":4}}
```

#### `knowledge.context`

The exact text a new session of an agent receives from the project's items, so the person can check it before starting one. Empty when nothing is sent. For Codex it is what the profile gives: the earlier copy while it is `older`, nothing while it is `off` or `changed`.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // Agent.
  agent: "claude" | "codex";
};

// Result
type Result = {
  // Agent.
  agent: "claude" | "codex";
  // Version it comes from.
  rev: number;
  // What is sent: framing sentence, then each item. Neutralised.
  text: string;
  // Size of `text`.
  bytes: number;
  // Items in it.
  items: number;
  // Enabled items for this agent that did not fit in the budget.
  leftOut: number;
  // How it reaches the session. `launch`: Claude Code reads it from a file of Shelltown's own data folder given at launch. `profile`: Codex reads it from the profile Shelltown names at launch. `none`: nothing is sent.
  delivery: "launch" | "profile" | "none";
};
```

Specific errors: `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1049",
  "method": "knowledge.context",
  "params": {"projectId":"prj_7f3a91c2","agent":"claude"}
}
```

```json
{
  "type": "response",
  "id": "c-1049",
  "ok": true,
  "result": {
              "agent": "claude",
              "rev": 3,
              "text": "# Project notes chosen in Shelltown\n\n## Instructions: House style\n\nAnswer in French. Keep commit messages in English.\n",
              "bytes": 113,
              "items": 1,
              "leftOut": 0,
              "delivery": "launch"
            }
}
```

#### `knowledge.codexProfile`

Gives the project's notes to Codex sessions, or stops: prepares writing, updating or removing the Codex profile file of the project in the person's Codex folder. The native surface shows the exact file and change; nothing is written before its single-use confirmation.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // `true`: write the notes as they are now (this also updates an `older` or `changed` file). `false`: remove the file.
  enabled: boolean;
};

// Result
type Result = NeedsGesture | {
  // `unchanged`: the file is already as asked; nothing to confirm. `applied`: the demo's invented project, whose state changes in memory; no file is ever written for it.
  status: "unchanged" | "applied";
  // The state now.
  codexProfile: KnowledgeCodexProfile;
};
```

Rules:

- Only on a direct action of the person in the main frame. The content comes from the notes only (`knowledge.context` for Codex shows it), never from the request.
- Codex sessions Shelltown starts or resumes afterwards are launched with `-p <name>` while the state is `current` or `older`, never while it is `off` or `changed`, and never for a conversation started without project notes. The notes never go on a command line.
- A project without a folder (`virtual`) answers `not_found`. Notes too large for the file answer `too_large`.

Specific errors: `not_found`, `not_available`, `too_large`.

Example:

```json
{
  "type": "request",
  "id": "c-1089",
  "method": "knowledge.codexProfile",
  "params": {"projectId":"prj_7f3a91c2","enabled":true}
}
```

```json
{
  "type": "response",
  "id": "c-1089",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "managed_write",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `project.requestTrust`

Requests the review of the configuration of a repository: hooks, `env`, MCP servers, rules. Everything is shown on the native surface.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // Show root approval even when there are no repository settings, to allow managed instruction/configuration writes.
  forFileWrites?: boolean;
};

// Result
type Result = NeedsGesture | {
  // Nothing to approve.
  status: "not_needed";
};
```

Rules:

- Accepting means moving this repository to `--setting-sources user,project,local`. Each change to these files puts the state back to `changed`.

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1058","method":"project.requestTrust","params":{"projectId":"prj_b20e44d1"}}
```

```json
{
  "type": "response",
  "id": "c-1058",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91REPO",
                           "kind": "repo_trust",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.repo_trust",
                                      "text": "Revoir la configuration du dépôt sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": "prj_b20e44d1",
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `protection.request`

Requests the installation or removal of the permissions hook. The exact change, the backup and the merge are shown on the native surface.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Action.
  action: "install" | "uninstall";
};

// Result
type Result = NeedsGesture;
```

Specific errors: `not_available`.

Example:

```json
{"type":"request","id":"c-1059","method":"protection.request","params":{"action":"install"}}
```

```json
{
  "type": "response",
  "id": "c-1059",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91HOOK",
                           "kind": "hook_install",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.hook_install",
                                      "text": "Confirmer l'installation du hook sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `quota.get`

Reads where the quotas of Claude then Codex stand: the last known state of each provider, with its time. Changes arrive through `quota.updated`.

Scope: `read`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // Always Claude then Codex.
  providers: QuotaProvider[];
};
```

Example:

```json
{"type":"request","id":"c-1060","method":"quota.get","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1060",
  "ok": true,
  "result": {
              "providers": [
                             {
                               "provider": "claude",
                               "availability": "known",
                               "state": "near_limit",
                               "source": "statusline",
                               "updatedAt": 1794020000000,
                               "windows": [
                                            {
                                              "id": "five_hour",
                                              "durationMinutes": 300,
                                              "percentUsed": 35,
                                              "resetsAt": 1794028040000,
                                              "status": "ok"
                                            },
                                            {
                                              "id": "seven_day",
                                              "durationMinutes": 10080,
                                              "percentUsed": null,
                                              "resetsAt": 1794320000000,
                                              "status": "warning"
                                            }
                                          ]
                             },
                             {
                               "provider": "codex",
                               "availability": "not_installed",
                               "state": "unknown",
                               "source": "none",
                               "updatedAt": null,
                               "windows": []
                             }
                           ]
            }
}
```

#### `project.requestGhAccess`

Allows or forbids Shelltown to read the pull requests of a project with the person's `gh` account (issue #38). Allowing is shown on the native surface and needs the person's confirmation; forbidding is immediate.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Project.
  projectId: ProjectId;
  // `true`: ask for the permission. `false`: withdraw it.
  enabled: boolean;
};

// Result
type Result = NeedsGesture | {
  // Done.
  status: "applied";
  // The state now.
  enabled: boolean;
};
```

Rules:

- The permission is a record bound to the project and sealed with the engine's signing key, like the approval of a repository configuration; a line written to the database by another process is not a permission. `Project.ghRead` reflects it.
- It only allows `gh pr view` with the fixed arguments of `pullRequest.status`: no merge, comment, approval or other call.

Specific errors: `not_found`, `not_available`.

Example:

```json
{
  "type": "request",
  "id": "c-1021",
  "method": "project.requestGhAccess",
  "params": {"projectId":"prj_7f3a91c2","enabled":true}
}
```

```json
{
  "type": "response",
  "id": "c-1021",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "pr_read",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.pr_read",
                                      "text": "Confirmer la lecture des pull requests sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```
<!-- /gen -->

### Settings

<!-- gen:requests settings -->
#### `claude.desktopListing`

Lists Shelltown's Claude Code sessions in the Claude app, or stops (issue #103). The app lists only the sessions of its own index (`~/Library/Application Support/Claude/claude-code-sessions/<account>/<org>/local_*.json`). `on: true` asks for the person's consent with a native gesture that names that folder; confirmed, `claude.listInDesktop` turns on, the Claude Code sessions Shelltown runs at that moment are listed at once, and from then on each one it starts, and each one it resumes that is not listed yet, gets one new file there (created exclusively, no link followed): its CLI session, folder, title, model and mode. A CLI session already in that folder (any `local_*.json` naming its `cliSessionId`, read without following a link and within bounds) or written during this run is never listed twice. A file of the app's own is never changed or removed. `on: false` turns it off at once, without a gesture; the entries already written stay the app's.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // True to list, false to stop.
  on: boolean;
};

// Result
type Result = NeedsGesture | {
  // Nothing to approve: already on, or turned off.
  status: "done";
};
```

Example:

```json
{"type":"request","id":"c-1056","method":"claude.desktopListing","params":{"on":false}}
```

```json
{"type":"response","id":"c-1056","ok":true,"result":{"status":"done"}}
```

#### `settings.get`

Reads the settings.

Scope: `read`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // Common to the engine.
  engine: Settings;
  // Specific to the principal.
  principal: Settings;
  // Keys that are read-only here.
  readOnly: string[];
};
```

Example:

```json
{"type":"request","id":"c-1061","method":"settings.get","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1061",
  "ok": true,
  "result": {
              "engine": {
                          "breakAfterMs": 90000,
                          "doneHoldMs": 8000,
                          "adapters.codex.enabled": true,
                          "adapters.codex.approval": "on-request",
                          "adapters.codex.sandbox": "workspace-write",
                          "launchAtLogin": false
                        },
              "principal": {
                             "locale": "fr",
                             "sound.enabled": false,
                             "sound.volume": 0.4,
                             "motion.mode": "system",
                             "render.maxFps": 60,
                             "notify.notch": true,
                             "notify.system": true
                           },
              "readOnly": ["launchAtLogin"]
            }
}
```

#### `settings.set`

Writes settings. Only known keys go through. Each value is validated.

Scope: `settings`.

```ts
// Parameters
type Params = {
  // Scope.
  scope: "engine" | "principal";
  // Keys to change.
  values: Settings;
};

// Result
type Result = {
  // Values retained.
  applied: Settings;
  // Keys refused.
  rejected: {
    // Key.
    key: string;
    // Reason.
    reason: Label;
  }[];
  // Keys waiting for a native gesture: a permissive default for new conversations (`default_mode`).
  gestures: GestureStatus[];
};
```

Rules:

- A permissive default for new conversations is never applied by this request (issue #73): `defaults.permissionMode` wider than `manual` or `plan` (`acceptEdits`, `auto`, `bypassPermissions`), or a Codex pair with `adapters.codex.approval` `never` or `adapters.codex.sandbox` `danger-full-access` (the two keys are read together, the one left out keeping its value). The engine opens a native gesture instead (`default_mode`, in `gestures`) that says in one sentence what it lets the agent do; confirmed on the notch, the value is written with a seal of the engine's signing key and `settings.updated` follows. Without the native surface or the key, nothing is written (`rejected`, `surface.absent`). The value already in place is applied as is, without a gesture. `defaults.allowBypass` `true` ("Allow skipping permissions", issue #143) follows the same rule; `false` is applied at once and applies to the next launches only.
- A cautious value is applied at once and drops the seal: going back asks nothing. A permissive value read back without a valid seal (a row another process wrote in the database) counts as the cautious one: `manual`, or `on-request` and `workspace-write` (`read-only` stays), or `defaults.allowBypass` `false`. `auto` is the exception: it is the factory default of `defaults.permissionMode` (Claude Code's classifier lets through what it judges safe and asks for the rest, on the notch), read without a seal; a person who narrowed it widens it again with the gesture.

Specific errors: `bad_request`, `scope_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1062",
  "method": "settings.set",
  "params": {
              "scope": "principal",
              "values": {"sound.enabled":true,"motion.mode":"reduced","launchAtLogin":true}
            }
}
```

```json
{
  "type": "response",
  "id": "c-1062",
  "ok": true,
  "result": {
              "applied": {"sound.enabled":true,"motion.mode":"reduced"},
              "rejected": [
                            {
                              "key": "launchAtLogin",
                              "reason": {
                                          "code": "settings.wrong_scope",
                                          "text": "Réglage du moteur : passer par `scope: engine`"
                                        }
                            }
                          ],
              "gestures": []
            }
}
```

#### `mcp.status`

Where Shelltown's MCP server stands with Claude Code and Codex. With `read`, the engine reads the CLIs' configuration files (`.claude.json`, `.codex/config.toml`) off its thread and answers at once with what it knows and `reading`; `mcp.updated` brings what the files say. A read that ended less than two seconds ago is not made again (a pane that redraws on `mcp.updated` does not read in a loop). It never runs a CLI to know it: `claude mcp get` starts the command the entry names. Without `read` (the first-launch card), nothing is read.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Read the configuration files now (Settings' Claude Code or Codex pane).
  read?: boolean;
};

// Result
type Result = {
  // State.
  status: McpStatus;
};
```

Example:

```json
{"type":"request","id":"c-1090","method":"mcp.status","params":{"read":true}}
```

```json
{
  "type": "response",
  "id": "c-1090",
  "ok": true,
  "result": {
              "status": {
                          "claude": {
                                      "enabled": true,
                                      "found": true,
                                      "connected": "yes",
                                      "reading": false,
                                      "allowed": true,
                                      "running": false,
                                      "last": {
                                                "action": "connect",
                                                "ok": true,
                                                "reason": null,
                                                "at": 1794020000000
                                              },
                                      "setup": true
                                    },
                          "codex": {
                                     "enabled": true,
                                     "found": true,
                                     "connected": "no",
                                     "reading": false,
                                     "allowed": false,
                                     "running": false,
                                     "last": null,
                                     "setup": true
                                   }
                        }
            }
}
```

#### `mcp.connect`

Connects Shelltown's MCP server to a CLI, reconnects it (an entry of that name that runs something else), or disconnects it. A native gesture shows the exact command lines and the entry they add to or remove from the CLI's user configuration; confirmed with a hardware input, the engine runs the verified CLI off its thread (`claude mcp add --scope user shelltown -- <helper>`, `codex mcp add shelltown -- <helper>`, their `mcp remove`, or `remove` then `add` to reconnect), with the closed environment, a time limit and a bounded output, and `mcp.updated` tells the result. Nothing is registered without the gesture. The confirmed gesture is also the person's consent (`McpCli.allowed`): a connection sets it once the CLI succeeds (an entry already in place needs no command), a disconnection clears it at once.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // CLI.
  agent: "claude" | "codex";
  // Action.
  action: "connect" | "disconnect" | "reconnect";
};

// Result
type Result = NeedsGesture;
```

Rules:

- Disconnecting removes only the entry named `shelltown` from the CLI's user configuration.
- Refused (`not_available`, `mcp.move_app`) while the app runs from a disk image or from a place macOS moved it to (App Translocation): the path registered would vanish.
- A connection or reconnection is refused while a command of this CLI runs (`mcp.busy`). A disconnection never is: it withdraws the consent at once, no command still running gives it back, and its removal runs after that command.
- A disconnection needs no usable CLI: with none (not found, not verified, Codex turned off) and the consent on, its gesture runs nothing and withdraws the consent alone; the entry stays. With neither, it is refused.

Specific errors: `adapter_unavailable`, `not_available`.

Example:

```json
{"type":"request","id":"c-1091","method":"mcp.connect","params":{"agent":"claude","action":"connect"}}
```

```json
{
  "type": "response",
  "id": "c-1091",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91MCPC",
                           "kind": "mcp_connect",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.mcp_connect",
                                      "text": "Confirm the connection on the native window"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `mcp.setup`

Starts a discussion (Shelltown's own folder, no project) where the CLI walks the person through the comfort settings with Shelltown's MCP server, given for this session only: `--strict-mcp-config --mcp-config` for Claude Code, `-c mcp_servers.shelltown=…` for Codex. Nothing is registered. Its first message is composed by the engine in the person's language and pasted at the idle prompt, as for any discussion. Shelltown's four tools are allowed in advance for this session only (`--allowedTools` for Claude Code; `enabled_tools` and `approval_mode = "approve"` on each of them for Codex): a change applies without a question, with its notice and Undo (seen with Claude Code 2.1.292 and Codex 0.167.1). Codex has no strict flag: the person's own MCP servers stay loaded in that session, and their tools ask as Codex's own settings say. While the session is alive, the engine serves the helper's calls even if the person never connected it.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // CLI.
  agent: "claude" | "codex";
  // Same key: same session, no new launch.
  idempotencyKey: string;
};

// Result
type Result = {
  // The discussion.
  session: Session;
};
```

Rules:

- Refused while the demo runs (a real session would start), unless the test build's CLI is the bench of `tools/cc-probe`.

Specific errors: `adapter_unavailable`, `not_available`, `bad_request`.

Example:

```json
{
  "type": "request",
  "id": "c-1092",
  "method": "mcp.setup",
  "params": {"agent":"claude","idempotencyKey":"mcp-setup-01JC94"}
}
```

<details><summary>`examples/client.res.mcp.setup.json` : 97 lines</summary>

```json
{
  "type": "response",
  "id": "c-1092",
  "ok": true,
  "result": {
              "session": {
                           "id": "ses_01JC8ZCHAT",
                           "source": "discussion",
                           "provider": {
                                         "kind": "claude",
                                         "sessionId": "e88afb77-e6a7-4add-8ed0-dc38208d04f7",
                                         "version": "2.1.292",
                                         "entry": "sdk",
                                         "app": null
                                       },
                           "projectId": null,
                           "roomId": "rom_hotdesks",
                           "seat": 1,
                           "title": "Set up Shelltown",
                           "appearanceSeed": 44119023,
                           "persona": null,
                           "state": "break",
                           "stateSince": 1794019700000,
                           "stateSource": "hook",
                           "stateReason": null,
                           "processAlive": true,
                           "lastSignalAt": 1794019610000,
                           "currentTool": null,
                           "activity": null,
                           "waiting": null,
                           "capabilities": {
                                             "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                             "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                             "canApprove": {
                                                             "allowed": true,
                                                             "modes": ["native_surface"],
                                                             "reason": null
                                                           },
                                             "canStop": {
                                                          "allowed": true,
                                                          "modes": ["interrupt","terminate"],
                                                          "reason": null
                                                        },
                                             "canResume": {
                                                            "allowed": false,
                                                            "modes": [],
                                                            "reason": {
                                                                        "code": "cap.resume.alive",
                                                                        "text": "Déjà en cours"
                                                                      }
                                                          }
                                           },
                           "branch": null,
                           "worktree": null,
                           "workdir": null,
                           "startedAt": 1794019100000,
                           "endedAt": null,
                           "durationMs": 34000,
                           "context": {
                                        "usedTokens": 6120,
                                        "maxTokens": 200000,
                                        "percent": 3.1,
                                        "exact": true,
                                        "source": "statusline",
                                        "asOf": 1794019610000
                                      },
                           "cost": {"usd":0.01,"estimated":true,"source":"statusline","asOf":1794019610000},
                           "model": {"id":"claude-sonnet-5-5","label":"Sonnet 5.5"},
                           "permissionMode": "manual",
                           "codexMode": null,
                           "modeHeld": null,
                           "remoteControl": false,
                           "subagents": [],
                           "terminal": {
                                         "available": true,
                                         "level": "live_screen",
                                         "reason": null,
                                         "commandActive": false,
                                         "hosted": true,
                                         "screen": "idle"
                                       },
                           "outbox": null,
                           "stats": {
                                      "messages": 6,
                                      "turns": 3,
                                      "filesTouched": 0,
                                      "linesAdded": 0,
                                      "linesRemoved": 0
                                    },
                           "warnings": [],
                           "experimental": false,
                           "archived": false,
                           "archivedAt": null,
                           "resumedFrom": null
                         }
            }
}
```

</details>
<!-- /gen -->

### Permissions and gestures

There is deliberately **no decision, no approval, no confirmation** here. An attempt ends in `method_not_found` and in the journal.

<!-- gen:requests native -->
#### `sound.play`

Routes a cue from the main page to the native sound player. No decision, file, path or arbitrary audio. The helper applies the master switch, volume, category choices, foreground, Focus when shared, and shared rate limit. A preview is only requested on a direct Settings button action; it bypasses category and attention suppression, never master mute or system mute.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Cue.
  name: SoundCue;
  // The page is showing the relevant conversation.
  looking: boolean;
  // Explicit preview in Settings.
  preview: boolean;
};

// Result
type Result = {
  // Handed to the helper; not a claim that audio was audible.
  routed: boolean;
};
```

Specific errors: `bad_request`, `scope_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1083",
  "method": "sound.play",
  "params": {"name":"success","looking":false,"preview":false}
}
```

```json
{"type":"response","id":"c-1083","ok":true,"result":{"routed":true}}
```

#### `permission.openSurface`

Asks the native surface to show a request. **That is all a client can do with a permission.** No decision request exists on this channel.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Request to show. Absent: the first in the queue.
  permissionId?: PermissionId;
};

// Result
type Result = {
  // The surface received the order.
  opened: boolean;
  // For example surface absent, or screen locked.
  reason: Label | null;
};
```

Specific errors: `not_found`, `scope_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1063",
  "method": "permission.openSurface",
  "params": {"permissionId":"prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48"}
}
```

```json
{"type":"response","id":"c-1063","ok":true,"result":{"opened":true,"reason":null}}
```

#### `gesture.cancel`

Cancels a pending gesture, requested by this principal.

Scope: `manage`.

```ts
// Parameters
type Params = {
  // Gesture.
  gestureId: GestureId;
};

// Result
type Result = {
  // Final state.
  gesture: GestureStatus;
};
```

Specific errors: `not_found`.

Example:

```json
{"type":"request","id":"c-1064","method":"gesture.cancel","params":{"gestureId":"ges_01JC91FOLD"}}
```

```json
{
  "type": "response",
  "id": "c-1064",
  "ok": true,
  "result": {
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "folder_pick",
                           "state": "cancelled",
                           "label": {
                                      "code": "gesture.folder_pick",
                                      "text": "Choisir un dossier sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": 1794020004000
                         }
            }
}
```
<!-- /gen -->

### Media and files

<!-- gen:requests media -->
#### `media.get`

Reads a media, in chunks. Works on all transports.

Scope: `media`.

```ts
// Parameters
type Params = {
  // Media.
  mediaId: MediaId;
  // Start, in bytes.
  offset?: number;
  // At most `limits.mediaChunkBytes`.
  length?: number;
};

// Result
type Result = {
  // Description.
  media: MediaRef;
  // Start of this chunk.
  offset: number;
  // Bytes in Base64 (RFC 4648).
  data: string;
  // Last chunk.
  eof: boolean;
};
```

Specific errors: `not_found`, `media_expired`, `media_refused`, `too_large`.

Example:

```json
{
  "type": "request",
  "id": "c-1065",
  "method": "media.get",
  "params": {"mediaId":"med_01JC92IMG0","offset":0,"length":12}
}
```

```json
{
  "type": "response",
  "id": "c-1065",
  "ok": true,
  "result": {
              "media": {
                         "id": "med_01JC92IMG0",
                         "mime": "image/png",
                         "size": 48213,
                         "sha256": null,
                         "name": "capture.png",
                         "width": 1280,
                         "height": 720,
                         "origin": "transcript_inline",
                         "expiresAt": null
                       },
              "offset": 0,
              "data": "iVBORw0KGgoAAAAN",
              "eof": false
            }
}
```

#### `media.put`

Sends an attachment, in chunks. The client reads the file itself (drag and drop) and sends only bytes: it never designates a path.

Scope: `media`.

```ts
// Parameters
type Params = {
  // Received with the first chunk.
  uploadId?: string;
  // Name, without folder. Neutralised.
  name: string;
  // Announced type, checked by the engine.
  mime: string;
  // Total size.
  size: number;
  // Position of this chunk.
  offset: number;
  // Bytes in Base64.
  data: string;
  // Last chunk.
  final: boolean;
  // Digest, verified at the end.
  sha256?: Hex64;
};

// Result
type Result = {
  // To be passed again with the next chunk.
  uploadId: string;
  // Bytes received.
  received: number;
  // Filled after the last chunk.
  media: MediaRef | null;
};
```

Specific errors: `bad_request`, `too_large`, `media_refused`, `rate_limited`.

Example:

```json
{
  "type": "request",
  "id": "c-1066",
  "method": "media.put",
  "params": {
              "name": "note.pdf",
              "mime": "application/pdf",
              "size": 912000,
              "offset": 911991,
              "data": "JVBERi0xLjcK",
              "final": true,
              "sha256": "a3f1c2d4e5b60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90",
              "uploadId": "up_01JC96"
            }
}
```

```json
{
  "type": "response",
  "id": "c-1066",
  "ok": true,
  "result": {
              "uploadId": "up_01JC96",
              "received": 912000,
              "media": {
                         "id": "med_01JC92PUT0",
                         "mime": "application/pdf",
                         "size": 912000,
                         "sha256": "a3f1c2d4e5b60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90",
                         "name": "note.pdf",
                         "origin": "attachment",
                         "expiresAt": 1794624800000
                       }
            }
}
```

#### `fs.reveal`

"Show in Finder". Takes a reference given by the engine, never a path.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Reference.
  ref: PathRefId;
};

// Result
type Result = {
  // Done.
  revealed: boolean;
};
```

Specific errors: `not_found`, `scope_denied`.

Example:

```json
{"type":"request","id":"c-1067","method":"fs.reveal","params":{"ref":"pth_01ABC"}}
```

```json
{"type":"response","id":"c-1067","ok":true,"result":{"revealed":true}}
```

#### `deliverable.open`

Opens a deliverable in the application chosen by the Mac, or shows it in Finder; an artifact opens in the default browser. Acts on the Mac screen: reserved for local connections, and called only on a direct gesture in the main frame. The client never gives a path or a link: it gives a session and a deliverable id.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Deliverable, as `session.deliverables` returned it.
  deliverableId: DeliverableId;
  // `open`: default application (refused for formats that run code when opened: web pages and SVG), or the browser for an artifact. `reveal`: Finder, selecting the file; nothing is run (`bad_request` for an artifact).
  action: "open" | "reveal";
};

// Result
type Result = {
  // The Mac was asked.
  done: boolean;
};
```

Rules:

- The engine finds the file itself: the relative path of a deliverable the transcript says the session wrote, under the project folder. Absolute paths, `..`, hidden folders, links that leave the folder, non-regular files and files over 512 MiB are refused (`not_found`). It never runs `git` there.
- An artifact: the engine finds its link again in the transcript and checks it again with the same strict rule (`https`, host `claude.ai` exactly, `/artifact/<id>` or `/code/artifact/<id>`), then runs `/usr/bin/open <link>` (a demo's artifact: `not_found`). Shelltown never shows the page itself: it runs its own scripts.
- `open -R` or `open` with an argument array, no shell, allow-listed environment. Not more than one open every 1.5 seconds (`rate_limited`).
- `open` is also refused (`capability_denied`) for a file that chooses its own application (an extended attribute outside a short allow-list: "Open with", resource fork, Finder information), and for a file with more than one name (`not_found`).

Specific errors: `bad_request`, `not_found`, `capability_denied`, `scope_denied`, `rate_limited`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1022",
  "method": "deliverable.open",
  "params": {"sessionId":"ses_01JC8Z3KAT","deliverableId":"dlv_3f9a1c0e22b7d4a8","action":"reveal"}
}
```

```json
{"type":"response","id":"c-1022","ok":true,"result":{"done":true}}
```

#### `pullRequest.open`

Opens a pull request address the session printed in the browser. Acts on the Mac screen: reserved for local connections, and called only on a direct gesture in the main frame. The client never gives an address: it gives a session, an owner, a repository and a number (or a branch), which the engine finds again in the transcript.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Owner, as `session.changes` returned it.
  owner: string;
  // Repository, as returned.
  repo: string;
  // Number of an existing pull request. Exactly one of `number` and `branch`.
  number?: number;
  // Branch of a "create a pull request" address.
  branch?: string;
};

// Result
type Result = {
  // The Mac was asked.
  done: boolean;
};
```

Rules:

- The engine validates the parts again (owner, repository, number or branch), checks that the session printed this address (`not_found` otherwise), and rebuilds `https://github.com/<owner>/<repo>/pull/<number>` (or `/pull/new/<branch>`) itself. It runs `/usr/bin/open <address>` with an argument array, no shell, allow-listed environment, not more than one open every 1.5 seconds (`rate_limited`).

Specific errors: `bad_request`, `not_found`, `scope_denied`, `rate_limited`, `provider_error`.

Example:

```json
{
  "type": "request",
  "id": "c-1019",
  "method": "pullRequest.open",
  "params": {"sessionId":"ses_01JC8Z3KAT","owner":"acme","repo":"widgets","number":128}
}
```

```json
{"type":"response","id":"c-1019","ok":true,"result":{"done":true}}
```

#### `pullRequest.status`

State of a pull request the session printed, read with the person's own `gh` (issue #38, option B). Local connections only. Nothing is read unless the person allowed it for the project through a native gesture (`project.requestGhAccess`). The answer is the cache; a read starts in the background when there is none or the last attempt is older than 30 seconds (opening the panel, the Refresh button), and the client asks again until `pending` is false.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Owner, as `session.changes` returned it.
  owner: string;
  // Repository, as returned.
  repo: string;
  // Number of the pull request.
  number: number;
};

// Result
type Result = {
  // `granted`: the project allows it. `not_granted`: ask for the gesture. `unavailable`: no project folder on this Mac, or the session is not one that can be read.
  access: "granted" | "not_granted" | "unavailable";
  // A read is running.
  pending: boolean;
  // When the answer in `pullRequest` was read; null if never.
  fetchedAt: Timestamp | null;
  // Earliest time a new read is accepted.
  nextRefreshAt: Timestamp | null;
  // Why the last read failed, in plain words (`gh` missing, not signed in, no network, rate limit, not found, unreadable). The last good answer, if any, stays in `pullRequest`.
  error: Label | null;
  // The last good answer.
  pullRequest: PullRequestInfo | null;
};
```

Rules:

- The engine checks that the session printed this pull request, and that the project of the session is allowed, at every call. A demo session gets a simulated answer and runs nothing.
- `gh pr view <number> --repo github.com/<owner>/<repo> --json …`, argument array, `gh` found in the usual folders and validated like `claude` and `codex`, allow-listed environment (the home folder for `gh`'s own configuration; no token is ever passed or read by Shelltown), working folder = the engine data folder (never the repository), 20-second timeout, 2 MiB of output, one read at a time. Nothing is ever written to GitHub.
- Everything in the answer is hostile text from GitHub: neutralised, secrets masked, cut and counted.

Specific errors: `bad_request`, `not_found`, `scope_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1020",
  "method": "pullRequest.status",
  "params": {"sessionId":"ses_01JC8Z3KAT","owner":"acme","repo":"widgets","number":128}
}
```

```json
{
  "type": "response",
  "id": "c-1020",
  "ok": true,
  "result": {
              "access": "granted",
              "pending": false,
              "fetchedAt": 1794020000000,
              "nextRefreshAt": 1794020030000,
              "error": null,
              "pullRequest": {
                               "state": "open",
                               "isDraft": false,
                               "title": "Add a cache to the session store",
                               "reviewDecision": "changes_requested",
                               "mergeable": "mergeable",
                               "checks": [
                                           {"name":"build","status":"passed"},
                                           {"name":"unit tests","status":"failed"}
                                         ],
                               "checksOmitted": 0,
                               "comments": [
                                             {
                                               "id": "r1",
                                               "kind": "review",
                                               "reviewState": "changes_requested",
                                               "author": "jdoe",
                                               "at": 1794012800000,
                                               "body": "The key should include the user id.",
                                               "truncated": false
                                             },
                                             {
                                               "id": "c2",
                                               "kind": "comment",
                                               "reviewState": null,
                                               "author": "octocat",
                                               "at": 1794016400000,
                                               "body": "Could you add a test for the expiry?",
                                               "truncated": false
                                             }
                                           ],
                               "commentsOmitted": 0
                             }
            }
}
```

#### `deliverable.read`

Reads an image deliverable as it is on the disk now, in chunks, so that the conversation can show it. The client never gives a path: it gives a session and a deliverable id.

Scope: `media`.

```ts
// Parameters
type Params = {
  // Session.
  sessionId: SessionId;
  // Deliverable, as `session.deliverables` returned it.
  deliverableId: DeliverableId;
  // Start, in bytes.
  offset?: number;
};

// Result
type Result = {
  // Type, from the extension, checked against the first bytes of the file.
  mime: "image/png" | "image/jpeg" | "image/gif" | "image/webp";
  // Size of the file, in bytes.
  size: number;
  // Start of this chunk.
  offset: number;
  // Bytes in Base64 (RFC 4648), at most `limits.mediaChunkBytes`.
  data: string;
  // Last chunk.
  eof: boolean;
};
```

Rules:

- Images only (PNG, JPEG, GIF, WebP; never SVG, which is text that can carry scripts). The file is found as for `deliverable.open` (same confinement) and must start with the signature of its format (`capability_denied` otherwise).
- At most 16 MiB (`capability_denied`, `deliverable.too_big`): a preview, not a transfer. The disk only has the latest version: older versions are not shown. An offset past the end is `bad_request` in a demo and an empty last chunk otherwise.
- Demo sessions: a picture drawn by the engine, never a file.

Specific errors: `bad_request`, `not_found`, `capability_denied`.

Example:

```json
{
  "type": "request",
  "id": "c-1023",
  "method": "deliverable.read",
  "params": {"sessionId":"ses_01JC8Z3KAT","deliverableId":"dlv_9c2e7a10b4d35f61","offset":0}
}
```

```json
{
  "type": "response",
  "id": "c-1023",
  "ok": true,
  "result": {"mime":"image/png","size":8,"offset":0,"data":"iVBORw0KGgo=","eof":true}
}
```
<!-- /gen -->

### Demo, diagnostics, connection

<!-- gen:requests misc -->
#### `demo.start`

Starts a demo mode scenario. All its sessions have `source: demo`.

Scope: `demo`.

```ts
// Parameters
type Params = {
  // Name, for example `load-100-30`.
  scenario: string;
  // Seed.
  seed?: number;
  // 1 by default.
  speed?: number;
};

// Result
type Result = {
  // State.
  demo: DemoStatus;
};
```

Specific errors: `bad_request`, `not_found`.

Example:

```json
{
  "type": "request",
  "id": "c-1068",
  "method": "demo.start",
  "params": {"scenario":"load-100-30","seed":42,"speed":1}
}
```

```json
{
  "type": "response",
  "id": "c-1068",
  "ok": true,
  "result": {"demo":{"active":true,"scenario":"load-100-30","seed":42,"speed":1,"startedAt":1794020000000}}
}
```

#### `demo.stop`

Stops the simulation. Its sessions leave the world.

Scope: `demo`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // State.
  demo: DemoStatus;
};
```

Example:

```json
{"type":"request","id":"c-1069","method":"demo.stop","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1069",
  "ok": true,
  "result": {"demo":{"active":false,"scenario":null,"seed":null,"speed":null,"startedAt":null}}
}
```

#### `setup.get`

Reads the installation: tools found and their version, `PATH` of launched sessions, Node folders spotted.

Scope: `read`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // Installation.
  setup: SetupInfo;
};
```

Example:

```json
{"type":"request","id":"c-1070","method":"setup.get","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1070",
  "ok": true,
  "result": {
              "setup": {
                         "claude": {
                                     "found": true,
                                     "version": "2.1.292 (Claude Code)",
                                     "source": "auto",
                                     "place": "home"
                                   },
                         "codex": {
                                    "found": true,
                                    "version": "codex-cli 0.167.0",
                                    "source": "auto",
                                    "place": "homebrew"
                                  },
                         "extraPath": [],
                         "suggested": [{"id":"dir_3fa91c27b0d4","label":"fnm","node":true}],
                         "env": [{"name":"MY_FLAG"}],
                         "terminals": [{"id":"terminal","installed":true},{"id":"iterm","installed":false}],
                         "editors": [{"id":"vscode","installed":true},{"id":"zed","installed":false}],
                         "refusal": null
                       }
            }
}
```

#### `setup.propose`

Proposes to change the paths of `claude` and `codex`, or the folders added to the `PATH` of sessions. Nothing changes before the native gesture, which shows the exact paths.

Scope: `settings`.

```ts
// Parameters
type Params = {
  // Path typed by the person; empty: automatic search. Absent: unchanged.
  claudePath?: string;
  // Same for `codex`.
  codexPath?: string;
  // Complete list wanted, in order: `dir_…` identifiers already known or typed paths. Absent: unchanged.
  extraPath?: string[];
  // Environment variables to add or replace (16 at most in all).
  envSet?: SetupEnvSet[];
  // Names of the variables to remove.
  envRemove?: string[];
};

// Result
type Result = NeedsGesture;
```

Rules:

- A tool path is absolute, an ordinary executable file, not writable by other users or by its group, owned by the user or by root.
- A folder added is absolute, exists, has no `:`, is not writable by others or by its group, and is owned by the user or by root.
- Closed list of names allowed, everything else is refused with a readable reason: `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` (any case), `NODE_EXTRA_CA_CERTS`, `CLAUDE_CODE_MAX_OUTPUT_TOKENS`, `MAX_THINKING_TOKENS`, `BASH_DEFAULT_TIMEOUT_MS`, `BASH_MAX_TIMEOUT_MS`, `MCP_TIMEOUT`, `MCP_TOOL_TIMEOUT`.
- After the gesture, the engine revalidates the file, binds it to the one that was shown (device, inode, date, size), then reads, outside its loop, the signature of `claude` and the version of the tool before retaining it; a refusal can be read in `setup.get` (`refusal`).
- Environment values are never returned or logged; the native gesture, the only surface that shows them, displays each variable added, modified or removed with its value.
- Sessions already launched keep their environment; the following ones take the new one.

Specific errors: `bad_request`, `not_available`.

Example:

```json
{"type":"request","id":"c-1071","method":"setup.propose","params":{"extraPath":["dir_3fa91c27b0d4"]}}
```

```json
{
  "type": "response",
  "id": "c-1071",
  "ok": true,
  "result": {
              "status": "needs_gesture",
              "gesture": {
                           "id": "ges_01JC91FOLD",
                           "kind": "setup_change",
                           "state": "pending",
                           "label": {
                                      "code": "gesture.setup_change",
                                      "text": "Confirmer l'installation sur la surface native"
                                    },
                           "sessionId": null,
                           "projectId": null,
                           "requestedBy": {
                                            "kind": "principal",
                                            "principalId": "prn_local",
                                            "connectionId": "con_01JC8ZHOST"
                                          },
                           "createdAt": 1794020000000,
                           "expiresAt": 1794020300000,
                           "resolvedAt": null
                         }
            }
}
```

#### `diag.stats`

Internal counters of the engine, for performance measurements.

Scope: `diag`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // Counters.
  stats: DiagStats;
};
```

Example:

```json
{"type":"request","id":"c-1072","method":"diag.stats","params":{}}
```

```json
{
  "type": "response",
  "id": "c-1072",
  "ok": true,
  "result": {
              "stats": {
                         "uptimeMs": 3600000,
                         "headSeq": 40140,
                         "events": {"emitted":40140,"coalesced":8120,"resets":0},
                         "connections": [
                                          {
                                            "id": "con_01JC8ZHOST",
                                            "clientKind": "host-webview",
                                            "queuedFrames": 0,
                                            "queuedBytes": 0,
                                            "sentBytes": 18203114
                                          }
                                        ],
                         "hooks": {"observed":2210,"permissions":14,"handlingP50Us":180,"handlingP99Us":950},
                         "transcripts": {
                                          "filesWatched": 100,
                                          "bytesRead": 4120334,
                                          "bytesAppended": 4120180,
                                          "fullRereads": 0,
                                          "linesParsed": 8210,
                                          "linesIgnored": 42,
                                          "linesBroken": 1,
                                          "longestLineBytes": 156022
                                        },
                         "agentListCalls": 120,
                         "process": {"cpuTimeMs":21000,"footprintBytes":62914560}
                       }
            }
}
```

#### `client.setVisibility`

Tells the engine that this interface is hidden or back. Hidden: no more `event` or `stream` for this connection, only `heartbeat`. A hidden page is therefore not woken up by 100 sessions at work. Back: the engine catches up as on a resume.

Scope: `read`.

```ts
// Parameters
type Params = {
  // True if the interface is visible.
  visible: boolean;
};

// Result
type Result = {
  // Last number sent to this connection.
  seq: Seq;
};
```

Rules:

- Back: the missing events, or `sync.reset` then `snapshot`, then `synced`. Subscriptions stay open: `transcript.subscribe` with `sinceRev` is needed only if a `sync.reset` took place.
- Applies only to this connection. The native helper stays served: it is the one that shows the requests when the window is closed.

Example:

```json
{"type":"request","id":"c-1073","method":"client.setVisibility","params":{"visible":false}}
```

```json
{"type":"response","id":"c-1073","ok":true,"result":{"seq":40140}}
```

#### `host.input`

An input reached the main window's page through AppKit, as the native host saw it: a key (from any source: a keyboard, the Accessibility Keyboard, Voice Control, a posted event), a click, a drag with a button held or a turn of the wheel (a full-screen CLI such as Claude Code's `tui: fullscreen` takes the mouse: a click picks a dialog's option, a drag selects text, the wheel scrolls its transcript; a pointer that only moves counts for nothing), text the input system inserted (dictation, an input method, the Character Viewer), or a menu, context-menu or Services action while the page has the focus. Only accepted on the dedicated inherited host connection. Nothing about the input but its kind: no character, no key, no text, no position.

Scope: `local`.

```ts
// Parameters
type Params = {
  // What the host saw: `key` (a key, text the input system inserted, a menu or Services action; the default), `pointer` (a mouse button, pressed, held while it drags, or released) or `wheel`.
  kind?: "key" | "pointer" | "wheel";
};

// Result
type Result = {
  // The input was counted.
  applied: boolean;
};
```

Rules:

- For 1 s after it, `terminal.input` is written where it needs one (see `terminal.input`: a dialog, a running turn, an unrecognised screen), however many messages the input produced (a paste in pieces, a dictated sentence).
- Each kind lets through only what it produces: after a `wheel`, only wheel reports (`CSI < 64…127 ; x ; y M`, which scroll and press nothing); after a `pointer`, only mouse reports; after a `key`, anything `terminal.input` accepts. So turning the wheel over the office never lets a key through, and a click never lets a typed answer through.
- What never went through AppKit, a page script on its own, opens nothing. The host cannot say which terminal or field had the input (the page draws them): a script in the page could at most use, within that second, an input of the same kind the person made anywhere in the window.
- The host sends at most one of each kind every 200 ms. Its test build has the test command `input-attest`, which sends one without an input.
- The notch is stricter: a decision there is only taken on a hardware click.

Specific errors: `scope_denied`.

Example:

```json
{"type":"request","id":"c-1088","method":"host.input","params":{}}
```

```json
{"type":"response","id":"c-1088","ok":true,"result":{"applied":true}}
```

#### `host.power`

Native host sleep/wake notification. Only accepted on the dedicated inherited host connection; wake refreshes observations and synchronizes pages.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Workspace notification.
  event: "sleep" | "wake";
};

// Result
type Result = {
  // Wake was handled.
  refreshed: boolean;
};
```

Specific errors: `scope_denied`.

Example:

```json
{"type":"request","id":"c-1087","method":"host.power","params":{"event":"wake"}}
```

```json
{"type":"response","id":"c-1087","ok":true,"result":{"refreshed":true}}
```

#### `host.quitImpact`

What closing the app now would stop: work that Shelltown itself drives and that is busy. Read-only counts, nothing else. Asked by the native host (not by the page) before it quits, to decide whether to ask for a confirmation; a session opened in a terminal or in Claude Desktop is not Shelltown's to stop and is never counted.

Scope: `local`.

```ts
// Parameters
type Params = Record<string, never>;

// Result
type Result = {
  // Sessions driven by Shelltown (Claude, Codex, discussions) that are working, running a tool or waiting for a permission or an answer. Without the members of a meeting, counted below.
  sessions: number;
  // Meetings in progress (their sessions are not counted in `sessions`).
  meetings: number;
  // Retained hosted sends still queued or awaiting delivery evidence.
  queuedMessages: number;
};
```

Rules:

- Idle sessions are not counted: stopping them loses nothing, and a session without a process resumes when a message is sent to it.
- The demo's simulated sessions, and a meeting of them, are never counted: they stop nothing real, so quitting in the demo asks nothing. A real session working beside the demo still counts.
- The host asks over its own inherited connection, independently of the page handshake and backpressure. A page asking the same read-only question learns only counts.

Example:

```json
{"type":"request","id":"c-1074","method":"host.quitImpact","params":{}}
```

```json
{"type":"response","id":"c-1074","ok":true,"result":{"sessions":2,"meetings":0,"queuedMessages":3}}
```

#### `host.windowScreen`

Which screen holds Shelltown's main window. Sent by the native host (not by the page) when the window appears, moves to another screen, or the screens change; the engine hands it to the notch (`decision.settings.shelltownDisplay`) so that the notch opens where the person is looking, even when the window is on another Space or in full screen.

Scope: `local`.

```ts
// Parameters
type Params = {
  // Display identifier (`CGDirectDisplayID`) of the window's screen, or null when there is no window.
  display: number | null;
};

// Result
type Result = {
  // The notch was told.
  applied: boolean;
};
```

Rules:

- Nothing about the window but a display number reaches the helper: no frame, no title, no content.
- A page asking the same question can only choose which screen the notch uses when the setting is `shelltown`: it cannot decide a permission, and the helper ignores a number that is not one of the screens.
- Not reported (or null): the helper falls back on the windows of Shelltown that it can see on screen, then on the main display.

Specific errors: `bad_request`.

Example:

```json
{"type":"request","id":"c-1075","method":"host.windowScreen","params":{"display":1}}
```

```json
{"type":"response","id":"c-1075","ok":true,"result":{"applied":true}}
```

#### `request.cancel`

Cancels a request in progress. No guarantee: the request may already have completed.

Scope: `read`.

```ts
// Parameters
type Params = {
  // Request to cancel.
  requestId: RequestId;
};

// Result
type Result = {
  // Cancellation taken into account.
  cancelled: boolean;
};
```

Example:

```json
{"type":"request","id":"c-1076","method":"request.cancel","params":{"requestId":"c-1042"}}
```

```json
{"type":"response","id":"c-1076","ok":true,"result":{"cancelled":true}}
```
<!-- /gen -->

## 10. Event reference

Form: `{"type":"event","seq":…,"at":…,"event":…,"actor":…,"data":…}`. `actor` can be missing.

<!-- gen:event-table -->
| Event | Audience | Role |
|---|---|---|
| [`session.added`](#sessionadded) | everyone | New session. |
| [`session.updated`](#sessionupdated) | everyone | Session modified. |
| [`outbox.updated`](#outboxupdated) | connections of the principal | The outbox of a session changed: a message was queued, pasted, confirmed, failed, sent again or discarded. |
| [`session.notice`](#sessionnotice) | everyone | Shelltown did something to or around a conversation (`SessionNotice`). |
| [`session.removed`](#sessionremoved) | everyone | Session removed from the model: end of simulation, or erasure by the source. |
| [`room.added`](#roomadded) | everyone | New room: the client builds it before the eyes of the user. |
| [`room.updated`](#roomupdated) | everyone | Room modified (seats, name, theme, counters). |
| [`room.removed`](#roomremoved) | everyone | Room removed. |
| [`project.added`](#projectadded) | everyone | New project. |
| [`project.updated`](#projectupdated) | everyone | Project modified. |
| [`project.removed`](#projectremoved) | everyone | Project removed. |
| [`memory.updated`](#memoryupdated) | everyone | The memories of a project changed (write, addition, removal). |
| [`toolstat.updated`](#toolstatupdated) | everyone | Toolbar entry created or modified. |
| [`meeting.added`](#meetingadded) | everyone | Meeting created. |
| [`meeting.updated`](#meetingupdated) | everyone | Meeting modified: an exchange, a change of speaker, the end. |
| [`meeting.removed`](#meetingremoved) | everyone | Meeting removed: a new meeting replaces the last finished one, or end of the simulation. |
| [`permission.requested`](#permissionrequested) | everyone | New permission request, as a summary. |
| [`permission.resolved`](#permissionresolved) | everyone | Request settled, withdrawn or expired, including outside Shelltown. |
| [`gesture.updated`](#gestureupdated) | everyone | Native gesture created or changed state. |
| [`usage.updated`](#usageupdated) | everyone | Usage and counters. |
| [`quota.updated`](#quotaupdated) | everyone | The quota of a provider changed: emitted only when its windows change. |
| [`adapter.updated`](#adapterupdated) | everyone | State of a source. |
| [`protection.updated`](#protectionupdated) | everyone | State of the hook. |
| [`settings.updated`](#settingsupdated) | everyone for `engine`, the connections of the principal for `principal` | Settings changed. |
| [`mcp.notice`](#mcpnotice) | connections of the principal | An agent changed a comfort setting through Shelltown's MCP server (its `settings.updated` follows: the page applies the value this event carries and never writes it back, so every `settings.set` of a comfort setting is the person's own choice), or suggests the guided tour or the demo. |
| [`mcp.updated`](#mcpupdated) | everyone | Shelltown's MCP server and the CLIs: a read of their configuration ended with a change, or the command a confirmed `mcp.connect` gesture ran ended. |
| [`demo.updated`](#demoupdated) | everyone | Demo mode starts or stops. |
| [`sync.reset`](#syncreset) | the connection concerned | The connection is too far behind. |
| [`message.upserted`](#messageupserted) | subscribers of the session | Message created or modified. |
<!-- /gen -->

### World

<!-- gen:events world -->
#### `session.added`

New session.

Audience: everyone.

```ts
type Data = {
  // Full session.
  session: Session;
};
```

Example:

<details><summary>`examples/client.evt.session.added.json` : 132 lines</summary>

```json
{
  "type": "event",
  "seq": 40141,
  "at": 1794020000010,
  "event": "session.added",
  "data": {
            "session": {
                         "id": "ses_01JC8Z3KAT",
                         "source": "claude-spawned",
                         "provider": {
                                       "kind": "claude",
                                       "sessionId": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
                                       "version": "2.1.292",
                                       "entry": "sdk",
                                       "app": null
                                     },
                         "projectId": "prj_7f3a91c2",
                         "roomId": "rom_atlas",
                         "seat": 2,
                         "title": "Refonte du cache",
                         "appearanceSeed": 3180226561,
                         "persona": {
                                      "role": "Architecte",
                                      "look": {
                                                "skin": 2,
                                                "hair": 5,
                                                "style": "bun",
                                                "shirt": 6,
                                                "pants": 1,
                                                "accessory": "glasses",
                                                "tie": 3
                                              },
                                      "desk": ["plant","mug"]
                                    },
                         "state": "tool",
                         "stateSince": 1794019995800,
                         "stateSource": "hook",
                         "stateReason": null,
                         "processAlive": true,
                         "lastSignalAt": 1794019999700,
                         "currentTool": {
                                          "toolId": "tol_bash",
                                          "name": "Bash",
                                          "label": "Terminal",
                                          "icon": "terminal",
                                          "mcpServer": null,
                                          "startedAt": 1794019995800,
                                          "summary": "npm test",
                                          "toolUseId": "toolu_01ABCDEF",
                                          "subagentId": null
                                        },
                         "activity": "Lance les tests du cache",
                         "waiting": null,
                         "capabilities": {
                                           "canRead": {"allowed":true,"modes":["live"],"reason":null},
                                           "canReply": {"allowed":true,"modes":["direct"],"reason":null},
                                           "canApprove": {
                                                           "allowed": true,
                                                           "modes": ["native_surface"],
                                                           "reason": null
                                                         },
                                           "canStop": {
                                                        "allowed": true,
                                                        "modes": ["interrupt","terminate"],
                                                        "reason": null
                                                      },
                                           "canResume": {
                                                          "allowed": false,
                                                          "modes": [],
                                                          "reason": {
                                                                      "code": "cap.resume.alive",
                                                                      "text": "Déjà en cours"
                                                                    }
                                                        }
                                         },
                         "branch": "refonte-cache",
                         "worktree": "cache",
                         "workdir": "moteur",
                         "startedAt": 1794018200000,
                         "endedAt": null,
                         "durationMs": 742000,
                         "context": {
                                      "usedTokens": 48210,
                                      "maxTokens": 200000,
                                      "percent": 24.1,
                                      "exact": true,
                                      "source": "statusline",
                                      "asOf": 1794019995000
                                    },
                         "cost": {"usd":0.42,"estimated":true,"source":"statusline","asOf":1794019910000},
                         "model": {"id":"claude-haiku-4-5-20251001","label":"Haiku 4.5"},
                         "permissionMode": "manual",
                         "codexMode": null,
                         "modeHeld": null,
                         "remoteControl": true,
                         "subagents": [
                                        {
                                          "id": "afd7a61606add9259",
                                          "type": "general-purpose",
                                          "description": "Relit la couche de cache",
                                          "state": "running",
                                          "background": true,
                                          "startedAt": 1794019970000,
                                          "endedAt": null,
                                          "currentTool": "Lecture de fichier",
                                          "appearanceSeed": 2719402
                                        }
                                      ],
                         "terminal": {
                                       "available": true,
                                       "level": "live_screen",
                                       "reason": null,
                                       "commandActive": true,
                                       "hosted": true,
                                       "screen": "busy"
                                     },
                         "outbox": {"queued":1,"unconfirmed":0,"failed":1},
                         "stats": {
                                    "messages": 84,
                                    "turns": 12,
                                    "filesTouched": 7,
                                    "linesAdded": 84,
                                    "linesRemoved": 21
                                  },
                         "warnings": [],
                         "experimental": false,
                         "archived": false,
                         "archivedAt": null,
                         "resumedFrom": null
                       }
          }
}
```

</details>

#### `session.updated`

Session modified. Moving to `waiting_*` never waits. The rest can be merged over a 100 ms window per session.

Audience: everyone.

```ts
type Data = {
  // Session.
  sessionId: SessionId;
  // Fields changed.
  patch: SessionPatch;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40142,
  "at": 1794020000020,
  "event": "session.updated",
  "data": {
            "sessionId": "ses_01JC8Z9LOC",
            "patch": {
                       "state": "waiting_permission",
                       "stateSince": 1794020000000,
                       "stateSource": "hook",
                       "currentTool": null,
                       "waiting": {
                                    "kind": "permission",
                                    "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                                    "questionId": null,
                                    "since": 1794020000000,
                                    "queued": 0
                                  },
                       "lastSignalAt": 1794020000000
                     }
          }
}
```

#### `outbox.updated`

The outbox of a session changed: a message was queued, pasted, confirmed, failed, sent again or discarded. Always the full list. The texts are content: they go only to the connections of the principal.

Audience: connections of the principal.

```ts
type Data = {
  // Session.
  sessionId: SessionId;
  // The whole outbox, oldest first.
  items: OutboxItem[];
};
```

Example:

```json
{
  "type": "event",
  "seq": 40143,
  "at": 1794020000030,
  "event": "outbox.updated",
  "data": {
            "sessionId": "ses_01JC8Z3KAT",
            "items": [
                       {
                         "messageId": "msg_01JC93H004",
                         "text": "Lance aussi les tests du module de paiement",
                         "truncated": false,
                         "attachments": 0,
                         "at": 1794019980000,
                         "state": "queued",
                         "maybeDelivered": false
                       }
                     ]
          }
}
```

#### `session.notice`

Shelltown did something to or around a conversation (`SessionNotice`). The same line is stored in the conversation, and `session.details` lists the recent ones.

Audience: everyone.

```ts
type Data = {
  // Session.
  sessionId: SessionId;
  // The notice.
  notice: SessionNotice;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40144,
  "at": 1794020000040,
  "event": "session.notice",
  "data": {
            "sessionId": "ses_01JC8Z3KAT",
            "notice": {
                        "id": "msg_01JC93N002",
                        "at": 1794019700000,
                        "level": "info",
                        "label": {
                                   "code": "notice.handover_to",
                                   "text": "Transmis à Codex",
                                   "params": {"agent":"Codex"}
                                 },
                        "link": {"sessionId":"ses_01JC8Z9LOC"}
                      }
          }
}
```

#### `session.removed`

Session removed from the model: end of simulation, or erasure by the source. Archiving is not removing.

Audience: everyone.

```ts
type Data = {
  // Session.
  sessionId: SessionId;
  // Reason.
  reason: Label;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40145,
  "at": 1794020000050,
  "event": "session.removed",
  "data": {
            "sessionId": "ses_demo0042",
            "reason": {"code":"session.removed.demo","text":"Fin de la simulation"}
          }
}
```

#### `room.added`

New room: the client builds it before the eyes of the user.

Audience: everyone.

```ts
type Data = {
  // Room.
  room: Room;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40146,
  "at": 1794020000060,
  "event": "room.added",
  "data": {
            "room": {
                      "id": "rom_quai",
                      "projectId": "prj_b20e44d1",
                      "kind": "project",
                      "name": "Quai Nord",
                      "nameIsCustom": true,
                      "theme": "bistrot",
                      "themeIsCustom": true,
                      "row": 0,
                      "order": 2,
                      "seats": 4,
                      "activeSessions": 1,
                      "createdAt": 1794016400000
                    }
          }
}
```

#### `room.updated`

Room modified (seats, name, theme, counters).

Audience: everyone.

```ts
type Data = {
  // Full room.
  room: Room;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40147,
  "at": 1794020000070,
  "event": "room.updated",
  "actor": {"kind":"principal","principalId":"prn_local","connectionId":"con_01JC8ZHOST"},
  "data": {
            "room": {
                      "id": "rom_atlas",
                      "projectId": "prj_7f3a91c2",
                      "kind": "project",
                      "name": "atlas",
                      "nameIsCustom": false,
                      "theme": "loft",
                      "themeIsCustom": false,
                      "row": 0,
                      "order": 1,
                      "seats": 12,
                      "activeSessions": 9,
                      "createdAt": 1793156000000
                    }
          }
}
```

#### `room.removed`

Room removed.

Audience: everyone.

```ts
type Data = {
  // Room.
  roomId: RoomId;
};
```

Example:

```json
{"type":"event","seq":40148,"at":1794020000080,"event":"room.removed","data":{"roomId":"rom_quai"}}
```

#### `project.added`

New project.

Audience: everyone.

```ts
type Data = {
  // Project.
  project: Project;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40149,
  "at": 1794020000090,
  "event": "project.added",
  "data": {
            "project": {
                         "id": "prj_b20e44d1",
                         "name": "quai-nord",
                         "hint": "…/clients/quai-nord",
                         "kind": "git",
                         "roomId": "rom_quai",
                         "worktrees": 1,
                         "repoConfig": {
                                         "state": "unreviewed",
                                         "hooks": 2,
                                         "mcpServers": 1,
                                         "envKeys": 1,
                                         "permissionRules": 0,
                                         "reviewedAt": null
                                       },
                         "lastActiveAt": 1794019940000,
                         "createdAt": 1794016400000
                       }
          }
}
```

#### `project.updated`

Project modified.

Audience: everyone.

```ts
type Data = {
  // Full project.
  project: Project;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40150,
  "at": 1794020000100,
  "event": "project.updated",
  "data": {
            "project": {
                         "id": "prj_b20e44d1",
                         "name": "quai-nord",
                         "hint": "…/clients/quai-nord",
                         "kind": "git",
                         "roomId": "rom_quai",
                         "worktrees": 1,
                         "repoConfig": {
                                         "state": "changed",
                                         "hooks": 2,
                                         "mcpServers": 1,
                                         "envKeys": 1,
                                         "permissionRules": 0,
                                         "reviewedAt": null
                                       },
                         "lastActiveAt": 1794019940000,
                         "createdAt": 1794016400000
                       }
          }
}
```

#### `project.removed`

Project removed.

Audience: everyone.

```ts
type Data = {
  // Project.
  projectId: ProjectId;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40151,
  "at": 1794020000110,
  "event": "project.removed",
  "data": {"projectId":"prj_b20e44d1"}
}
```

#### `memory.updated`

The memories of a project changed (write, addition, removal). Only the counter: the client re-reads `memory.list` if it shows this project. Merged over 2 s.

Audience: everyone.

```ts
type Data = {
  // Counter up to date.
  summary: MemorySummary;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40161,
  "at": 1794020000210,
  "event": "memory.updated",
  "data": {"summary":{"projectId":"prj_7f3a91c2","count":2,"latestAt":1794016400000}}
}
```

#### `toolstat.updated`

Toolbar entry created or modified. Merged over a 250 ms window per entry.

Audience: everyone.

```ts
type Data = {
  // Full entry.
  tool: ToolStat;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40152,
  "at": 1794020000120,
  "event": "toolstat.updated",
  "data": {
            "tool": {
                      "id": "tol_srv_tickets",
                      "kind": "mcp_server",
                      "name": "tickets",
                      "label": "tickets",
                      "icon": "mcp",
                      "mcpServer": "tickets",
                      "count": 12,
                      "activeCount": 0,
                      "failureCount": 3,
                      "deniedCount": 0,
                      "lastUsedAt": 1794019500000,
                      "since": 1794005600000,
                      "outage": {
                                  "since": 1794019880000,
                                  "reason": {"code":"tool.mcp.failed","text":"Connexion en panne"}
                                }
                    }
          }
}
```

#### `meeting.added`

Meeting created.

Audience: everyone.

```ts
type Data = {
  // Meeting.
  meeting: Meeting;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40153,
  "at": 1794020000130,
  "event": "meeting.added",
  "data": {
            "meeting": {
                         "id": "mtg_01JC95MEET",
                         "subject": "Faut-il découper le module de synchronisation ?",
                         "projectId": "prj_a41f90c2",
                         "roomId": "rom_reunion",
                         "participants": [
                                           {"sessionId":"ses_01JC8Z3KAT","name":"Architecte"},
                                           {"sessionId":"ses_01JC8Z9LOC","name":"Relecteur"}
                                         ],
                         "state": "running",
                         "reason": null,
                         "turnsUsed": 0,
                         "maxTurns": 12,
                         "speaker": "ses_01JC8Z3KAT",
                         "addressee": "ses_01JC8Z9LOC",
                         "summarizing": false,
                         "exchanges": [],
                         "summary": null,
                         "createdAt": 1794019880000,
                         "endedAt": null
                       }
          }
}
```

#### `meeting.updated`

Meeting modified: an exchange, a change of speaker, the end.

Audience: everyone.

```ts
type Data = {
  // Full meeting.
  meeting: Meeting;
};
```

Example:

<details><summary>`examples/client.evt.meeting.updated.json` : 48 lines</summary>

```json
{
  "type": "event",
  "seq": 40154,
  "at": 1794020000140,
  "event": "meeting.updated",
  "data": {
            "meeting": {
                         "id": "mtg_01JC95MEET",
                         "subject": "Faut-il découper le module de synchronisation ?",
                         "projectId": "prj_a41f90c2",
                         "roomId": "rom_reunion",
                         "participants": [
                                           {"sessionId":"ses_01JC8Z3KAT","name":"Architecte"},
                                           {"sessionId":"ses_01JC8Z9LOC","name":"Relecteur"}
                                         ],
                         "state": "running",
                         "reason": null,
                         "turnsUsed": 3,
                         "maxTurns": 12,
                         "speaker": "ses_01JC8Z3KAT",
                         "addressee": "ses_01JC8Z9LOC",
                         "summarizing": false,
                         "exchanges": [
                                        {
                                          "from": "ses_01JC8Z3KAT",
                                          "to": "ses_01JC8Z9LOC",
                                          "excerpt": "Je propose de séparer la file d’envoi du reste, pour la tester seule.",
                                          "at": 1794019910000
                                        },
                                        {
                                          "from": "ses_01JC8Z9LOC",
                                          "to": "ses_01JC8Z3KAT",
                                          "excerpt": "D’accord sur le principe, mais gardons une seule interface publique.",
                                          "at": 1794019955000
                                        },
                                        {
                                          "from": "ses_01JC8Z3KAT",
                                          "to": "ses_01JC8Z9LOC",
                                          "excerpt": "Une interface publique, deux modules internes : c’est noté.",
                                          "at": 1794019995000
                                        }
                                      ],
                         "summary": null,
                         "createdAt": 1794019880000,
                         "endedAt": null
                       }
          }
}
```

</details>

#### `meeting.removed`

Meeting removed: a new meeting replaces the last finished one, or end of the simulation.

Audience: everyone.

```ts
type Data = {
  // Meeting.
  meetingId: MeetingId;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40155,
  "at": 1794020000150,
  "event": "meeting.removed",
  "data": {"meetingId":"mtg_01JC95MEET"}
}
```

#### `usage.updated`

Usage and counters. Merged over 500 ms.

Audience: everyone.

```ts
type Data = {
  // Full usage.
  usage: Usage;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40159,
  "at": 1794020000190,
  "event": "usage.updated",
  "data": {
            "usage": {
                       "asOf": 1794020000000,
                       "counters": {
                                     "sessions": 6,
                                     "working": 3,
                                     "tool": 1,
                                     "waiting": 1,
                                     "idle": 0,
                                     "onBreak": 1,
                                     "done": 0,
                                     "error": 0,
                                     "stopped": 0,
                                     "unknown": 1
                                   },
                       "tokens": {"input":412000,"output":58120,"cacheRead":2100000,"cacheWrite":90000},
                       "cost": {"usd":3.87,"estimated":true},
                       "limits": []
                     }
          }
}
```

#### `quota.updated`

The quota of a provider changed: emitted only when its windows change.

Audience: everyone.

```ts
type Data = {
  // Full state of the provider.
  provider: QuotaProvider;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40160,
  "at": 1794020000200,
  "event": "quota.updated",
  "data": {
            "provider": {
                          "provider": "claude",
                          "availability": "known",
                          "state": "near_limit",
                          "source": "statusline",
                          "updatedAt": 1794020000000,
                          "windows": [
                                       {
                                         "id": "five_hour",
                                         "durationMinutes": 300,
                                         "percentUsed": 35,
                                         "resetsAt": 1794028040000,
                                         "status": "ok"
                                       },
                                       {
                                         "id": "seven_day",
                                         "durationMinutes": 10080,
                                         "percentUsed": null,
                                         "resetsAt": 1794320000000,
                                         "status": "warning"
                                       }
                                     ]
                        }
          }
}
```

#### `adapter.updated`

State of a source.

Audience: everyone.

```ts
type Data = {
  // Source.
  adapter: Adapter;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40162,
  "at": 1794020000220,
  "event": "adapter.updated",
  "data": {
            "adapter": {
                         "id": "discussion",
                         "state": "active",
                         "experimental": false,
                         "testedForReal": false,
                         "reason": {"code":"adapter.connectors_untested","text":"Connecteurs non testés"},
                         "version": null
                       }
          }
}
```
<!-- /gen -->

### Permissions and gestures

<!-- gen:events native -->
#### `permission.requested`

New permission request, as a summary. The full request goes out on the decision channel.

Audience: everyone.

```ts
type Data = {
  // Summary.
  permission: PermissionSummary;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40156,
  "at": 1794020000160,
  "event": "permission.requested",
  "data": {
            "permission": {
                            "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                            "sessionId": "ses_01JC8Z9LOC",
                            "subagentId": null,
                            "state": "pending",
                            "toolName": "Bash",
                            "toolLabel": "Terminal",
                            "icon": "terminal",
                            "mcpServer": null,
                            "summary": "npm run build",
                            "risk": "risky",
                            "requestedAt": 1794019988000,
                            "expiresAt": 1794020108000,
                            "resolvedAt": null,
                            "resolvedBy": null,
                            "decidable": {
                                           "allowed": true,
                                           "modes": ["native_surface"],
                                           "reason": {
                                                       "code": "cap.approve.surface",
                                                       "text": "La décision se prend sur la surface native. La demande normale reste active dans le terminal : la première réponse gagne."
                                                     }
                                         }
                          }
          }
}
```

#### `permission.resolved`

Request settled, withdrawn or expired, including outside Shelltown. The first to answer wins: a "Yes" in the terminal does not notify the hook, the engine deduces it from `status` and from what follows in the session.

Audience: everyone.

```ts
type Data = {
  // Final summary, or `unknown` while waiting to know.
  permission: PermissionSummary;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40157,
  "at": 1794020000170,
  "event": "permission.resolved",
  "data": {
            "permission": {
                            "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                            "sessionId": "ses_01JC8Z9LOC",
                            "subagentId": null,
                            "state": "allowed",
                            "toolName": "Bash",
                            "toolLabel": "Terminal",
                            "icon": "terminal",
                            "mcpServer": null,
                            "summary": "npm run build",
                            "risk": "risky",
                            "requestedAt": 1794019988000,
                            "expiresAt": 1794020108000,
                            "resolvedAt": 1794020003000,
                            "resolvedBy": "native_surface",
                            "decidable": {
                                           "allowed": false,
                                           "modes": [],
                                           "reason": {"code":"cap.approve.resolved","text":"Déjà réglée"}
                                         }
                          }
          }
}
```

#### `gesture.updated`

Native gesture created or changed state.

Audience: everyone.

```ts
type Data = {
  // State.
  gesture: GestureStatus;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40158,
  "at": 1794020000180,
  "event": "gesture.updated",
  "actor": {"kind":"principal","principalId":"prn_local","connectionId":"con_01JC8ZHOST"},
  "data": {
            "gesture": {
                         "id": "ges_01JC91FOLD",
                         "kind": "folder_pick",
                         "state": "confirmed",
                         "label": {
                                    "code": "gesture.folder_pick",
                                    "text": "Choisir un dossier sur la surface native"
                                  },
                         "sessionId": null,
                         "projectId": null,
                         "requestedBy": {
                                          "kind": "principal",
                                          "principalId": "prn_local",
                                          "connectionId": "con_01JC8ZHOST"
                                        },
                         "createdAt": 1794020000000,
                         "expiresAt": 1794020300000,
                         "resolvedAt": 1794020004000
                       }
          }
}
```

#### `protection.updated`

State of the hook. `tampered`: to be shown clearly.

Audience: everyone.

```ts
type Data = {
  // State.
  protection: Protection;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40163,
  "at": 1794020000230,
  "event": "protection.updated",
  "data": {
            "protection": {
                            "state": "tampered",
                            "reason": {
                                        "code": "protection.tampered",
                                        "text": "Protection inactive : l'entrée du hook a changé dans les réglages"
                                      },
                            "checkedAt": 1794020000000
                          }
          }
}
```
<!-- /gen -->

### Settings

<!-- gen:events settings -->
#### `settings.updated`

Settings changed.

Audience: everyone for `engine`, the connections of the principal for `principal`.

```ts
type Data = {
  // Scope.
  scope: "engine" | "principal";
  // Keys changed.
  values: Settings;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40164,
  "at": 1794020000240,
  "event": "settings.updated",
  "actor": {"kind":"principal","principalId":"prn_local","connectionId":"con_01JC8ZHOST"},
  "data": {"scope":"principal","values":{"sound.enabled":true}}
}
```

#### `mcp.notice`

An agent changed a comfort setting through Shelltown's MCP server (its `settings.updated` follows: the page applies the value this event carries and never writes it back, so every `settings.set` of a comfort setting is the person's own choice), or suggests the guided tour or the demo. The page composes the notice itself from the setting's name, the validated value and `agent`, never from a text the agent wrote: a change offers Undo (the page's own settings write of `previous`), a suggestion offers a button that starts it. Nothing starts by itself.

Audience: connections of the principal.

```ts
type Data = {
  // Who acted.
  agent: McpAgent;
  // What happened.
  kind: "changed" | "suggested";
  // `changed`: the setting, one of the comfort allow-list.
  key: string | null;
  // `changed`: the new value, validated. Null otherwise.
  value: unknown;
  // `changed`: the value before the first change of this burst on this setting (agent changes no more than two minutes apart, none by the person in between), for Undo. Null otherwise.
  previous: unknown;
  // `suggested`: what the agent suggests.
  suggestion: "tour" | "demo" | null;
  // When.
  at: Timestamp;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40168,
  "at": 1794020000280,
  "event": "mcp.notice",
  "data": {
            "agent": "claude_code",
            "kind": "changed",
            "key": "ui.ambiance",
            "value": "nuit",
            "previous": "auto",
            "suggestion": null,
            "at": 1794020000000
          }
}
```

#### `mcp.updated`

Shelltown's MCP server and the CLIs: a read of their configuration ended with a change, or the command a confirmed `mcp.connect` gesture ran ended.

Audience: everyone.

```ts
type Data = {
  // State.
  status: McpStatus;
  // The command a confirmed gesture ran, when this event follows one.
  result: {
    // CLI.
    agent: "claude" | "codex";
    // Action.
    action: "connect" | "disconnect" | "reconnect";
    // The CLI succeeded.
    ok: boolean;
    // Why it failed.
    reason: Label | null;
  } | null;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40169,
  "at": 1794020000290,
  "event": "mcp.updated",
  "data": {
            "status": {
                        "claude": {
                                    "enabled": true,
                                    "found": true,
                                    "connected": "yes",
                                    "reading": false,
                                    "allowed": true,
                                    "running": false,
                                    "last": {"action":"connect","ok":true,"reason":null,"at":1794020000000},
                                    "setup": true
                                  },
                        "codex": {
                                   "enabled": true,
                                   "found": true,
                                   "connected": "no",
                                   "reading": false,
                                   "allowed": false,
                                   "running": false,
                                   "last": null,
                                   "setup": true
                                 }
                      },
            "result": {"agent":"claude","action":"connect","ok":true,"reason":null}
          }
}
```
<!-- /gen -->

### Conversation

<!-- gen:events transcript -->
#### `message.upserted`

Message created or modified. Always the full message, and the `complete` version prevails. `Message.rev` is the `seq` of this event.

Audience: subscribers of the session.

```ts
type Data = {
  // Session.
  sessionId: SessionId;
  // Full message.
  message: Message;
};
```

Example:

<details><summary>`examples/client.evt.message.upserted.json` : 240 lines</summary>

```json
{
  "type": "event",
  "seq": 40120,
  "at": 1794020000270,
  "event": "message.upserted",
  "data": {
            "sessionId": "ses_01JC8Z3KAT",
            "message": {
                         "id": "msg_01JC93A002",
                         "sessionId": "ses_01JC8Z3KAT",
                         "rev": 40120,
                         "ordinal": 84,
                         "role": "assistant",
                         "origin": "model",
                         "author": {"kind":"agent","principalId":null,"label":null},
                         "subagentId": null,
                         "createdAt": 1794019942000,
                         "completedAt": 1794019960000,
                         "status": "complete",
                         "delivery": null,
                         "model": "claude-haiku-4-5-20251001",
                         "usage": {"input":3101,"output":280,"cacheRead":44000,"cacheWrite":0},
                         "redactions": 1,
                         "blocks": [
                                     {
                                       "kind": "thinking",
                                       "text": "The tests have to run before the diff is shown."
                                     },
                                     {
                                       "kind": "text",
                                       "format": "markdown",
                                       "text": "The tests pass. Here is the **diff**:\n\n```rust\nlet cache = Cache::new();\n```\n\nThe key `[secret masked]` was not modified.",
                                       "truncated": false,
                                       "fullMedia": null
                                     },
                                     {
                                       "kind": "tool",
                                       "toolUseId": "toolu_01ABCDEF",
                                       "toolId": "tol_bash",
                                       "name": "Bash",
                                       "label": "Terminal",
                                       "icon": "terminal",
                                       "mcpServer": null,
                                       "status": "done",
                                       "startedAt": 1794019948000,
                                       "endedAt": 1794019956000,
                                       "durationMs": 8000,
                                       "outputTiming": "live",
                                       "input": {
                                                  "summary": "Lance les tests",
                                                  "blocks": [
                                                              {
                                                                "kind": "code",
                                                                "language": "shell",
                                                                "text": "npm test",
                                                                "path": null,
                                                                "truncated": false,
                                                                "fullMedia": null
                                                              }
                                                            ]
                                                },
                                       "result": {
                                                   "isError": false,
                                                   "summary": "42 tests réussis",
                                                   "exitCode": 0,
                                                   "interrupted": false,
                                                   "blocks": [
                                                               {
                                                                 "kind": "code",
                                                                 "language": null,
                                                                 "text": "PASS cache.test.ts\nTests: 42 passed",
                                                                 "path": null,
                                                                 "truncated": true,
                                                                 "fullMedia": {
                                                                                "id": "med_01JC92OUT0",
                                                                                "mime": "text/plain",
                                                                                "size": 268114,
                                                                                "sha256": null,
                                                                                "name": "sortie.txt",
                                                                                "origin": "tool_result",
                                                                                "expiresAt": null
                                                                              }
                                                               }
                                                             ],
                                                   "truncated": true,
                                                   "fullMedia": {
                                                                  "id": "med_01JC92OUT0",
                                                                  "mime": "text/plain",
                                                                  "size": 268114,
                                                                  "sha256": null,
                                                                  "name": "sortie.txt",
                                                                  "origin": "tool_result",
                                                                  "expiresAt": null
                                                                }
                                                 }
                                     },
                                     {
                                       "kind": "tool",
                                       "toolUseId": "toolu_01GHIJKL",
                                       "toolId": "tol_edit",
                                       "name": "Edit",
                                       "label": "Modification de fichier",
                                       "icon": "file-edit",
                                       "mcpServer": null,
                                       "status": "done",
                                       "startedAt": 1794019957000,
                                       "endedAt": 1794019957100,
                                       "durationMs": 100,
                                       "outputTiming": "final_only",
                                       "input": {
                                                  "summary": "moteur/src/cache.rs",
                                                  "blocks": [
                                                              {
                                                                "kind": "diff",
                                                                "path": {
                                                                          "display": "moteur/src/cache.rs",
                                                                          "scope": "project",
                                                                          "ref": "pth_01ABC"
                                                                        },
                                                                "change": "modify",
                                                                "language": "rust",
                                                                "added": 1,
                                                                "removed": 1,
                                                                "binary": false,
                                                                "hunks": [
                                                                           {
                                                                             "oldStart": 12,
                                                                             "oldLines": 3,
                                                                             "newStart": 12,
                                                                             "newLines": 3,
                                                                             "lines": [
                                                                                        " fn taille() -> usize {",
                                                                                        "-    64",
                                                                                        "+    128",
                                                                                        " }"
                                                                                      ]
                                                                           }
                                                                         ],
                                                                "truncated": false,
                                                                "fullMedia": null
                                                              }
                                                            ]
                                                },
                                       "result": {
                                                   "isError": false,
                                                   "summary": null,
                                                   "exitCode": null,
                                                   "interrupted": false,
                                                   "blocks": [],
                                                   "truncated": false,
                                                   "fullMedia": null
                                                 }
                                     },
                                     {
                                       "kind": "image",
                                       "state": "available",
                                       "media": {
                                                  "id": "med_01JC92IMG0",
                                                  "mime": "image/png",
                                                  "size": 48213,
                                                  "sha256": null,
                                                  "name": "capture.png",
                                                  "width": 1280,
                                                  "height": 720,
                                                  "origin": "transcript_inline",
                                                  "expiresAt": null
                                                },
                                       "alt": "Capture du résultat",
                                       "remoteHost": null
                                     },
                                     {
                                       "kind": "image",
                                       "state": "blocked_remote",
                                       "media": null,
                                       "alt": "Schéma",
                                       "remoteHost": "images.example.com"
                                     },
                                     {
                                       "kind": "file",
                                       "state": "available",
                                       "name": "sortie.txt",
                                       "media": {
                                                  "id": "med_01JC92OUT0",
                                                  "mime": "text/plain",
                                                  "size": 268114,
                                                  "sha256": null,
                                                  "name": "sortie.txt",
                                                  "origin": "tool_result",
                                                  "expiresAt": null
                                                },
                                       "path": null
                                     },
                                     {
                                       "kind": "permission",
                                       "permission": {
                                                       "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
                                                       "sessionId": "ses_01JC8Z9LOC",
                                                       "subagentId": null,
                                                       "state": "pending",
                                                       "toolName": "Bash",
                                                       "toolLabel": "Terminal",
                                                       "icon": "terminal",
                                                       "mcpServer": null,
                                                       "summary": "npm run build",
                                                       "risk": "risky",
                                                       "requestedAt": 1794019988000,
                                                       "expiresAt": 1794020108000,
                                                       "resolvedAt": null,
                                                       "resolvedBy": null,
                                                       "decidable": {
                                                                      "allowed": true,
                                                                      "modes": ["native_surface"],
                                                                      "reason": {
                                                                                  "code": "cap.approve.surface",
                                                                                  "text": "La décision se prend sur la surface native. La demande normale reste active dans le terminal : la première réponse gagne."
                                                                                }
                                                                    }
                                                     }
                                     },
                                     {
                                       "kind": "notice",
                                       "level": "info",
                                       "label": {
                                                  "code": "notice.compact_boundary",
                                                  "text": "Conversation résumée : 6 107 jetons ramenés à 1 330",
                                                  "params": {"pre":6107,"post":1330}
                                                }
                                     },
                                     {
                                       "kind": "unsupported",
                                       "sourceType": "server_tool_use",
                                       "label": {
                                                  "code": "block.unsupported",
                                                  "text": "Contenu non pris en charge"
                                                }
                                     }
                                   ]
                       }
          }
}
```

</details>
<!-- /gen -->

### Demo and synchronisation

<!-- gen:events misc -->
#### `demo.updated`

Demo mode starts or stops.

Audience: everyone.

```ts
type Data = {
  // State.
  demo: DemoStatus;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40165,
  "at": 1794020000250,
  "event": "demo.updated",
  "actor": {"kind":"principal","principalId":"prn_local","connectionId":"con_01JC8ZHOST"},
  "data": {"demo":{"active":true,"scenario":"load-100-30","seed":42,"speed":1,"startedAt":1794020000000}}
}
```

#### `sync.reset`

The connection is too far behind. A `snapshot` follows right away, then `synced`. The client replaces its whole model.

Audience: the connection concerned.

```ts
type Data = {
  // Reason.
  reason: Label;
};
```

Example:

```json
{
  "type": "event",
  "seq": 40166,
  "at": 1794020000260,
  "event": "sync.reset",
  "data": {"reason":{"code":"sync.overflow","text":"Trop de retard : nouvel instantané"}}
}
```
<!-- /gen -->

## 11. Ephemeral streams

Form: `{"type":"stream","stream":…,"data":…}`. No `seq`, no replay: these frames are too numerous, or only make sense at the moment they are sent.

There is no streaming of a message: the conversation is drawn by the CLI in its terminal (`terminal.frame`). The messages Shelltown
reads from the transcript (or the rollout) arrive whole, line by line, through `message.upserted`.

<!-- gen:streams -->
#### `journal.entry`

Line of the raw journal created or updated. Ephemeral and without `seq`: a loss is recovered through `journal.subscribe`.

Audience: subscribers of the session journal.

```ts
type Data = {
  // Session.
  sessionId: SessionId;
  // Full line.
  entry: JournalEntry;
};
```

Example:

```json
{
  "type": "stream",
  "stream": "journal.entry",
  "data": {
            "sessionId": "ses_01JC8Z3KAT",
            "entry": {
                       "id": 2,
                       "at": 1794020000000,
                       "kind": "tool",
                       "title": "Bash",
                       "status": "done",
                       "input": "npm test",
                       "output": "Tests: 42 passed",
                       "durationMs": 4120
                     }
          }
}
```

#### `terminal.frame`

Frame of the terminal screen. `screen`: bytes for the emulator, base64, cleaned by the engine: colours, cursor movement, erasing, scrolling and the modes a TUI needs (alternate screen, mouse, focus, bracketed paste) are kept; OSC, DCS, APC, PM and SOS (clipboard, title, links), window operations, every query a terminal answers, and control characters other than line feed, carriage return, tab and backspace are removed. The emulator must still run with automatic replies, clipboard, link opening and title off.

Audience: subscriber of the screen.

```ts
type Data = {
  // Subscription.
  subscriptionId: SubscriptionId;
  // Number within this subscription.
  n: number;
  // Nature. `closed`: the CLI ended or the session went away; the subscription is over. `stale`: the connection was hidden or stalled while the screen changed and nothing was sent; the view subscribes again to draw it. Sent once, when the connection is back, and only if something was withheld.
  kind: "screen" | "closed" | "stale";
  // Encoding of `data`, for `screen`.
  encoding?: "base64";
  // Content, for `screen`.
  data?: string;
  // For `closed`.
  notice?: Label;
};
```

Example:

```json
{
  "type": "stream",
  "stream": "terminal.frame",
  "data": {
            "subscriptionId": "sub_01JC95TERM",
            "n": 12,
            "kind": "screen",
            "encoding": "base64",
            "data": "G1szMm1UZXN0czogNDIgcGFzc2VkG1swbQ0K"
          }
}
```

#### `shell.closed`

A shell of the tools' dock ended: it exited, its tab was closed (`shell.close`) or the engine stopped. Its tab goes; a screen still open on it also got its `closed` frame.

Audience: the connection that opened the shell.

```ts
type Data = {
  // The shell.
  shellId: ShellId;
};
```

Example:

```json
{"type":"stream","stream":"shell.closed","data":{"shellId":"shl_01JC96SHEL"}}
```

#### `ui.focus`

Request to bring a session to the screen, coming from a button of the native surface. Ephemeral: a reconnection does not replay it. The helper activates Shelltown, then the host orders its window: `NSApp.activate()` in the host fails silently.

Audience: local connections.

```ts
type Data = {
  // Session to open.
  sessionId: SessionId;
};
```

Example:

```json
{"type":"stream","stream":"ui.focus","data":{"sessionId":"ses_01JC8Z9LOC"}}
```
<!-- /gen -->

## 12. Media

The engine serves all media. A client never receives a path to open.

- **Reading on any transport:** `media.get`, in chunks, in Base64.
- **Display:** the main frame receives the bytes and creates a `blob:`, the only image source allowed to the panel frame (`img-src blob:`, `native/Host/ResourcePolicy.swift`). The conversation content thus stays without access to the bridge or to the scheme.
- **Transport option:** `welcome.media.urlTemplate` is null in v1. A future remote transport will be able to put a short-lived signed URL there, with `{id}`.
- **Types served:** `welcome.media.allowedMimes`, on an allowlist. **No SVG, no HTML**: they can carry script. The type comes from checking the content, never from the file name or the transcript.
- **Where a media can come from:** an inline image in a transcript (`transcript_inline`), an attachment (`attachment`), a full output kept by the session (`tool_result`, `<session>/tool-results/<id>.txt`), or a production of the engine (`generated`). **A path read from a transcript never creates a media**: otherwise a booby-trapped transcript could read any file. The image then stays `blocked_scope`.
- **Remote image:** never loaded automatically. The block carries `blocked_remote` and the real host.
- **Secrets:** the text served as `text/plain` is masked like the rest.
- **Identifiers:** unguessable, with a bounded lifetime for attachments, and checked against the principal.
- **Sending:** `media.put`, in chunks. The client reads the file itself (drag and drop, paste) and sends only bytes. For a hosted Claude Code, the engine writes each image (private, named by its hash) in the session's attachments folder, given to the CLI with `--add-dir`, and pastes its path after the text: Claude Code reads a pasted image path as an image (tested against the fake terminal of `engine/shelltown-engine/tests/hosted.rs`). Only images are accepted; Codex takes none from Shelltown.
- **File references:** `PathRef.ref` is used only with `fs.reveal`. It is the only way to reach a local path.

## 13. Decision channel (native helper)

This channel exists only for `Shelltown Notch.app`. It inherits a descriptor at its creation: nothing on disk, nothing to guess, and no other process has access to it. The web view has no access to it, even if compromised.

**Strict reading.** The engine refuses any frame that contains an unforeseen field. This is the opposite of the client channel, and it is deliberate.

**Peer checked, even here.** The engine checks its peer before any read, then after each one, and the request identifier, random and single-use, serves as a challenge. Otherwise, an engine launched by an attacker would accept a socket inherited from them.

**A single strict reader, in the engine.** It is the one that reads `tool_input` and produces `fields`. The helper receives this typed display model and never parses `tool_input`. Two parsers would give two truths. Duplicate keys, lone surrogates, excessive depth or size, unknown shape or tool: no decision, hence the normal request.

### Flow

```
agent/hook        engine                    native helper          web client
   │                │                           │                      │
   │─ hook.permission ▶│  strict reader          │                      │
   │                │── decision.request ──────▶│ queues or shows      │
   │                │── permission.requested ─────────────────────────▶│ summary
   │                │◀─ decision.ack (≤ 500 ms) ─│                      │
   │◀─ hook.ack ────│                           │                      │
   │                │                           │ all displayed, arming
   │                │                           │ hardware input       │
   │                │◀─ decision.submit ────────│ behavior + fingerprint
   │                │  checks identifier,       │                      │
   │                │  fingerprint, rate, delay │                      │
   │◀─ hook.verdict ─│── decision.result ───────▶│ character reaction   │
   │                │── permission.resolved ──────────────────────────▶│
   ▼ hookSpecificOutput.decision.behavior
```

### The first answer wins

The normal request of the terminal is displayed **as soon as the hook starts** and stays active while it waits (tested). A decision from Shelltown and an answer in the terminal are therefore in competition:

| What happens | What the engine sees | Frame to the helper | State |
|---|---|---|---|
| "No" in the terminal | The hook receives SIGTERM right away: `hook.withdraw` | `decision.withdrawn`, `answered_elsewhere` | `withdrawn`, then `denied` when the transcript confirms it (`toolDenialKind`) |
| "Yes" in the terminal | Nothing on the hook. `status` leaves `waiting` in under 50 ms (`~/.claude/sessions/<pid>.json`) | `decision.withdrawn`, `answered_elsewhere` | `unknown`, then `allowed` when the tool runs |
| Hook delay exceeded | SIGTERM: `hook.withdraw`, and the engine knows the delay | `decision.withdrawn`, `hook_timeout` | `expired` |
| Another hook of the person decides first | Our hook receives SIGTERM: `hook.withdraw`. Who decided stays unknown | `decision.withdrawn`, `answered_elsewhere` | `unknown`, then `allowed` if `PostToolUse` arrives on the same input |
| Late click in the notch | Request already settled | `decision.result`, `already_resolved` | Unchanged |

A late click cannot do any harm: the output of an old hook is ignored by the source (tested). The helper refuses it anyway, so as not to lie.

**One path.** A hosted Claude Code receives Shelltown's hook through `--settings` (or the person's own entry, when the user settings carry it): the hook is the only way a permission reaches the notch.

### What goes to the source

- **Hook:** `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}`, or `deny` with a fixed text from the binary. Never `updatedInput`: the test confirms that a rewritten command goes out without a request. Never `updatedPermissions`: they would create a durable rule. Never `onFailure: "block"`.
- **Codex:** nothing. A Codex approval is answered by the person in Codex's own terminal; Shelltown decides none.

### Fingerprint of what is displayed

Each decision is bound to a request identifier and to the fingerprint of what is shown. It is a chain:

1. Hook: `H`, SHA-256 of its standard input.
2. Engine: display model, fingerprint `F`, random 128-bit identifier.
3. Helper: recomputes `F` on what it received and displayed. `decision.ack` carries it at receipt, `decision.submit` at the moment of the click.
4. Engine: checks the identifier is still open and `F`. If it differs: `fingerprint_mismatch`, the helper displays again and the arming delay restarts.
5. Hook: checks its challenge and `H` in `hook.verdict`, then writes one of the two constant strings.

**Algorithm `sha256-jcs-v1`:** SHA-256 in lowercase hexadecimal, over the UTF-8 bytes of the JCS canonical form (RFC 8785) of this object:

```ts
{
  v: 1,
  kind: "permission",
  id: PermissionId,
  sessionId: SessionId,
  channel: string,
  agent: { subagentId: string | null, subagentType: string | null },
  tool: { name: string, mcpServer: string | null, mcpTool: string | null },
  cwd: string,
  permissionMode: PermissionMode | null,
  fields: { path: string, type: string, value: string }[]   // in displayed order
}
```

For a gesture: `{ v: 1, kind: "gesture", id, gestureKind, fields }`. The labels and the alerts do not enter the fingerprint, so that it does not depend on the language. The numbers of `tool_input` are strings there, so JCS never has to round.

Test vector, taken from `examples/decision.request.json`. Rust and Swift must find this value:

<!-- gen:fingerprint-vector -->
```json
{
  "v": 1,
  "kind": "permission",
  "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
  "sessionId": "ses_01JC8Z9LOC",
  "channel": "hook",
  "agent": {"subagentId":null,"subagentType":null},
  "tool": {"name":"Bash","mcpServer":null,"mcpTool":null},
  "cwd": "/Users/example/projets/atlas",
  "permissionMode": "manual",
  "fields": [
              {"path":"command","type":"string","value":"npm run build && rm -rf dist/\\u{202E}gpj.exe"},
              {"path":"description","type":"string","value":"Reconstruit le projet"},
              {"path":"dangerouslyDisableSandbox","type":"boolean","value":"true"},
              {"path":"timeout","type":"number","value":"120000"}
            ]
}
```

Canonical form (JCS), on one line:

```text
{"agent":{"subagentId":null,"subagentType":null},"channel":"hook","cwd":"/Users/example/projets/atlas","fields":[{"path":"command","type":"string","value":"npm run build && rm -rf dist/\\u{202E}gpj.exe"},{"path":"description","type":"string","value":"Reconstruit le projet"},{"path":"dangerouslyDisableSandbox","type":"boolean","value":"true"},{"path":"timeout","type":"number","value":"120000"}],"id":"prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48","kind":"permission","permissionMode":"manual","sessionId":"ses_01JC8Z9LOC","tool":{"mcpServer":null,"mcpTool":null,"name":"Bash"},"v":1}
```

Expected SHA-256: `5bd78b81d7556546aabec05c6607ac994ab7391de9e59c27a50d8d5231d918af`
<!-- /gen -->

### Engine checks on `decision.submit`

1. The frame comes from the descriptor of the helper. Any unknown field: refusal.
2. `permissionId` exists and is still pending.
3. `fingerprint` equals that of the current request.
4. The delay has not passed. A `can_use_tool` without its own delay receives the delay of the engine.
5. Rate limit per session (`rateLimit` of `decision.welcome`).
6. `allow`: `analysis.action` different from `normal_prompt`. `evidence.fullyDisplayed` is recorded in the decision log, never required: the buttons stay in view and the person decides without scrolling.
7. `allow`: `evidence.input` is `hardware`, or `test_build` in the test build only. Without a hardware witness, Accept stays inactive, while Deny and "Open the terminal" remain possible (`unverified`).
8. The `decision.submit` frame is single-use for an identifier.
9. Local log of the decision: time, session, tool, fingerprint, `behavior`, result. Never `tool_input` or any secret.

### Helper checks before sending

They are not part of the protocol, but it depends on them: `NSView` button, never `NSButton`, `accessibilityPerformPress()` false, source pid 0 and source state 1 on press and release, no active interception, IOHID witness, session unlocked, arming delay elapsed, delay re-armed at each change or queue advance, no window above the panel. No "always allow", no global keyboard shortcut. **These checks have been exercised only in refusal: no real click has been tested.**

### Questions

An open question is not a decision, and the notch shows none: an `AskUserQuestion`, a Codex approval or a trust question is
answered in the CLI's own dialog, in its terminal. The engine reads that screen (`TerminalInfo.screen: dialog`) and the session
shows as waiting (`waiting_permission`, reason `state.terminal_dialog`). The `PermissionRequest` hook of an `AskUserQuestion` is not
an approval: the strict reader refuses its shape and the hook answers nothing, so the CLI keeps its own dialog.

The keys that answer it are the person's: at a `dialog` screen, under a running turn and on a screen the detectors do not
recognise, the engine writes a `terminal.input` only within 1 s of an input the native host saw AppKit deliver to the page (a key
from any source, text the input system inserted, a menu or Services action), announced on its own connection (`host.input`). A
page's script alone is refused (`cap.terminal.unattested`).

### Frames

<!-- gen:types DisplayField Fingerprint PermissionRequest InputEvidence GestureRequest -->
```ts
// A field displayed on the native surface. All the fields of `tool_input` are there, flattened. Nothing is masked or cut. Control characters and formatting Unicode made visible (`\u{202E}`). Numbers go through as strings, so that the fingerprint does not depend on rounding.
interface DisplayField {
  // Path of the field, for example `edits[0].old_string`.
  path: string;
  // Type in the source.
  type: "string" | "number" | "boolean" | "null" | "empty_object" | "empty_array";
  // Neutralised value.
  value: string;
  // Alert or detail: `dangerouslyDisableSandbox`, or "said by the agent" for `description`.
  flagged: Label | null;
}

// Fingerprint of what is displayed. Exact definition in the Fingerprint section.
interface Fingerprint {
  // Algorithm.
  algo: "sha256-jcs-v1";
  // Value.
  value: Hex64;
}

// The **full** request, for the native surface only. It contains the absolute folder and the unmasked input: it never leaves this channel.
interface PermissionRequest {
  // Identifier.
  id: PermissionId;
  // Who asks.
  session: {
    // Session.
    id: SessionId;
    // Name of the agent.
    title: string | null;
    // Source.
    source: SessionSource;
    // Project.
    projectName: string | null;
    // Branch.
    branch: string | null;
    // For the character that comes out of the notch.
    appearanceSeed: number;
  };
  // Where the request came through. `hook`: no `tool_use_id`. `terminal`: a question the CLI asks in its own terminal, which no hook announces (a Codex approval or question): shown for the person to see and withdrawn once answered; it is answered in the terminal only, and the notch decides nothing (Accept and Refuse inactive, `analysis.action` `normal_prompt`).
  channel: "hook" | "codex_hook" | "simulation" | "terminal";
  // Requesting subagent.
  agent: {
    // `agent_id`.
    subagentId: string | null;
    // `agent_type`.
    subagentType: string | null;
  };
  // Tool.
  tool: {
    // Exact name.
    name: string;
    // Name given by the source.
    displayName: string | null;
    // MCP server.
    mcpServer: string | null;
    // MCP tool.
    mcpTool: string | null;
  };
  // **Absolute** folder. The only exception in the protocol.
  cwd: string;
  // Mode.
  permissionMode: PermissionMode | null;
  // Null through the hook, present through `can_use_tool`.
  toolUseId: string | null;
  // To link the request to `PreToolUse`.
  promptId: string | null;
  // Text from the source, neutralised.
  decisionReason: string | null;
  // All of `tool_input`, flattened, in a stable order.
  fields: DisplayField[];
  // Strict analysis.
  analysis: {
    // Class from the strict reader.
    class: "simple" | "risky" | "unknown_shape";
    // `one_click`: allowlist only. `detail_view`: detailed view mandatory. `normal_prompt`: Accept inactive, back to the normal request.
    action: "one_click" | "detail_view" | "normal_prompt";
    // Why: interpreter, chaining, unknown MCP tool, unknown shape…
    reasons: Label[];
  };
  // Signed `claude` parent and known session. False: "origin not verified" badge, and `analysis.action` is never `one_click`.
  originVerified: boolean;
  // Can the agent simulate inputs? Proposal not tested in a hook.
  agentCanSynthesizeInput: boolean | null;
  // Fingerprint of this request.
  fingerprint: Fingerprint;
  // Start.
  requestedAt: Timestamp;
  // End of the delay. Null: `can_use_tool` waits without limit on the source side, the engine can withdraw the request.
  expiresAt: Timestamp | null;
  // Delay before Accept is active, re-armed at each change or queue advance.
  armDelayMs: DurationMs;
}

// What the surface attests. The engine records it in its decision log; `fullyDisplayed` is never required (the buttons stay in view, the person decides without scrolling).
interface InputEvidence {
  // `hardware`: input proven by the filter. `unverified`: witness absent, allowed for `deny` and `cancel` only. `test_build`: test build only, refused by the final build.
  input: "hardware" | "unverified" | "test_build";
  // Time elapsed since the last arming.
  armedMs: DurationMs;
  // Everything was displayed.
  fullyDisplayed: boolean;
}

// Full native gesture, for the native surface only.
interface GestureRequest {
  // Identifier.
  id: GestureId;
  // Nature.
  kind: GestureKind;
  // Title.
  title: Label;
  // Explanation.
  body: Label | null;
  // Everything that will be applied: instruction, folder, tools, exact settings change.
  fields: DisplayField[];
  // Text of the confirmation button.
  confirmLabel: Label;
  // Text of the cancel button.
  cancelLabel: Label;
  // Opens a system picker: a text file for file_pick, a folder otherwise.
  folderPick: boolean;
  // Fingerprint.
  fingerprint: Fingerprint;
  // Expiry.
  expiresAt: Timestamp | null;
  // Delay before activation.
  armDelayMs: DurationMs;
}
```
<!-- /gen -->

<!-- gen:decision-frames decision.hello decision.welcome decision.settings decision.sound decision.request decision.ack decision.submit decision.result decision.withdrawn surface.show surface.openSession surface.openTerminal gesture.request gesture.submit gesture.result gesture.withdrawn -->
#### `decision.hello`

First frame of the decision channel. The engine accepts it only on the inherited descriptor of the native helper (`--notch-fd`).

Direction: native helper → engine.

```ts
type Frame = {
  // Frame type.
  type: "decision.hello";
  // Version.
  protocol: {
    // Major version.
    major: number;
    // Minor version.
    minor: number;
  };
  // Native helper.
  helper: {
    // Version.
    version: string;
    // `test`: hardware input filter disabled at compile time.
    build: "final" | "test";
    // IOHID witness. Without it, Accept is inactive.
    hardwareWitness: "granted" | "denied" | "unknown";
  };
  // Language.
  locale: string;
};
```

Example:

```json
{
  "type": "decision.hello",
  "protocol": {"major":1,"minor":0},
  "helper": {"version":"0.1.0","build":"final","hardwareWitness":"granted"},
  "locale": "fr"
}
```

#### `decision.welcome`

The engine accepts. It then sends back all the pending requests and gestures: a relaunched helper loses nothing.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "decision.welcome";
  // Version.
  protocol: {
    // Major version.
    major: number;
    // Minor version.
    minor: number;
  };
  // Clock.
  serverTime: Timestamp;
  // Requests and gestures that will follow.
  pending: number;
  // Rate limit per session.
  rateLimit: {
    // Decisions per session.
    perSession: number;
    // Window.
    windowMs: DurationMs;
  };
};
```

Example:

```json
{
  "type": "decision.welcome",
  "protocol": {"major":1,"minor":0},
  "serverTime": 1794020000000,
  "pending": 1,
  "rateLimit": {"perSession":6,"windowMs":10000}
}
```

#### `decision.settings`

User settings useful to the helper: the sound of the notch chime (off by default), the language of the notch texts and the screens the notch opens on. Sent right after `decision.welcome`, then at each change. Carries no conversation data.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "decision.settings";
  // Sound.
  sound: {
    // Sound enabled.
    enabled: boolean;
    // Volume, from 0 to 1.
    volume: number;
    // Requests enabled. Missing on an older engine: true.
    needsYou?: boolean;
    // Finished cues enabled. Missing on an older engine: true.
    finished?: boolean;
    // Interface feedback enabled. Missing on an older engine: false.
    interface?: boolean;
  };
  // Language chosen in Settings: `en`, `fr`, `it`, `es`, `de`, `ja`, `zh` or `ko`. The texts of the requests (`Label`) already arrive in this language; the helper translates its own words (buttons, titles).
  locale: string;
  // Screens the notch opens on (Settings › Alerts › Show the notch on): `all` (the default) = every connected screen at once, one panel each showing the same request, a decision on any of them closing them all; `shelltown` = the one that holds Shelltown's main window (`shelltownDisplay`; the main display when it is not known), `main` = the main display (the one with the menu bar), `builtin` = the Mac's built-in display (the main display when there is none). The hover summary opens at the notch of a screen the setting covers. A helper that reads a frame without it keeps `all`.
  screen: "all" | "shelltown" | "main" | "builtin";
  // Display identifier (`CGDirectDisplayID`) of the screen that holds Shelltown's main window, as the host reported it with `host.windowScreen`: wherever the window is (another Space, full screen, minimized). Null while the host has not said. The helper looks for a screen with this identifier and, finding none, reads the windows of Shelltown's process on screen.
  shelltownDisplay: number | null;
};
```

Example:

```json
{
  "type": "decision.settings",
  "sound": {"enabled":false,"volume":0.4},
  "locale": "en",
  "screen": "shelltown",
  "shelltownDisplay": 1
}
```

#### `decision.sound`

A sound cue from the main page, through sound.play. Audio only: it never enters the decision or gesture state machine. The helper is the sole native player and applies its sound policy. Nothing is queued for later.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "decision.sound";
  // Cue.
  name: SoundCue;
  // The relevant conversation is being viewed.
  looking: boolean;
  // Explicit Settings preview.
  preview: boolean;
};
```

Example:

```json
{"type":"decision.sound","name":"success","looking":false,"preview":false}
```

#### `decision.request`

Full request to show. The helper answers `decision.ack` as soon as it has it queued or on screen.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "decision.request";
  // Full request.
  request: PermissionRequest;
};
```

Example:

<details><summary>`examples/decision.request.json` : 67 lines</summary>

```json
{
  "type": "decision.request",
  "request": {
               "id": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
               "session": {
                            "id": "ses_01JC8Z9LOC",
                            "title": "Corrige le fil de connexion",
                            "source": "claude-local",
                            "projectName": "atlas",
                            "branch": "main",
                            "appearanceSeed": 1049782211
                          },
               "channel": "hook",
               "agent": {"subagentId":null,"subagentType":null},
               "tool": {"name":"Bash","displayName":null,"mcpServer":null,"mcpTool":null},
               "cwd": "/Users/example/projets/atlas",
               "permissionMode": "manual",
               "toolUseId": null,
               "promptId": "8d627b53-3562-41b0-94d5-b41eafa76f9f",
               "decisionReason": null,
               "fields": [
                           {
                             "path": "command",
                             "type": "string",
                             "value": "npm run build && rm -rf dist/\\u{202E}gpj.exe",
                             "flagged": {"code":"flag.bidi","text":"Contient un caractère de mise en forme"}
                           },
                           {
                             "path": "description",
                             "type": "string",
                             "value": "Reconstruit le projet",
                             "flagged": {"code":"field.agent_claim","text":"Dit par l'agent"}
                           },
                           {
                             "path": "dangerouslyDisableSandbox",
                             "type": "boolean",
                             "value": "true",
                             "flagged": {
                                          "code": "flag.sandbox_off",
                                          "text": "Demande de sortir du bac à sable"
                                        }
                           },
                           {"path":"timeout","type":"number","value":"120000","flagged":null}
                         ],
               "analysis": {
                             "class": "risky",
                             "action": "detail_view",
                             "reasons": [
                                          {
                                            "code": "risk.script_runner",
                                            "text": "Lance un script du projet (`npm run`)"
                                          },
                                          {"code":"risk.chain","text":"Enchaîne plusieurs commandes"},
                                          {"code":"risk.sandbox_off","text":"Sort du bac à sable"}
                                        ]
                           },
               "originVerified": true,
               "agentCanSynthesizeInput": null,
               "requestedAt": 1794019988000,
               "expiresAt": 1794020108000,
               "armDelayMs": 800,
               "fingerprint": {
                                "algo": "sha256-jcs-v1",
                                "value": "5bd78b81d7556546aabec05c6607ac994ab7391de9e59c27a50d8d5231d918af"
                              }
             }
}
```

</details>

#### `decision.ack`

Acknowledgement of receipt, queuing included. Without it within about 500 ms, the hook exits without a decision and the normal request stands alone. Screen locked, queue full or rate exceeded: no acknowledgement.

Direction: native helper → engine.

```ts
type Frame = {
  // Frame type.
  type: "decision.ack";
  // Request.
  permissionId: PermissionId;
  // Recomputed by the helper on what it is about to display. If it differs, Accept stays inactive and the engine logs it.
  fingerprint: Fingerprint;
  // Queued behind another.
  queued: boolean;
};
```

Example:

```json
{
  "type": "decision.ack",
  "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
  "fingerprint": {
                   "algo": "sha256-jcs-v1",
                   "value": "5bd78b81d7556546aabec05c6607ac994ab7391de9e59c27a50d8d5231d918af"
                 },
  "queued": false
}
```

#### `decision.submit`

**The decision.** This frame exists only on this channel. It carries only `behavior`: never `updatedInput`, `updatedPermissions`, `interrupt` or free text. Any unknown field gets the frame refused.

Direction: native helper → engine.

```ts
type Frame = {
  // Frame type.
  type: "decision.submit";
  // Identifier of the request.
  permissionId: PermissionId;
  // Fingerprint of what is displayed.
  fingerprint: Fingerprint;
  // Decision.
  behavior: "allow" | "deny";
  // What the surface attests.
  evidence: InputEvidence;
};
```

Example:

```json
{
  "type": "decision.submit",
  "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
  "fingerprint": {
                   "algo": "sha256-jcs-v1",
                   "value": "5bd78b81d7556546aabec05c6607ac994ab7391de9e59c27a50d8d5231d918af"
                 },
  "behavior": "deny",
  "evidence": {"input":"hardware","armedMs":3120,"fullyDisplayed":true}
}
```

#### `decision.result`

The engine accepted or refused the decision. The helper plays the reaction of the character only after this frame.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "decision.result";
  // Request.
  permissionId: PermissionId;
  // Decision retained and transmitted.
  accepted: boolean;
  // State of the request.
  state: PermissionState;
  // Why, if refused.
  refusal: "unknown_request" | "already_resolved" | "expired" | "fingerprint_mismatch" | "rate_limited" | "accept_blocked" | "input_unverified" | "test_input_refused" | null;
};
```

Example:

```json
{
  "type": "decision.result",
  "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
  "accepted": true,
  "state": "denied",
  "refusal": null
}
```

#### `decision.withdrawn`

Request withdrawn: the notch closes or moves to the next one. A late click is refused, so as not to lie.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "decision.withdrawn";
  // Request.
  permissionId: PermissionId;
  // Reason.
  reason: "answered_elsewhere" | "hook_ended" | "hook_timeout" | "session_ended" | "host_cancelled" | "engine_stopping";
  // Final state known.
  state: PermissionState;
};
```

Example:

```json
{
  "type": "decision.withdrawn",
  "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48",
  "reason": "answered_elsewhere",
  "state": "unknown"
}
```

#### `surface.show`

A client asked to show a request (`permission.openSurface`). This frame decides nothing. If the request displayed changes, the arming delay restarts.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "surface.show";
  // Request, or the first in the queue.
  permissionId: PermissionId | null;
};
```

Example:

```json
{"type":"surface.show","permissionId":"prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48"}
```

#### `surface.openSession`

"Open the conversation" button. The engine emits `ui.focus` to the local connections.

Direction: native helper → engine.

```ts
type Frame = {
  // Frame type.
  type: "surface.openSession";
  // Session.
  sessionId: SessionId;
};
```

Example:

```json
{"type":"surface.openSession","sessionId":"ses_01JC8Z9LOC"}
```

#### `surface.openTerminal`

"Open the terminal" button, always available, even when Accept is inactive. The conversation window is the session's terminal: same effect as `surface.openSession`.

Direction: native helper → engine.

```ts
type Frame = {
  // Frame type.
  type: "surface.openTerminal";
  // Session.
  sessionId: SessionId;
};
```

Example:

```json
{"type":"surface.openTerminal","sessionId":"ses_01JC8Z9LOC"}
```

#### `gesture.request`

Native gesture to show in full.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "gesture.request";
  // Gesture.
  gesture: GestureRequest;
};
```

Example:

```json
{
  "type": "gesture.request",
  "gesture": {
               "id": "ges_01JC91FOLD",
               "kind": "folder_pick",
               "title": {"code":"gx.folder.title","text":"Ajouter un projet"},
               "body": {
                         "code": "gx.folder.body",
                         "text": "Choisissez le dossier du projet. Avant toute session, Shelltown montre ce que son dépôt exécuterait."
                       },
               "fields": [],
               "confirmLabel": {"code":"gesture.confirm","text":"Choisir…"},
               "cancelLabel": {"code":"gesture.cancel","text":"Annuler"},
               "folderPick": true,
               "expiresAt": 1794020300000,
               "armDelayMs": 800,
               "fingerprint": {
                                "algo": "sha256-jcs-v1",
                                "value": "418636b029607edd138ee168d740e643fb1d4c0e6b0c385c2f3b2835261ecf3b"
                              }
             }
}
```

#### `gesture.submit`

Answer to a gesture, after the same proof of hardware input as a decision.

Direction: native helper → engine.

```ts
type Frame = {
  // Frame type.
  type: "gesture.submit";
  // Gesture.
  gestureId: GestureId;
  // Fingerprint of what is displayed.
  fingerprint: Fingerprint;
  // Action.
  action: "confirm" | "cancel";
  // Attestation.
  evidence: InputEvidence;
  // For `folder_pick`: absolute path chosen. Never leaves this channel.
  folderPath: string | null;
};
```

Example:

```json
{
  "type": "gesture.submit",
  "gestureId": "ges_01JC91FOLD",
  "fingerprint": {
                   "algo": "sha256-jcs-v1",
                   "value": "418636b029607edd138ee168d740e643fb1d4c0e6b0c385c2f3b2835261ecf3b"
                 },
  "action": "confirm",
  "evidence": {"input":"hardware","armedMs":5400,"fullyDisplayed":true},
  "folderPath": null
}
```

#### `gesture.result`

Answer of the engine to `gesture.submit`.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "gesture.result";
  // Gesture.
  gestureId: GestureId;
  // Retained.
  accepted: boolean;
  // Why.
  refusal: "unknown_gesture" | "already_resolved" | "expired" | "fingerprint_mismatch" | "invalid_folder" | "input_unverified" | "test_input_refused" | null;
};
```

Example:

```json
{"type":"gesture.result","gestureId":"ges_01JC91FOLD","accepted":true,"refusal":null}
```

#### `gesture.withdrawn`

Gesture cancelled by the client, expired, or made pointless.

Direction: engine → native helper.

```ts
type Frame = {
  // Frame type.
  type: "gesture.withdrawn";
  // Gesture.
  gestureId: GestureId;
  // Reason.
  reason: "cancelled" | "expired" | "obsolete" | "engine_stopping";
};
```

Example:

```json
{"type":"gesture.withdrawn","gestureId":"ges_01JC91FOLD","reason":"expired"}
```
<!-- /gen -->

## 14. Hook channel

Appendix: this channel connects the engine to `shelltown-hook`, which is not an interface. It is described here because the life of a request depends on it.

- **The binary is called by absolute path**, in `exec` form, without a shell (`command` hook, not `http`, because `SessionStart` does not accept `http`). It ignores the environment and the current folder: a hook sees the whole environment of the session, tokens included.
- **The hook judges its peer before any send, then at each read.** `LOCAL_PEERTOKEN` does not return the identity of whoever connected, but of the last process that touched the socket: an attacker can connect then `exec` a signed binary. All of the following are therefore needed together: cdhash pinning, same pid and same `pidversion` after each read, a `challenge`, and `H` repeated in the answer. The signing identity alone proves nothing, because any process of the same user can sign with the same key. Peer refused: "no decision". Detail: `docs/security/threat-model.md`, section 6. Measured cost of an equivalent C binary, without challenge or cdhash: 6.7 ms median overall.
- **Engine absent, slow or lying:** code 0, nothing on the output, hence the normal request of Claude Code. In `-p` without a host, it is a refusal. Never an implicit approval.
- **A process of the same user can submit a false request.** It receives only the answer to its own request and gains nothing from it, but it is displayed: hence `parentVerified` and the "origin not verified" badge, never with a single click. Rate per session, global ceiling, bounded queue, payload of 1 MiB at most: beyond that, no acknowledgement, hence the normal request.
- **Reading of `payload`:** tolerant for `hook.observe`, strict for `hook.permission`. Unknown shape: `hook.verdict` set to `none` right away. `PermissionRequest` has no `tool_use_id`: the engine links it to `PreToolUse` through `session_id`, `prompt_id` and `tool_input`.
- **SIGTERM:** the hook sends `hook.withdraw`, then exits with code 0 without writing anything. It is the only direct signal of a "No" in the terminal or of an exceeded delay.
- **No `hello`:** the process lives a few milliseconds. `v` is enough. Everything else gets the frame refused.
- **The status line (`shelltown-hook statusline`).** A Claude Code that Shelltown hosts gets a private `--settings` file (0600, in the
  engine's data folder) whose `statusLine` command is the hook, its two paths quoted for the shell. The hook reads what the CLI gives
  (1 MiB at most), sends numbers and short identifiers only (`hook.statusline`, no reply, 300 ms at most), then prints the person's
  own status line: when `~/.claude/settings.json` has a `statusLine` of type `command`, it runs it with `/bin/sh -c`, the same
  standard input, environment and folder, and passes its output and exit code through. Any failure: silent, the CLI's status
  line is never slowed or broken by Shelltown.

<!-- gen:hook-frames hook.observe hook.permission hook.statusline hook.ack hook.verdict hook.withdraw -->
#### `hook.observe`

Observation event. No reply. The hook exits right away, silent.

Direction: shelltown-hook → engine.

```ts
type Frame = {
  // Frame type.
  type: "hook.observe";
  // Version.
  v: 1;
  // `hook_event_name`.
  event: string;
  // Time.
  sentAt: Timestamp;
  // Standard input received, as is. Read by the tolerant reader.
  payload: unknown;
};
```

Example:

```json
{
  "type": "hook.observe",
  "v": 1,
  "event": "PreToolUse",
  "sentAt": 1794020000000,
  "payload": {
               "session_id": "0606b045-8167-4a08-be8c-9177ab39be04",
               "transcript_path": "/Users/example/.claude/projects/-Users-example-projets-atlas/0606b045-8167-4a08-be8c-9177ab39be04.jsonl",
               "cwd": "/Users/example/projets/atlas",
               "prompt_id": "8d627b53-3562-41b0-94d5-b41eafa76f9f",
               "permission_mode": "default",
               "hook_event_name": "PreToolUse",
               "tool_name": "Bash",
               "tool_input": {"command":"ls","description":"Liste les fichiers"},
               "tool_use_id": "toolu_01MNOPQR"
             }
}
```

#### `hook.permission`

Submits a request and waits for its own answer, which returns only to this connection. That is all this channel allows: no reading, no decision.

Direction: shelltown-hook → engine.

```ts
type Frame = {
  // Frame type.
  type: "hook.permission";
  // Version.
  v: 1;
  // Drawn at random by the hook.
  requestId: string;
  // Random 32-byte challenge, drawn after the first check of the peer. Every answer must repeat it.
  challenge: Hex64;
  // `H`, SHA-256 of the standard input, 1 MiB at most. Every answer must repeat it: the decision is bound to this payload.
  inputSha256: Hex64;
  // The parent is a `claude` signed by the expected team. False or null: origin not verified, never with a single click.
  parentVerified: boolean | null;
  // Time.
  sentAt: Timestamp;
  // Explicit delay of the hook, 120,000 by default.
  deadlineMs: DurationMs;
  // Proposal not tested in a hook.
  inputTrust: {
    // `AXIsProcessTrusted()` in the context of the hook.
    accessibility: boolean | null;
    // `CGPreflightPostEventAccess()`.
    postEvents: boolean | null;
  };
  // Standard input received, as is. Read by the **strict** reader.
  payload: unknown;
};
```

Example:

```json
{
  "type": "hook.permission",
  "v": 1,
  "requestId": "hk-7f19c2a6d4",
  "challenge": "389a3eab0d3a7e69b6c61596dd6ad6c94ae801ad58100a0cea1546cde0a6cae3",
  "inputSha256": "d0252408f49d0fd8801df1956624c490c02b31518fcbd041007574f68207144b",
  "parentVerified": true,
  "sentAt": 1794019988000,
  "deadlineMs": 120000,
  "inputTrust": {"accessibility":null,"postEvents":null},
  "payload": {
               "session_id": "0606b045-8167-4a08-be8c-9177ab39be04",
               "transcript_path": "/Users/example/.claude/projects/-Users-example-projets-atlas/0606b045-8167-4a08-be8c-9177ab39be04.jsonl",
               "cwd": "/Users/example/projets/atlas",
               "prompt_id": "8d627b53-3562-41b0-94d5-b41eafa76f9f",
               "permission_mode": "default",
               "hook_event_name": "PermissionRequest",
               "tool_name": "Bash",
               "tool_input": {"command":"npm run build","description":"Reconstruit le projet"},
               "permission_suggestions": [
                                           {
                                             "type": "addRules",
                                             "rules": [{"toolName":"Bash","ruleContent":"npm run build *"}],
                                             "behavior": "allow",
                                             "destination": "localSettings"
                                           }
                                         ]
             }
}
```

#### `hook.statusline`

What Claude Code gave the status line command of a session Shelltown hosts (`shelltown-hook statusline`, set by the `--settings` file of the launch). The hook extracts numbers and short identifiers only; the engine checks them again and accepts the frame only for a session it hosts; a frame that changes nothing sends nothing, and `quota.updated` goes out at most once a second. No reply: the hook then prints the person's own status line, if their user settings have one.

Direction: shelltown-hook → engine.

```ts
type Frame = {
  // Frame type.
  type: "hook.statusline";
  // Version.
  v: 1;
  // Time.
  sentAt: Timestamp;
  // `session_id` of the CLI.
  sessionId: string;
  // Model in use.
  model: {
    // `model.id`.
    id: string;
    // `model.display_name`, printable characters only.
    displayName: string | null;
  } | null;
  // Context window.
  context: {
    // `context_window.used_percentage`.
    usedPercentage: number;
    // `context_window.context_window_size`.
    windowSize: number | null;
  } | null;
  // `cost.total_cost_usd`.
  costUsd: number | null;
  // `rate_limits`: the subscription windows, empty when the CLI gave none.
  rateLimits: {
    // Name of the window (`five_hour`, `seven_day`…).
    id: string;
    // `used_percentage`.
    usedPercentage: number | null;
    // `resets_at` (Unix seconds in the source), in milliseconds.
    resetsAt: Timestamp | null;
  }[];
};
```

Example:

```json
{
  "type": "hook.statusline",
  "v": 1,
  "sentAt": 1794020000000,
  "sessionId": "0606b045-8167-4a08-be8c-9177ab39be04",
  "model": {"id":"claude-haiku-4-5-20251001","displayName":"Haiku 4.5"},
  "context": {"usedPercentage":18,"windowSize":200000},
  "costUsd": 0.07389,
  "rateLimits": [
                  {"id":"five_hour","usedPercentage":35,"resetsAt":1794028040000},
                  {"id":"seven_day","usedPercentage":58,"resetsAt":1794320000000}
                ]
}
```

#### `hook.ack`

The panel acknowledged receipt. The hook waits up to its explicit delay. Without this frame within about 500 ms, or if the challenge or `H` differ, it exits without a decision.

Direction: engine → shelltown-hook.

```ts
type Frame = {
  // Frame type.
  type: "hook.ack";
  // Request.
  requestId: string;
  // Challenge received, repeated as is.
  challenge: Hex64;
  // `H` received, repeated as is.
  inputSha256: Hex64;
  // Engine identifier.
  permissionId: PermissionId;
};
```

Example:

```json
{
  "type": "hook.ack",
  "requestId": "hk-7f19c2a6d4",
  "challenge": "389a3eab0d3a7e69b6c61596dd6ad6c94ae801ad58100a0cea1546cde0a6cae3",
  "inputSha256": "d0252408f49d0fd8801df1956624c490c02b31518fcbd041007574f68207144b",
  "permissionId": "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48"
}
```

#### `hook.verdict`

Final answer. `allow` and `deny` are translated word for word into `hookSpecificOutput.decision.behavior`, and `deny` receives a fixed text from the binary. `none`: exit code 0, nothing on the output.

Direction: engine → shelltown-hook.

```ts
type Frame = {
  // Frame type.
  type: "hook.verdict";
  // Request.
  requestId: string;
  // Challenge received, repeated as is. Wrong or absent: the hook exits without a decision.
  challenge: Hex64;
  // `H` received, repeated as is. Wrong or absent: the hook exits without a decision.
  inputSha256: Hex64;
  // Decision.
  decision: "allow" | "deny" | "none";
};
```

Example:

```json
{
  "type": "hook.verdict",
  "requestId": "hk-7f19c2a6d4",
  "challenge": "389a3eab0d3a7e69b6c61596dd6ad6c94ae801ad58100a0cea1546cde0a6cae3",
  "inputSha256": "d0252408f49d0fd8801df1956624c490c02b31518fcbd041007574f68207144b",
  "decision": "allow"
}
```

#### `hook.withdraw`

The hook received SIGTERM: "No" in the terminal, or delay exceeded. It announces it then exits with code 0 without writing anything.

Direction: shelltown-hook → engine.

```ts
type Frame = {
  // Frame type.
  type: "hook.withdraw";
  // Version.
  v: 1;
  // Request.
  requestId: string;
  // Signal received.
  signal: "SIGTERM";
};
```

Example:

```json
{"type":"hook.withdraw","v":1,"requestId":"hk-7f19c2a6d4","signal":"SIGTERM"}
```
<!-- /gen -->

## 14b. MCP helper channel

Appendix: this channel connects the engine to `shelltown-mcp`, the small MCP server (stdio, JSON-RPC 2.0) that Claude Code or Codex
runs once the person connected it (`mcp.connect`, a native gesture; the registration is user-wide: the tools appear in every session
of that CLI on this Mac, also outside Shelltown) or for one setup session (`mcp.setup`). The helper speaks MCP to the CLI and relays
each tool call as one `mcp.call`; everything else is decided in the engine.

- **Every agent is a possible local attacker, and anything can start the helper.** The protection is the scope, enforced by the engine:
  `list_settings`, `change_setting` (an allow-list of comfort settings: `ui.ambiance`, `motion.mode`, `ui.seasonal`, `ui.assistants`,
  `ui.avatar`, `ui.toolbarFolded`, `sound.finished`, `sound.interface`, through the same validation as `settings.set`),
  `office_status` (how many agents work, wait or rest: no name, no conversation, no path) and `suggest_tour` (a notice in the app with
  a button the person clicks: nothing starts by itself). Never the language (it is also the notch's), the sounds' switch, volume or
  "needs you" cue (whether a waiting request is heard), the mode new conversations start in, a permission, an approval or a sandbox
  default, `setup.*`, `open.*`, `visibility.*`, `notify.*`, `notch.*`, `launchAtLogin`, environment variables, the hook,
  a repository's approval, a capability or a file: such a key is refused with a readable error. `list_settings` names what the person
  keeps for themselves, and where they change it, without their values.
- **Only with the person's consent.** The engine answers only while the person has connected the server with the native gesture
  (`McpCli.allowed`, cleared by the disconnect gesture) or while a setup session they started is alive; every tool otherwise gets
  `not_connected`. Withdrawing it needs no CLI (with none usable, the gesture runs nothing and clears the consent alone), and a
  disconnection confirmed while a command of that CLI runs clears it at once: that command ending never gives it back, and the
  removal runs after it.
- **No prompt in Shelltown's own sessions.** A setup session, and while the consent holds every session Shelltown launches of
  that CLI, gets the server on its command line, defined as this copy's helper, with exactly the four tools pre-approved:
  Claude Code `--allowedTools mcp__shelltown__list_settings,…` before `--mcp-config` (that definition wins over a `shelltown`
  of the person's in the user, local and project scopes, which then never starts: measured on Claude Code 2.1.292,
  `tools/cc-probe/tests/t17.py`), Codex `-c mcp_servers.shelltown={…}` with `approval_mode = "approve"` for each of the four
  (merged into the person's entry and a trusted project's, the command line winning: Codex 0.167.1, `t18.py`). The agent then
  lists, asks and applies with no permission request: the notice with Undo is the person's control, one per change (made while
  no page is connected, the last four wait for the next page, after its snapshot; dropped for a setting the person changes
  first). The consent
  governs Shelltown's sessions (Disconnect stops the tools there); the user-wide entry serves the CLI outside Shelltown, where it
  asks as its CLI does. Nothing else is pre-approved and nothing is written to the person's files.
- **The person's choice wins.** A setting the person changed themselves (Undo included) is refused to agents for ten minutes
  (`person_chose`). Every `settings.set` of a comfort setting is the person's: the page never writes an agent's change back, it
  applies the value `mcp.notice` carries (sent before its `settings.updated`). Undo restores the value from before the first change
  of an agent's burst on that setting; a burst ends two minutes after its last change.
- **The engine judges its peer** (`LOCAL_PEERTOKEN`, then the code signature: the helper's identifier, and its team in a build signed
  with one) before reading, and again after the read (same pid, same `pidversion`). The helper judges the engine the same way as
  the hook does (identifier, team, cdhash in the final build); an engine that matches but for its cdhash is an updated Shelltown, and
  the helper says to restart the conversation.
- **Who acted** comes from the signature of the helper's parent process, read by the engine: a `claude` signed by its publisher, a
  `codex` signed by its publisher, or "an agent". Never from what the client sends.
- **Bounded.** One call per connection: one line of 64 KiB at most, received within 3 seconds, then the reply and the end of the
  connection; its nesting is bounded before it is parsed, and `value` is a scalar. 8 connections at most; changes and suggestions
  limited to a burst of 5 then one every 12 seconds, reads to a burst of 30 then 2 a second. Beyond: `rate_limited`, nothing
  changed. Refusals and rate limits are journaled as one summary row a minute, never one row a call. A call the engine answered too
  late is never applied afterwards.
- **Shelltown not running:** the helper cannot connect and each tool answers so, as an error result the agent reads.

<!-- gen:mcp-frames mcp.call mcp.reply -->
#### `mcp.call`

One tool call of an agent, relayed by Shelltown's MCP helper on `mcp.sock` (0600, in the engine's `run` folder). One call per connection: the whole line within a few seconds, then the reply, then the engine closes it. The engine serves the connection only if its peer is the signed helper (identifier, and team when the build has one), checked again after the read, and knows who started the helper from the signature of its parent process. It answers only while the person has connected the server (`McpCli.allowed`) or a setup session they started is alive; otherwise every tool gets `not_connected`. The frame is read strictly, its nesting is bounded before it is parsed, and `value` must be a text, a number, a boolean or null. What it can do is closed and decided by the engine: list and change the settings of its comfort allow-list (through the same validation as `settings.set`; never a setting the person changed themselves in the last ten minutes), read how many agents work, wait or rest, and suggest the guided tour or the demo. Changes and suggestions share a rate limit.

Direction: shelltown-mcp → engine.

```ts
type Frame = {
  // Frame type.
  type: "mcp.call";
  // Version.
  v: 1;
  // Chosen by the helper; the reply repeats it.
  id: number;
  // The tool.
  tool: "list_settings" | "change_setting" | "office_status" | "suggest_tour";
  // `change_setting`: the setting, as the agent gave it.
  key: string | null;
  // `change_setting`: the value, as the agent gave it. Null otherwise.
  value: unknown;
  // `suggest_tour`: `tour` or `demo`, as the agent gave it.
  what: string | null;
};
```

Example:

```json
{"type":"mcp.call","v":1,"id":3,"tool":"change_setting","key":"ui.ambiance","value":"nuit","what":null}
```

#### `mcp.reply`

The answer to one `mcp.call`: a short English text the agent reads, composed by the engine. Never a path, a conversation, or a project or session name.

Direction: engine → shelltown-mcp.

```ts
type Frame = {
  // Frame type.
  type: "mcp.reply";
  // The call's `id`.
  id: number;
  // False: the tool's result is an error.
  ok: boolean;
  // Why, when refused. `not_connected`: the person has not connected the server (and no setup session they started is alive); `person_chose`: the person set this setting themselves less than ten minutes ago.
  code: "unknown_key" | "not_allowed" | "invalid_value" | "rate_limited" | "bad_call" | "busy" | "not_connected" | "person_chose" | null;
  // What the agent reads.
  text: string;
};
```

Example:

```json
{
  "type": "mcp.reply",
  "id": 3,
  "ok": true,
  "code": null,
  "text": "Ambience is now \"nuit\" (night). Shelltown shows the person a notice with Undo."
}
```
<!-- /gen -->

## 15. Preparing for sharing

Nothing is built, but nothing is closed (brief, section 8).

| Topic | What the protocol already allows | What will need to be added |
|---|---|---|
| Several humans | `Principal`, `Actor`, rights per connection, settings per principal, capabilities evaluated for the principal | Accounts, presence (`presence.*` reserved), permissions per session |
| Remote client | Free transport, resume, media through `media.get`, no absolute path, no pid or socket | Authentication (`auth.scheme`), encryption, rights without `local` |
| Web, phone | `Capability` and `Label` drive the interface, no action reserved to a keyboard or mouse input | Notifications |
| Remote decisions | **Nothing, deliberately.** The decision channel is local and hardware-based | To be designed separately: physical presence, signature, and risk on the limit of one subscription per person |
| Content | Subscription per session: a client can receive only what is shown to it | Read rights per session, database encryption |

**What stays local in a content field:** a command or a tool output can contain an absolute path. It is content, the engine does not rewrite it entirely. It only replaces the home folder with `~` in summaries. A future remote client will therefore see what the conversation contains.

## 16. Real-world facts taken into account

Tests on `claude` 2.1.292 with a simulated model.

| Fact | Consequence in the protocol |
|---|---|
| The terminal request stays active during the hook, the first answer wins (§2) | `PermissionState` has `withdrawn` and `unknown`. `decision.withdrawn` exists. A late click is refused |
| "Yes" in the terminal does not notify the hook, "No" sends it SIGTERM (§2) | `hook.withdraw`. The engine watches `status` to close the notch |
| The transcript has no partial output (§7) | `outputTiming: final_only`, "result at the end of the command" |
| `claude attach` shows the interface, restarts a stopped session, and can answer a request (§4) | Shelltown never attaches: `live_screen` is only the CLI it hosts itself |
| The mailbox delivers without acknowledgement, without commands, without approval value (§8) | No cross-session mailbox (decision 0030): `cap.reply.elsewhere`, "Continue in Shelltown" |
| `state` comes from a model, `status` from the process (§3) | State table. `stateSource` |
| A `-p` session appears as `kind: interactive` (§3) | `ProviderRef.entry` comes from `entrypoint` |
| `--resume` on a live interactive session is not refused (§5) | `two_writers`, `canResume` |
| `--resume --bg` can create a copy (§4) | `createdCopy`, `Session.resumedFrom` |
| `/clear` changes `session_id` (§5, §10) | `Session.id` separate from `provider.sessionId`, `notice` block |
| Message sent during a turn: `queued` then `started`, no separate turn (§5) | `Delivery.queued` and `started` |
| Unknown command: goes to the model as text (§10) | Nothing is blocked on the engine side |
| One `assistant` line per block, same `usage` (§7) | `Message` aggregates, `TokenUsage` de-duplicated |
| `total_cost_usd` is a session total, estimated (§5) | `CostInfo.estimated`, `source` |
| `AskUserQuestion` opens the CLI's own dialog (§5) | Answered in the terminal: `TerminalInfo.screen: dialog`, `state.terminal_dialog` |
| `PermissionRequest` has no `tool_use_id` (§1, §5) | `PermissionRequest.toolUseId` possibly null, `promptId` |
| `<task-notification>` arrives through `UserPromptSubmit` (§1) | `origin: task_notification` |
| Background subagent: `PostToolUse:Agent` is not its end (§1) | `Subagent.background`, life from `SubagentStart` to `SubagentStop` |
| `--bare` and `--safe-mode` apply the `env` block of the repository (§6) | `RepoConfig`, `--setting-sources user`, `repo_trust` gesture |
| Without `--permission-mode`, `-p` may start in `auto` (§5) | The engine always passes the mode explicitly |
| Large output: `<persisted-output>`, `stdout` cut at 30,000 characters (§7) | `truncated`, `fullMedia`, `origin: tool_result` |
| `claude agents --json` takes 0.13 s (§3) and uses 0.06 s of CPU per call | The engine prefers hooks and `sessions/<pid>.json`. `agentListCalls` monitors it |
| A second hook that decides sends SIGTERM to the slow hook (`securite-macos.md`, CC-deuxhooks) | `hook.withdraw`, `resolvedBy: unknown`, deduction through `PostToolUse` |
| The peer of a Unix socket can change after the check, and any process of the same user can sign (`securite-macos.md`, A to F) | `challenge` and `inputSha256` in `hook.permission`, repeated by `hook.ack` and `hook.verdict` |

## 17. Versions and compatibility

- **Minor:** only additions that any reader can ignore (field, event, method, enumeration value with a fallback rule). A client counts on an addition only if `welcome.protocol.minor` announces it, or if `features` says so.
- **Major:** everything else. The engine can speak several majors.
- **Decision channel:** any change alters the version, because it refuses the unknown. The native helper and the engine come from the same bundle: they change together.
- **Reserved names:** `presence.*`, `room.move`.
- **The schema describes the sender.** It refuses extra fields to detect mistakes, whereas a reader of the client channel ignores them.

## 18. What is not tested

- **The whole protocol for real.** Engine, host, native helper and hook do not exist yet.
- **Sizes and rates** (8 MiB queue, 10,000 events, 33 ms): proposals to be measured.
- **Each line of the capability matrix against a real model:** the tests on the source had no real session (0 out of 16).
- **Loss of the process after an hour, 600 s delay of the hook.**
- **Attachments** quoted by path, **connectors** of discussions, `limits` of `Usage`: no reliable source seen.
- **Codex:** documentation only, no execution.
- **The MCP server with a real Codex** (`mcp.connect`, `mcp.setup`, the tools' schemas as Codex reads them): only a fake `codex`
  has run its command lines.
- **Real click on the decision surface:** only refusals have been exercised.
- **JCS compatibility between Rust, Swift and JavaScript:** the test vector exists, only the JavaScript version passes it.

## 19. Sources

Read on November 7, 2026.

- [NDJSON specification](https://github.com/ndjson/ndjson-spec), [JSON Lines](https://jsonlines.org/)
- [JSON-RPC 2.0](https://www.jsonrpc.org/specification)
- [MCP lifecycle, 2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)
- [LSP 3.19](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.19/specification)
- [Server-Sent Events, WHATWG](https://html.spec.whatwg.org/multipage/server-sent-events.html)
- [RFC 8785, JCS](https://www.rfc-editor.org/rfc/rfc8785), [RFC 7396, JSON Merge Patch](https://www.rfc-editor.org/rfc/rfc7396), [RFC 7493, I-JSON](https://www.rfc-editor.org/rfc/rfc7493), [RFC 4648, Base64](https://www.rfc-editor.org/rfc/rfc4648)
- [JSON Schema 2020-12](https://json-schema.org/draft/2020-12)
- [`codex app-server`](https://learn.chatgpt.com/docs/app-server)
- Local tests: see the repository history.
- Brief: sections 5, 7, 8, 10, 11.
