#!/usr/bin/env python3
"""The Shelltown engine against the real `claude` binary, against the fake API, in an isolated HOME.

    PROBE_WORK=$(mktemp -d) SHELLTOWN_ENGINE=engine/target/debug/shelltown-engine python3 tools/cc-probe/tests/engine_e2e.py [flows…]

The engine is a test binary (--features test-tools) connected through a socketpair. It only sees the bench's fake `~/.claude`.
No model is called, no real file is read, except `/private/tmp/claude-<uid>/<bench project>`.
Output: one line per check, then a summary. Exit code 0 if everything passes.
"""
import glob
import json
import os
import re
import signal
import socket
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.environ.get("PROBE_LIB") or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *  # noqa: E402,F403

ENGINE = os.environ["SHELLTOWN_ENGINE"]
ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".."))
VALIDATOR = os.path.join(ROOT, "engine", "shelltown-engine", "tests", "validate-frames.mjs")

results = []


def check(name, ok, detail=None):
    results.append((name, bool(ok)))
    line = ("ok     " if ok else "FAILED  ") + name
    if not ok and detail is not None:
        line += "  <- " + str(detail)[:1500]
    print(line)
    sys.stdout.flush()
    return ok


class Engine:
    """The engine and a fake client over a socketpair. All received frames stay in `frames`."""

    def __init__(self, run, *extra, data=None):
        ours, theirs = socket.socketpair()
        self.sock = ours
        self.data = data or os.path.join(run.dir, "data")
        args = [ENGINE, "--client-fd", str(theirs.fileno()), "--data-dir", self.data, "--claude-home", run.config, "--home", run.home]
        args += list(extra)
        self.stderr_path = os.path.join(run.logs, "engine.stderr")
        self.proc = subprocess.Popen(args, pass_fds=[theirs.fileno()], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(self.stderr_path, "a"))
        theirs.close()
        self.frames = []
        self.cond = threading.Condition()
        self.sessions = {}
        self.next_id = 0
        self.closed = False
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        buf = b""
        while True:
            try:
                chunk = self.sock.recv(1 << 16)
            except OSError:
                chunk = b""
            if not chunk:
                with self.cond:
                    self.closed = True
                    self.cond.notify_all()
                return
            buf += chunk
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                frame = json.loads(line)
                with self.cond:
                    self._apply(frame)
                    self.frames.append(frame)
                    self.cond.notify_all()

    def _apply(self, f):
        if f.get("type") == "snapshot":
            self.sessions = {s["id"]: s for s in f["data"]["sessions"]}
        elif f.get("type") == "event":
            d = f["data"]
            if f["event"] == "session.added":
                # A copy: the patches that follow must not rewrite the frame kept in `frames`.
                self.sessions[d["session"]["id"]] = dict(d["session"])
            elif f["event"] == "session.updated":
                self.sessions.setdefault(d["sessionId"], {}).update(d["patch"])

    def send(self, frame):
        self.sock.sendall(json.dumps(frame).encode() + b"\n")

    def wait(self, pred, timeout=30.0, since=0):
        end = time.time() + timeout
        with self.cond:
            i = since
            while True:
                while i < len(self.frames):
                    if pred(self.frames[i]):
                        return self.frames[i]
                    i += 1
                left = end - time.time()
                if left <= 0 or self.closed:
                    return None
                self.cond.wait(left)

    def wait_world(self, pred, timeout=30.0):
        """Waits for a condition on the world, as a client rebuilds it, to become true."""
        end = time.time() + timeout
        with self.cond:
            while True:
                found = pred(self.sessions)
                if found:
                    return found
                left = end - time.time()
                if left <= 0 or self.closed:
                    return None
                self.cond.wait(left)

    def mark(self):
        with self.cond:
            return len(self.frames)

    def hello(self):
        self.send({"type": "hello", "protocol": {"major": 1, "minor": 0}, "client": {"kind": "other", "name": "bench", "version": "0"}, "locale": "fr", "features": [], "resume": None, "auth": None})
        return self.wait(lambda f: f.get("type") == "synced", 10)

    def request(self, method, params=None, timeout=15.0):
        self.next_id += 1
        rid = "b-%d" % self.next_id
        at = self.mark()
        self.send({"type": "request", "id": rid, "method": method, "params": params or {}})
        return self.wait(lambda f: f.get("type") == "response" and f.get("id") == rid, timeout, at)

    def ok(self, method, params=None):
        r = self.request(method, params)
        if not r or not r.get("ok"):
            raise AssertionError("%s: %s" % (method, r))
        return r["result"]

    def session_by_uuid(self, uuid):
        for s in self.sessions.values():
            if (s.get("provider") or {}).get("sessionId") == uuid:
                return s
        return None

    def states_of(self, session_id, since=0):
        with self.cond:
            frames = self.frames[since:]
        return [f["data"]["patch"]["state"] for f in frames if f.get("event") == "session.updated" and f["data"]["sessionId"] == session_id and "state" in f["data"]["patch"]]

    def validate(self, label):
        with self.cond:
            frames = [f for f in self.frames if f.get("type") != "response"]
        path = os.path.join(WORK, "frames-%s.ndjson" % label)
        with open(path, "w") as handle:
            for f in frames:
                handle.write(json.dumps(f, ensure_ascii=False) + "\n")
        out = subprocess.run(["node", VALIDATOR, path], capture_output=True, text=True)
        check("%s: %d frames conform to the schema" % (label, len(frames)), out.returncode == 0, out.stdout[-1200:] + out.stderr[-400:])

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(6)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                check("the engine stops on SIGTERM", False)
        self.sock.close()
        return self.proc.returncode


def git(cwd, *args):
    subprocess.run(["/usr/bin/git", "-c", "user.name=bench", "-c", "user.email=bench@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args], cwd=cwd, check=True, capture_output=True, env={"PATH": "/usr/bin:/bin", "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null", "HOME": cwd})


def init_repo(path, branch="primary"):
    os.makedirs(path, exist_ok=True)
    git(path, "init", "-q", "-b", branch)
    with open(os.path.join(path, "a.txt"), "w") as handle:
        handle.write("a")
    git(path, "add", "a.txt")
    git(path, "commit", "-q", "-m", "start")


def flow_print():
    """`claude -p`: appearance, state, tools, live output, final message, end."""
    add_scenarios({"e2e-p": {"steps": [{"blocks": [{"type": "text", "text": "I start a trial."}, bash("./probe.sh un")]}, {"blocks": [bash("./probe.sh slow")]}], "final": "Done e2e."}})
    run = Run("e2e-p")
    init_repo(run.proj)
    settings = run.settings(events=[], extra={"permissions": {"allow": ["Bash(./probe.sh un)", "Bash(./probe.sh slow)"]}})
    engine = Engine(run, "--no-agents-cli", "--no-history", "--archive-after-ms", "600000", "--room-linger-ms", "600000")
    engine.hello()
    argv = [CLAUDE, "-p", "SCENARIO:e2e-p Run the steps.", "--model", "haiku", "--max-turns", "6", "--settings", settings, "--permission-mode", "manual"]
    proc = subprocess.Popen(argv, env=run.env(), cwd=run.proj, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    added = engine.wait(lambda f: f.get("event") == "session.added", 25)
    if not check("-p: the session appears", added):
        proc.kill()
        engine.stop()
        return
    session = added["data"]["session"]
    sid = session["id"]
    files = glob.glob(os.path.join(run.config, "sessions", "*.json"))
    check("-p: the real binary writes sessions/<pid>.json", len(files) == 1, files)
    check("-p: source and entry type", session["source"] == "claude-local" and session["provider"]["entry"] in ("print", "sdk", "unknown"), session["provider"])
    room = engine.wait(lambda f: f.get("event") == "room.added" and f["data"]["room"]["kind"] == "project", 5)
    check("-p: project room built, repository name", room and room["data"]["room"]["name"] == "proj", room)
    check("-p: branch read from .git", session.get("branch") == "primary", session.get("branch"))
    engine.ok("transcript.subscribe", {"sessionId": sid})
    sub = engine.request("terminal.subscribe", {"sessionId": sid})
    check("-p: no screen for a session another application runs (capability_denied, term.no_screen)", sub and not sub["ok"] and sub["error"]["code"] == "capability_denied" and (sub["error"].get("reason") or {}).get("code") == "term.no_screen", sub)
    tool = engine.wait_world(lambda w: w[sid].get("state") == "tool" and (w[sid].get("currentTool") or {}).get("name") == "Bash" and w[sid], 25)
    check("-p: tool state, Bash visible", tool, engine.sessions.get(sid))
    if tool:
        check("-p: readable tool summary", "probe.sh" in ((tool.get("currentTool") or {}).get("summary") or ""), tool.get("currentTool"))
    stat = engine.wait(lambda f: f.get("event") == "toolstat.updated" and f["data"]["tool"]["name"] == "Bash", 15)
    check("-p: tool bar", stat and stat["data"]["tool"]["icon"] == "terminal", stat)
    final = engine.wait(lambda f: f.get("event") == "message.upserted" and f["data"]["message"]["role"] == "assistant" and any(b.get("text") == "Done e2e." for b in f["data"]["message"]["blocks"]), 40)
    check("-p: final message received by the subscriber", final)
    proc.wait(30)
    stopped = engine.wait_world(lambda w: w[sid].get("state") == "stopped" and w[sid], 15)
    check("-p: clean end: stopped, processAlive false", stopped and stopped.get("processAlive") is False, engine.sessions.get(sid))
    check("-p: the session file is removed on exit", not glob.glob(os.path.join(run.config, "sessions", "*.json")))
    page = engine.ok("transcript.page", {"sessionId": sid, "limit": 200})
    check("-p: complete conversation in the store, without duplicates", page["total"] >= 3 and len({m["id"] for m in page["messages"]}) == len(page["messages"]), page["total"])
    stats = engine.ok("diag.stats")["stats"]["transcripts"]
    check("-p: no full re-read, nothing broken", stats["fullRereads"] == 0 and stats["linesBroken"] == 0, stats)
    print("       states seen:", engine.states_of(sid))
    print("       lines read: %d, ignored: %d" % (stats["linesParsed"], stats["linesIgnored"]))
    engine.validate("print")
    engine.stop()
    run.close()


def flow_interactive():
    """Interactive session: permission at the terminal, output, /clear, /exit."""
    add_scenarios({"e2e-i": {"steps": steps_bash("./probe.sh none"), "final": "Termine e2e-i."}, "e2e-i2": {"steps": [], "final": "Second conversation."}})
    run = Run("e2e-i")
    init_repo(run.proj)
    settings = run.settings(events=[])
    engine = Engine(run, "--no-agents-cli", "--no-history", "--archive-after-ms", "600000", "--room-linger-ms", "600000")
    engine.hello()
    engine.ok("settings.set", {"scope": "engine", "values": {"doneHoldMs": 500, "breakAfterMs": 2000}})
    term = Term([CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual", "--name", "e2e-inter"], run.env(), run.proj, run.logs, name="inter")
    term.accept_trust()
    term.wait_for(r"manual mode on", 15)
    added = engine.wait(lambda f: f.get("event") == "session.added", 20)
    if not check("interactive: the session appears before any message", added):
        term.stop()
        engine.stop()
        return
    session = added["data"]["session"]
    sid = session["id"]
    check("interactive: entry type", session["provider"]["entry"] == "interactive", session["provider"])
    check("interactive: idle, process alive, name", engine.wait_world(lambda w: w[sid].get("state") == "idle" and w[sid].get("processAlive") is True and w[sid], 10), engine.sessions.get(sid))
    first_uuid = session["provider"]["sessionId"]
    engine.ok("transcript.subscribe", {"sessionId": sid})
    term.send("SCENARIO:e2e-i Run ./probe.sh none then reply.")
    time.sleep(0.3)
    at = engine.mark()
    send_time = time.time()
    term.send("\r")
    busy = engine.wait_world(lambda w: w[sid].get("state") in ("working", "tool", "waiting_permission") and w[sid], 15)
    check("interactive: working after sending", busy, engine.sessions.get(sid))
    if busy:
        print("       delay until the working state: %.0f ms" % ((time.time() - send_time) * 1000))
    human = engine.wait(lambda f: f.get("event") == "message.upserted" and f["data"]["message"]["role"] == "human", 15, at)
    check("interactive: message coming from the terminal", human and human["data"]["message"]["origin"] == "terminal", human)
    term.wait_for(r"Do you want to proceed", 25)
    waiting = engine.wait_world(lambda w: w[sid].get("state") == "waiting_permission" and w[sid], 15)
    check("interactive: hand raised, the process status is authoritative", waiting and waiting.get("stateSource") == "process" and (waiting.get("waiting") or {}).get("kind") == "permission", engine.sessions.get(sid))
    time.sleep(1.0)  # Claude Code ignores keys right after the dialog opens
    term.send("1", label="accept at the terminal")
    done = engine.wait_world(lambda w: w[sid].get("state") in ("done", "idle") and w[sid], 25)
    check("interactive: answer at the terminal, end of turn", done, engine.sessions.get(sid))
    seen = engine.states_of(sid, at)
    print("       states seen:", seen)
    check("interactive: tool seen after the permission", "tool" in seen or "working" in seen, seen)
    engine.wait_world(lambda w: w[sid].get("state") == "break" and w[sid], 10)
    check("interactive: goes on break after the delay", engine.sessions[sid].get("state") == "break", engine.sessions[sid].get("state"))
    # /clear: same process, different source identifier, same character.
    at = engine.mark()
    term.send("/clear")
    time.sleep(0.4)
    term.send("\r")
    changed = engine.wait(lambda f: f.get("event") == "session.updated" and f["data"]["sessionId"] == sid and (f["data"]["patch"].get("provider") or {}).get("sessionId") not in (None, first_uuid), 15, at)
    check("/clear: same session, source identifier changed", changed, [f for f in engine.frames[at:] if f.get("type") == "event"][-4:])
    if changed:
        notice = engine.wait(lambda f: f.get("event") == "message.upserted" and any((b.get("label") or {}).get("code") == "notice.conversation_reset" for b in f["data"]["message"]["blocks"]), 5, at)
        check("/clear: marker in the conversation", notice)
        term.send("SCENARIO:e2e-i2 Reply.")
        time.sleep(0.3)
        at2 = engine.mark()
        term.send("\r")
        again = engine.wait(lambda f: f.get("event") == "message.upserted" and any(b.get("text") == "Second conversation." for b in f["data"]["message"]["blocks"]), 20, at2)
        check("/clear: the continuation is displayed in the same place", again and again["data"]["sessionId"] == sid, again)
    engine.wait_world(lambda w: w[sid].get("state") in ("done", "idle") and w[sid], 10)
    term.send("/exit")
    time.sleep(0.4)
    term.send("\r")
    code = term.wait_exit(15)
    stopped = engine.wait_world(lambda w: w[sid].get("state") == "stopped" and w[sid], 15)
    check("interactive: /exit gives stopped", stopped, (code, engine.sessions.get(sid)))
    term.stop()
    check("interactive: a single session in the world", len(engine.sessions) == 1, list(engine.sessions))
    engine.validate("interactive")
    engine.stop()
    run.close()


def flow_kill():
    """SIGKILL in the middle of a command: we do not know how it ended, and we say so."""
    add_scenarios({"e2e-k": {"steps": steps_bash("./probe.sh sleep60"), "final": "Never seen."}})
    run = Run("e2e-k")
    init_repo(run.proj)
    settings = run.settings(events=[], extra={"permissions": {"allow": ["Bash(./probe.sh sleep60)"]}})
    engine = Engine(run, "--no-agents-cli", "--no-history")
    engine.hello()
    term = Term([CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual", "--name", "e2e-kill"], run.env(), run.proj, run.logs, name="kill")
    term.accept_trust()
    term.wait_for(r"manual mode on", 15)
    added = engine.wait(lambda f: f.get("event") == "session.added", 20)
    if not check("kill: session seen", added):
        term.stop()
        engine.stop()
        return
    sid = added["data"]["session"]["id"]
    term.send("SCENARIO:e2e-k Run ./probe.sh sleep60.")
    time.sleep(0.3)
    term.send("\r")
    tool = engine.wait_world(lambda w: w[sid].get("state") == "tool" and w[sid], 25)
    check("kill: the command is running", tool, engine.sessions.get(sid))
    kept = glob.glob(os.path.join(run.config, "sessions", "*.json"))
    os.kill(term.pid, signal.SIGKILL)
    lost = engine.wait_world(lambda w: w[sid].get("state") == "unknown" and w[sid], 10)
    check("kill: unknown with a reason, no invented end", lost and (lost.get("stateReason") or {}).get("code") == "state.process_lost" and lost.get("processAlive") is False, engine.sessions.get(sid))
    check("kill: session file left on disk, Shelltown does not touch it", kept and all(os.path.exists(p) for p in kept), kept)
    term.stop()
    engine.validate("kill")
    # The engine restarts: the lost session stays lost, never invented as idle.
    engine.stop()
    again = Engine(run, "--no-agents-cli", "--no-history")
    snapshot = None
    again.hello()
    snapshot = again.wait(lambda f: f.get("type") == "snapshot", 5)
    rows = [s for s in snapshot["data"]["sessions"] if s["id"] == sid]
    check("kill: after the engine restarts, still unknown", rows and rows[0]["state"] == "unknown", rows)
    again.stop()
    run.close()


def flow_worktree():
    """Real repository, real worktree, names with `.` and `_`: same room, transcript found."""
    add_scenarios({"e2e-w": {"steps": [], "final": "Termine e2e-w."}})
    run = Run("e2e-w")
    repo = os.path.join(run.dir, "code", "mon.depot_essai")
    tree = os.path.join(run.dir, "code", "arbre_un.deux")
    init_repo(repo)
    git(repo, "worktree", "add", "-q", "-b", "other-branch", tree)
    repo = os.path.realpath(repo)
    tree = os.path.realpath(tree)
    engine = Engine(run, "--no-agents-cli", "--no-history", "--archive-after-ms", "600000", "--room-linger-ms", "600000")
    engine.hello()
    env = run.env()
    for cwd in (repo, tree):
        res = run_cli(["-p", "SCENARIO:e2e-w Reply.", "--model", "haiku", "--max-turns", "2", "--permission-mode", "manual"], env, cwd, timeout=60)
        check("worktree: claude -p answers in %s" % os.path.basename(cwd), res.returncode == 0, res.stderr[:300])
    both = engine.wait_world(lambda w: len(w) >= 2 and all(s.get("state") == "stopped" for s in w.values()) and w, 20)
    check("worktree: two sessions seen, finished", both, engine.sessions)
    if both:
        rows = list(both.values())
        check("worktree: same room for the repository and its worktree", len({s["roomId"] for s in rows}) == 1, [s["roomId"] for s in rows])
        check("worktree: same project", len({s["projectId"] for s in rows}) == 1, [s["projectId"] for s in rows])
        branches = sorted(s.get("branch") or "" for s in rows)
        check("worktree: each its own branch", branches == ["other-branch", "primary"], branches)
        check("worktree: worktree name", any(s.get("worktree") == "arbre_un.deux" for s in rows), [s.get("worktree") for s in rows])
        check("worktree: each its own desk", len({s["seat"] for s in rows}) == 2, [s["seat"] for s in rows])
        dirs = sorted(os.path.basename(p) for p in glob.glob(os.path.join(run.config, "projects", "*")))
        print("       project folders:", dirs)
        check("worktree: `.` and `_` sanitised to `-` by the real binary", any("mon-depot-essai" in d for d in dirs) and any("arbre-un-deux" in d for d in dirs), dirs)
        for s in rows:
            total = engine.ok("transcript.page", {"sessionId": s["id"], "limit": 10})["total"]
            check("worktree: transcript found for %s" % (s.get("worktree") or "the repository"), total >= 2, total)
    engine.validate("worktree")
    engine.stop()
    run.close()


def flow_subagent():
    """Subagent: row in the session, separate conversation."""
    add_scenarios({
        "e2e-a": {"steps": [{"blocks": [{"type": "tool_use", "name": "Agent", "input": {"description": "Bench subagent", "prompt": "SCENARIO:e2e-a-enfant Run ls then report back.", "subagent_type": "general-purpose"}}]}], "final": "Termine e2e-a."},
        "e2e-a-enfant": {"steps": steps_bash("ls"), "final": "Subagent report."},
    })
    run = Run("e2e-a")
    init_repo(run.proj)
    settings = run.settings(events=[], extra={"permissions": {"allow": ["Bash(ls)"]}})
    engine = Engine(run, "--no-agents-cli", "--no-history", "--archive-after-ms", "600000", "--room-linger-ms", "600000")
    engine.hello()
    res = run_cli(["-p", "SCENARIO:e2e-a Launch the subagent.", "--model", "haiku", "--max-turns", "6", "--settings", settings, "--permission-mode", "manual"], run.env(), run.proj, timeout=90)
    check("subagent: claude -p answers", res.returncode == 0, res.stderr[:300])
    row = engine.wait_world(lambda w: next((s for s in w.values() if s.get("subagents")), None), 15)
    check("subagent: row in the session", row, engine.sessions)
    if row:
        sub = row["subagents"][0]
        check("subagent: type and description read from .meta.json", sub.get("type") == "general-purpose" and sub.get("description") == "Bench subagent", sub)
        page = engine.ok("transcript.page", {"sessionId": row["id"], "subagentId": sub["id"], "limit": 20})
        check("subagent: separate conversation", page["total"] >= 2, page["total"])
        main = engine.ok("transcript.page", {"sessionId": row["id"], "limit": 50})
        check("subagent: nothing mixed into the main conversation", not any(m.get("subagentId") for m in main["messages"]), main["total"])
        done = engine.wait_world(lambda w: w[row["id"]]["subagents"][0].get("state") == "done" and w[row["id"]], 15)
        check("subagent: finished", done, engine.sessions[row["id"]]["subagents"])
    engine.validate("subagent")
    engine.stop()
    run.close()


def flow_agents():
    """`claude agents --json --all`, the real one, in the isolated HOME: reference, rarely, breaks nothing."""
    add_scenarios({"e2e-g": {"steps": [], "final": "Termine e2e-g."}})
    run = Run("e2e-g")
    init_repo(run.proj)
    settings = run.settings(events=[])
    env = run.env()
    t = time.time()
    res = run_cli(["agents", "--json", "--all"], env, run.proj, timeout=30, stdin="")
    print("       cost of `claude agents --json --all` when empty: %.0f ms" % ((time.time() - t) * 1000))
    check("agents: the command exists and returns JSON", res.returncode == 0 and isinstance(json.loads(res.stdout or "null"), list), (res.returncode, res.stderr[:300]))
    engine = Engine(run, "--no-history", "--claude-bin", CLAUDE, "--agents-every-ms", "1500", "--agents-timeout-ms", "15000")
    engine.hello()
    term = Term([CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual", "--name", "e2e-agents"], env, run.proj, run.logs, name="agents")
    term.accept_trust()
    term.wait_for(r"manual mode on", 15)
    added = engine.wait(lambda f: f.get("event") == "session.added", 20)
    check("agents: session seen through the file", added)
    end = time.time() + 20
    calls = 0
    while time.time() < end and calls < 2:
        calls = engine.ok("diag.stats")["stats"]["agentListCalls"]
        time.sleep(0.5)
    check("agents: called by the engine, without breaking tracking", calls >= 2, calls)
    check("agents: the session file remains the source, a single session", len(engine.sessions) == 1, engine.sessions)
    listed = run_cli(["agents", "--json", "--all"], env, run.proj, timeout=30, stdin="")
    print("       fields of `claude agents` for an interactive session:", sorted({k for row in json.loads(listed.stdout or "[]") for k in row}), [row.get("kind") for row in json.loads(listed.stdout or "[]")])
    sid = added["data"]["session"]["id"] if added else None
    if sid:
        check("agents: state still correct", engine.sessions[sid].get("state") == "idle" and engine.sessions[sid].get("stateSource") == "process", engine.sessions[sid])
    term.send("/exit")
    time.sleep(0.4)
    term.send("\r")
    term.wait_exit(15)
    term.stop()
    engine.validate("agents")
    engine.stop()
    run.close()


FLOWS = {"print": flow_print, "interactive": flow_interactive, "kill": flow_kill, "worktree": flow_worktree, "subagent": flow_subagent, "agents": flow_agents}


def main():
    wanted = sys.argv[1:] or list(FLOWS)
    for name in wanted:
        print("--- flow", name)
        sys.stdout.flush()
        try:
            FLOWS[name]()
        except Exception as error:  # noqa: BLE001
            check("flow %s without exception" % name, False, repr(error))
    failed = [n for n, ok in results if not ok]
    print("=== %d checks, %d failed" % (len(results), len(failed)))
    for name in failed:
        print("FAILED:", name)
    sys.stdout.flush()
    os._exit(1 if failed else 0)


if __name__ == "__main__":
    main()
