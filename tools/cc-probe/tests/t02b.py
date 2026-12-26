import sys, os, json, time, signal
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *

PROMPT = r"Do you want to proceed"
BUSY = r"esc to interrupt"

def hook_records(run, tag):
    out = {"start": None, "end": None, "signal": None, "pid": None}
    pid = None
    for h in run.hook_log():
        if h.get("event") != "PermissionRequest":
            continue
        if h.get("k") == "start":
            cmd = ((h.get("stdin") or {}).get("tool_input") or {}).get("command", "")
            if tag in cmd:
                pid = h["pid"]; out["start"] = h["t"]; out["pid"] = pid
        elif pid and h.get("pid") == pid:
            if h.get("k") == "end": out["end"] = h["t"]; out["action"] = h.get("action"); out["exit"] = h.get("exit")
            if h.get("k") == "signal": out["signal"] = (h["sig"], h["t"])
    return out

def wait_hook_start(run, tag, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        r = hook_records(run, tag)
        if r["start"]:
            return r
        time.sleep(0.03)
    return None

def tool_result_of(run, name):
    # Find the first request that follows step 0 of the scenario: it carries the tool_result seen by the model.
    best = None
    for req in run.mock.requests():
        if req.get("kind") == "messages" and req.get("scenario") == name and (req.get("step") or 0) >= 1:
            body = json.load(open(os.path.join(run.mock.log_dir, "requests", "%04d.json" % req["n"])))
            for m in reversed(body["messages"]):
                if m["role"] == "user" and isinstance(m["content"], list):
                    for b in m["content"]:
                        if b.get("type") == "tool_result":
                            c = b.get("content")
                            if isinstance(c, list):
                                c = " ".join(x.get("text", "") for x in c if isinstance(x, dict))
                            best = {"is_error": b.get("is_error"), "content": (c or "")[:300]}
                            return best
    return best

def prompt_events(term, since):
    out = []
    for line in open(term.timeline_path):
        e = json.loads(line)
        if e.get("kind") == "watch" and e.get("name") == "prompt" and e["t"] >= since - 2:
            out.append((round(e["t"] - since, 2), e["state"]))
    return out

def wait_idle(term, timeout=30):
    end = time.time() + timeout
    calm = 0
    while time.time() < end:
        txt = term.text()
        if not re.search(PROMPT, txt) and not re.search(BUSY, txt):
            calm += 1
            if calm >= 10:
                return True
        else:
            calm = 0
        time.sleep(0.1)
    return False

results = []

def run_case(term, run, label, tag, actions=(), extra_wait=0.0, kill_hook_at=None, observe=4.0):
    """Sends an instruction, waits for the hook, plays the keys at the planned instants (seconds after the hook starts)."""
    name = "case-" + label
    add_scenarios({name: {"steps": steps_bash("./probe.sh " + tag), "final": "End " + label}})
    before = len(run.ran_log())
    term.send("SCENARIO:%s Run with Bash: ./probe.sh %s, then reply." % (name, tag), label="instruction " + label)
    time.sleep(0.25)
    term.send("\r", label="enter")
    r = wait_hook_start(run, tag)
    if not r:
        print(label, "HOOK NOT STARTED"); term.snapshot("nohook-" + label); return
    t0 = r["start"]
    time.sleep(0.5)
    shown_at_half_sec = bool(re.search(PROMPT, term.text()))
    term.snapshot(label + " +0.5s")
    for at, keys in actions:
        delay = t0 + at - time.time()
        if delay > 0: time.sleep(delay)
        term.send(keys, label="key %r at +%.1fs" % (keys, at))
    if kill_hook_at is not None:
        delay = t0 + kill_hook_at - time.time()
        if delay > 0: time.sleep(delay)
        try:
            os.kill(r["pid"], signal.SIGKILL)
            term.event("hook_sigkill")
        except ProcessLookupError:
            pass
    if extra_wait: time.sleep(extra_wait)
    time.sleep(observe)
    term.snapshot(label + " after")
    if re.search(PROMPT, term.text()):
        prompt_left = True
        term.snapshot(label + " request still open")
        term.send("1", label="key 1 to finish (request left open)")
        time.sleep(1.5)
    else:
        prompt_left = False
    wait_idle(term)
    rec = hook_records(run, tag)
    ran = run.ran_log()[before:]
    ran_at = round(float(ran[0].split()[0]) - t0, 2) if ran else None
    res = {
        "case": label, "tag": tag,
        "prompt_visible_0.5s": shown_at_half_sec,
        "prompt_transitions_rel_hook": prompt_events(term, t0),
        "hook_end_rel": round(rec["end"] - t0, 2) if rec.get("end") else None,
        "hook_signal": (rec["signal"][0], round(rec["signal"][1] - t0, 2)) if rec.get("signal") else None,
        "hook_action": rec.get("action"), "hook_exit": rec.get("exit"),
        "prompt_still_open_after_observe": prompt_left,
        "tool_ran_rel": ran_at,
        "tool_result": tool_result_of(run, name),
        "screen_tail": "\n".join(term.text().splitlines()[-30:])[:900],
    }
    results.append(res)
    print(json.dumps({k: v for k, v in res.items() if k != "screen_tail"}, ensure_ascii=False))
    sys.stdout.flush()

which = sys.argv[1]
if which == "A":
    run = Run("i2a")
    settings = run.settings(timeouts={"PermissionRequest": 60})
    argv = [CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual"]
    term = Term(argv, run.env(), run.proj, run.logs, name="term", watch={"prompt": PROMPT})
    term.accept_trust()
    term.wait_for(r"manual mode on", 15)
    time.sleep(0.5)
    # The central question: answer in the terminal while the hook waits.
    run_case(term, run, "term-yes-while-hook-none", "wait20-none", actions=[(5, "1")], observe=3)
    run_case(term, run, "term-no-while-hook-none", "wait21-none", actions=[(5, "3")], observe=3)
    run_case(term, run, "term-no-while-hook-allow", "wait22-allow", actions=[(5, "3")], observe=3)
    run_case(term, run, "term-yes-while-hook-deny", "wait23-deny", actions=[(5, "1")], observe=3)
elif which == "B":
    run = Run("i2b")
    settings = run.settings(timeouts={"PermissionRequest": 60})
    argv = [CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual"]
    term = Term(argv, run.env(), run.proj, run.logs, name="term", watch={"prompt": PROMPT})
    term.accept_trust()
    term.wait_for(r"manual mode on", 15)
    time.sleep(0.5)
    run_case(term, run, "hook-allow-slow", "wait4-allow", observe=6)
    run_case(term, run, "hook-deny-slow", "wait5-deny", observe=7)
    run_case(term, run, "hook-allow-fast", "allow", observe=2)
    run_case(term, run, "hook-deny-fast", "deny", observe=2)
    run_case(term, run, "hook-deny-interrupt", "denyint", observe=2)
    run_case(term, run, "hook-none", "none", observe=2)
    run_case(term, run, "hook-exit2", "exit2", observe=2)
    run_case(term, run, "hook-exit1", "exit1", observe=2)
    run_case(term, run, "hook-garbage", "garbage", observe=2)
    run_case(term, run, "hook-updated-input", "updated", observe=2)
    run_case(term, run, "keys-then-hook-allow", "wait6-allow", actions=[(2, "\x1b[B"), (3, "\x1b[B")], observe=6)
    run_case(term, run, "hook-sigkill", "wait24-none", kill_hook_at=3, observe=3)
elif which == "C":
    run = Run("i2c")
    settings = run.settings(timeouts={"PermissionRequest": 5})
    argv = [CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual"]
    term = Term(argv, run.env(), run.proj, run.logs, name="term", watch={"prompt": PROMPT})
    term.accept_trust()
    term.wait_for(r"manual mode on", 15)
    time.sleep(0.5)
    run_case(term, run, "hook-timeout5", "wait20-allow", observe=9)
    run_case(term, run, "hook-timeout5-none-answer-after", "wait25-none", observe=8)
term.send("/exit\r", label="/exit")
print("exit", term.wait_exit(10))
term.stop()
json.dump(results, open(os.path.join(run.logs, "results.json"), "w"), ensure_ascii=False, indent=1)
run.close()
