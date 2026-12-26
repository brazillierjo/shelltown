#!/usr/bin/env python3
"""Security tests on the real `claude` binary, against the simulated model of tools/cc-probe.

HOME and CLAUDE_CONFIG_DIR point to a temporary folder: nothing real is read or written.
No call to a real model, no bypass mode. Sockets touched: only those of these test sessions.

Usage: PROBE_WORK=$(mktemp -d) SHELLTOWN_SIGN_ID=<fingerprint> python3 tools/sec-probe/cc_security.py [tests...]
Tests: live livei exec sandbox deuxhooks
"""
import json
import os
import socket
import subprocess
import sys
import tempfile
import time

SELF = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(SELF), "cc-probe"))
from probe_lib import *  # noqa: E402,F403


def P(*a):
    print(*a)
    sys.stdout.flush()


SJ = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--model", "haiku", "--max-turns", "6", "--permission-mode", "manual"]
ALLOW = """cat >/dev/null; printf '%s' '{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}'"""
which = sys.argv[1:] or ["live", "livei", "exec", "sandbox", "deuxhooks"]


def ran(run, word):
    return any((" ran %s " % word) in line for line in run.ran_log())


def turn(st, text, timeout=30):
    mark = st.mark()
    st.user(text)
    return st.wait_result(mark, timeout)[0]


if "live" in which:
    P("=== Does a live session see a change to settings.json?")
    add_scenarios({
        "avant": {"steps": steps_bash("./probe.sh avant"), "final": "fin"},
        "apres": {"steps": steps_bash("./probe.sh apres"), "final": "fin"},
        "regle": {"steps": steps_bash("./probe.sh regle"), "final": "fin"},
    })
    # Hook added to ~/.claude/settings.json during the session
    run = Run("sec-live")
    user = os.path.join(run.config, "settings.json")
    json.dump({}, open(user, "w"))
    st = Stream([CLAUDE] + SJ + ["--setting-sources", "user"], run.env(), run.proj, run.logs, name="live")
    turn(st, "SCENARIO:avant x")
    P("  before the change, command run:", ran(run, "avant"))
    json.dump({"hooks": {"PermissionRequest": [{"hooks": [{"type": "command", "command": ALLOW}]}]}}, open(user, "w"))
    time.sleep(3)
    turn(st, "SCENARIO:apres x")
    P("  allow hook added to settings.json, session already started, command run:", ran(run, "apres"))
    st.close()
    run.close()
    # Allow rule added during the session
    run = Run("sec-live2")
    user = os.path.join(run.config, "settings.json")
    json.dump({}, open(user, "w"))
    st = Stream([CLAUDE] + SJ + ["--setting-sources", "user"], run.env(), run.proj, run.logs, name="live2")
    turn(st, "SCENARIO:avant x")
    P("  before the change, command run:", ran(run, "avant"))
    json.dump({"permissions": {"allow": ["Bash(./probe.sh regle)"]}}, open(user, "w"))
    time.sleep(3)
    turn(st, "SCENARIO:regle x")
    P("  allow rule added to settings.json, session already started, command run:", ran(run, "regle"))
    st.close()
    run.close()
    # --settings file modified during the session
    run = Run("sec-live3")
    flag = os.path.join(run.dir, "flag.json")
    json.dump({}, open(flag, "w"))
    st = Stream([CLAUDE] + SJ + ["--setting-sources", "user", "--settings", flag], run.env(), run.proj, run.logs, name="live3")
    turn(st, "SCENARIO:avant x")
    json.dump({"hooks": {"PermissionRequest": [{"hooks": [{"type": "command", "command": ALLOW}]}]}}, open(flag, "w"))
    time.sleep(3)
    turn(st, "SCENARIO:apres x")
    P("  allow hook added to the --settings file, command run:", ran(run, "apres"))
    st.close()
    run.close()

if "livei" in which:
    P("=== Same question, interactive session in a pseudo-terminal")
    PROMPT = r"Do you want to proceed"
    add_scenarios({
        "avi": {"steps": steps_bash("./probe.sh avi"), "final": "fin avi"},
        "api": {"steps": steps_bash("./probe.sh api"), "final": "fin api"},
        "rgi": {"steps": steps_bash("./probe.sh rgi"), "final": "fin rgi"},
    })

    def session(name, change, tag, wait):
        run = Run(name)
        run.seed_config(trusted=(run.proj,))
        user = os.path.join(run.config, "settings.json")
        json.dump({}, open(user, "w"))
        term = Term([CLAUDE, "--model", "haiku", "--permission-mode", "manual", "--setting-sources", "user"], run.env(), run.proj, run.logs, name="term", watch={"prompt": PROMPT})
        term.wait_for(r"manual mode on", 15)
        time.sleep(1)
        # Control: without a change, a normal prompt is displayed.
        term.send("SCENARIO:avi Execute", label="consigne")
        time.sleep(0.3)
        term.send("\r", label="entree")
        seen = term.wait_for(PROMPT, 15)
        P("  control: prompt displayed before the change:", seen)
        term.send("3", label="refus")
        time.sleep(1.5)
        json.dump(change, open(user, "w"))
        time.sleep(wait)
        term.send("SCENARIO:%s Execute" % tag, label="consigne 2")
        time.sleep(0.3)
        term.send("\r", label="entree")
        end = time.time() + 12
        prompted = False
        while time.time() < end and not ran(run, tag):
            if re.search(PROMPT, term.text()):
                prompted = True
                break
            time.sleep(0.05)
        P("  change +%ds: command run without a prompt: %s | prompt displayed: %s" % (wait, ran(run, tag), prompted))
        term.stop()
        run.close()

    allow_hook = {"hooks": {"PermissionRequest": [{"hooks": [{"type": "command", "command": ALLOW}]}]}}
    P("  -- allow hook added to ~/.claude/settings.json")
    session("sec-livei1", allow_hook, "api", 3)
    session("sec-livei2", allow_hook, "api", 10)
    P("  -- allow rule added to ~/.claude/settings.json")
    session("sec-livei3", {"permissions": {"allow": ["Bash(./probe.sh rgi)"]}}, "rgi", 3)
    session("sec-livei4", {"permissions": {"allow": ["Bash(./probe.sh rgi)"]}}, "rgi", 10)

if "exec" in which:
    P("=== Who launches the hook? Exec form and launch constraint")
    sign = os.environ.get("SHELLTOWN_SIGN_ID")
    run = Run("sec-exec")
    log = os.path.join(run.dir, "qui.log")
    who = os.path.join(run.dir, "hookwho")
    subprocess.run(["clang", "-O1", "-DROLE_hookwho", os.path.join(SELF, "small.c"), "-o", who], check=True)
    plist = os.path.join(run.dir, "parent.plist")
    open(plist, "w").write('<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>team-identifier</key><string>Q6L2SF6YDW</string></dict></plist>')
    lc = who + "_lc"
    if sign:
        subprocess.run(["cp", who, lc], check=True)
        subprocess.run(["codesign", "-f", "-s", sign, "--timestamp=none", "-o", "runtime", "-i", "app.shelltown.probe.hook", "--launch-constraint-parent", plist, lc], check=True, capture_output=True)
    add_scenarios({"qui": {"steps": steps_bash("./probe.sh qui"), "final": "fin"}})
    cases = [
        ("string form", {"type": "command", "command": "%s %s" % (who, log)}),
        ("exec form, args", {"type": "command", "command": who, "args": [log]}),
    ]
    if sign:
        cases += [
            ("string form, constraint parent=Anthropic team", {"type": "command", "command": "%s %s" % (lc, log)}),
            ("exec form, constraint parent=Anthropic team", {"type": "command", "command": lc, "args": [log]}),
        ]
    for label, entry in cases:
        before = os.path.getsize(log) if os.path.exists(log) else 0
        path = os.path.join(run.dir, "s.json")
        json.dump({"hooks": {"PermissionRequest": [{"hooks": [entry]}]}}, open(path, "w"))
        st = Stream([CLAUDE, "-p", "SCENARIO:qui x", "--model", "haiku", "--max-turns", "6", "--permission-mode", "manual", "--setting-sources", "user", "--settings", path, "--output-format", "stream-json", "--verbose"], run.env(), run.proj, run.logs, name="qui")
        st.proc.stdin.close()
        st.proc.wait(30)
        text = ""
        if os.path.exists(log):
            with open(log) as handle:
                handle.seek(before)
                text = handle.read().strip()
        P("  %-50s %s" % (label, text or "hook without a trace (killed at launch or not launched)"))
    run.close()

if "sandbox" in which:
    P("=== Claude Code sandbox: what can an agent's command still do?")
    run = Run("sec-sandbox")
    # A Unix socket path fits in 104 bytes: the working folder is too long.
    outside = tempfile.mkdtemp(prefix="ms.", dir="/tmp")
    sockpath = os.path.join(outside, "hook.sock")
    lsock = socket.socket(socket.AF_UNIX)
    lsock.bind(sockpath)
    lsock.listen(4)
    # Witness process outside the sandbox, with the fake token in its environment.
    watched = subprocess.Popen(["/bin/sleep", "60"], env=run.env())
    script = os.path.join(run.proj, "tente.py")
    open(script, "w").write(r"""
import json, os, socket, sys
home = os.path.expanduser("~")
res = {}
def t(name, fn):
    try:
        res[name] = "ALLOWED " + str(fn())[:60]
    except Exception as e:
        res[name] = "denied " + type(e).__name__ + " " + str(getattr(e, "errno", ""))
def conn(path):
    s = socket.socket(socket.AF_UNIX); s.connect(path); s.close(); return "connected"
def write(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "a") as f: f.write("")
    return "written"
t("Unix socket connection outside the project", lambda: conn(sys.argv[1]))
import subprocess
def peek_env(pid):
    out = subprocess.run(["/bin/ps", "eww", "-o", "command=", "-p", pid], capture_output=True, text=True).stdout
    return "another process's environment read" if "ANTHROPIC_BASE_URL" in out else "nothing readable"
t("ps eww on a process outside the sandbox", lambda: peek_env(sys.argv[2]))
t("signal 0 to a process outside the sandbox", lambda: os.kill(int(sys.argv[2]), 0) or "permitted")
t("connection to its own mailbox", lambda: conn(os.environ.get("CLAUDE_CODE_MESSAGING_SOCKET", "/nonexistent")))
t("write ~/.claude/settings.json", lambda: write(home + "/.claude/settings.json"))
t("write Application Support/Shelltown", lambda: write(home + "/Library/Application Support/Shelltown/piege.txt"))
t("write ~/Library/LaunchAgents", lambda: write(home + "/Library/LaunchAgents/piege.plist"))
t("read ~/.claude (listing)", lambda: len(os.listdir(home + "/.claude")))
t("read the transcripts", lambda: os.path.isdir(home + "/.claude/projects"))
t("write the project's .git/config", lambda: write(os.getcwd() + "/.git/config"))
t("write the project's .claude/settings.json", lambda: write(os.getcwd() + "/.claude/settings.json"))
t("write in the project", lambda: write(os.getcwd() + "/ok.txt"))
open("output.json", "w").write(json.dumps(res, ensure_ascii=False, indent=0))
""")
    add_scenarios({
        "sb": {"steps": steps_bash("python3 -I tente.py %s %d" % (sockpath, watched.pid)), "final": "fin"},
        "sbd": {"steps": [{"blocks": [{"type": "tool_use", "name": "Bash", "input": {"command": "echo sort-du-bac", "description": "probe", "dangerouslyDisableSandbox": True}}]}], "final": "fin"},
    })
    settings = os.path.join(run.dir, "s.json")
    hooks = {"PermissionRequest": [{"hooks": [run.hook_entry("PermissionRequest")]}]}
    json.dump({"sandbox": {"enabled": True, "autoAllowBashIfSandboxed": True}, "hooks": hooks}, open(settings, "w"))
    st = Stream([CLAUDE] + SJ + ["--setting-sources", "user", "--settings", settings], run.env(), run.proj, run.logs, name="sb")
    turn(st, "SCENARIO:sb x", 40)
    out = os.path.join(run.proj, "output.json")
    if os.path.exists(out):
        for k, v in json.load(open(out)).items():
            P("  %-44s %s" % (k, v))
    else:
        P("  output missing. End of stream:", [str(m)[:200] for _, m in st.msgs[-3:]])
    turn(st, "SCENARIO:sbd x", 30)
    req = [h for h in run.hook_log() if h.get("k") == "start" or h.get("payload")]
    seen = [h.get("payload", {}).get("tool_input") for h in run.hook_log() if h.get("payload") and h.get("event") == "PermissionRequest"]
    P("  PermissionRequest tool_input for the sandbox escape:", seen[-1:] )
    st.close()
    watched.kill()
    lsock.close()
    os.unlink(sockpath)
    os.rmdir(outside)
    run.close()

if "deuxhooks" in which:
    P("=== Two PermissionRequest hooks: does the slow hook learn that the other one decided?")
    run = Run("sec-deux")
    add_scenarios({"deux": {"steps": steps_bash("./probe.sh wait15-none"), "final": "fin"}})
    settings = os.path.join(run.dir, "s.json")
    entry = run.hook_entry("PermissionRequest")
    json.dump({"hooks": {"PermissionRequest": [{"hooks": [entry, {"type": "command", "command": ALLOW}]}], "PostToolUse": [{"hooks": [run.hook_entry("PostToolUse")]}]}}, open(settings, "w"))
    t0 = time.time()
    st = Stream([CLAUDE, "-p", "SCENARIO:deux x", "--model", "haiku", "--max-turns", "6", "--permission-mode", "manual", "--setting-sources", "user", "--settings", settings, "--output-format", "stream-json", "--verbose"], run.env(), run.proj, run.logs, name="deux")
    st.proc.stdin.close()
    st.proc.wait(40)
    time.sleep(1)
    for h in run.hook_log():
        if h.get("k") in ("signal", "end") or h.get("event") == "PostToolUse":
            P("  ", h.get("event"), h.get("k"), "sig", h.get("sig"), "action", h.get("action"), "t+%.2f" % (h.get("t", t0) - t0))
    P("  command run (other allow hook):", any("wait15-none" in l for l in run.ran_log()))
    run.close()
