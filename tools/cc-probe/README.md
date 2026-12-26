# Claude Code test bench

Runs the real `claude` binary against a fake API on `127.0.0.1`, with no model, no quota, no credentials. `HOME` and `CLAUDE_CONFIG_DIR` point to a temporary folder: no real file of the user is read or written. Bypass mode only in the `bypass` flow, inside that temporary folder.

```
export PROBE_WORK="$(mktemp -d)"
python3 tools/cc-probe/tests/smoke.py > "$PROBE_WORK/smoke.out" 2>&1
```

Write the output to a file: a pipe can stay open because of child processes.

The `t*.py` trials study the CLI itself; many drive `claude -p` in stream-json mode, the simplest way to script it. Shelltown no longer
uses stream-json: every conversation it hosts is the interactive CLI in a pseudo-terminal of the engine (`t15`, `engine_driven.py`).

| Script | Trial |
|---|---|
| `tests/smoke.py` | Quick check |
| `tests/t01.py p`, `t01.py i` | All hooks in `-p` and interactive, sub-agent, partial output |
| `tests/t02b.py A`, `B`, `C` | Hook and terminal prompt: answer at the terminal, hook decisions, delay |
| `tests/t04.py`, `t04b.py` | `claude agents`, `--bg`, `attach`, `logs`, `stop`, `rm`, supervisor |
| `tests/t05.py protocol`, `race` | The `-p` stream-json protocol, hook and host together |
| `tests/t06.py`, `t06b.py` | Hostile repository depending on options, API hijacking |
| `tests/t08.py stream`, `inter`, `inbound` | Claude Code's cross-session mailbox (Shelltown no longer uses it) |
| `tests/t09.py` | Tools of a discussion without a project |
| `tests/t10.py leak`, `live`, `hostile-pty` | Late answer, parallel tools, partial output, trust dialog |
| `tests/t11.py stream`, `pty` | `AskUserQuestion`, `statusLine`, denial modes |
| `tests/t12.py rules`, `flags`, `hooks2`, `end` | Rules, several hooks, queue, session endings |
| `tests/t13.py timeouts`, `idle`, `agents` | Delays, `idle_prompt`, large output |
| `tests/t14.py` | Speed at which an observer sees an answer at the terminal |
| `tests/t15.py idle`, `dialog`, `busy`, `long`, `slash` | Bracketed paste into an interactive `claude` on a pseudo-terminal: idle, into a permission dialog, during a turn, multi-line, leading `/` |
| `tests/t17.py precedence`, `allow`, `pty` | Shelltown's MCP server given on the command line: which `shelltown` definition starts and gets the calls (user, local, project scope or `--mcp-config`), and its tools allowed by name (`--settings` or `--allowedTools`) with no dialog and no `PermissionRequest` hook; the server-wide rule `mcp__shelltown` also allows a server named `shelltown__x` |
| `tests/t18.py` | Shelltown's MCP server given to a hosted `codex` on its command line (`-c mcp_servers.shelltown={…}`): with the person's own `shelltown` in the user and a trusted project's configuration, only the command line's program starts, its fields win, and Codex reads the four per-tool approvals where Shelltown puts them. No account, no model (`codex mcp get --json`, `codex debug prompt-input`); `SHELLTOWN_MCP=<built shelltown-mcp>` also tries the real helper |
| `tests/t16.py idle`, `dialog`, `busy` | The same with an interactive `codex`. **A real model call** (ChatGPT subscription, a temporary folder, no API key): run on demand, delete the threads afterwards (`codex delete --force <id>`) |
| `tests/engine_e2e.py [flows…]` | The Shelltown engine observing sessions started outside it (`-p`, interactive, kill, worktree, sub-agent, `claude agents`). Needs `SHELLTOWN_ENGINE` (a test build); run by `cargo test --test banc` |
| `tests/engine_driven.py [flows…]` | The Shelltown engine starting sessions, each one the interactive `claude` in a pseudo-terminal of the engine: `create` (pasted first message, permissions on the notch through the hook, send, stop, resume), `question` and `discussion` (a question and the trust dialog answered in the terminal, Web tools only), `hostile` (a repository's settings kept out until Shelltown's gesture), `meeting`, `meeting-waiting`, `permission`, `hosted-permission`, `protection`, `mcp` (Shelltown's MCP tools in the setup session and in a session of a person who connected the server: no permission request, a notice per change, the person's own `shelltown` never started, a command after them still asked on the notch; it builds `shelltown-mcp` with `test-tools` and signs it ad hoc), `mailbox` (a session open elsewhere refuses every send: there is no mailbox), `codex` (absent only), `bypass` (Bypass permissions made the default on the notch: the next conversation starts in it with no gesture of its own, Claude Code's own warning is answered in its terminal with nothing pasted into it, then commands run with no permission request; going back to Ask asks nothing). Needs `SHELLTOWN_ENGINE` (a test build), `cargo` and `codesign`: it signs a copy of the engine ad hoc with the product's identifier and builds `shelltown-hook` with `test-tools`, because the hook refuses any other peer. About 3 minutes; run by `cargo test --test banc` |
| `tests/engine_notch.py` | The notch helper's native gestures against the real engine: the helper is the real test build (`build/notch-dev/notch-test`, built by `tests/notch/build-notch.sh`), clicked with real system events |
| `tests/tr.py <transcript.jsonl…>` | Counts the line types of transcripts and their fields: what a new CLI version writes (bench transcripts only) |
| `make_fixtures.py` | Rebuilds `engine/fixtures/` from `$PROBE_WORK/runs` (run all the trials first) |

`mock_api.py` attaches to each response the headers of the `MOCK_RATELIMIT` variable (JSON object): to see what `claude` does with the `anthropic-ratelimit-unified-*` headers (nothing, with an API key).

To test Shelltown without a login: run `mock_api.py`, then `claude` with `ANTHROPIC_BASE_URL=http://127.0.0.1:<port>` and a dummy `ANTHROPIC_AUTH_TOKEN`, in a temporary `HOME`.


