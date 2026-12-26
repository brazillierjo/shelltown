#!/usr/bin/env python3
"""Claude Code test bench: simulated model, isolated settings, pseudo-terminal, stream-json.

Everything is confined to a temporary folder (PROBE_WORK variable):
- HOME and CLAUDE_CONFIG_DIR point there, so no real user file is read or written,
  and the keychain is not consulted for a real credential;
- ANTHROPIC_BASE_URL points to mock_api.py on 127.0.0.1, with a dummy token.
No bypass mode is ever used.
"""
import codecs
import fcntl
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import termios
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = os.environ.get("PROBE_WORK")
if not WORK:
    raise SystemExit("PROBE_WORK missing: folder created with mktemp -d")
WORK = os.path.realpath(WORK)
CLAUDE = shutil.which("claude")
PY = sys.executable
SCENARIOS = os.path.join(WORK, "scenarios.json")

MOCK_TOKEN = "mock-not-a-secret"

ALL_EVENTS = [
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "PermissionDenied",
    "Notification",
    "Stop",
    "StopFailure",
    "SubagentStart",
    "SubagentStop",
    "PreCompact",
    "PostCompact",
]

PROBE_SH = r"""#!/bin/sh
now() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%.3f", time'; }
echo "$(now) ran $1 pid=$$" >> "$(dirname "$0")/ran.log"
case "$1" in
  slow)
    for i in 1 2 3 4 5 6; do echo "tick $i"; sleep 2; done ;;
  sleep*)
    n=$(echo "$1" | sed 's/sleep//'); echo "sleeping $n"; sleep "$n"; echo "done" ;;
  *) echo "probe $1 ok" ;;
esac
"""


def add_scenarios(new):
    current = {}
    try:
        with open(SCENARIOS) as handle:
            current = json.load(handle)
    except (OSError, ValueError):
        pass
    current.update(new)
    tmp = SCENARIOS + ".tmp"
    with open(tmp, "w") as handle:
        json.dump(current, handle, ensure_ascii=False, indent=1)
    os.replace(tmp, SCENARIOS)


def bash(command, description="probe"):
    return {"type": "tool_use", "name": "Bash", "input": {"command": command, "description": description}}


def steps_bash(*commands):
    return [{"blocks": [bash(c)]} for c in commands]


class Mock:
    def __init__(self, log_dir):
        os.makedirs(log_dir, exist_ok=True)
        self.log_dir = log_dir
        self.port_file = os.path.join(log_dir, "port")
        if os.path.exists(self.port_file):
            os.unlink(self.port_file)
        self.proc = subprocess.Popen(
            [PY, os.path.join(HERE, "mock_api.py"), "--scenarios", SCENARIOS, "--log-dir", log_dir, "--port-file", self.port_file],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=open(os.path.join(log_dir, "mock.stderr"), "a"),
        )
        for _ in range(200):
            if os.path.exists(self.port_file):
                break
            time.sleep(0.05)
        self.port = int(open(self.port_file).read())

    def requests(self):
        path = os.path.join(self.log_dir, "mock.jsonl")
        out = []
        if os.path.exists(path):
            for line in open(path):
                out.append(json.loads(line))
        return out

    def stop(self):
        self.proc.terminate()
        try:
            self.proc.wait(5)
        except subprocess.TimeoutExpired:
            self.proc.kill()


class Run:
    """One experiment: a fake HOME, a throwaway project, logs."""

    def __init__(self, name, fresh=True):
        self.name = name
        self.dir = os.path.join(WORK, "runs", name)
        if fresh and os.path.exists(self.dir):
            shutil.rmtree(self.dir)
        self.home = os.path.join(self.dir, "home")
        self.config = os.path.join(self.home, ".claude")
        self.proj = os.path.join(self.dir, "proj")
        self.logs = os.path.join(self.dir, "logs")
        self.tmp = os.path.join(self.dir, "t")
        for path in (self.config, self.proj, self.logs, self.tmp):
            os.makedirs(path, exist_ok=True)
        self.proj = os.path.realpath(self.proj)
        probe = os.path.join(self.proj, "probe.sh")
        with open(probe, "w") as handle:
            handle.write(PROBE_SH)
        os.chmod(probe, 0o755)
        self.seed_config()
        self.mock = Mock(os.path.join(self.logs, "mock"))

    def seed_config(self, trusted=()):
        projects = {p: {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True} for p in trusted}
        data = {
            "hasCompletedOnboarding": True,
            "lastOnboardingVersion": "2.1.292",
            "lastReleaseNotesSeen": "2.1.292",
            "theme": "dark",
            "numStartups": 5,
            "autoUpdates": False,
            "hasSeenTasksHint": True,
            "projects": projects,
        }
        path = os.path.join(self.config, ".claude.json")
        if os.path.exists(path):
            current = json.load(open(path))
            current.setdefault("projects", {}).update(projects)
            data = current
        with open(path, "w") as handle:
            json.dump(data, handle)

    def env(self, **extra):
        env = {
            "HOME": self.home,
            "CLAUDE_CONFIG_DIR": self.config,
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "USER": os.environ.get("USER", "probe"),
            "LOGNAME": os.environ.get("USER", "probe"),
            "SHELL": "/bin/zsh",
            "TMPDIR": self.tmp + "/",
            "LANG": "en_US.UTF-8",
            "LC_ALL": "en_US.UTF-8",
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "ANTHROPIC_BASE_URL": "http://127.0.0.1:%d" % self.mock.port,
            "ANTHROPIC_AUTH_TOKEN": MOCK_TOKEN,
            "DISABLE_AUTOUPDATER": "1",
            "DISABLE_TELEMETRY": "1",
            "DISABLE_ERROR_REPORTING": "1",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        }
        env.update(extra)
        return env

    def hook_entry(self, event, timeout=None, condition=None):
        entry = {"type": "command", "command": "%s %s %s %s" % (PY, os.path.join(HERE, "hook_logger.py"), event, self.logs)}
        if timeout is not None:
            entry["timeout"] = timeout
        if condition:
            entry["if"] = condition
        return entry

    def settings(self, events=ALL_EVENTS, timeouts=None, extra=None, filename="settings.json"):
        timeouts = timeouts or {}
        hooks = {}
        for event in events:
            hooks[event] = [{"hooks": [self.hook_entry(event, timeouts.get(event))]}]
        data = {"hooks": hooks}
        if extra:
            data.update(extra)
        path = os.path.join(self.dir, filename)
        with open(path, "w") as handle:
            json.dump(data, handle, indent=1)
        return path

    def hook_log(self):
        path = os.path.join(self.logs, "hooks.jsonl")
        out = []
        if os.path.exists(path):
            for line in open(path):
                try:
                    out.append(json.loads(line))
                except ValueError:
                    pass
        return out

    def ran_log(self):
        path = os.path.join(self.proj, "ran.log")
        return open(path).read().splitlines() if os.path.exists(path) else []

    def transcripts(self):
        out = []
        root = os.path.join(self.config, "projects")
        for base, _dirs, files in os.walk(root):
            for name in files:
                if name.endswith(".jsonl"):
                    out.append(os.path.join(base, name))
        return sorted(out)

    def close(self):
        self.mock.stop()


# Minimal terminal emulator: enough to read the interface screen.
class Screen:
    def __init__(self, rows, cols):
        self.rows = rows
        self.cols = cols
        self.clear()
        self.state = "text"
        self.seq = ""
        self.replies = []
        self.decoder = codecs.getincrementaldecoder("utf-8")(errors="replace")

    def clear(self):
        self.grid = [[" "] * self.cols for _ in range(self.rows)]
        self.x = 0
        self.y = 0

    def scroll(self):
        self.grid.pop(0)
        self.grid.append([" "] * self.cols)

    def put(self, ch):
        if self.x >= self.cols:
            self.x = 0
            self.y += 1
        if self.y >= self.rows:
            self.scroll()
            self.y = self.rows - 1
        self.grid[self.y][self.x] = ch
        self.x += 1

    def feed(self, data):
        for ch in self.decoder.decode(data):
            self.step(ch)

    def step(self, ch):
        state = self.state
        if state == "text":
            if ch == "\x1b":
                self.state = "esc"
            elif ch == "\r":
                self.x = 0
            elif ch == "\n":
                self.y += 1
                if self.y >= self.rows:
                    self.scroll()
                    self.y = self.rows - 1
            elif ch == "\b":
                self.x = max(0, self.x - 1)
            elif ch == "\t":
                self.x = min(self.cols - 1, (self.x // 8 + 1) * 8)
            elif ord(ch) >= 0x20:
                self.put(ch)
        elif state == "esc":
            if ch == "[":
                self.state = "csi"
                self.seq = ""
            elif ch == "]":
                self.state = "osc"
            elif ch in "PX^_":
                self.state = "dcs"
            elif ch in "()#%":
                self.state = "charset"
            elif ch == "M":
                self.y = max(0, self.y - 1)
                self.state = "text"
            elif ch == "c":
                self.clear()
                self.state = "text"
            else:
                self.state = "text"
        elif state == "charset":
            self.state = "text"
        elif state == "osc":
            if ch == "\x07":
                self.state = "text"
            elif ch == "\x1b":
                self.state = "st"
        elif state == "dcs":
            if ch == "\x1b":
                self.state = "st"
        elif state == "st":
            self.state = "text"
        elif state == "csi":
            if 0x40 <= ord(ch) <= 0x7e:
                self.csi(self.seq, ch)
                self.state = "text"
            else:
                self.seq += ch

    def csi(self, seq, final):
        private = seq[:1] in ("?", ">", "<", "=")
        body = seq[1:] if private else seq
        try:
            nums = [int(p) if p else 0 for p in re.split("[;:]", body)] if body else []
        except ValueError:
            nums = []

        def arg(i, default):
            return nums[i] if len(nums) > i and nums[i] else default

        if private:
            if final in "hl" and arg(0, 0) in (1049, 47, 1047):
                self.clear()
            if final == "c":
                self.replies.append(b"\x1b[>0;0;0c")
            if final == "u" and seq.startswith("?"):
                self.replies.append(b"\x1b[?0u")
            return
        if final in "Hf":
            self.y = min(self.rows - 1, arg(0, 1) - 1)
            self.x = min(self.cols - 1, arg(1, 1) - 1)
        elif final == "A":
            self.y = max(0, self.y - arg(0, 1))
        elif final == "B":
            self.y = min(self.rows - 1, self.y + arg(0, 1))
        elif final == "C":
            self.x = min(self.cols - 1, self.x + arg(0, 1))
        elif final == "D":
            self.x = max(0, self.x - arg(0, 1))
        elif final == "E":
            self.y = min(self.rows - 1, self.y + arg(0, 1))
            self.x = 0
        elif final == "F":
            self.y = max(0, self.y - arg(0, 1))
            self.x = 0
        elif final == "G":
            self.x = min(self.cols - 1, arg(0, 1) - 1)
        elif final == "d":
            self.y = min(self.rows - 1, arg(0, 1) - 1)
        elif final == "J":
            mode = arg(0, 0)
            if mode == 0:
                self.grid[self.y][self.x :] = [" "] * (self.cols - self.x)
                for row in range(self.y + 1, self.rows):
                    self.grid[row] = [" "] * self.cols
            elif mode == 1:
                for row in range(0, self.y):
                    self.grid[row] = [" "] * self.cols
                self.grid[self.y][: self.x + 1] = [" "] * (self.x + 1)
            else:
                for row in range(self.rows):
                    self.grid[row] = [" "] * self.cols
        elif final == "K":
            mode = arg(0, 0)
            if mode == 0:
                self.grid[self.y][self.x :] = [" "] * (self.cols - self.x)
            elif mode == 1:
                self.grid[self.y][: self.x + 1] = [" "] * (self.x + 1)
            else:
                self.grid[self.y] = [" "] * self.cols
        elif final == "L":
            for _ in range(arg(0, 1)):
                self.grid.insert(self.y, [" "] * self.cols)
                self.grid.pop()
        elif final == "M":
            for _ in range(arg(0, 1)):
                self.grid.pop(self.y)
                self.grid.append([" "] * self.cols)
        elif final == "P":
            count = arg(0, 1)
            row = self.grid[self.y]
            self.grid[self.y] = row[: self.x] + row[self.x + count :] + [" "] * count
        elif final == "@":
            count = arg(0, 1)
            row = self.grid[self.y]
            self.grid[self.y] = (row[: self.x] + [" "] * count + row[self.x :])[: self.cols]
        elif final == "X":
            count = arg(0, 1)
            for i in range(self.x, min(self.cols, self.x + count)):
                self.grid[self.y][i] = " "
        elif final == "S":
            for _ in range(arg(0, 1)):
                self.scroll()
        elif final == "T":
            for _ in range(arg(0, 1)):
                self.grid.pop()
                self.grid.insert(0, [" "] * self.cols)
        elif final == "n" and arg(0, 0) == 6:
            self.replies.append(("\x1b[%d;%dR" % (self.y + 1, self.x + 1)).encode())
        elif final == "c":
            self.replies.append(b"\x1b[?1;2c")

    def text(self):
        return "\n".join("".join(row).rstrip() for row in self.grid).rstrip()


class Term:
    """Runs a command in a pseudo-terminal, keeps the screen and the timeline."""

    def __init__(self, argv, env, cwd, log_dir, name="term", rows=50, cols=140, watch=None, read_only=False):
        self.rows = rows
        self.cols = cols
        self.screen = Screen(rows, cols)
        self.log_dir = log_dir
        self.name = name
        self.t0 = time.time()
        self.watch = dict(watch or {})
        self.watch_state = {key: False for key in self.watch}
        self.timeline_path = os.path.join(log_dir, name + ".timeline.jsonl")
        self.screens_path = os.path.join(log_dir, name + ".screens.txt")
        self.raw = open(os.path.join(log_dir, name + ".raw"), "wb", buffering=0)
        self.lock = threading.Lock()
        self.last_saved = ""
        self.last_saved_t = 0.0
        self.alive = True
        self.exit_status = None
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(cwd)
            os.execvpe(argv[0], argv, env)
        self.pid = pid
        self.fd = fd
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.thread = threading.Thread(target=self._pump, daemon=True)
        self.thread.start()
        self.event("spawn", argv=[os.path.basename(argv[0])] + argv[1:])

    def event(self, kind, **fields):
        fields.update({"t": time.time(), "rel": round(time.time() - self.t0, 3), "kind": kind})
        with open(self.timeline_path, "a") as handle:
            handle.write(json.dumps(fields, ensure_ascii=False) + "\n")

    def _pump(self):
        while True:
            try:
                ready, _, _ = select.select([self.fd], [], [], 0.2)
                if ready:
                    data = os.read(self.fd, 65536)
                    if not data:
                        break
                    self.raw.write(data)
                    with self.lock:
                        self.screen.feed(data)
                        replies = self.screen.replies
                        self.screen.replies = []
                    for reply in replies:
                        os.write(self.fd, reply)
                self._observe()
            except OSError:
                break
        self.alive = False
        self.event("eof")

    def _observe(self):
        with self.lock:
            text = self.screen.text()
        now = time.time()
        for key, pattern in self.watch.items():
            state = bool(re.search(pattern, text))
            if state != self.watch_state[key]:
                self.watch_state[key] = state
                self.event("watch", name=key, state=state)
        if text != self.last_saved and now - self.last_saved_t > 0.25:
            self.last_saved = text
            self.last_saved_t = now
            with open(self.screens_path, "a") as handle:
                handle.write("\n===== t=+%.2fs =====\n%s\n" % (now - self.t0, text))

    def text(self):
        with self.lock:
            return self.screen.text()

    def wait_for(self, pattern, timeout=30.0, label=None):
        end = time.time() + timeout
        while time.time() < end:
            if re.search(pattern, self.text()):
                self.event("seen", pattern=label or pattern)
                return True
            if not self.alive:
                break
            time.sleep(0.05)
        self.event("timeout", pattern=label or pattern)
        return False

    def send(self, data, label=None):
        if isinstance(data, str):
            data = data.encode()
        self.event("send", data=label or data.decode(errors="replace"))
        os.write(self.fd, data)

    def accept_trust(self, timeout=15.0):
        """The trust dialog opens on "No, exit": we must go down, then confirm."""
        if not self.wait_for(r"Yes, I trust this folder", timeout, label="trust dialog"):
            return False
        time.sleep(0.6)
        self.send("\x1b[B", label="arrow down")
        time.sleep(0.2)
        self.send("\r", label="enter (trust)")
        return True

    def snapshot(self, label):
        text = self.text()
        with open(self.screens_path, "a") as handle:
            handle.write("\n===== SNAPSHOT %s t=+%.2fs =====\n%s\n" % (label, time.time() - self.t0, text))
        return text

    def _reap(self):
        if self.exit_status is not None:
            return True
        try:
            done, status = os.waitpid(self.pid, os.WNOHANG)
        except ChildProcessError:
            self.exit_status = -1
            return True
        if done:
            self.exit_status = status
            self.event("exit", status=status)
            return True
        return False

    def stop(self, sig=signal.SIGTERM, wait=8.0):
        if self._reap():
            return self.exit_status
        try:
            os.kill(self.pid, sig)
        except ProcessLookupError:
            pass
        end = time.time() + wait
        while time.time() < end:
            if self._reap():
                return self.exit_status
            time.sleep(0.1)
        try:
            os.kill(self.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        try:
            os.waitpid(self.pid, 0)
        except ChildProcessError:
            pass
        self.exit_status = -9
        self.event("killed")
        return None

    def wait_exit(self, timeout=15.0):
        end = time.time() + timeout
        while time.time() < end:
            if self._reap():
                return self.exit_status
            time.sleep(0.1)
        return None


class Stream:
    """Drives `claude -p` in stream-json: one JSON line per message, with timestamps."""

    def __init__(self, argv, env, cwd, log_dir, name="stream", on_permission=None):
        self.t0 = time.time()
        self.log_path = os.path.join(log_dir, name + ".jsonl")
        self.log = open(self.log_path, "a", buffering=1)
        self.msgs = []
        self.cond = threading.Condition()
        self.on_permission = on_permission
        self.counter = 0
        self.proc = subprocess.Popen(
            argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, cwd=cwd, bufsize=0
        )
        self.stderr_lines = []
        threading.Thread(target=self._read_out, daemon=True).start()
        threading.Thread(target=self._read_err, daemon=True).start()

    def _note(self, direction, obj):
        self.log.write(json.dumps({"rel": round(time.time() - self.t0, 3), "dir": direction, "msg": obj}, ensure_ascii=False) + "\n")

    def _read_out(self):
        for raw in iter(self.proc.stdout.readline, b""):
            line = raw.decode(errors="replace").strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except ValueError:
                obj = {"_nonjson": line[:2000]}
            self._note("out", obj)
            with self.cond:
                self.msgs.append((time.time(), obj))
                self.cond.notify_all()
            if obj.get("type") == "control_request" and obj.get("request", {}).get("subtype") == "can_use_tool":
                if self.on_permission:
                    threading.Thread(target=self.on_permission, args=(self, obj), daemon=True).start()

    def _read_err(self):
        for raw in iter(self.proc.stderr.readline, b""):
            line = raw.decode(errors="replace").rstrip()
            self.stderr_lines.append(line)
            self._note("err", line)

    def send(self, obj):
        self._note("in", obj)
        self.proc.stdin.write((json.dumps(obj, ensure_ascii=False) + "\n").encode())
        self.proc.stdin.flush()

    def user(self, text, uuid_value=None):
        message = {
            "type": "user",
            "session_id": "",
            "parent_tool_use_id": None,
            "message": {"role": "user", "content": [{"type": "text", "text": text}]},
        }
        if uuid_value:
            message["uuid"] = uuid_value
        self.send(message)

    def request(self, subtype, **fields):
        self.counter += 1
        request_id = "req_%d" % self.counter
        body = {"subtype": subtype}
        body.update(fields)
        self.send({"type": "control_request", "request_id": request_id, "request": body})
        return request_id

    def respond_ok(self, request_id, response):
        self.send({"type": "control_response", "response": {"subtype": "success", "request_id": request_id, "response": response}})

    def respond_error(self, request_id, error):
        self.send({"type": "control_response", "response": {"subtype": "error", "request_id": request_id, "error": error}})

    def wait(self, predicate, timeout=30.0, start=0):
        end = time.time() + timeout
        with self.cond:
            index = start
            while True:
                while index < len(self.msgs):
                    if predicate(self.msgs[index][1]):
                        return self.msgs[index][1], index
                    index += 1
                remaining = end - time.time()
                if remaining <= 0:
                    return None, index
                self.cond.wait(remaining)

    def wait_response(self, request_id, timeout=20.0):
        msg, _ = self.wait(
            lambda m: m.get("type") == "control_response" and m.get("response", {}).get("request_id") == request_id, timeout
        )
        return msg

    def wait_result(self, start=0, timeout=40.0):
        return self.wait(lambda m: m.get("type") == "result", timeout, start)

    def mark(self):
        with self.cond:
            return len(self.msgs)

    def close(self, timeout=15.0):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            self.proc.wait(timeout)
        except subprocess.TimeoutExpired:
            self.proc.terminate()
            try:
                self.proc.wait(5)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        return self.proc.returncode


def run_cli(args, env, cwd, timeout=60, stdin=None):
    return subprocess.run([CLAUDE] + args, env=env, cwd=cwd, capture_output=True, text=True, timeout=timeout, input=stdin)


def shape(value, depth=0):
    """Shape of a value: used to show the fields without the content."""
    if isinstance(value, dict):
        if depth > 3:
            return "{...}"
        return {k: shape(v, depth + 1) for k, v in value.items()}
    if isinstance(value, list):
        return [shape(value[0], depth + 1), "... x%d" % len(value)] if value else []
    return type(value).__name__
