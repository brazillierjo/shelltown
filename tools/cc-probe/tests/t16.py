"""Terminal hosting trials with an interactive codex (issue #46). REAL model call (ChatGPT subscription, never an API key).

Temporary folder, minimal environment, no read of ~/.codex/auth.json. Folder trust passed with -c, so no config file is edited.
Cases: idle (screen), paste+Enter at idle, approval dialog (paste during it), paste while busy.
Usage: t16.py idle|dialog|busy
"""
import sys, os, json, time, glob, shutil
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *

def P(*a):
    print(*a); sys.stdout.flush()

CODEX = shutil.which("codex")
PASTE_ON, PASTE_OFF = "\x1b[200~", "\x1b[201~"

def start(name, extra=()):
    d = os.path.realpath(os.path.join(WORK, "runs", name)); os.makedirs(d, exist_ok=True)
    logs = os.path.join(d, "logs"); os.makedirs(logs, exist_ok=True)
    proj = os.path.join(d, "proj"); os.makedirs(proj, exist_ok=True); proj = os.path.realpath(proj)
    env = {"HOME": os.path.expanduser("~"), "PATH": os.environ.get("PATH", "/usr/bin:/bin"), "USER": os.environ.get("USER", "probe"),
           "TERM": "xterm-256color", "LANG": "en_US.UTF-8", "LC_ALL": "en_US.UTF-8", "TMPDIR": d + "/"}
    argv = [CODEX, "-c", 'projects."%s".trust_level="trusted"' % proj, "-c", 'model_reasoning_effort="low"', *extra]
    term = Term(argv, env, proj, logs, name="term", rows=50, cols=140)
    return d, proj, term

def tail(term):
    return "\n".join(l for l in term.text().splitlines() if l.strip())[-1500:]

def rollouts(since):
    out = []
    for p in glob.glob(os.path.expanduser("~/.codex/sessions/*/*/*/rollout-*.jsonl")):
        if os.path.getmtime(p) >= since:
            out.append(p)
    return out

def user_lines(path):
    res = []
    for line in open(path):
        try:
            o = json.loads(line)
        except ValueError:
            continue
        pl = o.get("payload") or {}
        if o.get("type") == "event_msg" and pl.get("type") == "user_message":
            res.append(("event_msg.user_message", (pl.get("message") or "")[:80]))
        if o.get("type") == "response_item" and pl.get("type") == "message" and pl.get("role") == "user":
            txt = json.dumps(pl.get("content"))[:80]
            res.append(("response_item.user", txt))
    return res

which = sys.argv[1]
t0 = time.time()
if which == "idle":
    d, proj, term = start("t16-idle")
    time.sleep(6)
    P("IDLE SCREEN:\n" + tail(term))
    term.send(PASTE_ON + "Reply with the single word OK." + PASTE_OFF, label="paste")
    time.sleep(0.8)
    P("AFTER PASTE:\n" + tail(term))
    term.send("\r", label="enter")
    time.sleep(1.5)
    P("BUSY SCREEN:\n" + tail(term))
    term.wait_for(r"OK", 40); time.sleep(4)
    P("DONE SCREEN:\n" + tail(term))
    for r in rollouts(t0 - 5): P("rollout user lines:", user_lines(r))
    term.send("\x03"); time.sleep(0.5); term.stop()
elif which == "dialog":
    d, proj, term = start("t16-dialog", extra=["--sandbox", "read-only", "-a", "on-request"])
    time.sleep(6)
    term.send(PASTE_ON + "Run this exact shell command and nothing else: touch probe-file.txt" + PASTE_OFF, label="paste")
    time.sleep(0.6); term.send("\r", label="enter")
    ok = term.wait_for(r"Would you like to run|Yes, proceed|\(y\)|approve|Allow", 60)
    time.sleep(1.0)
    P("DIALOG SCREEN (seen=%s):\n%s" % (ok, tail(term)))
    term.send(PASTE_ON + "PASTED-IN-DIALOG" + PASTE_OFF, label="paste in dialog")
    time.sleep(0.8)
    P("DIALOG AFTER PASTE:\n" + tail(term))
    P("file created after paste:", os.path.exists(os.path.join(proj, "probe-file.txt")))
    term.send("\r", label="enter in dialog")
    time.sleep(4)
    P("AFTER ENTER IN DIALOG:\n" + tail(term))
    P("file created after Enter:", os.path.exists(os.path.join(proj, "probe-file.txt")))
    term.send("\x03"); time.sleep(0.5); term.send("\x03"); time.sleep(0.5); term.stop()
elif which == "busy":
    d, proj, term = start("t16-busy")
    time.sleep(6)
    term.send(PASTE_ON + "Count from 1 to 40, one number per line, nothing else." + PASTE_OFF, label="paste")
    time.sleep(0.5); term.send("\r", label="enter")
    time.sleep(1.2)
    P("BUSY SCREEN:\n" + tail(term))
    term.send(PASTE_ON + "Then reply with the single word DONE." + PASTE_OFF, label="paste busy")
    time.sleep(0.6)
    P("BUSY AFTER PASTE:\n" + tail(term))
    term.send("\r", label="enter busy")
    time.sleep(1.0)
    P("BUSY AFTER ENTER:\n" + tail(term))
    term.wait_for(r"DONE", 60); time.sleep(4)
    P("FINAL SCREEN:\n" + tail(term))
    for r in rollouts(t0 - 5): P("rollout user lines:", user_lines(r))
    term.send("\x03"); time.sleep(0.5); term.stop()
