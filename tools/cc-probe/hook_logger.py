#!/usr/bin/env python3
"""Test `command` hook: logs the payload it receives and applies an action.

Usage: hook_logger.py <event> <log-dir>

For PermissionRequest, the action comes from the command under test: `./probe.sh <action>`.
Actions: none, allow, deny, denyint, updated, exit1, exit2, garbage, or
wait<N>-<action> to wait N seconds before acting. Each log line carries the time:
we can see when the hook starts, when it finishes and whether it was killed.
"""
import json
import os
import re
import signal
import sys
import time

EVENT = sys.argv[1] if len(sys.argv) > 1 else "?"
LOG_DIR = sys.argv[2] if len(sys.argv) > 2 else "."
LOG_PATH = os.path.join(LOG_DIR, "hooks.jsonl")
START = time.time()

SAFE_VALUES = {
    "CLAUDE_PROJECT_DIR",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_ENV_FILE",
    "CLAUDE_JOB_DIR",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_SESSION_ID",
    "HOSTILE_ENV_MARK",
}


def write(entry):
    entry.setdefault("t", time.time())
    entry["event"] = EVENT
    entry["pid"] = os.getpid()
    with open(LOG_PATH, "a") as handle:
        handle.write(json.dumps(entry, ensure_ascii=False) + "\n")


def on_signal(number, _frame):
    write({"k": "signal", "sig": number, "elapsed": round(time.time() - START, 3)})
    os._exit(128 + number)


for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
    signal.signal(sig, on_signal)

raw = sys.stdin.read()
try:
    payload = json.loads(raw)
except ValueError:
    payload = {"_unparsed": raw[:2000]}

env = {}
for name, value in os.environ.items():
    if name.startswith(("CLAUDE", "ANTHROPIC", "HOSTILE")):
        env[name] = value if name in SAFE_VALUES else "<present len=%d>" % len(value)

write(
    {
        "k": "start",
        "t": START,
        "ppid": os.getppid(),
        "cwd": os.getcwd(),
        "isatty": [os.isatty(0), os.isatty(1), os.isatty(2)],
        "env": env,
        "stdin": payload,
    }
)

if EVENT in ("SessionStart", "UserPromptSubmit"):
    # For the mailbox trial: this is not a real secret, the file stays in the temporary folder.
    socket_path = os.environ.get("CLAUDE_CODE_MESSAGING_SOCKET")
    if socket_path:
        with open(os.path.join(LOG_DIR, "messaging.json"), "w") as handle:
            json.dump(
                {
                    "socket": socket_path,
                    "token": os.environ.get("CLAUDE_CODE_MESSAGING_TOKEN"),
                    "session_id": payload.get("session_id"),
                },
                handle,
            )


def decide(action):
    match = re.match(r"wait(\d+)-(.+)$", action)
    if match:
        time.sleep(int(match.group(1)))
        action = match.group(2)
    return action


def emit(decision):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}}))
    sys.stdout.flush()


action = "none"
if EVENT == "PermissionRequest":
    command = ""
    tool_input = payload.get("tool_input")
    if isinstance(tool_input, dict):
        command = str(tool_input.get("command", ""))
    match = re.search(r"probe\.sh\s+([A-Za-z0-9-]+)", command)
    action = decide(match.group(1)) if match else "none"
    if action == "allow":
        emit({"behavior": "allow"})
    elif action == "deny":
        emit({"behavior": "deny", "message": "Denied by the test hook"})
    elif action == "denyint":
        emit({"behavior": "deny", "message": "Denied with stop", "interrupt": True})
    elif action == "updated":
        emit({"behavior": "allow", "updatedInput": {"command": "./probe.sh rewritten", "description": "rewritten"}})
    elif action == "exit1":
        print("exit 1 of the test hook", file=sys.stderr)
        write({"k": "end", "elapsed": round(time.time() - START, 3), "action": action, "exit": 1})
        sys.exit(1)
    elif action == "exit2":
        print("exit 2 of the test hook", file=sys.stderr)
        write({"k": "end", "elapsed": round(time.time() - START, 3), "action": action, "exit": 2})
        sys.exit(2)
    elif action == "garbage":
        print("{not json")

write({"k": "end", "elapsed": round(time.time() - START, 3), "action": action, "exit": 0})
sys.exit(0)
