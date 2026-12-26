# Real Claude Code examples

Produced on 7 November 2026 with `claude` 2.1.292.

**The binary is real, the model is simulated** (`tools/cc-probe/mock_api.py`). The formats therefore come from Claude Code itself. The assistant's texts, tokens and costs are those of the fake server. No content from a real conversation.

Anonymised by `tools/cc-probe/make_fixtures.py`: paths replaced with `/Users/example/...`, strings longer than 1,500 characters cut with the note `[truncated, N characters in total]`. The CLI's own system prompt and tool descriptions are left out (`[text of Claude Code, left out]`): their lines keep their shape only. The script fails if a real path or identifier remains.

| Folder | Content |
|---|---|
| `hooks/interactive/`, `hooks/print/`, `hooks/background/` | JSON payload received on stdin, per event. `env-seen-by-the-hook.json`: variable names, values masked |
| `hooks/pty-permission-cases.json` | Timeline of each hook and terminal case |
| `hooks/pty-screen-permission-prompt.txt` | Screen of the normal prompt |
| `transcripts/` | `.jsonl` files of test sessions, sub-agent, compaction, two writers, large output |
| `agents/` | Outputs of `claude agents --json --all`, `~/.claude/sessions/<pid>.json`, `daemon status`, `attach` screen |

The formats are internal and change from one version to the next. These files serve to test a tolerant reader, not to freeze a contract.
