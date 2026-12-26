"""Shared tools for the notch tests: fake protocol engine, helper launch, screenshots, clicks."""
import hashlib, json, os, queue, signal, socket, subprocess, sys, threading, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
DEV = os.path.join(ROOT, "build", "notch-dev")
DRIVE = os.path.join(ROOT, "build", "drive")
PREUVES = os.path.join(ROOT, "build", "evidence", "encoche")


def jcs_str(s):
    return json.dumps(s, ensure_ascii=False, separators=(",", ":"))


def jcs(obj):
    """JCS (RFC 8785) for the fingerprint objects: keys sorted in UTF-16, no whitespace."""
    if isinstance(obj, dict):
        keys = sorted(obj, key=lambda k: k.encode("utf-16-be"))
        return "{" + ",".join(jcs_str(k) + ":" + jcs(obj[k]) for k in keys) + "}"
    if isinstance(obj, list):
        return "[" + ",".join(jcs(v) for v in obj) + "]"
    if obj is None:
        return "null"
    if obj is True:
        return "true"
    if obj is False:
        return "false"
    if isinstance(obj, int):
        return str(obj)
    return jcs_str(obj)


def fingerprint(req):
    doc = {"v": 1, "kind": "permission", "id": req["id"], "sessionId": req["session"]["id"], "channel": req["channel"],
           "agent": {"subagentId": req["agent"]["subagentId"], "subagentType": req["agent"]["subagentType"]},
           "tool": {"name": req["tool"]["name"], "mcpServer": req["tool"]["mcpServer"], "mcpTool": req["tool"]["mcpTool"]},
           "cwd": req["cwd"], "permissionMode": req["permissionMode"],
           "fields": [{"path": f["path"], "type": f["type"], "value": f["value"]} for f in req["fields"]]}
    return hashlib.sha256(jcs(doc).encode()).hexdigest()


def make_request(rid, command, fields=None, action="one_click", reasons=None, title="Corrige le fil de connexion", project="atlas", seed=1049782211, tool="Bash", flagged=None):
    fields = fields or [{"path": "command", "type": "string", "value": command, "flagged": None},
                        {"path": "description", "type": "string", "value": "Essai de l'encoche", "flagged": {"code": "field.agent_claim", "text": "Dit par l'agent"}}]
    req = {"id": rid, "session": {"id": "ses_01JC8Z9LOC", "title": title, "source": "claude-local", "projectName": project, "branch": "main", "appearanceSeed": seed},
           "channel": "hook", "agent": {"subagentId": None, "subagentType": None},
           "tool": {"name": tool, "displayName": None, "mcpServer": None, "mcpTool": None}, "cwd": "/Users/example/projets/atlas", "permissionMode": "manual",
           "toolUseId": None, "promptId": None, "decisionReason": None, "fields": fields,
           "analysis": {"class": "simple" if action == "one_click" else "risky", "action": action, "reasons": reasons or []},
           "originVerified": True, "agentCanSynthesizeInput": None, "fingerprint": {"algo": "sha256-jcs-v1", "value": "0" * 64},
           "requestedAt": int(time.time() * 1000), "expiresAt": int(time.time() * 1000) + 120000, "armDelayMs": 800}
    req["fingerprint"]["value"] = fingerprint(req)
    return req


class Helper:
    """Launches a helper variant with an inherited descriptor, as the host does."""

    def __init__(self, variant, log=None, env_extra=None, read=True):
        self.engine_side, helper_side = socket.socketpair()
        env = {"HOME": os.environ["HOME"], "PATH": "/usr/bin:/bin"}
        if log:
            env["SHELLTOWN_NOTCH_LOG"] = log
        env.update(env_extra or {})
        self.proc = subprocess.Popen([os.path.join(DEV, variant), "--engine-fd", str(helper_side.fileno())], pass_fds=[helper_side.fileno()],
                                     env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        helper_side.close()
        self.frames = queue.Queue()
        self.log = log
        if read:
            threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        buf = b""
        while True:
            try:
                chunk = self.engine_side.recv(65536)
            except OSError:
                return
            if not chunk:
                return
            buf += chunk
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                if line.strip():
                    try:
                        self.frames.put(json.loads(line))
                    except ValueError:
                        pass

    def send(self, frame):
        self.engine_side.sendall((json.dumps(frame, ensure_ascii=False) + "\n").encode())

    def next(self, kind=None, timeout=5.0):
        end = time.time() + timeout
        while time.time() < end:
            try:
                f = self.frames.get(timeout=max(0.05, end - time.time()))
            except queue.Empty:
                return None
            if kind is None or f.get("type") == kind:
                return f
        return None

    def drain(self, timeout=0.3):
        out = []
        end = time.time() + timeout
        while time.time() < end:
            try:
                out.append(self.frames.get(timeout=0.05))
            except queue.Empty:
                pass
        return out

    def stop(self):
        try:
            self.engine_side.close()
        except OSError:
            pass
        try:
            self.proc.terminate()
            self.proc.wait(timeout=3)
        except Exception:
            self.proc.kill()

    def windows(self):
        out = subprocess.run([DRIVE, "windows-pid", str(self.proc.pid)], capture_output=True, text=True).stdout.strip().splitlines()
        res = []
        for line in out:
            parts = line.split("\t")
            x, y, w, h = [int(v) for v in parts[2].split()]
            res.append({"id": int(parts[0]), "layer": parts[1], "x": x, "y": y, "w": w, "h": h})
        return res


def drive(*args):
    return subprocess.run([DRIVE, *map(str, args)], capture_output=True, text=True).stdout


def _presses(log):
    """The press and release phases the helper logged for its buttons, in order (`clic`, and `clic-inactif` for a greyed one)."""
    if not log or not os.path.exists(log):
        return []
    out = []
    for line in open(log).read().splitlines():
        if '"ev":"clic"' in line or '"ev":"clic-inactif"' in line:
            out.append(json.loads(line).get("phase"))
    return out


def click_button(xy, log=None):
    """A real system click on a panel's button. When the helper's log shows the press but never the release, the system lost
    the release before AppKit (a mouse utility's event tap, a hand on the mouse): the helper decided nothing, and the click is
    made once more, said aloud. Never retried when the release arrived, whatever the helper made of it."""
    before = len(_presses(log))
    drive("click", *xy)
    if not log:
        return
    time.sleep(0.3)
    new = _presses(log)[before:]
    if "down" in new and "up" not in new:
        print("  (the system lost the release of that click: clicked again)", flush=True)
        drive("click", *xy)


def _centre(frame):
    x, y, fw, fh = frame
    return round(x + fw / 2), round(y + fh / 2)


def decision_buttons(window, log, pid):
    """Centres of Accept and Deny, in screen coordinates, where the panel `window` really draws them (their width follows their
    titles, the panel's height the screen's camera housing): the positions a test build logs (`boutons`, the request it shows
    last), else, for the final build that logs nothing, the accessibility tree (the two rightmost buttons of the bottom row).
    Raises when neither says: a click at a guessed place proves nothing."""
    w = window

    def within(frame):
        return w["x"] <= frame[0] < w["x"] + w["w"] and w["y"] <= frame[1] < w["y"] + w["h"]

    # The panel's own buttons: with a notch on several screens, each panel logs its own, on its own display.
    boxes = [json.loads(l) for l in open(log).read().splitlines() if '"ev":"boutons"' in l] if log and os.path.exists(log) else []
    boxes = [b for b in boxes if within(b["accepter"]) and within(b["refuser"])]
    if boxes:
        return _centre(boxes[-1]["accepter"]), _centre(boxes[-1]["refuser"])
    try:
        found = json.loads(drive("ax-buttons", pid) or "[]")
    except ValueError:
        found = []
    inside = [b["frame"] for b in found if within(b["frame"])]
    if inside:
        bottom = max(f[1] for f in inside)
        row = sorted((f for f in inside if abs(f[1] - bottom) < 4), key=lambda f: f[0])
        if len(row) >= 2:
            return _centre(row[-1]), _centre(row[-2])
    raise RuntimeError("the decision buttons are neither logged nor in the accessibility tree")


def screenshot(window_id, name):
    os.makedirs(PREUVES, exist_ok=True)
    path = os.path.join(PREUVES, name)
    subprocess.run(["screencapture", "-x", "-o", "-l", str(window_id), path], check=False)
    return path


def notched_screen():
    """(x, y, width, height) in CG coordinates of the notched screen, or None."""
    for line in drive("screens").splitlines():
        if "encoche=0.0" not in line and "encoche=" in line:
            pass
    return None
