#!/usr/bin/env python3
"""Copies the trial logs to engine/fixtures, anonymised and trimmed.

All sources come from test sessions against the simulated model (mock_api.py):
no real conversation is read. The script refuses to write if a real path or
identifier remains in the result.
"""
import glob
import json
import os
import re
import shutil
import sys

WORK = os.path.realpath(os.environ["PROBE_WORK"])
RUNS = os.path.join(WORK, "runs")
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(REPO, "engine", "fixtures")
HOME = os.path.expanduser("~")
USER = os.path.basename(HOME)
MAX_STRING = 1500
CLI_TEXT = "[text of Claude Code, left out]"

TOP = WORK
while os.path.basename(TOP) != "" and not os.path.basename(TOP).startswith("shelltown-cc-"):
    TOP = os.path.dirname(TOP)
TAG = os.path.basename(TOP)


def anon_text(text):
    text = text.replace(REPO, "/Users/example/shelltown")
    for run in sorted(os.listdir(RUNS), key=len, reverse=True):
        base = os.path.join(RUNS, run)
        text = text.replace(base + "/proj", "/Users/example/projets/demo")
        text = text.replace(base + "/home/.claude", "/Users/example/.claude")
        text = text.replace(base + "/home", "/Users/example")
        text = text.replace(base + "/logs", "/Users/example/.shelltown-test/logs")
        text = text.replace(base, "/Users/example/.shelltown-test")
        slug = base.replace("/", "-") + "-proj"
        text = text.replace(slug, "-Users-example-projets-demo")
    text = text.replace("/private" + TOP, "/tmp/shelltown-test")
    text = text.replace(TOP, "/tmp/shelltown-test")
    text = text.replace(TAG, "shelltown-test")
    text = re.sub(r"/opt/homebrew/opt/python@[0-9.]+/bin/python[0-9.]*", "/usr/bin/python3", text)
    text = re.sub(r"/opt/homebrew/Cellar/python@[^ \"']*?/python[0-9.]*", "/usr/bin/python3", text)
    text = text.replace(HOME, "/Users/example")
    return text


def walk(value):
    if isinstance(value, dict):
        return {k: walk(v) for k, v in value.items()}
    if isinstance(value, list):
        return [walk(v) for v in value]
    if isinstance(value, str):
        if len(value) > MAX_STRING:
            return value[:MAX_STRING] + "...[truncated, %d characters in total]" % len(value)
        return value
    return value


def without_cli_prompt(row):
    """A transcript line that holds the CLI's own system prompt and tool descriptions keeps its shape, not their text: that text is
    Anthropic's, and nothing here reads it."""
    attachment = row.get("attachment") if isinstance(row, dict) else None
    if not isinstance(attachment, dict) or attachment.get("type") != "prompt_snapshot":
        return row
    attachment = dict(attachment)
    if isinstance(attachment.get("systemPrompt"), list):
        attachment["systemPrompt"] = [CLI_TEXT] * len(attachment["systemPrompt"])
    if isinstance(attachment.get("tools"), list):
        attachment["tools"] = [{"name": tool.get("name"), "description": CLI_TEXT,
                                "schema": {"name": tool.get("name"), "description": CLI_TEXT, "input_schema": {"type": "object"}}}
                               for tool in attachment["tools"]]
    return dict(row, attachment=attachment)


def clean(value):
    return json.loads(anon_text(json.dumps(walk(value), ensure_ascii=False)))


def save_json(rel, value):
    path = os.path.join(OUT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as handle:
        json.dump(clean(value), handle, ensure_ascii=False, indent=1)
        handle.write("\n")


def save_jsonl(rel, rows):
    path = os.path.join(OUT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as handle:
        for row in rows:
            handle.write(json.dumps(clean(without_cli_prompt(row)), ensure_ascii=False) + "\n")


def save_text(rel, text):
    path = os.path.join(OUT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as handle:
        handle.write(anon_text(text))


def read_jsonl(path):
    out = []
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if line:
                out.append(json.loads(line))
    return out


def hooks(run):
    return read_jsonl(os.path.join(RUNS, run, "logs", "hooks.jsonl"))


def first(records, event, predicate=None):
    for record in records:
        if record.get("k") == "start" and record.get("event") == event:
            if predicate is None or predicate(record["stdin"]):
                return record
    return None


def transcripts(run):
    root = os.path.join(RUNS, run, "home", ".claude", "projects")
    return sorted(glob.glob(os.path.join(root, "*", "*.jsonl")))


def main():
    if os.path.exists(OUT):
        for part in ("hooks", "transcripts", "agents"):
            shutil.rmtree(os.path.join(OUT, part), ignore_errors=True)

    # --- hooks ---
    interactive = hooks("t1i")
    printed = hooks("t1p")
    for name, event, pred in [
        ("session-start", "SessionStart", None),
        ("user-prompt-submit", "UserPromptSubmit", None),
        ("pre-tool-use", "PreToolUse", None),
        ("post-tool-use", "PostToolUse", None),
        ("post-tool-use-failure", "PostToolUseFailure", None),
        ("permission-request", "PermissionRequest", lambda s: "agent_id" not in s),
        ("permission-request-subagent", "PermissionRequest", lambda s: "agent_id" in s),
        ("notification-permission-prompt", "Notification", None),
        ("stop", "Stop", None),
        ("subagent-start", "SubagentStart", None),
        ("subagent-stop", "SubagentStop", None),
        ("session-end", "SessionEnd", None),
    ]:
        record = first(interactive, event, pred)
        if record:
            save_json("hooks/interactive/%s.json" % name, record["stdin"])
        record = first(printed, event, pred)
        if record:
            save_json("hooks/print/%s.json" % name, record["stdin"])
    record = first(interactive, "UserPromptSubmit", lambda s: "task-notification" in s.get("prompt", ""))
    if record:
        save_json("hooks/interactive/user-prompt-submit-task-notification.json", record["stdin"])
    question = hooks("q-pty")
    record = first(question, "PermissionRequest", lambda s: s.get("tool_name") == "AskUserQuestion")
    if record:
        save_json("hooks/interactive/permission-request-ask-user-question.json", record["stdin"])
    status = [r for r in question if r.get("k") == "start" and r.get("event") == "StatusLine"]
    if status:
        save_json("hooks/interactive/statusline.json", status[-1]["stdin"])
    record = first(hooks("idle"), "Notification", lambda s: s.get("notification_type") == "idle_prompt")
    if record:
        save_json("hooks/interactive/notification-idle-prompt.json", record["stdin"])
    record = first(hooks("bg2"), "SessionStart")
    if record:
        save_json("hooks/background/session-start.json", record["stdin"])
        env = dict(record["env"])
        save_json("hooks/background/env-seen-by-the-hook.json", env)
    env = first(interactive, "PreToolUse")["env"]
    save_json("hooks/interactive/env-seen-by-the-hook.json", env)
    cases = []
    for run in ("i2a", "i2b", "i2c"):
        for row in json.load(open(os.path.join(RUNS, run, "logs", "results.json"))):
            row = dict(row)
            row.pop("screen_tail", None)
            row["session"] = run
            cases.append(row)
    save_json("hooks/pty-permission-cases.json", cases)
    screens = open(os.path.join(RUNS, "i2b", "logs", "term.screens.txt")).read()
    match = re.search(r"===== SNAPSHOT hook-none \+0\.5s .*?(?=\n===== )", screens, re.S)
    if match:
        save_text("hooks/pty-screen-permission-prompt.txt", match.group(0) + "\n")

    # --- transcripts ---
    main_print = transcripts("t1p")[0]
    save_jsonl("transcripts/print-session.jsonl", read_jsonl(main_print))
    sub = glob.glob(os.path.join(main_print[:-6], "subagents", "*.jsonl"))
    if sub:
        save_jsonl("transcripts/print-session.subagent.jsonl", read_jsonl(sub[0]))
        meta = sub[0].replace(".jsonl", ".meta.json")
        if os.path.exists(meta):
            save_json("transcripts/print-session.subagent.meta.json", json.load(open(meta)))
    save_jsonl("transcripts/interactive-session.jsonl", read_jsonl(transcripts("t1i")[0]))
    save_jsonl("transcripts/interactive-permission-cases.jsonl", read_jsonl(transcripts("i2b")[0]))
    for path in transcripts("s1"):
        rows = read_jsonl(path)
        if any(r.get("subtype") == "compact_boundary" or r.get("isCompactSummary") for r in rows):
            save_jsonl("transcripts/with-compact.jsonl", rows)
            break
    save_jsonl("transcripts/two-writers.jsonl", read_jsonl(transcripts("two-writers")[0]))
    save_jsonl("transcripts/large-output.jsonl", read_jsonl(transcripts("bigout")[0]))

    # --- agents ---
    names = {
        "bg/logs/agents/01-vide.json": "empty.json",
        "bg/logs/agents/02-inter-et-p-en-attente.json": "interactive-and-print-waiting.json",
        "bg/logs/agents/03-bg-en-cours.json": "background-working.json",
        "bg/logs/agents/06-bg-bloquee.json": "background-blocked.json",
        "bg/logs/agents/07-bg-arretee-sans-processus.json": "background-stopped-no-process.json",
        "bg2/logs/agents/02-b1-fin-tour.json": "background-done.json",
        "bg2/logs/agents/14-apres-arret-superviseur.json": "after-supervisor-stop.json",
    }
    for src, dst in names.items():
        path = os.path.join(RUNS, src)
        if os.path.exists(path):
            save_json("agents/" + dst, json.load(open(path)))
    raw_attach = os.path.join(RUNS, "bg", "logs", "attach.screens.txt")
    if os.path.exists(raw_attach):
        text = open(raw_attach).read()
        parts = re.findall(r"===== SNAPSHOT attach14 .*?(?=\n===== )", text, re.S)
        if parts:
            save_text("agents/attach-screen.txt", parts[0] + "\n")

    # Text outputs kept by the trial scripts (working folder)
    t14 = os.path.join(WORK, "t14.out")
    if os.path.exists(t14):
        for line in open(t14):
            if line.startswith("full sessions.json:"):
                save_json("agents/sessions-pid.json", json.loads(line.split(":", 1)[1]))
    t04 = os.path.join(WORK, "t04.out")
    if os.path.exists(t04):
        text = open(t04).read()
        match = re.search(r"out=(backgrounded .*?)\n err=", text, re.S)
        if match:
            save_text("agents/bg-launch-output.txt", match.group(1) + "\n")
        match = re.search(r"out=(pid: .*?)\n err=", text, re.S)
        if match:
            save_text("agents/daemon-status-running.txt", match.group(1) + "\n")
        match = re.search(r"out=(not running.*?)\n err=", text, re.S)
        if match:
            save_text("agents/daemon-status-stopped.txt", match.group(1) + "\n")

    # --- final check ---
    bad = [USER, TAG, HOME, "/private/tmp/shelltown-cc"]
    for key in ("CLAUDE_CODE_USER_EMAIL", "CLAUDE_CODE_ACCOUNT_UUID", "CLAUDE_CODE_ORGANIZATION_UUID"):
        value = os.environ.get(key)
        if value:
            bad.append(value)
    problems = 0
    total = 0
    for base, _dirs, files in os.walk(OUT):
        for name in files:
            path = os.path.join(base, name)
            total += os.path.getsize(path)
            data = open(path, errors="replace").read()
            for needle in bad:
                if needle in data:
                    problems += 1
                    print("LEAK in", os.path.relpath(path, OUT))
            if name.endswith(".jsonl"):
                for line in data.splitlines():
                    json.loads(line)
            elif name.endswith(".json"):
                json.loads(data)
    print("fixtures: %d bytes, %d problem(s)" % (total, problems))
    if problems:
        sys.exit(1)


if __name__ == "__main__":
    main()
