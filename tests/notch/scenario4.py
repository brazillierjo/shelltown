#!/usr/bin/env python3
"""Scenario 4 of the brief: the real `claude` (against a fake API, no model or account) asks for a permission, the notch
helper shows it, one request is accepted, another denied, the session receives the right decision. Then Shelltown is
closed: Claude Code's normal prompt comes back. Test-specific settings (`claude --settings`), never the user's.

Real chain: claude -> shelltown-hook (real binary) -> decisions.rs module (engine-harness bench) -> notch helper (test build,
synthetic click accepted) -> real system click (build/drive). The user's hardware click remains to be checked by hand.
"""
import json, os, re, shutil, signal, socket, subprocess, sys, tempfile, threading, time
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
D = tempfile.mkdtemp(prefix="mts4", dir="/tmp")
os.environ["PROBE_WORK"] = os.path.join(D, "probe")
os.makedirs(os.environ["PROBE_WORK"])
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(ROOT, "tools", "cc-probe"))
from lib import Helper, click_button, decision_buttons, drive, screenshot, PREUVES, DEV
from probe_lib import Run, Term, CLAUDE, add_scenarios, steps_bash

RUST = os.path.join(DEV, "rust")
REAL = os.environ.get("S4_ENGINE") == "real"
results = []
PROMPT = r"Do you want to proceed"


def check(ok, what):
    results.append((bool(ok), what))
    print(("ok    " if ok else "FAIL  ") + what, flush=True)


def tool_result_of(run, name):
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
                            return {"is_error": b.get("is_error"), "content": (c or "")[:300]}
    return None


def panels(helper):
    return [w for w in helper.windows() if w["w"] > 400]


def wait_panel(helper, present=True, timeout=12.0):
    end = time.time() + timeout
    while time.time() < end:
        if bool(panels(helper)) == present:
            return panels(helper)[0] if present else None
        time.sleep(0.15)
    return None


def accept_xy(w, helper):
    return decision_buttons(w, helper.log, helper.proc.pid)[0]


def deny_xy(w, helper):
    return decision_buttons(w, helper.log, helper.proc.pid)[1]


class Shelltown:
    """Engine (decisions module) + test notch helper, linked by an inherited socketpair."""

    def __init__(self, sock, journal, run=None):
        self.sock, self.journal = sock, journal
        self.helper = Helper("notch-test", log=os.path.join(D, "notch.log"), read=False)
        fd = self.helper.engine_side.fileno()
        self.host_side = None
        if REAL:
            # The real engine: a fake host (client-fd) to keep it alive, the helper on --notch-fd, the test's Claude folder.
            engine_client, self.host_side = socket.socketpair()
            data = os.path.join(D, "data")
            os.makedirs(data)
            args = [os.path.join(RUST, "engine-real"), "--client-fd", str(engine_client.fileno()), "--notch-fd", str(fd), "--data-dir", data,
                    "--claude-home", run.config, "--home", run.home, "--no-agents-cli", "--no-history"]
            self.engine = subprocess.Popen(args, pass_fds=[fd, engine_client.fileno()], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(os.path.join(D, "engine.err"), "w"))
            engine_client.close()
            self.sock = os.path.join(data, "run", "hook.sock")
        else:
            self.engine = subprocess.Popen([os.path.join(RUST, "engine-harness"), "--socket", sock, "--notch-fd", str(fd), "--journal", journal, "--test-input"],
                                           pass_fds=[fd], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        # The engine now holds the descriptor: the helper talks to the engine, no longer to this script.
        self.helper.engine_side.close()
        self.lines = []
        if not REAL:
            threading.Thread(target=lambda: [self.lines.append(l.strip()) for l in self.engine.stdout], daemon=True).start()
        for _ in range(200):
            if (REAL and os.path.exists(self.sock)) or any("ready" in l for l in self.lines):
                break
            time.sleep(0.05)

    def stop(self):
        for p in (self.engine,):
            try:
                p.kill(); p.wait(3)
            except Exception:
                pass
        self.helper.stop()


def main():
    sock = os.path.join(D, "hook.sock")
    journal = os.path.join(D, "journal.jsonl")
    hook = os.path.join(RUST, "hook-test")
    run = Run("n4")
    drive("move", 3400, 700)
    mt = Shelltown(sock, journal, run)
    sock = mt.sock
    journal = os.path.join(D, "data", "decisions.jsonl") if REAL else journal
    settings_path = os.path.join(run.dir, "settings-shelltown.json")
    json.dump({"hooks": {
        "PermissionRequest": [{"hooks": [{"type": "command", "command": hook, "args": ["permission", "--socket", sock], "timeout": 125}]}],
        "PreToolUse": [{"hooks": [{"type": "command", "command": hook, "args": ["observe", "--socket", sock], "timeout": 5}]}],
    }}, open(settings_path, "w"), indent=1)
    argv = [CLAUDE, "--settings", settings_path, "--model", "haiku", "--permission-mode", "manual"]
    term = Term(argv, run.env(), run.proj, run.logs, name="term", watch={"prompt": PROMPT})
    try:
        term.accept_trust()
        check(term.wait_for(r"manual mode on", 20), "real claude started with isolated --settings (dummy HOME, fake API)")
        time.sleep(0.5)

        def ask(name, tag):
            add_scenarios({name: {"steps": steps_bash("./probe.sh " + tag), "final": "Fin " + name}})
            term.send("SCENARIO:%s Execute avec Bash : ./probe.sh %s, puis reponds." % (name, tag), label="instruction " + name)
            time.sleep(0.25)
            term.send("\r", label="enter")

        # 0. The user at the terminal while the hook waits: the normal prompt is on screen at the same time,
        #    "No" at the terminal removes the request from the notch (SIGTERM to the hook).
        ask("n4-terminal", "terminal")
        w = wait_panel(mt.helper)
        check(w is not None, "a real request from claude opens the notch")
        seen = term.wait_for(PROMPT, 6)
        check(seen, "Claude Code's normal prompt is on screen at the same time as the notch")
        if w:
            screenshot(w["id"], "s4-01-demande-reelle-dans-lencoche.png")
        term.snapshot("n4: notch and terminal together")
        time.sleep(1.0)
        term.send("3", label="\"No\" at the terminal")
        gone = wait_panel(mt.helper, present=False, timeout=6)
        check(gone is None and not panels(mt.helper), "'No' at the terminal: the notch closes (the hook received SIGTERM and withdrew the request)")
        time.sleep(1.5)
        check(not any("terminal" in l for l in run.ran_log()) and "Interrupted" in term.text(), "the session received the terminal's 'No': command not run, turn interrupted")

        # 1. Accepter depuis l'encoche.
        ask("n4-accept", "accept")
        w = wait_panel(mt.helper)
        check(w is not None, "demande n°2 : l'encoche s'ouvre")
        time.sleep(2.0)
        w = panels(mt.helper)[0]
        screenshot(w["id"], "s4-02-avant-accepter.png")
        before = len(run.ran_log())
        click_button(accept_xy(w, mt.helper), mt.helper.log)
        time.sleep(3.0)
        ran = run.ran_log()[before:]
        r = tool_result_of(run, "n4-accept")
        check(ran and any("accept" in l for l in ran) and r and not r["is_error"] and "probe accept ok" in r["content"], "ACCEPTED from the notch: the session ran the command and received its output (%s)" % (r["content"][:40] if r else r))
        check("Allowed by PermissionRequest hook" in term.snapshot("n4: screen after accept"), "claude itself reports 'Allowed by PermissionRequest hook'")
        term.snapshot("n4: after accept")
        check(wait_panel(mt.helper, present=False, timeout=5) is None, "the notch closes after the decision")

        # 2. Refuser depuis l'encoche.
        ask("n4-deny", "deny")
        w = wait_panel(mt.helper)
        time.sleep(2.0)
        w = panels(mt.helper)[0] if panels(mt.helper) else None
        check(w is not None, "demande n°3 : l'encoche s'ouvre")
        if w:
            screenshot(w["id"], "s4-03-avant-refuser.png")
            before = len(run.ran_log())
            click_button(deny_xy(w, mt.helper), mt.helper.log)
            time.sleep(3.0)
            ran = run.ran_log()[before:]
            r = tool_result_of(run, "n4-deny")
            check(not any("deny" in l for l in ran) and r and r["is_error"] and "Refused from Shelltown" in r["content"], "DENIED from the notch: the command did not run, the session received the denial (%s)" % (r["content"][:60] if r else r))
        term.snapshot("n4: after deny")
        time.sleep(1.0)

        if REAL:
            # "Yes" at the terminal while the notch waits: status leaves waiting, the engine closes the notch.
            ask("n4-yes", "yes")
            w = wait_panel(mt.helper)
            check(w is not None, "VRAI MOTEUR : demande n°4, l'encoche s'ouvre")
            time.sleep(2.0)
            term.send("1", label="\"Yes\" at the terminal")
            check(wait_panel(mt.helper, present=False, timeout=8) is None and not panels(mt.helper), "REAL ENGINE: 'Yes' at the terminal, `status` leaves waiting and the notch closes")
            time.sleep(2.0)

        # 3. Engine decision log: one line per decision, without the command.
        lines = [json.loads(l) for l in open(journal).read().splitlines()] if os.path.exists(journal) else []
        accepted = [l for l in lines if l.get("result") == "accepted"]
        check([l["behavior"] for l in accepted] == ["allow", "deny"] and not any("probe.sh" in json.dumps(l) for l in lines), "engine log: allow then deny, chained, without the command content (%d lines)" % len(lines))

        # 4. Shelltown closed: the normal prompt comes back, nothing is approved silently.
        mt.stop()
        time.sleep(0.5)
        check(not panels(mt.helper), "Shelltown closed: no more notch")
        ask("n4-closed", "closed")
        seen = term.wait_for(PROMPT, 10)
        time.sleep(1.5)
        term.snapshot("n4: Shelltown closed, normal prompt")
        still = bool(re.search(PROMPT, term.text())) and "Allowed by PermissionRequest hook" not in term.text().split("n4-closed")[-1]
        check(seen and still, "SHELLTOWN CLOSED: Claude Code's normal prompt is on screen, no implicit approval")
        ran_before = len(run.ran_log())
        time.sleep(3.0)
        check(len(run.ran_log()) == ran_before, "as long as nobody answers, the command does not run")
        term.send("1", label="\"Yes\" at the terminal")
        time.sleep(3.0)
        r = tool_result_of(run, "n4-closed")
        check(r and not r["is_error"] and "probe closed ok" in r["content"], "answering at the terminal works as before (%s)" % (r["content"][:40] if r else r))
    finally:
        try:
            term.send("/exit\r", label="/exit")
            term.wait_exit(8)
        except Exception:
            pass
        term.stop()
        mt.stop()
        run.close()
        os.makedirs(PREUVES, exist_ok=True)
        shutil.copy(os.path.join(run.logs, "term.screens.txt"), os.path.join(PREUVES, "s4-ecrans-terminal-%s.txt" % ("moteur-reel" if REAL else "banc"))) if os.path.exists(os.path.join(run.logs, "term.screens.txt")) else None
        with open(os.path.join(PREUVES, "scenario4-%s-journal.txt" % ("moteur-reel" if REAL else "banc")), "w") as f:
            for ok, what in results:
                f.write(("ok    " if ok else "FAIL  ") + what + "\n")
        shutil.rmtree(D, ignore_errors=True)
    bad = [w for ok, w in results if not ok]
    print("\n%d checks, %d failure(s)" % (len(results), len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
