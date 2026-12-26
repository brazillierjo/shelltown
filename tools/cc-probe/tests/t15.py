"""Terminal hosting trials (issue #46): bracketed paste into an interactive claude, on a pseudo-terminal.

Real `claude` binary, fake API (no model, no quota), isolated HOME. No bypass mode.
Cases: idle paste, paste into an open permission dialog, paste during a running turn, long multi-line paste, leading slash.
Usage: t15.py idle|dialog|busy|long|slash
"""
import sys, os, json, time
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *

def P(*a):
    print(*a); sys.stdout.flush()

PASTE_ON, PASTE_OFF = "\x1b[200~", "\x1b[201~"
add_scenarios({
    "plain": {"steps": [], "final": "Plain reply."},
    "perm": {"steps": steps_bash("./probe.sh perm"), "final": "End perm."},
    "slowrun": {"steps": steps_bash("./probe.sh sleep9"), "final": "End slowrun."},
})

def start(name, allow=None):
    run = Run(name)
    extra = {"permissions": {"allow": allow}} if allow else None
    settings = run.settings(events=["SessionStart", "UserPromptSubmit", "Stop", "PermissionRequest", "Notification"], extra=extra)
    argv = [CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual"]
    term = Term(argv, run.env(), run.proj, run.logs, name="term")
    term.accept_trust()
    term.wait_for(r"manual mode on|\? for shortcuts", 20)
    time.sleep(1.0)
    return run, term

def user_texts(run):
    out = []
    for req in run.mock.requests():
        if req.get("kind") != "messages":
            continue
        body = json.load(open(os.path.join(run.mock.log_dir, "requests", "%04d.json" % req["n"])))
        for m in body["messages"]:
            if m["role"] == "user":
                c = m["content"]
                t = c if isinstance(c, str) else " ".join(b.get("text", "") for b in c if isinstance(b, dict) and b.get("type") == "text")
                if t and not t.startswith("<session>") and t not in out:
                    out.append(t)
    return out

def transcript_users(run):
    out = []
    for path in run.transcripts():
        for line in open(path):
            try:
                o = json.loads(line)
            except ValueError:
                continue
            if o.get("type") == "user":
                out.append({k: o.get(k) for k in ("userType", "isSidechain", "entrypoint", "promptId", "origin")} | {"content": json.dumps(o.get("message", {}).get("content"))[:200]})
    return out

def hooks(run, event):
    return [(round(h["t"], 2), (h.get("stdin") or {}).get("prompt", "")[:60]) for h in run.hook_log() if h.get("k") == "start" and h.get("event") == event]

def tail(term, n=12):
    return "\n".join(l for l in term.text().splitlines() if l.strip())[-1400:]

which = sys.argv[1]
if which == "idle":
    run, term = start("t15-idle")
    P("IDLE SCREEN:\n" + tail(term))
    term.send(PASTE_ON + "SCENARIO:plain hello from a paste" + PASTE_OFF, label="paste")
    time.sleep(0.6)
    P("AFTER PASTE, BEFORE ENTER:\n" + tail(term))
    P("UserPromptSubmit before Enter:", hooks(run, "UserPromptSubmit"))
    term.send("\r", label="enter")
    time.sleep(0.4)
    P("BUSY SCREEN:\n" + tail(term))
    term.wait_for(r"Plain reply", 20)
    time.sleep(1.5)
    P("UserPromptSubmit after Enter:", hooks(run, "UserPromptSubmit"))
    P("Stop hooks:", hooks(run, "Stop"))
    P("Transcript user lines:", transcript_users(run))
    P("model got the pasted text:", any("hello from a paste" in t for t in user_texts(run)))
    term.stop(); run.close()
elif which == "dialog":
    run, term = start("t15-dialog")
    term.send(PASTE_ON + "SCENARIO:perm run it" + PASTE_OFF, label="paste")
    time.sleep(0.4); term.send("\r", label="enter")
    term.wait_for(r"Do you want to proceed", 25)
    time.sleep(0.8)
    P("DIALOG SCREEN:\n" + tail(term))
    term.send(PASTE_ON + "PASTED-IN-DIALOG" + PASTE_OFF, label="paste in dialog")
    time.sleep(0.8)
    P("DIALOG AFTER PASTE:\n" + tail(term))
    P("tool ran after paste (ran.log):", run.ran_log())
    term.send("\r", label="enter in dialog")
    time.sleep(2.0)
    P("AFTER ENTER IN DIALOG:\n" + tail(term))
    P("tool ran after Enter (ran.log):", run.ran_log())
    P("Transcript user lines:", transcript_users(run))
    term.send("\x1b", label="escape")
    time.sleep(1.0)
    term.stop(); run.close()
elif which == "busy":
    run, term = start("t15-busy", allow=["Bash(./probe.sh:*)"])
    term.send(PASTE_ON + "SCENARIO:slowrun go" + PASTE_OFF, label="paste")
    time.sleep(0.4); term.send("\r", label="enter")
    term.wait_for(r"esc to interrupt", 15)
    time.sleep(1.5)
    P("BUSY SCREEN:\n" + tail(term))
    t0 = time.time()
    term.send(PASTE_ON + "SCENARIO:plain second message during the turn" + PASTE_OFF, label="paste busy")
    time.sleep(0.6)
    P("BUSY AFTER PASTE:\n" + tail(term))
    term.send("\r", label="enter busy")
    time.sleep(1.0)
    P("BUSY AFTER ENTER:\n" + tail(term))
    term.wait_for(r"End slowrun", 30)
    time.sleep(6)
    P("FINAL SCREEN:\n" + tail(term))
    P("UserPromptSubmit:", [(round(t - t0, 1), p) for t, p in hooks(run, "UserPromptSubmit")])
    P("Stop:", [round(t - t0, 1) for t, _ in hooks(run, "Stop")])
    P("Transcript user lines:", transcript_users(run))
    P("Second message reached the model (request count with it):", sum(1 for t in user_texts(run) if "second message during the turn" in t))
    term.stop(); run.close()
elif which == "long":
    run, term = start("t15-long")
    body = "SCENARIO:plain long multi-line paste\n" + "\n".join("line %02d: " % i + "x" * 60 for i in range(1, 41)) + "\nLAST-LINE-MARK"
    term.send(PASTE_ON + body + PASTE_OFF, label="long paste")
    time.sleep(0.8)
    P("AFTER LONG PASTE:\n" + tail(term))
    P("UserPromptSubmit before Enter:", hooks(run, "UserPromptSubmit"))
    term.send("\r", label="enter")
    term.wait_for(r"Plain reply", 20)
    time.sleep(1.5)
    seen = user_texts(run)
    hit = [t[t.index("SCENARIO:"):] for t in seen if "LAST-LINE-MARK" in t]
    P("model got LAST-LINE-MARK:", bool(hit), "line 40:", any("line 40" in t for t in hit), "newlines kept:", [t.count("\n") for t in hit], "raw placeholder text:", any("[Pasted text" in t for t in seen))
    P("model text head:", [t[:100] for t in hit])
    term.stop(); run.close()
elif which == "slash":
    run, term = start("t15-slash")
    term.send(PASTE_ON + "/help" + PASTE_OFF, label="paste slash")
    time.sleep(0.6)
    P("AFTER PASTE /help:\n" + tail(term))
    term.send("\r", label="enter")
    time.sleep(1.5)
    P("AFTER ENTER:\n" + tail(term))
    P("UserPromptSubmit:", hooks(run, "UserPromptSubmit"))
    P("Model requests:", len([r for r in run.mock.requests() if r.get("kind") == "messages"]))
    term.send("\x1b"); time.sleep(0.5)
    term.stop(); run.close()
