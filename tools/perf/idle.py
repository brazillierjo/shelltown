#!/usr/bin/env python3
"""Idle page CPU and startup, in the real app (test build), on the real GPU.

    python3 tools/perf/idle.py [--seconds 15] [--out build/evidence/final/perf-repos-cadence.json] [--check] [--from run.json]
                               [--events-date 2026-12-31]

For each demo (none, `tour`, `load-100-30`), the app is launched with a temporary HOME (`CFFIXED_USER_HOME`), without
local observation (`--no-local`) and a temporary data folder: no real data. The engine plays the demo.
Nothing is clicked or typed during the measurements: the page is idle. Each case is measured with the adaptive frame rate on, then
off (`__shelltown.governor.enabled = false`), to compare on the same machine at the same moment.

Measurements: the host's `measure` (rAF per second, CPU of the page, the GPU, the host, the engine, the helper), and startup:
from process launch to the page's first-frame signal (`firstFrameAt`). Wake-ups and the CPU energy indicator come from `procstat.py`,
summed over the app and the processes it is responsible for (WebKit, engine, helper), in a window of their own just before the host's
measurement: the host's sampler wakes the host about 250 times a second and adds about 1 % of CPU to it.

`governorWindow`: the world's frames over the host's own window, and how the governor paced them (`immediate`: at full pace, for 4 s
after an input or 1.5 s after an engine event such as an agent starting to wait; `delayed`: slowed down). With 100 agents the demo's
waits fall where they fall: the load case's frame rate, and its GPU with it, follows the full-pace frames of its window (from about 30
to about 45 frames a second between runs of the same build). Compare them before reading a difference as a regression.

`--check` compares the run with `tools/perf/budget.json` (one budget per case id) and exits with 1 when one is exceeded;
`--from <run.json>` checks a run already written, without measuring. `--events-date` shows that day's seasonal decorations in every
case (the test build's `world.eventsDate`): New Year's Eve has the most that moves (snow, and fireworks from dusk).
"""
import argparse
import json
import os
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import procstat  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
APP = os.path.join(ROOT, "build", "test", "Shelltown.app")

DRIVE = os.path.join(ROOT, "build", "drive")
BUDGET = os.path.join(ROOT, "tools", "perf", "budget.json")
CF_EPOCH = 978307200
OPENED = []  # every app launched, closed at the end even when a case fails
EVENTS_DATE = None  # --events-date: the day whose seasonal decorations every case shows


def ask(sock_path, cmd, timeout=90):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(timeout)
    s.connect(sock_path)
    s.sendall((json.dumps(cmd) + "\n").encode())
    buf = b""
    while True:
        chunk = s.recv(1 << 16)
        if not chunk:
            break
        buf += chunk
    s.close()
    return json.loads(buf.decode())


def js(sock_path, code):
    # callAsyncJavaScript: function body, it needs "return".
    r = ask(sock_path, {"cmd": "eval", "js": "return (" + code + ");"})
    return r.get("result") if r.get("ok", True) else r


class App:
    def __init__(self, demo):
        self.dir = tempfile.mkdtemp(prefix="mtn-perf.", dir="/tmp")
        self.pid = None
        OPENED.append(self)
        self.sock = os.path.join(self.dir, "c.sock")
        home = os.path.join(self.dir, "home")
        os.makedirs(home)
        args = "--no-local --data-dir %s/data" % self.dir
        if demo:
            args += " --demo %s" % demo
        env = {"CFFIXED_USER_HOME": home, "SHELLTOWN_TEST_CONTROL": self.sock, "SHELLTOWN_TEST_ENGINE_ARGS": args, "SHELLTOWN_TEST_NO_BROWSER": "1"}
        # Launched through `open`: otherwise the WebKit processes do not have the app as "responsible" and are not measured.
        cmd = ["open", "-n", "-F"]
        for k, v in env.items():
            cmd += ["--env", "%s=%s" % (k, v)]
        # No App Nap: covered by the person's own windows, the app would otherwise be throttled to a few frames a second and the
        # measurement would depend on what is on screen (argument domain only: nothing is written to the defaults).
        cmd += [APP, "--args", "-NSAppSleepDisabled", "YES"]
        self.t0 = time.time()
        subprocess.run(cmd, check=True, capture_output=True)
        self.pid = None
        end = time.time() + 60
        self.first_frame = None
        while time.time() < end:
            try:
                st = ask(self.sock, {"cmd": "state"}, 10)
                self.pid = st.get("pid", self.pid)
                ff = st.get("window", {}).get("firstFrameAt", 0)
                if ff:
                    self.first_frame = ff + CF_EPOCH - self.t0
                    break
            except (OSError, ValueError):
                pass
            time.sleep(0.05)
        if self.first_frame is None:
            raise RuntimeError("the app did not signal a first frame")
        # The test page exposes __shelltown only with the probe flag: wait for the world.
        for _ in range(100):
            if js(self.sock, "!!(window.__shelltown && window.__shelltown.world && window.__shelltown.world.firstFrame)") is True:
                break
            time.sleep(0.2)
        if EVENTS_DATE is not None:
            js(self.sock, "(window.__shelltown.world.eventsDate = new Date('%sT12:00:00'), true)" % EVENTS_DATE)
        # As `tools/driver/mt`: the built-in display, and the page keeps painting even if another app holds that display in full screen.
        for cmd in ({"cmd": "set-frame", "screen": "builtin"}, {"cmd": "offscreen", "on": True}):
            if not ask(self.sock, cmd).get("ok", False):
                raise RuntimeError("the host refused %s: the measurement would not run in the expected setup" % cmd["cmd"])

    def front(self):
        ask(self.sock, {"cmd": "front"})
        # The measured app runs behind the person's own work and never gets the focus: the governor is told it has it, so the
        # active-window cases run at the pace a person sees with Shelltown in front.
        if js(self.sock, "(document.hasFocus = () => true, document.hasFocus())") is not True:
            raise RuntimeError("the page did not take the simulated focus")
        time.sleep(0.5)

    def unfocus(self):
        js(self.sock, "(delete document.hasFocus, true)")
        subprocess.run([DRIVE, "activate", "com.apple.finder"], capture_output=True)
        time.sleep(1.0)

    def hide(self):
        ask(self.sock, {"cmd": "offscreen", "on": False})
        subprocess.run([DRIVE, "hide", str(self.pid)], capture_output=True)
        time.sleep(1.0)
        if js(self.sock, "document.visibilityState") != "hidden":
            raise RuntimeError("the window did not hide: the hidden case would measure a visible page")

    def show(self):
        subprocess.run([DRIVE, "unhide", str(self.pid)], capture_output=True)
        ask(self.sock, {"cmd": "offscreen", "on": True})
        self.front()

    def paced(self):
        return json.loads(js(self.sock, "JSON.stringify({frames: window.__shelltown.world.perf.frames, ...window.__shelltown.governor.stats})"))

    def measure(self, seconds):
        # Wake-ups and energy first, while nothing samples the processes; then the host's measurement, in the same state.
        procs = procstat.discover(self.pid, set())
        r0 = {p: procstat.rusage(p) for p in procs}
        time.sleep(seconds)
        r1 = {p: procstat.rusage(p) for p in procs}
        g0 = self.paced()
        m = ask(self.sock, {"cmd": "measure", "seconds": seconds}, seconds + 60)
        g1 = self.paced()
        m["governorWindow"] = {k: g1[k] - g0[k] for k in g0}
        both = [(r0[p], r1[p]) for p in procs if r0[p] and r1[p]]
        m["wakeupsPerS"] = sum(b.interrupt_wkups - a.interrupt_wkups for a, b in both) / seconds
        m["energyCpuW"] = sum(b.energy_nj - a.energy_nj for a, b in both) / seconds / 1e9
        return m

    def close(self):
        try:
            os.kill(self.pid, signal.SIGTERM)
            for _ in range(100):
                time.sleep(0.1)
                os.kill(self.pid, 0)
        except (ProcessLookupError, TypeError, OSError):
            pass
        shutil.rmtree(self.dir, ignore_errors=True)


def summarize(m):
    p = m.get("processes", {})
    pick = lambda k: round(p.get(k, {}).get("cpuPct", -1), 1)  # noqa: E731
    total = sum(v.get("cpuPct", 0) for v in p.values() if isinstance(v, dict))
    return {"rafParSeconde": round(m["raf"]["perSecond"], 1), "pageCPU": pick("webcontent"), "gpuCPU": pick("gpu"), "hoteCPU": pick("host"), "moteurCPU": pick("engine"), "aideCPU": pick("notch"),
            "totalCPU": round(total, 1), "wakeupsPerS": round(m["wakeupsPerS"]), "energyCpuW": round(m["energyCpuW"], 3),
            "pageMoMo": round(p.get("webcontent", {}).get("footprintMB", -1)), "moteurMoMo": round(p.get("engine", {}).get("footprintMB", -1)),
            "blocageMaxMs": round(m.get("mainThreadMaxGapMs", -1), 1)}


def case(app, cid, name, focused, governor, idle_s, seconds, results, before=None):
    js(app.sock, "window.__shelltown.governor.enabled = %s" % ("true" if governor else "false"))
    # We land directly in the desk (decision 0014): nothing to open.
    app.front() if focused else app.unfocus()
    if before:
        before(app)
    time.sleep(idle_s)
    m = app.measure(seconds)
    gov = js(app.sock, "JSON.stringify({iv: window.__shelltown.governor.interval, st: window.__shelltown.governor.stats, focus: document.hasFocus(), visible: document.visibilityState, reduce: window.__shelltown.world.rig.reduce, frames: window.__shelltown.world.perf.frames})")
    row = {"id": cid, "cas": name, "fenetreActive": focused, "cadenceAdaptative": governor, "reposAvantMesureS": idle_s, **summarize(m), "gouverneur": gov,
           "governorWindow": m["governorWindow"]}
    results.append(row)
    print(json.dumps(row, ensure_ascii=False), flush=True)


def motion(value):
    # The case does not depend on the machine's "Reduce motion": the app's own setting decides.
    def apply(app):
        js(app.sock, "window.__shelltownSettingsSet('motion', '%s').then(() => true)" % value)
        time.sleep(0.5)
        if js(app.sock, "window.__shelltown.world.rig.reduce") is not (value == "reduced"):
            raise RuntimeError("the motion setting %s did not apply" % value)
    return apply


def open_dashboard(app):
    # A counter of the top-left corner opens the projects dashboard.
    js(app.sock, "(document.querySelector('button.pill')?.click(), true)")
    time.sleep(1.0)
    if js(app.sock, "document.querySelector('.dash-room') !== null") is not True:
        raise RuntimeError("the projects dashboard did not open")


def check(results, startups, path):
    budget = json.load(open(path))
    over = []
    # The median: the first launch after a build is a cold one, slower than what the person sees.
    if startups and statistics.median(startups) > budget["startupS"]:
        over.append("startup: %.2f s > %.2f s" % (statistics.median(startups), budget["startupS"]))
    for row in results:
        for metric, limit in budget["cases"].get(row.get("id"), {}).items():
            # A process the host did not find reads -1: not measured is not within budget.
            value = row.get(metric)
            if value is None or value < 0 or value > limit:
                over.append("%s (%s): %s %s > %s" % (row["id"], row["cas"], metric, "not measured" if value is None or value < 0 else value, limit))
    missing = sorted(set(budget["cases"]) - {r.get("id") for r in results})
    for line in over:
        print("OVER BUDGET  " + line)
    if missing:
        print("not measured: " + ", ".join(missing))
    print("budget %s: %s" % (os.path.relpath(path, ROOT), "%d exceeded" % len(over) if over else "every case within"))
    return not over


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seconds", type=int, default=15)
    ap.add_argument("--out", default=os.path.join(ROOT, "build", "evidence", "final", "perf-repos-cadence.json"))
    ap.add_argument("--startups", type=int, default=3)
    ap.add_argument("--check", action="store_true", help="compare with tools/perf/budget.json, exit 1 if a budget is exceeded")
    ap.add_argument("--from", dest="saved", help="check a run already written against the budget, without measuring")
    ap.add_argument("--events-date", help="YYYY-MM-DD: measure with that day's seasonal decorations")
    a = ap.parse_args()
    global EVENTS_DATE
    if a.events_date:
        time.strptime(a.events_date, "%Y-%m-%d")
        EVENTS_DATE = a.events_date
    if a.saved:
        run = json.load(open(a.saved))
        sys.exit(0 if check(run["cas"], run["demarrageS"], BUDGET) else 1)
    results, startups = [], []
    # Startup: several cold launches for the empty engine (the most representative of a first launch).
    for i in range(a.startups):
        app = App(None)
        startups.append(round(app.first_frame, 2))
        print("startup %d: %.2f s to the first frame" % (i + 1, app.first_frame), flush=True)
        if i == 0:
            case(app, "rest", "desk, no session, full motion, idle 8 s", True, True, 8, a.seconds, results, motion("full"))
            case(app, "rest-ungoverned", "desk, no session, idle 8 s, no adaptive frame rate", True, False, 8, a.seconds, results)
            case(app, "rest-long", "desk, no session, idle 40 s", True, True, 40, a.seconds, results)
            case(app, "rest-inactive", "desk, no session, inactive window", False, True, 6, a.seconds, results)
            case(app, "rest-hidden", "desk, no session, hidden window", False, True, 6, a.seconds, results, App.hide)
            app.show()
        app.close()
    app = App("tour")
    case(app, "work", "desk, tour demo, full motion, idle 8 s", True, True, 8, a.seconds, results, motion("full"))
    case(app, "work-ungoverned", "desk, tour demo, full motion, idle 8 s, no adaptive frame rate", True, False, 8, a.seconds, results)
    case(app, "work-long", "desk, tour demo, full motion, idle 70 s", True, True, 70, a.seconds, results)
    case(app, "work-reduced", "desk, tour demo, reduced motion, idle 8 s", True, True, 8, a.seconds, results, motion("reduced"))
    case(app, "work-inactive", "desk, tour demo, inactive window", False, True, 6, a.seconds, results, motion("full"))
    case(app, "work-hidden", "desk, tour demo, hidden window", False, True, 6, a.seconds, results, App.hide)
    app.show()
    app.close()
    app = App("load-100-30")
    case(app, "load", "desk, 100 sessions, full motion, idle 8 s", True, True, 8, a.seconds, results, motion("full"))
    case(app, "load-ungoverned", "desk, 100 sessions, full motion, idle 8 s, no adaptive frame rate", True, False, 8, a.seconds, results)
    case(app, "load-inactive", "desk, 100 sessions, inactive window", False, True, 6, a.seconds, results)
    case(app, "load-hidden", "desk, 100 sessions, hidden window", False, True, 6, a.seconds, results, App.hide)
    app.show()
    case(app, "load-dashboard", "desk, 100 sessions, projects dashboard open", True, True, 8, a.seconds, results, open_dashboard)
    app.close()
    out = {"demarrageS": startups, "cas": results}
    os.makedirs(os.path.dirname(a.out), exist_ok=True)
    json.dump(out, open(a.out, "w"), ensure_ascii=False, indent=1)
    print("written", a.out)
    if a.check and not check(results, startups, BUDGET):
        sys.exit(1)


if __name__ == "__main__":
    try:
        main()
    finally:
        for opened in OPENED:
            opened.close()
