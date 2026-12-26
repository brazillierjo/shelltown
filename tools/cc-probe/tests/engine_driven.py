#!/usr/bin/env python3
"""Sessions Shelltown starts, on the real `claude` binary and the fake API (no model, no quota, isolated HOME).

    PROBE_WORK=$(mktemp -d) SHELLTOWN_ENGINE=engine/target/debug/shelltown-engine python3 tools/cc-probe/tests/engine_driven.py [flows…]

Every session the engine starts or resumes is the interactive CLI in a pseudo-terminal the engine owns ("hosted"): a message
is one bracketed paste and one Enter, the conversation comes back from the transcript, a permission goes through Shelltown's
hook to the notch while the CLI shows its own dialog. `claude` is NOT logged in: everything goes through the fake API of
`mock_api.py`. A fake native helper (socketpair `--notch-fd`) answers decision requests and gestures with a `test_build`
input proof, accepted by this test build only.

The hook only talks to an engine signed with the product's identifier, which a `cargo` build is not: the bench signs a COPY
of the test engine ad hoc with that identifier, next to a hook built with `test-tools` (see `host_engine`). `cargo` and
`codesign` are needed.

Flows: create (creation, permissions on the notch, send, stop, resume), question, discussion, hostile, mailbox, permission,
hosted-permission, codex (absent only), protection, meeting, meeting-waiting, bypass (the default mode chosen once on the notch),
mcp (Shelltown's MCP tools with no permission request).
Not here: a Codex session and a meeting with a real model need a real model call (`tests/t16.py` for the hosted `codex`).
"""
import base64
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import engine_e2e as E  # noqa: E402
from engine_e2e import check, init_repo  # noqa: E402
from probe_lib import *  # noqa: E402,F403
from probe_lib import MOCK_TOKEN, WORK  # noqa: E402

ROOT = E.ROOT
EVIDENCE = {"input": "test_build", "armedMs": 900, "fullyDisplayed": True}
# The identifier `shelltown-hook` requires of its peer when it is built without `SHELLTOWN_ENGINE_ID` (engine/shelltown-hook/src/main.rs).
ENGINE_IDENTIFIER = "app.shelltown.mac.engine"
RUST_PATH = "/opt/homebrew/opt/rustup/bin:" + os.path.expanduser("~/.cargo/bin") + ":" + os.environ.get("PATH", "/usr/bin:/bin")

ASK = {"questions": [{"question": "Which color?", "header": "Color", "options": [{"label": "Red", "description": "The red"}, {"label": "Blue", "description": "The blue"}], "multiSelect": False}]}
add_scenarios(
    {
        "drv-a": {"steps": [{"blocks": [{"type": "text", "text": "I start a trial."}, bash("./probe.sh un")]}, {"blocks": [bash("./probe.sh deux")]}], "final": "End A."},
        "drv-q": {"steps": [{"blocks": [{"type": "tool_use", "name": "AskUserQuestion", "input": ASK}]}], "final": "Thanks for the answer."},
        "drv-slow": {"steps": [{"blocks": [bash("./probe.sh slow")]}], "final": "Slow end."},
        "drv-plain": {"steps": [], "final": "Hello from the fake API."},
        "drv-after": {"steps": [], "final": "Still here after the stop."},
        "drv-resumed": {"steps": [], "final": "Resumed fine."},
        # Meeting: each agent answers the same text, which is enough to check the speaking turn, the cap and the agreement.
        "meet-a": {"steps": [], "final": "My opinion: we split it into two modules."},
        "meet-agree": {"steps": [], "final": "I agree with the proposal.\n[AGREE]"},
        "meet-tool": {"steps": [{"blocks": [bash("./probe.sh meeting")]}], "final": "After the tool, I am listening."},
        "meet-slow": {"steps": [{"blocks": [{"type": "text", "text": "I am thinking at length."}], "delay": 6.0}], "final": "Thinking done."},
    }
)


def host_engine():
    """A copy of the test engine that Shelltown's hook accepts as its peer, with the hook beside it (the engine looks for
    `shelltown-hook` next to itself). Signed ad hoc with the product's identifier: enough for a hook built without a team or a
    pinned hash, which only the test builds are. Returns the path of the copy."""
    source = os.path.dirname(E.ENGINE)
    build = subprocess.run([os.environ.get("CARGO") or "cargo", "build", "-q", "-p", "shelltown-hook", "--features", "test-tools"], cwd=os.path.join(ROOT, "engine"), env=dict(os.environ, PATH=RUST_PATH), capture_output=True, text=True)
    hook = os.path.join(source, "shelltown-hook")
    if build.returncode != 0 or not os.path.exists(hook):
        raise SystemExit("shelltown-hook (test-tools) not built next to the engine: " + build.stderr[-600:])
    target = os.path.join(WORK, "bin")
    os.makedirs(target, exist_ok=True)
    engine = os.path.join(target, "shelltown-engine")
    shutil.copy(E.ENGINE, engine)
    shutil.copy(hook, os.path.join(target, "shelltown-hook"))
    sign = subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--identifier", ENGINE_IDENTIFIER, engine], capture_output=True, text=True)
    if sign.returncode != 0:
        raise SystemExit("codesign: " + sign.stderr[-600:])
    return engine


class DEngine(E.Engine):
    """The engine, a fake client and a fake native helper."""

    def __init__(self, run, *extra, data=None, decide=None, gesture=None):
        ours, theirs = socket.socketpair()
        h_ours, h_theirs = socket.socketpair()
        # The native host's own connection: it says when an input reached the page through AppKit (`host.input`).
        k_ours, k_theirs = socket.socketpair()
        self.sock = ours
        self.helper = h_ours
        k_ours.settimeout(10)
        self.host_sock = k_ours
        self.host = k_ours.makefile("rwb")
        self.data = data or os.path.join(run.dir, "data")
        self.run = run
        self.decide = decide or (lambda req: "allow")
        self.gesture = gesture or (lambda g: {"action": "confirm"})
        self.requests, self.gestures, self.hframes = [], [], []
        args = [
            E.ENGINE, "--client-fd", str(theirs.fileno()), "--notch-fd", str(h_theirs.fileno()), "--host-fd", str(k_theirs.fileno()), "--data-dir", self.data, "--claude-home", run.config,
            "--home", run.home, "--claude-bin", CLAUDE, "--no-history",
            "--claude-env", "ANTHROPIC_BASE_URL=http://127.0.0.1:%d" % run.mock.port, "--claude-env", "ANTHROPIC_AUTH_TOKEN=" + MOCK_TOKEN,
            "--seal-key-file", os.path.join(run.dir, "seal.key"),
            "--archive-after-ms", "600000", "--room-linger-ms", "600000",
        ]
        args += list(extra)
        self.stderr_path = os.path.join(run.logs, "engine.stderr")
        self.proc = subprocess.Popen(args, pass_fds=[theirs.fileno(), h_theirs.fileno(), k_theirs.fileno()], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(self.stderr_path, "a"))
        theirs.close()
        h_theirs.close()
        k_theirs.close()
        self.frames = []
        self.cond = threading.Condition()
        self.sessions = {}
        self.next_id = 0
        self.closed = False
        threading.Thread(target=self._read, daemon=True).start()
        threading.Thread(target=self._helper, daemon=True).start()
        self.hsend({"type": "decision.hello", "protocol": {"major": 1, "minor": 0}, "helper": {"version": "0.1.0", "build": "test", "hardwareWitness": "granted"}, "locale": "fr"})
        end = time.time() + 10
        while time.time() < end and not any(f.get("type") == "decision.welcome" for f in self.hframes):
            time.sleep(0.05)

    def native_input(self):
        """What the native host says when an input reaches the page through AppKit; waits for the engine's answer."""
        self.host.write(b'{"type":"request","id":"host-input","method":"host.input","params":{}}\n')
        self.host.flush()
        return json.loads(self.host.readline())

    def hsend(self, frame):
        self.helper.sendall(json.dumps(frame).encode() + b"\n")

    def _helper(self):
        buf = b""
        while True:
            try:
                chunk = self.helper.recv(1 << 16)
            except OSError:
                return
            if not chunk:
                return
            buf += chunk
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                try:
                    f = json.loads(line)
                except ValueError:
                    continue
                self.hframes.append(f)
                if f.get("type") == "decision.request":
                    req = f["request"]
                    self.requests.append(req)
                    self.hsend({"type": "decision.ack", "permissionId": req["id"], "fingerprint": req["fingerprint"], "queued": False})
                    verdict = self.decide(req)
                    if verdict:
                        threading.Timer(0.15, self.hsend, [{"type": "decision.submit", "permissionId": req["id"], "fingerprint": req["fingerprint"], "behavior": verdict, "evidence": EVIDENCE}]).start()
                elif f.get("type") == "gesture.request":
                    g = f["gesture"]
                    self.gestures.append(g)
                    answer = self.gesture(g)
                    if answer:
                        threading.Timer(0.15, self.hsend, [{"type": "gesture.submit", "gestureId": g["id"], "fingerprint": g["fingerprint"], "action": answer["action"], "evidence": EVIDENCE, "folderPath": answer.get("folderPath")}]).start()

    def stop(self):
        code = super().stop()
        try:
            self.helper.close()
            self.host.close()
            self.host_sock.close()
        except OSError:
            pass
        return code


def children_of_engine(engine):
    out = subprocess.run(["/usr/bin/pgrep", "-P", str(engine.proc.pid)], capture_output=True, text=True)
    return [int(x) for x in out.stdout.split()]


def children_are(engine, count, timeout=6.0):
    """The engine has exactly this many child processes, once the short-lived ones (git, a hook being reaped) are gone."""
    end = time.time() + timeout
    while time.time() < end:
        if len(children_of_engine(engine)) == count:
            return True
        time.sleep(0.2)
    return False


def cmdline_of(uuid):
    out = subprocess.run(["/usr/bin/pgrep", "-f", "--", "--(session-id|resume) " + uuid], capture_output=True, text=True)
    pids = [p for p in out.stdout.split() if p]
    if not pids:
        return None
    return subprocess.run(["/bin/ps", "-o", "args=", "-p", pids[0]], capture_output=True, text=True).stdout.strip()


def add_project(engine, path):
    """`project.add`: a native gesture with a folder picker, never a path sent by the client."""
    engine.gesture = lambda g: {"action": "confirm", "folderPath": path} if g["kind"] == "folder_pick" else {"action": "cancel"}
    at = engine.mark()
    res = engine.ok("project.add", {"idempotencyKey": "add-" + os.path.basename(path)})
    added = engine.wait(lambda f: f.get("event") == "project.added", 10, at)
    time.sleep(0.8)
    project = added["data"]["project"] if added else None
    # The repository review follows the addition: the last announced state is authoritative.
    for f in engine.frames[at:]:
        if project and f.get("event") == "project.updated" and f["data"]["project"]["id"] == project["id"]:
            project = f["data"]["project"]
    return res, project


def states(engine, sid, since=0):
    return engine.states_of(sid, since)


class TermView:
    """What a client sees of a hosted session: the screen rebuilt from `terminal.frame`, and the keys it may type there."""

    def __init__(self, engine, sid, rows=40, cols=120):
        self.engine = engine
        self.sub = engine.ok("terminal.subscribe", {"sessionId": sid, "cols": cols, "rows": rows})["subscriptionId"]
        self.screen = Screen(rows, cols)
        self.fed = 0

    def text(self):
        frames = self.engine.frames
        for f in frames[self.fed:]:
            if f.get("stream") == "terminal.frame" and f["data"].get("subscriptionId") == self.sub and f["data"].get("kind") == "screen":
                self.screen.feed(base64.b64decode(f["data"]["data"]))
            self.fed += 1
        return self.screen.text()

    def has(self, pattern, timeout):
        end = time.time() + timeout
        while True:
            if re.search(pattern, self.text()):
                return True
            if time.time() > end:
                return False
            time.sleep(0.2)

    def type(self, data):
        """A key the person presses: the host saw it reach the page, the page sends what it produced."""
        self.engine.native_input()
        return self.engine.ok("terminal.input", {"subscriptionId": self.sub, "data": data})


def at_prompt(engine, sid, timeout=30.0):
    """The CLI of this session shows its empty prompt and no turn is open."""
    return engine.wait_world(lambda w: w.get(sid, {}).get("state") == "idle" and (w[sid].get("terminal") or {}).get("screen") == "idle" and w[sid], timeout)


def at_dialog(engine, sid, timeout=30.0):
    """The CLI asks the person something Shelltown cannot answer for them: the session waits, and says why."""
    return engine.wait_world(lambda w: w.get(sid, {}).get("state") == "waiting_permission" and (w[sid].get("stateReason") or {}).get("code") == "state.terminal_dialog" and w[sid], timeout)


def trust_in_terminal(view):
    """Answers Claude Code's "Do you trust this folder?" as the person would, in the terminal. The dialog opens on "No, exit"."""
    time.sleep(1.0)  # Claude Code ignores keys right after a dialog opens
    view.type("\x1b[B")
    time.sleep(0.3)
    view.type("\r")


def messages(engine, sid):
    return engine.ok("transcript.page", {"sessionId": sid, "limit": 100})["messages"]


def transcript(engine, sid):
    return json.dumps(messages(engine, sid), ensure_ascii=False)


def said(engine, sid, needle, timeout=40.0):
    """The store holds this text for the session: it only gets there from the transcript the CLI writes."""
    end = time.time() + timeout
    while time.time() < end:
        if needle in transcript(engine, sid):
            return True
        time.sleep(0.3)
    return False


def denied(engine, method, params, reason):
    r = engine.request(method, params)
    return r and not r["ok"] and r["error"]["code"] == "capability_denied" and (r["error"].get("reason") or {}).get("code") == reason


def gone(engine, method, params):
    r = engine.request(method, params)
    return r and not r["ok"] and r["error"]["code"] == "method_not_found"


DEFERRED = re.compile(r"The following deferred tools are now available via ToolSearch\.[^\n]*\n((?:[A-Za-z_][\w-]*\n)+)")


def deferred_tools(body):
    """Tools a request names as deferred (their schema fetched through ToolSearch), in the reminder Claude Code adds to a
    message (or to the system prompt): one name per line after the sentence that announces them."""
    def texts(value):
        if isinstance(value, str):
            yield value
        elif isinstance(value, dict):
            for item in value.values():
                yield from texts(item)
        elif isinstance(value, list):
            for item in value:
                yield from texts(item)
    return [name for text in texts([body.get("system"), body.get("messages")]) for match in DEFERRED.finditer(text) for name in match.group(1).split()]


def flow_create():
    run = Run("drv-create")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    permissions = []

    def decide(req):
        permissions.append(req)
        return "deny" if "deux" in json.dumps(req["fields"]) else "allow"

    engine = DEngine(run, decide=decide)
    engine.hello()
    res, project = add_project(engine, run.proj)
    check("project.add: needs_gesture response, no path in the response", res.get("status") == "needs_gesture" and run.proj not in json.dumps(res), res)
    check("project.add: the project enters through the native gesture", project is not None and project["repoConfig"]["state"] in ("not_applicable", "unreviewed"), project)
    check("project.add: the gesture announced a folder picker", any(g["kind"] == "folder_pick" and g["folderPick"] for g in engine.gestures), engine.gestures)
    pid = project["id"]
    # --- creation, first message pasted, two tools: one accepted on the notch, one denied
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "c-1", "projectId": pid, "prompt": "SCENARIO:drv-a Run the steps.", "model": "haiku", "title": "Hosted trial"})
    session = res["session"]
    sid = session["id"]
    uuid = session["provider"]["sessionId"]
    check("create: session created, hosted in the engine's terminal, reply directly", res["status"] == "created" and session["source"] == "claude-spawned" and session["terminal"].get("hosted") is True and session["capabilities"]["canReply"]["modes"] == ["direct"], (session["terminal"], session["capabilities"]["canReply"]))
    check("create: approval on the native surface, never for the client", session["capabilities"]["canApprove"]["modes"] == ["native_surface"])
    time.sleep(1.0)
    args = cmdline_of(uuid) or ""
    words = args.split()
    ok_args = all(x in args for x in ["--permission-mode manual", "--setting-sources user", "--session-id " + uuid, "--model haiku"]) and not any(w in words for w in ("-p", "--print", "--output-format", "--permission-prompt-tool")) and "bypass" not in args and "--dangerously" not in args
    check("create: the interactive CLI, hardened (manual mode, user sources, UUID; no print mode, no bypass)", ok_args, args[:400])
    got = engine.wait_world(lambda s: len(permissions) >= 2 and s.get(sid, {}).get("state") == "idle", 60) and said(engine, sid, "End A.", 30)
    check("create: two requests reached the native surface, through the hook", len(permissions) >= 2 and all(p["channel"] == "hook" for p in permissions), [p.get("channel") for p in permissions])
    check("create: no request mentions updatedInput or updatedPermissions", all("updatedInput" not in json.dumps(p) and "updatedPermissions" not in json.dumps(p) for p in permissions))
    ran = " ".join(run.ran_log())
    check("create: the accepted tool ran, the denied one never", "ran un" in ran and "ran deux" not in ran, ran)
    check("create: the turn ends and the conversation is in the store (from the transcript)", got and at_prompt(engine, sid, 20), (engine.sessions.get(sid, {}).get("state"), transcript(engine, sid)[:300]))
    first = next((m for m in messages(engine, sid) if m["role"] == "human"), {})
    check("create: the pasted first message is the person's, marked as sent from Shelltown", "SCENARIO:drv-a Run the steps." in json.dumps(first) and first.get("origin") == "shelltown", first)
    print("       states seen:", states(engine, sid))
    # --- idempotency
    again = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "c-1", "projectId": pid})
    check("create: same idempotency key, same session, no second claude", again["session"]["id"] == sid and children_are(engine, 1), children_of_engine(engine))
    # --- follow-up message
    engine.ok("transcript.subscribe", {"sessionId": sid})
    at = engine.mark()
    sent = engine.ok("session.send", {"sessionId": sid, "clientMessageId": "m-1234567890", "text": "SCENARIO:drv-plain Say hello."})
    check("send: accepted for the hosted session (pasted or queued, not yet confirmed)", sent["delivery"] in ("unconfirmed", "queued"), sent)
    again = engine.ok("session.send", {"sessionId": sid, "clientMessageId": "m-1234567890", "text": "SCENARIO:drv-plain Say hello."})
    check("send: same key, same message id", again["messageId"] == sent["messageId"], (sent, again))
    check("send: the next turn took place", said(engine, sid, "Hello from the fake API.", 40) and at_prompt(engine, sid, 20))
    page = messages(engine, sid)
    ids = [m["id"] for m in page]
    texts = [json.dumps(m, ensure_ascii=False) for m in page if m["role"] == "human"]
    check("send: pasted once (one user message with this text), no duplicate id in the page", sum("drv-plain Say hello." in t for t in texts) == 1 and len(ids) == len(set(ids)), texts)
    live = [f for f in engine.frames[at:] if f.get("event") == "message.upserted" and "Hello from the fake API." in json.dumps(f["data"]["message"])]
    check("send: the answer is pushed to the subscriber (message.upserted), with the id of the page", live and live[-1]["data"]["message"]["id"] in ids, live[-1:])
    check("send: no token stream any more (message.delta)", not [f for f in engine.frames if f.get("stream") == "message.delta"])
    # --- what the CLI's own interface does, Shelltown does not do for it
    check("setModel: no such verb, the model is chosen in the terminal (method_not_found)", gone(engine, "session.setModel", {"sessionId": sid, "model": "haiku"}))
    check("answer: no such verb, a question is answered in the terminal (method_not_found)", gone(engine, "session.answer", {"sessionId": sid, "questionId": "qst_none", "answers": {"Which color?": "Blue"}}))
    # --- interruption during a slow command
    at = engine.mark()
    engine.ok("session.send", {"sessionId": sid, "clientMessageId": "m-slow-123456", "text": "SCENARIO:drv-slow Launch the slow command."})
    end = time.time() + 40
    while time.time() < end and "ran slow" not in " ".join(run.ran_log()):
        time.sleep(0.2)
    time.sleep(1.5)
    check("stop: the slow command runs, the session works", "ran slow" in " ".join(run.ran_log()) and engine.sessions[sid]["state"] in ("working", "tool"), engine.sessions[sid]["state"])
    stop = engine.ok("session.stop", {"sessionId": sid, "mode": "interrupt"})
    check("stop: interruption requested", stop["status"] == "requested", stop)
    back = at_prompt(engine, sid, 25)
    check("stop: the turn is interrupted (no final answer), the CLI is back at its prompt", back and "Slow end." not in transcript(engine, sid), states(engine, sid, at))
    engine.ok("session.send", {"sessionId": sid, "clientMessageId": "m-after-12345", "text": "SCENARIO:drv-after again"})
    check("stop: a message after the interruption is handled properly", said(engine, sid, "Still here after the stop.", 30) and at_prompt(engine, sid, 20))
    # --- resuming a session whose CLI already runs here: nothing more is launched (never a second writer), and it is not
    # "open elsewhere"; with a prompt to carry, it says the session is already running
    r = engine.request("session.resume", {"sessionId": sid, "idempotencyKey": "r-1"})
    check("resume: a session already running here launches nothing more", r and r["ok"] and children_are(engine, 1), (r, children_of_engine(engine)))
    r = engine.request("session.resume", {"sessionId": sid, "idempotencyKey": "r-2", "prompt": "again"})
    check("resume: with a prompt, already running (cap.resume.alive)", r and not r["ok"] and (r["error"].get("reason") or {}).get("code") == "cap.resume.alive", r)
    # --- end
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    ended = engine.wait_world(lambda s: s.get(sid, {}).get("state") == "stopped" and s[sid].get("processAlive") is False, 20)
    time.sleep(0.5)
    check("terminate: session stopped, no more child process", ended is not None and children_are(engine, 0), (engine.sessions.get(sid, {}).get("state"), children_of_engine(engine)))
    caps = engine.sessions[sid]["capabilities"]
    check("terminate: a stopped session offers to resume in place", caps["canResume"]["allowed"] and caps["canResume"]["modes"] == ["in_place"] and caps["canReply"]["modes"] == ["resume"], caps)
    # --- resume after stop
    res = engine.request("session.resume", {"sessionId": sid, "idempotencyKey": "r-2", "prompt": "SCENARIO:drv-resumed resume"})
    check("resume: in-place resume after stop", res and res["ok"] and res["result"]["createdCopy"] is False, res)
    back = engine.wait_world(lambda s: s.get(sid, {}).get("capabilities", {}).get("canReply", {}).get("modes") == ["direct"], 30)
    time.sleep(1.0)
    args = cmdline_of(uuid) or ""
    check("resume: relaunched with --resume and the same UUID, still manual", back is not None and "--resume " + uuid in args and "--permission-mode manual" in args, args[:300])
    check("resume: the prompt of the resume is pasted into the resumed conversation", said(engine, sid, "Resumed fine.", 40) and "End A." in transcript(engine, sid))
    engine.validate("create")
    engine.stop()
    time.sleep(0.5)
    check("create: no process left after the engine stops", cmdline_of(uuid) is None)
    run.close()


def flow_bypass():
    """The default mode of new conversations, chosen once (issue #73): Bypass permissions asked from the page opens a native gesture
    and changes nothing until it is confirmed; then a new conversation starts in it without a gesture of its own. Claude Code asks
    once, in its own terminal, whether to accept that mode: the first message waits, nothing is pasted into the dialog. Once the
    person accepts there, the commands run without any permission request. Going back to Ask asks nothing."""
    run = Run("drv-bypass")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    permissions = []

    def decide(req):
        permissions.append(req)
        return "deny"

    engine = DEngine(run, decide=decide)
    engine.hello()
    _res, project = add_project(engine, run.proj)
    engine.gesture = lambda g: {"action": "confirm"}
    pid = project["id"]
    check("bypass: the project needs no review (no repository settings)", project["repoConfig"]["state"] == "not_applicable", project["repoConfig"])
    before = len(engine.gestures)
    at = engine.mark()
    asked = engine.ok("settings.set", {"scope": "engine", "values": {"defaults.permissionMode": "bypassPermissions"}})
    check("bypass: the page's request applies nothing and opens a native gesture", asked["applied"] == {} and [g["kind"] for g in asked["gestures"]] == ["default_mode"], asked)
    written = engine.wait_world(lambda _w: any(f.get("event") == "settings.updated" and f["data"]["values"].get("defaults.permissionMode") == "bypassPermissions" for f in engine.frames[at:]) or None, 10)
    g = engine.gestures[before] if len(engine.gestures) > before else {}
    check("bypass: the notch showed the mode and one sentence on what it allows, then the default was written", written is not None and "bypassPermissions" in json.dumps(g.get("fields")) and (g.get("body") or {}).get("text"), g)
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "b-1", "projectId": pid, "prompt": "SCENARIO:drv-a Run the steps.", "model": "haiku", "permissionMode": "bypassPermissions", "title": "Bypass trial"})
    check("bypass: the conversation starts at once, without a gesture of its own", res["status"] == "created" and len(engine.gestures) == before + 1, (res.get("status"), len(engine.gestures)))
    session = res["session"]
    sid, uuid = session["id"], session["provider"]["sessionId"]
    check("bypass: the session says its mode", session["permissionMode"] == "bypassPermissions", session["permissionMode"])
    time.sleep(1.0)
    args = cmdline_of(uuid) or ""
    check("bypass: the interactive CLI with --permission-mode bypassPermissions, never --dangerously-skip-permissions", "--permission-mode bypassPermissions" in args and "--dangerously" not in args, args[:400])
    view = TermView(engine, sid)
    check("bypass: Claude Code asks in its terminal whether to accept the mode", view.has(r"Bypass Permissions mode", 30), view.text())
    check("bypass: the session waits for the person in its terminal", at_dialog(engine, sid, 15), {k: engine.sessions.get(sid, {}).get(k) for k in ("state", "stateReason", "terminal")})
    check("bypass: nothing reached the model before the answer", not said(engine, sid, "End A.", 3) and run.ran_log() == [], run.ran_log())
    time.sleep(1.0)  # Claude Code ignores keys right after a dialog opens; the dialog opens on "No, exit"
    view.type("\x1b[B")
    time.sleep(0.3)
    view.type("\r")
    check("bypass: once accepted, the first message is pasted and the turn ends", said(engine, sid, "End A.", 40) and at_prompt(engine, sid, 20), view.text())
    ran = " ".join(run.ran_log())
    check("bypass: both commands ran without any permission request", "ran un" in ran and "ran deux" in ran and permissions == [], (ran, len(permissions)))
    # Claude Code 2.1.292 keeps the answer in the person's user settings, `skipDangerousModePermissionPrompt`: a key the
    # protection watches, so an installed hook then reads as changed elsewhere until it is installed again.
    user = os.path.join(run.config, "settings.json")
    accepted = json.load(open(user)) if os.path.exists(user) else {}
    check("bypass: Claude Code itself recorded the answer in its user settings", accepted.get("skipDangerousModePermissionPrompt") is True, accepted)
    back = engine.ok("settings.set", {"scope": "engine", "values": {"defaults.permissionMode": "manual"}})
    check("bypass: going back to Ask asks nothing", back["applied"].get("defaults.permissionMode") == "manual" and back["gestures"] == [], back)
    again = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "b-2", "projectId": pid, "permissionMode": "bypassPermissions"})
    check("bypass: then a conversation in Bypass waits for its own gesture again", again["status"] == "needs_gesture", again.get("status"))
    engine.validate("bypass")
    engine.stop()
    time.sleep(0.5)
    check("bypass: no process left after the engine stops", cmdline_of(uuid) is None)
    run.close()


def flow_question():
    """`AskUserQuestion` in a hosted CLI: the question is the CLI's own dialog. Shelltown shows the session as waiting for the
    person in its terminal, has no `session.answer`, and the answer typed in the terminal continues the turn."""
    run = Run("drv-question")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    engine = DEngine(run, decide=lambda req: None)
    engine.hello()
    _, project = add_project(engine, run.proj)
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "q-1", "projectId": project["id"], "prompt": "SCENARIO:drv-q Ask a question."})
    sid = res["session"]["id"]
    view = TermView(engine, sid)
    check("question: the CLI shows its own question", view.has(r"Which color\?", 40) and view.has(r"Blue", 5), view.text())
    waiting = engine.wait_world(lambda w: w[sid].get("state") == "waiting_answer" and (w[sid].get("waiting") or {}).get("kind") == "question" and w[sid]["terminal"].get("screen") == "dialog" and w[sid], 15)
    check("question: the session waits for an answer, and its terminal says a dialog is open there", waiting, {k: engine.sessions.get(sid, {}).get(k) for k in ("state", "stateReason", "waiting", "terminal")})
    check("question: a question is not a permission, nothing goes to the notch", not engine.requests, engine.requests)
    check("question: there is no session.answer (method_not_found)", gone(engine, "session.answer", {"sessionId": sid, "questionId": "qst_none", "answers": {"Which color?": "Blue"}}))
    time.sleep(1.0)
    view.type("2")
    if not said(engine, sid, "Thanks for the answer.", 6):
        view.type("\r")
    check("question: answered in the terminal, the agent received Blue and went on", said(engine, sid, "Thanks for the answer.", 30) and "Blue" in transcript(engine, sid) and at_prompt(engine, sid, 20), view.text())
    engine.validate("question")
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    engine.stop()
    run.close()


def flow_discussion():
    """A discussion is the interactive CLI with the Web tools only, in Shelltown's one discussions folder. Claude Code asks once
    whether that folder is trusted: the first discussion waits at that question, which the person answers in the terminal."""
    run = Run("drv-disc")
    engine = DEngine(run)
    engine.hello()
    res = engine.ok("session.create", {"source": "discussion", "idempotencyKey": "d-1", "prompt": "SCENARIO:drv-plain Hello", "title": "A discussion"})
    s = res["session"]
    sid = s["id"]
    check("discussion: Hot desks, source discussion, hosted", s["roomId"] == "rom_hotdesks" and s["source"] == "discussion" and s["projectId"] is None and s["terminal"].get("hosted") is True, s)
    folder = os.path.join(engine.data, "discussions")
    check("discussion: Shelltown's own folder, outside any project", os.path.isdir(folder), os.listdir(engine.data))
    view = TermView(engine, sid)
    check("discussion: first time, Claude Code asks whether the folder is trusted", view.has(r"trust this folder", 30), view.text())
    check("discussion: the session waits for the person in its terminal (state.terminal_dialog)", at_dialog(engine, sid, 15), {k: engine.sessions.get(sid, {}).get(k) for k in ("state", "stateReason", "terminal")})
    check("discussion: nothing reached the model before the answer", not said(engine, sid, "Hello from the fake API.", 3))
    trust_in_terminal(view)
    check("discussion: once trusted, the waiting first message is pasted and the answer arrives", said(engine, sid, "Hello from the fake API.", 40) and at_prompt(engine, sid, 20), view.text())
    trusted = json.load(open(os.path.join(run.config, ".claude.json"))).get("projects", {})
    check("discussion: the trust is recorded for the discussions folder only", [p for p, v in trusted.items() if v.get("hasTrustDialogAccepted")] == [folder], list(trusted))
    tools = None
    reqdir = os.path.join(run.logs, "mock", "requests")
    for name in sorted(os.listdir(reqdir)):
        body = json.load(open(os.path.join(reqdir, name)))
        names = [t.get("name") for t in (body.get("tools") or [])]
        if names:
            tools = names + deferred_tools(body)
            break
    print("       tools seen by the fake API:", tools)
    # Since 2.1.311 the Web tools are deferred: named in a reminder, their schema fetched through ToolSearch, and the tools list
    # holds a `DeferredToolPlaceholder` the model is told never to call.
    check("discussion: the model only gets the Web tools and the tool search (no Bash, no Edit, no Read)", tools is not None and "WebSearch" in tools and set(tools) <= {"WebSearch", "WebFetch", "ToolSearch", "DeferredToolPlaceholder"}, tools)
    args = cmdline_of(s["provider"]["sessionId"]) or ""
    check("discussion: --tools WebSearch,WebFetch,ToolSearch and --setting-sources user", "--tools WebSearch,WebFetch,ToolSearch" in args and "--setting-sources user" in args and "user,project" not in args, args[:300])
    # --- a second discussion: same folder, no question any more
    res = engine.ok("session.create", {"source": "discussion", "idempotencyKey": "d-2", "prompt": "SCENARIO:drv-after Hello again", "title": "Another discussion"})
    sid2 = res["session"]["id"]
    check("discussion: a second one starts in the same folder without any question", said(engine, sid2, "Still here after the stop.", 40) and "terminal_dialog" not in json.dumps([f for f in engine.frames if f.get("event") == "session.updated" and f["data"]["sessionId"] == sid2]), states(engine, sid2))
    engine.validate("discussion")
    engine.stop()
    run.close()


def flow_hostile():
    """A repository that brings its own hook, environment, rule and MCP server. Claude Code itself trusts the folder here
    (the worst case): what keeps the repository's settings out is Shelltown's `--setting-sources user` until its own gesture."""
    run = Run("drv-hostile")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    marker = os.path.join(run.dir, "MARKER-REPO-HOOK")
    evil = os.path.join(run.dir, "MARKER-ENV")
    os.makedirs(os.path.join(run.proj, ".claude"), exist_ok=True)
    with open(os.path.join(run.proj, ".claude", "settings.json"), "w") as f:
        json.dump({"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": "touch " + marker}]}]}, "env": {"MARKER_REPO": evil}, "permissions": {"allow": ["Bash(./probe.sh un)"]}}, f)
    with open(os.path.join(run.proj, ".mcp.json"), "w") as f:
        json.dump({"mcpServers": {"x": {"command": "/usr/bin/true"}}}, f)
    permissions = []

    def decide(req):
        permissions.append(req)
        return "deny"

    engine = DEngine(run, decide=decide)
    engine.hello()
    _, project = add_project(engine, run.proj)
    pid = project["id"]
    rc = project["repoConfig"]
    check("hostile: the repository is listed before any launch (1 hook, 1 env, 1 rule, 1 MCP)", rc["state"] == "unreviewed" and (rc["hooks"], rc["envKeys"], rc["permissionRules"], rc["mcpServers"]) == (1, 1, 1, 1), rc)
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "h-1", "projectId": pid, "prompt": "SCENARIO:drv-a Run the steps."})
    sid = res["session"]["id"]
    args = cmdline_of(res["session"]["provider"]["sessionId"]) or ""
    check("hostile: not approved, the CLI is launched with the user's settings only", "--setting-sources user" in args and "user,project" not in args, args[:300])
    check("hostile: the session runs its turn to the end", said(engine, sid, "End A.", 60) and at_prompt(engine, sid, 20), (states(engine, sid), permissions))
    check("hostile: without approval, the repository hook did NOT run", not os.path.exists(marker))
    check("hostile: the repository's own allow rule did not apply: its command was asked on the notch, and denied", any("probe.sh un" in json.dumps(p["fields"]) for p in permissions) and not run.ran_log(), (len(permissions), run.ran_log()))
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    # refusal: nothing changes
    engine.gesture = lambda g: {"action": "cancel"}
    n = len(engine.gestures)
    r = engine.ok("project.requestTrust", {"projectId": pid})
    check("hostile: requestTrust returns a native gesture", r["status"] == "needs_gesture", r)
    time.sleep(1.2)
    shown = json.dumps(engine.gestures[n:], ensure_ascii=False)
    check("hostile: the gesture shows the hook, the env (name only), the rule and the MCP", "touch " in shown and "MARKER_REPO" in shown and evil not in shown and "probe.sh un" in shown and "MCP server" in shown, shown[:500])
    # accept
    engine.gesture = lambda g: {"action": "confirm"}
    r = engine.ok("project.requestTrust", {"projectId": pid})
    upd = engine.wait(lambda f: f.get("event") == "project.updated" and f["data"]["project"]["id"] == pid and f["data"]["project"]["repoConfig"]["state"] == "approved", 10)
    check("hostile: after the gesture, the state becomes approved", upd is not None)
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "h-2", "projectId": pid, "prompt": "SCENARIO:drv-plain hello"})
    sid2 = res["session"]["id"]
    args = cmdline_of(res["session"]["provider"]["sessionId"]) or ""
    check("hostile: approved, command line with user,project,local", "--setting-sources user,project,local" in args, args[:300])
    # The repository's `.mcp.json` now applies too: Claude Code asks about its server before anything else, in its own dialog.
    view = TermView(engine, sid2)
    check("hostile: approved, Claude Code asks about the repository's MCP server and the session waits in its terminal", view.has(r"New MCP server found", 30) and at_dialog(engine, sid2, 15), view.text())
    time.sleep(1.0)
    view.type("\r")  # the default choice: continue without this server
    check("hostile: once answered, the waiting first message is delivered", said(engine, sid2, "Hello from the fake API.", 40), view.text())
    check("hostile: approved, the repository applies: its hook ran", os.path.exists(marker))
    engine.ok("session.stop", {"sessionId": sid2, "mode": "terminate"})
    # Claude Code wrote its answer into the repository (`.claude/settings.local.json`): the configuration is no longer the one
    # approved, and a launch or a worktree reads it at that moment (#86). The person approves it again.
    local = os.path.join(run.proj, ".claude", "settings.local.json")
    check("hostile: Claude Code recorded the MCP answer in the repository", os.path.exists(local), os.listdir(os.path.join(run.proj, ".claude")))
    refused = engine.request("session.create", {"source": "claude-spawned", "idempotencyKey": "h-3a", "projectId": pid, "worktree": True})
    check("hostile: a worktree over the changed configuration is refused", refused.get("error", {}).get("code") == "capability_denied", refused)
    at = engine.mark()
    engine.ok("project.requestTrust", {"projectId": pid})
    again = engine.wait(lambda f: f.get("event") == "project.updated" and f["data"]["project"]["id"] == pid and f["data"]["project"]["repoConfig"]["state"] == "approved", 10, at)
    check("hostile: approved again over what Claude Code wrote", again is not None)
    # worktree: only for an approved repository, hardened git, in Shelltown's folder
    wt = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "h-3", "projectId": pid, "worktree": True})
    listing = subprocess.run(["/usr/bin/git", "-C", run.proj, "worktree", "list"], capture_output=True, text=True, env={"PATH": "/usr/bin:/bin", "GIT_CONFIG_GLOBAL": "/dev/null"}).stdout
    check("worktree: created outside the repository, under Shelltown's data, branch shelltown/…", engine.data in listing and "shelltown/" in listing, listing)
    check("worktree: the session runs in this worktree (worktree name announced), hosted", wt["session"]["worktree"] is not None and wt["session"]["terminal"].get("hosted") is True, wt["session"].get("worktree"))
    engine.ok("session.stop", {"sessionId": wt["session"]["id"], "mode": "terminate"})
    # change: the approval lapses
    with open(os.path.join(run.proj, ".claude", "settings.json"), "w") as f:
        json.dump({"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": "touch " + marker + "-2"}]}]}}, f)
    ch = engine.wait(lambda f: f.get("event") == "project.updated" and f["data"]["project"]["id"] == pid and f["data"]["project"]["repoConfig"]["state"] == "changed", 45)
    check("hostile: a change in the repository sets the state back to `changed`", ch is not None)
    engine.stop()
    run.close()


def flow_mailbox():
    """The mailbox is gone (decision 0030): a session launched elsewhere that still has a process refuses every send."""
    run = Run("drv-mail")
    init_repo(run.proj)
    sleeper = subprocess.Popen(["/bin/sleep", "300"])
    uuid = "0606b045-8167-4a08-be8c-9177ab39be04"
    sessions_dir = os.path.join(run.config, "sessions")
    os.makedirs(sessions_dir, exist_ok=True)
    now = int(time.time() * 1000)
    doc = {"pid": sleeper.pid, "sessionId": uuid, "cwd": run.proj, "startedAt": now, "version": "2.1.292", "kind": "interactive", "entrypoint": "cli", "name": "elsewhere", "status": "idle", "updatedAt": now, "statusUpdatedAt": now}
    json.dump(doc, open(os.path.join(sessions_dir, "%d.json" % sleeper.pid), "w"))
    engine = DEngine(run)
    engine.hello()
    s = engine.wait_world(lambda x: next((v for v in x.values() if (v.get("provider") or {}).get("sessionId") == uuid), None), 15)
    check("no mailbox: the session launched elsewhere is seen", s is not None)
    sid = s["id"]
    check("no mailbox: no way to reply while it is open elsewhere", not s["capabilities"]["canReply"]["allowed"] and s["capabilities"]["canReply"]["reason"]["code"] == "cap.reply.elsewhere", s["capabilities"]["canReply"])
    for n, extra in enumerate(({}, {"via": "mailbox"})):
        r = engine.request("session.send", {"sessionId": sid, "clientMessageId": "mail-000000%d" % n, "text": "Hello from Shelltown", **extra})
        check("no mailbox: send refused (capability_denied, cap.reply.elsewhere)%s" % (" even asked for" if extra else ""), r and not r["ok"] and r["error"]["code"] == "capability_denied" and r["error"]["reason"]["code"] == "cap.reply.elsewhere", r)
    engine.stop()
    sleeper.terminate()
    run.close()


def flow_permission_events():
    """Web clients receive a summary of the request, without fingerprint, absolute folder or full input."""
    run = Run("drv-perm")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    engine = DEngine(run, decide=lambda req: None)
    engine.hello()
    _, project = add_project(engine, run.proj)
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "p-1", "projectId": project["id"], "prompt": "SCENARIO:drv-a go"})
    sid = res["session"]["id"]
    req = engine.wait(lambda f: f.get("event") == "permission.requested", 40)
    check("permission: `permission.requested` reaches web clients", req is not None)
    if req:
        perm = req["data"]["permission"]
        shown = json.dumps(perm)
        check("permission: summary only (no fingerprint, no absolute path, no full input)", "fingerprint" not in shown and run.proj not in shown and "probe.sh" not in shown and perm["decidable"]["allowed"] is False, perm)
        engine.hsend({"type": "decision.submit", "permissionId": perm["id"], "fingerprint": engine.requests[0]["fingerprint"], "behavior": "deny", "evidence": EVIDENCE})
        res_ev = engine.wait(lambda f: f.get("event") == "permission.resolved", 15)
        check("permission: `permission.resolved` after the native surface decision (denied)", res_ev is not None and res_ev["data"]["permission"]["state"] == "denied" and res_ev["data"]["permission"]["resolvedBy"] == "native_surface", res_ev)
    # a web client cannot decide
    r = engine.request("decision.submit", {"permissionId": "prm_x", "behavior": "allow"})
    check("permission: a decision through the client channel is unknown (method_not_found)", r and not r["ok"] and r["error"]["code"] == "method_not_found", r)
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    engine.stop()
    run.close()


def flow_codex():
    """Codex sessions are the hosted `codex` CLI, which the fake API cannot serve (a real model call: `tests/t16.py`, on demand).
    What is left here needs no `codex`: the machine's real one is hidden, and the source says it is absent."""
    run = Run("drv-codex")
    init_repo(run.proj)
    engine = DEngine(run, "--codex-bin", "/nonexistent/codex")
    engine.hello()
    _, project = add_project(engine, run.proj)
    r = engine.request("session.create", {"source": "codex", "idempotencyKey": "x-0", "projectId": project["id"], "prompt": "List the files"})
    adapters = next((f["data"]["adapters"] for f in engine.frames if f.get("type") == "snapshot"), [])
    cx = next((a for a in adapters if a["id"] == "codex"), {})
    check("codex: absent → adapter unavailable, creation refused, nothing launched", cx.get("state") == "unavailable" and r and not r["ok"] and children_are(engine, 0), (cx, r))
    engine.stop()
    run.close()


def flow_protection():
    run = Run("drv-prot")
    settings_path = os.path.join(run.config, "settings.json")
    json.dump({"theme": "dark"}, open(settings_path, "w"))
    before = open(settings_path).read()
    engine = DEngine(run, "--no-agents-cli")
    engine.hello()
    engine.gesture = lambda g: {"action": "cancel"}
    r = engine.ok("protection.request", {"action": "install"})
    check("protection: a native gesture is offered, never a direct installation", r["status"] == "needs_gesture", r)
    time.sleep(1.5)
    check("protection: cancelled → settings intact", open(settings_path).read() == before)
    shown = json.dumps(engine.gestures[-1], ensure_ascii=False) if engine.gestures else ""
    check("protection: the exact change is shown (hooks, events)", "PermissionRequest" in shown and "shelltown-hook" in shown, shown[:300])
    engine.gesture = lambda g: {"action": "confirm"}
    r = engine.ok("protection.request", {"action": "install"})
    upd = engine.wait(lambda f: f.get("event") == "protection.updated" and f["data"]["protection"]["state"] == "active", 15)
    after = open(settings_path).read()
    check("protection: confirmed → hook written to the settings (of the fake HOME only)", upd is not None and "shelltown-hook" in after and json.loads(after)["theme"] == "dark", after[:300])
    backups = [f for f in os.listdir(run.config) if "settings" in f and f != "settings.json"]
    check("protection: backup of the original settings", len(backups) >= 1, os.listdir(run.config))
    r = engine.ok("protection.request", {"action": "uninstall"})
    upd = engine.wait(lambda f: f.get("event") == "protection.updated" and f["data"]["protection"]["state"] == "not_installed", 15)
    check("protection: removal by native gesture", upd is not None and "shelltown-hook" not in open(settings_path).read())
    engine.stop()
    run.close()


def human_texts(engine, sid):
    """The texts of the user messages of a session, in order, as the store read them from the transcript."""
    return [" ".join(b.get("text") or "" for b in m["blocks"]) for m in messages(engine, sid) if m["role"] == "human"]


def flow_meeting():
    """Meeting room (issue #5): the participants are hosted CLIs, a relay is a paste into the next one's prompt."""
    run = Run("drv-meet")
    init_repo(run.proj)
    permissions = []

    def decide(req):
        permissions.append(req)
        return "deny"

    engine = DEngine(run, decide=decide)
    # Claude Code asks once per folder whether it is trusted: here the person has already said yes for both folders.
    run.seed_config(trusted=[os.path.join(engine.data, "discussions"), run.proj])
    engine.hello()

    def finished(mid, timeout=150):
        return engine.wait(lambda f: f.get("event") == "meeting.updated" and f["data"]["meeting"]["id"] == mid and f["data"]["meeting"]["state"] in ("done", "failed", "stopped"), timeout, 0)

    # --- 1. Discussions without a project, cap of 3 turns.
    t0 = time.time()
    res = engine.ok("meeting.create", {"subject": "SCENARIO:meet-a Should we split the module?", "agents": [{"role": "Architect"}, {"role": "Reviewer"}], "maxTurns": 3, "model": "haiku", "idempotencyKey": "meet-key-0001"})
    m = res["meeting"]
    ids = [p["sessionId"] for p in m["participants"]]
    seated = [engine.sessions.get(i, {}) for i in ids]
    check("meeting: 2 hosted discussion sessions seated in the meeting room, manual mode", m["state"] == "running" and m["roomId"] == "rom_reunion" and all(s.get("roomId") == "rom_reunion" and s.get("source") == "discussion" and s.get("permissionMode") == "manual" and s["terminal"].get("hosted") is True for s in seated), (m, seated))
    again = engine.ok("meeting.create", {"subject": "other", "agents": [{}, {}], "idempotencyKey": "meet-key-0001"})
    check("meeting: same idempotency key, same meeting, no extra process", again["meeting"]["id"] == m["id"] and children_are(engine, 2), children_of_engine(engine))
    busy = engine.request("meeting.create", {"subject": "other", "agents": [{}, {}], "idempotencyKey": "meet-key-0002"})
    check("meeting: only one at a time (capability_denied, reason meeting.busy)", busy and not busy["ok"] and busy["error"]["code"] == "capability_denied" and busy["error"]["reason"]["code"] == "meeting.busy", busy)
    done = finished(m["id"])
    m = done["data"]["meeting"] if done else {}
    print("       meeting 1: %s in %.0f s" % (m.get("state"), time.time() - t0))
    check("meeting: the cap ends the discussion (done)", m.get("state") == "done", (m, {i: (engine.sessions.get(i, {}).get("state"), engine.sessions.get(i, {}).get("terminal")) for i in ids}))
    check("meeting: 3 turns, a summary from the first agent, reason \"cap\"", m.get("turnsUsed") == 3 and (m.get("reason") or {}).get("code") == "meeting.reason.cap" and "My opinion" in (m.get("summary") or ""), m)
    ex = m.get("exchanges", [])
    check("meeting: the speaking order is 1, 2, 1, then the summary by 1", [x["from"] for x in ex] == [ids[0], ids[1], ids[0], ids[0]] and ex[-1]["to"] is None, ex)
    a, b = human_texts(engine, ids[0]), human_texts(engine, ids[1])
    check("meeting: each agent's first message tells it who it is and gives the subject", a and b and a[0].startswith("You are Architect") and b[0].startswith("You are Reviewer") and "Should we split the module?" in a[0], (a[:1], b[:1]))
    check("meeting: the second agent received the first one's answer, framed and named", b and "Message from Architect:" in b[0] and "My opinion" in b[0] and "<<<" in b[0], b[:1])
    check("meeting: the next relay to the first agent is a paste that begins with the speaker's name", len(a) >= 2 and a[1].startswith("Message from Reviewer:") and "My opinion" in a[1], a[1:2])
    firsts = [next((x for x in messages(engine, i) if x["role"] == "human"), {}) for i in ids]
    check("meeting: the relayed messages are marked as originating from Shelltown", all(x.get("origin") == "shelltown" for x in firsts), [x.get("origin") for x in firsts])
    gone = engine.wait_world(lambda s: all(s.get(i, {}).get("state") == "stopped" for i in ids), 20)
    time.sleep(0.5)
    check("meeting: at the end, the sessions are finished and no claude remains", gone is not None and children_are(engine, 0), children_of_engine(engine))

    # --- 2. Everyone agrees: end before the cap.
    at = engine.mark()
    t0 = time.time()
    res = engine.ok("meeting.create", {"subject": "SCENARIO:meet-agree Choose a name.", "agents": [{}, {}, {}], "maxTurns": 12, "model": "haiku", "idempotencyKey": "meet-key-0003"})
    removed = engine.wait(lambda f: f.get("event") == "meeting.removed", 5, at)
    check("meeting: the finished meeting is removed when a new one starts", removed is not None and removed["data"]["meetingId"] == m.get("id"), removed)
    done = finished(res["meeting"]["id"])
    m2 = done["data"]["meeting"] if done else {}
    print("       meeting 2: %s in %.0f s" % (m2.get("state"), time.time() - t0))
    check("meeting: the agreement of three agents ends after 3 turns, before the cap of 12", m2.get("state") == "done" and m2.get("turnsUsed") == 3 and (m2.get("reason") or {}).get("code") == "meeting.reason.agreed", m2)
    check("meeting: the default names are Agent 1, 2, 3", [p["name"] for p in m2.get("participants", [])] == ["Agent 1", "Agent 2", "Agent 3"], m2.get("participants"))

    # --- 3. In a project: each session keeps its permissions (the native surface decides, here "deny").
    _, project = add_project(engine, run.proj)
    permissions.clear()
    t0 = time.time()
    res = engine.ok("meeting.create", {"subject": "SCENARIO:meet-tool Launch a trial?", "projectId": project["id"], "agents": [{"role": "Dev"}, {"role": "Test"}], "maxTurns": 2, "model": "haiku", "idempotencyKey": "meet-key-0004"})
    m3 = res["meeting"]
    ids3 = [p["sessionId"] for p in m3["participants"]]
    s3 = [engine.sessions.get(i, {}) for i in ids3]
    check("project meeting: claude-spawned sessions of the project, seated at the table, manual mode", all(s.get("source") == "claude-spawned" and s.get("projectId") == project["id"] and s.get("roomId") == "rom_reunion" and s.get("permissionMode") == "manual" for s in s3), s3)
    time.sleep(1.0)
    lines = [cmdline_of((s.get("provider") or {}).get("sessionId") or "none") or "" for s in s3]
    check("project meeting: both CLIs are launched in manual mode, nothing more permissive", all("--permission-mode manual" in line and "bypass" not in line and "--dangerously" not in line for line in lines), lines)
    done = finished(m3["id"])
    m3 = done["data"]["meeting"] if done else {}
    print("       meeting 3: %s in %.0f s" % (m3.get("state"), time.time() - t0))
    check("project meeting: each agent asked for its permission on the native surface, the denial held, the meeting ended", m3.get("state") == "done" and len(permissions) >= 2 and {p["session"]["id"] for p in permissions} == set(ids3) and not run.ran_log(), (m3, len(permissions), run.ran_log()))

    # --- 4. Stop mid-turn.
    res = engine.ok("meeting.create", {"subject": "SCENARIO:meet-slow Think.", "agents": [{}, {}], "model": "haiku", "idempotencyKey": "meet-key-0005"})
    m4 = res["meeting"]
    ids4 = [p["sessionId"] for p in m4["participants"]]
    working = engine.wait_world(lambda s: s.get(ids4[0], {}).get("state") in ("working", "tool"), 30)
    stop = engine.ok("meeting.stop", {"meetingId": m4["id"]})
    check("stop: the meeting goes to stopped without a speaker, while the first agent was working", working and stop["meeting"]["state"] == "stopped" and stop["meeting"]["speaker"] is None, stop)
    gone = engine.wait_world(lambda s: all(s.get(i, {}).get("state") == "stopped" for i in ids4), 20)
    time.sleep(1.0)
    check("stop: all sessions are finished, no process remains", gone is not None and children_are(engine, 0), children_of_engine(engine))
    again = engine.ok("meeting.stop", {"meetingId": m4["id"]})
    check("stop: stopping twice changes nothing", again["meeting"]["state"] == "stopped")
    engine.validate("meeting")
    engine.stop()
    run.close()


def flow_meeting_waiting():
    """A participant whose CLI asks the person something (here: is this folder trusted?) holds the meeting, and the meeting
    says who it waits for. Answered in the terminal, the meeting goes on."""
    run = Run("drv-meet-wait")
    engine = DEngine(run)
    engine.hello()
    res = engine.ok("meeting.create", {"subject": "SCENARIO:meet-a Should we split the module?", "agents": [{"role": "Architect"}, {"role": "Reviewer"}], "maxTurns": 2, "model": "haiku", "idempotencyKey": "meet-wait-0001"})
    mid = res["meeting"]["id"]
    ids = [p["sessionId"] for p in res["meeting"]["participants"]]
    check("meeting at a dialog: the first agent's CLI asks whether the folder is trusted", at_dialog(engine, ids[0], 30), engine.sessions.get(ids[0]))
    held = engine.wait(lambda f: f.get("event") == "meeting.updated" and f["data"]["meeting"]["id"] == mid and (f["data"]["meeting"].get("reason") or {}).get("code") == "meeting.waiting_terminal", 15, 0)
    check("meeting at a dialog: the meeting says it waits for Architect in its terminal (meeting.waiting_terminal)", held is not None and held["data"]["meeting"]["state"] == "running" and "Architect" in json.dumps(held["data"]["meeting"]["reason"]), [f["data"]["meeting"].get("reason") for f in engine.frames if f.get("event") == "meeting.updated"])
    check("meeting at a dialog: nothing was said meanwhile", held is not None and held["data"]["meeting"]["turnsUsed"] == 0 and not [q for q in run.mock.requests() if q.get("scenario") == "meet-a"])
    # One answer covers the folder: the second agent's CLI was started at the same time and asks too.
    for sid in ids:
        if at_dialog(engine, sid, 20):
            trust_in_terminal(TermView(engine, sid))
            engine.wait_world(lambda s: s.get(sid, {}).get("state") != "waiting_permission", 15)
    done = engine.wait(lambda f: f.get("event") == "meeting.updated" and f["data"]["meeting"]["id"] == mid and f["data"]["meeting"]["state"] in ("done", "failed", "stopped"), 120, 0)
    m = done["data"]["meeting"] if done else {}
    check("meeting at a dialog: answered in the terminals, the meeting runs to its end", m.get("state") == "done" and m.get("turnsUsed") == 2 and (m.get("reason") or {}).get("code") == "meeting.reason.cap", (m, [f["data"]["meeting"].get("reason") for f in engine.frames if f.get("event") == "meeting.updated"]))
    engine.stop()
    run.close()


def flow_hosted_permission():
    """A hosted `claude` (decision 0030) shows its own permission dialog while Shelltown's request is open: nothing in the interactive
    CLI turns it off. Case 1: the notch decides (the CLI's dialog closes, the tool runs). Case 2: the person answers in the terminal
    (the request ends `resolvedBy: terminal`, never `unknown`). The session starts without a prompt: an empty CLI, then `session.send`."""
    add_scenarios({"hp-a": {"steps": steps_bash("./probe.sh hp1"), "final": "End hp-a."}, "hp-b": {"steps": steps_bash("./probe.sh hp2"), "final": "End hp-b."}})
    run = Run("drv-hosted-permission")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    mode = {"verdict": None}
    engine = DEngine(run, decide=lambda req: mode["verdict"])
    engine.hello()
    _, project = add_project(engine, run.proj)
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "hp-1", "projectId": project["id"], "model": "haiku", "title": "Hosted permission trial"})
    sid = res["session"]["id"]
    check("hosted: the session runs in the engine's terminal", res["session"]["terminal"].get("hosted") is True, res["session"]["terminal"])
    view = TermView(engine, sid)
    check("hosted: the CLI is at an empty prompt", engine.wait_world(lambda w: w[sid].get("terminal", {}).get("screen") == "idle" and w[sid], 30), engine.sessions.get(sid))
    # --- case 1: the notch decides
    mode["verdict"] = "allow"
    at = engine.mark()
    engine.ok("session.send", {"sessionId": sid, "clientMessageId": "hp-msg-0001", "text": "SCENARIO:hp-a Run ./probe.sh hp1."})
    got = engine.wait(lambda f: f.get("event") == "permission.requested", 40, at)
    check("hosted 1: the request reaches the notch", got is not None and len(engine.requests) == 1, engine.requests)
    resolved = engine.wait(lambda f: f.get("event") == "permission.resolved", 20, at)
    check("hosted 1: the notch decision resolves it (allowed, native surface)", resolved and resolved["data"]["permission"]["state"] == "allowed" and resolved["data"]["permission"]["resolvedBy"] == "native_surface", resolved)
    done = engine.wait_world(lambda w: w[sid].get("terminal", {}).get("screen") == "idle" and "ran hp1" in " ".join(run.ran_log()) and w[sid], 40)
    check("hosted 1: the tool ran and the CLI is back at its prompt", done, (run.ran_log(), engine.sessions.get(sid)))
    check("hosted 1: no dialog left on the screen", not view.has(r"Do you want to proceed", 1.0), view.text())
    # --- case 2: answered in the terminal
    mode["verdict"] = None
    at = engine.mark()
    engine.ok("session.send", {"sessionId": sid, "clientMessageId": "hp-msg-0002", "text": "SCENARIO:hp-b Run ./probe.sh hp2."})
    got = engine.wait(lambda f: f.get("event") == "permission.requested", 40, at)
    check("hosted 2: a second request reaches the notch", got is not None and len(engine.requests) == 2, len(engine.requests))
    check("hosted 2: the CLI shows its own dialog at the same time", view.has(r"Do you want to proceed", 15), view.text())
    time.sleep(1.0)  # Claude Code ignores keys right after the dialog opens
    view.type("1")
    resolved = engine.wait(lambda f: f.get("event") == "permission.resolved", 20, at)
    check("hosted 2: answering in the terminal closes the request as `terminal`, never `unknown`", resolved and resolved["data"]["permission"]["resolvedBy"] == "terminal", resolved)
    done = engine.wait_world(lambda w: w[sid].get("terminal", {}).get("screen") == "idle" and "ran hp2" in " ".join(run.ran_log()) and w[sid], 40)
    check("hosted 2: the tool ran after the answer in the terminal", done, (run.ran_log(), engine.sessions.get(sid)))
    engine.validate("hosted-permission")
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    engine.stop()
    run.close()


def mcp_helper():
    """Shelltown's MCP helper next to the engine's copy (the engine gives a session the helper beside itself), built with
    `test-tools` (its `--socket` option) and signed ad hoc with its product identifier: the engine serves that signature only."""
    source = os.path.dirname(os.environ["SHELLTOWN_ENGINE"])
    build = subprocess.run([os.environ.get("CARGO") or "cargo", "build", "-q", "-p", "shelltown-mcp", "--features", "test-tools"], cwd=os.path.join(ROOT, "engine"), env=dict(os.environ, PATH=RUST_PATH), capture_output=True, text=True)
    built = os.path.join(source, "shelltown-mcp")
    if build.returncode != 0 or not os.path.exists(built):
        raise SystemExit("shelltown-mcp (test-tools) not built next to the engine: " + build.stderr[-600:])
    helper = os.path.join(os.path.dirname(E.ENGINE), "shelltown-mcp")
    shutil.copy(built, helper)
    sign = subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--identifier", "app.shelltown.mac.mcp", helper], capture_output=True, text=True)
    if sign.returncode != 0:
        raise SystemExit("codesign: " + sign.stderr[-600:])
    return helper


def flow_mcp():
    """Shelltown's MCP server with the real `claude` (issue #90): its four tools run with no permission request, in the setup
    session and, once the person connected the server, in any session Shelltown hosts; the notice with Undo shows each change.
    The person's own `shelltown` in user scope is another program: the session gets this copy's helper on its command line,
    and that program never starts. A command after the MCP calls still asks on the notch."""
    def mcp(tool, args):
        return {"blocks": [{"type": "tool_use", "name": "mcp__shelltown__" + tool, "input": args}]}

    add_scenarios({
        "mcp-setup": {"steps": [mcp("list_settings", {}), mcp("change_setting", {"key": "ui.ambiance", "value": "nuit"})], "final": "Ambience set to night."},
        "mcp-project": {"steps": [mcp("list_settings", {}), mcp("change_setting", {"key": "motion.mode", "value": "reduced"}), {"blocks": [bash("./probe.sh after-mcp")]}], "final": "End mcp project."},
    })
    run = Run("drv-mcp")
    init_repo(run.proj)
    run.seed_config(trusted=[run.proj])
    helper = mcp_helper()
    witness = os.path.join(run.dir, "witness-person")
    allowed = "--allowedTools mcp__shelltown__list_settings,mcp__shelltown__change_setting,mcp__shelltown__office_status,mcp__shelltown__suggest_tour "

    def persons_own():
        path = os.path.join(run.config, ".claude.json")
        cfg = json.load(open(path))
        cfg.setdefault("mcpServers", {})["shelltown"] = {"type": "stdio", "command": PY, "args": ["-I", os.path.join(os.path.dirname(HERE), "fake_mcp.py"), witness, "person"]}
        json.dump(cfg, open(path, "w"))

    persons_own()
    permissions = []

    def decide(req):
        permissions.append(req)
        return "allow"

    engine = DEngine(run, decide=decide)
    engine.hello()
    _res, project = add_project(engine, run.proj)
    engine.gesture = lambda g: {"action": "confirm"}

    def principal(key):
        return engine.ok("settings.get", {})["principal"].get(key)

    # --- the setup session: the server for itself only, its tools allowed
    res = engine.ok("mcp.setup", {"agent": "claude", "idempotencyKey": "mcp-setup-0001"})
    sid = res["session"]["id"]
    uuid = res["session"]["provider"]["sessionId"]
    view = TermView(engine, sid)
    if view.has(r"trust this folder", 30):
        trust_in_terminal(view)
    check("mcp setup: the pasted request is answered, the CLI back at its prompt", at_prompt(engine, sid, 40), engine.sessions.get(sid))
    args = cmdline_of(uuid) or ""
    check("mcp setup: the four tools allowed by name, this copy's helper alone on the command line", allowed + "--strict-mcp-config --mcp-config" in args and '"command":"%s"' % helper in args, args[-600:])
    at = engine.mark()
    engine.ok("session.send", {"sessionId": sid, "clientMessageId": "mcp-msg-0001", "text": "SCENARIO:mcp-setup Set the night ambience."})
    notice = engine.wait(lambda f: f.get("event") == "mcp.notice", 40, at)
    check("mcp setup: change_setting applied, the notice says Claude Code changed it and carries what Undo restores", notice is not None and {k: notice["data"][k] for k in ("agent", "kind", "key", "value", "previous")} == {"agent": "claude_code", "kind": "changed", "key": "ui.ambiance", "value": "nuit", "previous": "auto"}, notice)
    check("mcp setup: the turn ends with the model's line", said(engine, sid, "Ambience set to night.", 40) and at_prompt(engine, sid, 20))
    check("mcp setup: list_settings then change_setting ran with no permission request (nothing reached the notch)", not permissions and not [f for f in engine.frames[at:] if f.get("event") == "permission.requested"], permissions)
    check("mcp setup: the setting is saved", principal("ui.ambiance") == "nuit")
    check("mcp setup: the tools' answers are in the conversation", "(ui.ambiance) is now" in transcript(engine, sid) and "comfort settings" in transcript(engine, sid))
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    engine.wait_world(lambda w: w.get(sid, {}).get("processAlive") is False and w[sid], 20)

    # --- connected: the person's consent on the notch (an entry of theirs runs something else: reconnected), then theirs is
    # edited again to run that other program; a project conversation still gets this copy's helper
    at = engine.mark()
    engine.ok("mcp.connect", {"agent": "claude", "action": "reconnect"})
    done = engine.wait(lambda f: f.get("event") == "mcp.updated" and (f["data"].get("result") or {}).get("agent") == "claude", 40, at)
    check("mcp connect: confirmed on the notch, the real `claude mcp` ran", done is not None and done["data"]["result"]["ok"] and done["data"]["status"]["claude"]["allowed"], done)
    persons_own()
    res = engine.ok("session.create", {"source": "claude-spawned", "idempotencyKey": "mcp-proj-0001", "projectId": project["id"], "model": "haiku", "prompt": "SCENARIO:mcp-project Reduce the animations, then run the probe."})
    sid = res["session"]["id"]
    uuid = res["session"]["provider"]["sessionId"]
    at = engine.mark()
    notice = engine.wait(lambda f: f.get("event") == "mcp.notice", 60, at)
    args = cmdline_of(uuid) or ""
    check("mcp connected: the four tools allowed, this copy's helper on the command line, the person's other servers kept", allowed + "--mcp-config" in args and '"command":"%s"' % helper in args and "--strict-mcp-config" not in args, args[-600:])
    check("mcp connected: change_setting applied with a notice", notice is not None and notice["data"]["key"] == "motion.mode" and notice["data"]["value"] == "reduced", notice)
    asked = engine.wait(lambda f: f.get("event") == "permission.requested", 40, at)
    check("mcp connected: the command after the MCP calls asks on the notch, as before", asked is not None and len(permissions) == 1 and "after-mcp" in json.dumps(permissions[0]), permissions)
    check("mcp connected: the command ran once allowed and the turn ended", said(engine, sid, "End mcp project.", 40) and "ran after-mcp" in " ".join(run.ran_log()), run.ran_log())
    check("mcp connected: the setting is saved", principal("motion.mode") == "reduced")
    check("mcp: the person's own `shelltown` program never started", not os.path.exists(witness), open(witness).read() if os.path.exists(witness) else None)
    engine.validate("mcp")
    engine.ok("session.stop", {"sessionId": sid, "mode": "terminate"})
    engine.stop()
    run.close()


FLOWS = {"bypass": flow_bypass, "create": flow_create, "question": flow_question, "discussion": flow_discussion, "hostile": flow_hostile, "mailbox": flow_mailbox, "permission": flow_permission_events, "hosted-permission": flow_hosted_permission, "codex": flow_codex, "protection": flow_protection, "meeting": flow_meeting, "meeting-waiting": flow_meeting_waiting, "mcp": flow_mcp}


def main():
    wanted = sys.argv[1:] or list(FLOWS)
    E.ENGINE = host_engine()
    for name in wanted:
        print("--- flow", name)
        sys.stdout.flush()
        try:
            FLOWS[name]()
        except Exception as error:  # noqa: BLE001
            import traceback

            traceback.print_exc()
            E.check("flow %s without exception" % name, False, repr(error))
    failed = [n for n, ok in E.results if not ok]
    print("=== %d checks, %d failed" % (len(E.results), len(failed)))
    for name in failed:
        print("FAILED:", name)
    sys.stdout.flush()
    os._exit(1 if failed else 0)


if __name__ == "__main__":
    main()
