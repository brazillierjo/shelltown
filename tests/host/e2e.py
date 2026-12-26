#!/usr/bin/env python3
"""End-to-end tests of the native host, on the real app, the real GPU and real system events.

Usage: tests/host/e2e.py [section ...]
Without arguments, all sections. Results: build/evidence/hote/e2e.json and the screenshots next to it.

The fake engine and the fake helper (tests/host/fake_engine.swift) stay outside the bundle. Each launch has its own
home folder (CFFIXED_USER_HOME in mktemp -d): nothing is written to the user's real preferences.

Every app is launched in English (-AppleLanguages), whatever the Mac's language: the menu and sheet titles below are the
English ones. The page is the real one (the office, the sidebar, the conversation panel); beside it, the test build's probe
(web/src/test/page-probe.ts, `window.__shelltownTest`) gives the raw lines of the transport. The `app` section runs the real
engine in demo mode and walks through the interface: the conversation is the CLI's terminal.
"""
import json
import os
import plistlib
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PRODUCT = json.loads((ROOT / "shared/product.json").read_text())
NAME = PRODUCT["name"]
APP_TEST = ROOT / f"build/test/{NAME}.app"
APP_FINAL = ROOT / f"build/final/{NAME}.app"
DRIVE = str(ROOT / "build/drive")
# Copied into the temporary folder at startup: launched from ~/Documents, a binary outside the bundle wakes TCC
# ("fake-engine would like to access files in your Documents folder"), and its dyld stays blocked until an answer.
FAKE_SOURCE = ROOT / "build/test-tools/fake-engine"
FAKE = str(FAKE_SOURCE)
FLASH = str(ROOT / "build/test-tools/flashwatch")
DRAG_SOURCE = str(ROOT / "build/test-tools/dragsource")
PROOF = ROOT / "build/evidence/hote"
PROOF.mkdir(parents=True, exist_ok=True)
# The stage's true black (native/Host/Product.swift, SceneColor.background; `--bg` in web/src/styles/tokens.css).
SCENE_BG = (0, 0, 0)
# A white flash fills the window; the interface's own white (a labelled button is a white tile, about 0.3 % of the window)
# is content. A frame whiter than this is a flash.
FLASH_WHITE = 0.02
LANGUAGE = ["-AppleLanguages", "(en)"]

results = []
current_section = ""


def check(name, condition, detail=None):
    ok = bool(condition)
    results.append({"section": current_section, "test": name, "ok": ok, "detail": detail})
    mark = "ok   " if ok else "FAIL "
    suffix = f"  [{detail}]" if detail is not None else ""
    print(f"  {mark} {name}{suffix}", flush=True)
    return ok


def note(name, detail):
    results.append({"section": current_section, "test": name, "ok": None, "detail": detail})
    print(f"  note  {name}  [{detail}]", flush=True)


def run(*args, timeout=30):
    return subprocess.run(args, capture_output=True, text=True, timeout=timeout)


def drive(*args):
    return run(DRIVE, *[str(a) for a in args])


def drive_json(*args):
    out = drive(*args)
    if out.returncode != 0:
        raise RuntimeError(f"drive {args}: {out.stderr.strip()}")
    return json.loads(out.stdout)


def alive(pid):
    if not pid:
        return False
    out = run("ps", "-o", "stat=", "-p", str(pid))
    stat = out.stdout.strip()
    return bool(stat) and not stat.startswith("Z")


def wait_for(fn, timeout=8.0, interval=0.05, label="condition"):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        try:
            last = fn()
            if last:
                return last
        except Exception as error:  # The target may not answer yet.
            last = error
        time.sleep(interval)
    raise TimeoutError(f"{label}: timed out ({last})")


def screens():
    """Screens in Cocoa coordinates: (name, x, y, w, h, notch, fps)."""
    out = []
    for line in drive("screens").stdout.splitlines():
        m = re.match(r"(.*)\tframe=\(([-\d.]+), ([-\d.]+), ([-\d.]+), ([-\d.]+)\)\tnotch=([\d.]+)\tmax=(\d+)fps", line)
        if m:
            out.append((m[1], float(m[2]), float(m[3]), float(m[4]), float(m[5]), float(m[6]), int(m[7])))
    return out


class App:
    def __init__(self, tmp, home=None, engine=True, notch=True, env=None, app=APP_TEST, args=None, label="app"):
        self.tmp = Path(tmp)
        self.home = Path(home) if home else self.tmp / f"home-{label}"
        self.home.mkdir(parents=True, exist_ok=True)
        self.sock = self.tmp / f"{label}.sock"
        self.stderr = self.tmp / f"{label}.stderr"
        self.env = dict(env or {})
        self.app = app
        self.args = args or []
        self.engine = engine
        self.notch = notch
        self.pid = None
        self.known_children = set()

    def launch(self, wait_ready=True):
        if self.sock.exists():
            self.sock.unlink()
        env = {"SHELLTOWN_TEST_CONTROL": str(self.sock), "CFFIXED_USER_HOME": str(self.home), "SHELLTOWN_TEST_NO_BROWSER": "1",
               # The fake engine does not answer the quit question: the confirmation (issue #39) is not what these tests look at.
               "SHELLTOWN_TEST_QUIT_CONFIRM": "never"}
        # Without an engine requested: a missing path, so as not to depend on what the bundle contains that day.
        if not getattr(self, "launch_real", False):
            env["SHELLTOWN_TEST_ENGINE"] = FAKE if self.engine else "/missing/path/shelltown-engine"
            env["SHELLTOWN_TEST_NOTCH"] = FAKE if self.notch else "/missing/path/shelltown-notch"
        env.update(self.env)
        command = ["open", "-n", "-F", "--stderr", str(self.stderr), "--stdout", str(self.stderr)]
        for key, value in env.items():
            command += ["--env", f"{key}={value}"]
        command.append(str(self.app))
        command += ["--args"] + (self.args if "-AppleLanguages" in self.args else self.args + LANGUAGE)
        self.launched_at = time.monotonic()
        out = run(*command)
        if out.returncode != 0:
            raise RuntimeError(f"open: {out.stderr}")
        wait_for(lambda: self.sock.exists(), label="command socket")
        state = wait_for(self.state, label="state")
        self.pid = state["pid"]
        if wait_ready:
            self.wait_ready()
        return state

    def ctl(self, timeout=30, **command):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(timeout)
            s.connect(str(self.sock))
            s.sendall((json.dumps(command) + "\n").encode())
            chunks = []
            while True:
                chunk = s.recv(1 << 20)
                if not chunk:
                    break
                chunks.append(chunk)
        return json.loads(b"".join(chunks))

    def state(self):
        out = self.ctl(cmd="state", timeout=10)
        if not out.get("ok"):
            raise RuntimeError(out)
        self.remember_children(out)
        return out

    def remember_children(self, state):
        supervisor = state.get("supervisor", {})
        for key in ("enginePid", "notchPid"):
            if supervisor.get(key):
                self.known_children.add(supervisor[key])

    def js(self, code, frame=None, world=None, timeout=30):
        command = {"cmd": "eval", "js": code, "timeout": timeout}
        if frame:
            command["frame"] = frame
        if world:
            command["world"] = world
        out = self.ctl(**command)
        if not out.get("ok"):
            raise RuntimeError(out.get("error"))
        return out.get("result")

    def wait_ready(self):
        wait_for(lambda: self.js("return !!window.__shelltownTest"), timeout=12, label="page ready")
        wait_for(lambda: self.state()["window"]["webViewAlpha"] > 0.99, timeout=6, label="view revealed")

    def wait_engine(self, generation=None, timeout=12):
        def ready():
            supervisor = self.state()["supervisor"]
            if supervisor["state"] != "up":
                return False
            if generation is not None and supervisor["generation"] != generation:
                return False
            return supervisor
        return wait_for(ready, timeout=timeout, label="engine")

    def wait_status_open(self, generation=None, timeout=12):
        expression = "const s=window.__shelltownTest.statuses; const l=s[s.length-1]; return l && l.state==='open' && l.generation"
        def ready():
            value = self.js(expression)
            return value if value and (generation is None or value == generation) else False
        return wait_for(ready, timeout=timeout, label="open state in the page")

    def full_pace(self):
        """Turns the page's frame governor off (web/src/core/idle.ts): at rest it draws the office 8 times a second, and a
        measure of the frames would read that pace, not what the window can do."""
        return self.js("window.__shelltown.governor.enabled = false; return true")

    def send(self, line):
        return self.js(f"return window.__shelltownTest.send({json.dumps(line)})")

    def bridge_post(self, body_js):
        """Posts directly to the native bridge, from its world: as a script that had gotten past the relay would."""
        return self.js(f"webkit.messageHandlers.shelltown.postMessage({body_js}); return true", world="bridge")

    def expect_line(self, send_line, needle, timeout_ms=6000):
        code = (
            f"const t=window.__shelltownTest; const p=t.waitForLine({json.dumps(needle)},{timeout_ms});"
            f" const sent=t.send({json.dumps(send_line)}); if(!sent) throw new Error('refused at send'); return await p"
        )
        return self.js(code, timeout=timeout_ms / 1000 + 5)

    def capture(self, name):
        path = PROOF / f"{name}.png"
        number = self.state()["windowNumber"]
        out = run("screencapture", "-x", "-o", "-l", str(number), str(path))
        if out.returncode != 0:
            raise RuntimeError(out.stderr)
        return drive_json("imagestat", path, *SCENE_BG)

    def window_center_cg(self):
        frame = self.state()["window"]["frame"]
        primary = screens()[0]
        return frame["x"] + frame["w"] / 2, primary[4] - (frame["y"] + frame["h"] / 2)

    def quit_via_menu(self):
        out = drive("ax-menu-press", self.pid, NAME, f"Quit {NAME}")
        if out.returncode != 0:
            raise RuntimeError(out.stderr)

    def wait_sheet(self, label="sheet"):
        """Waits for a sheet on the window and returns what it says, in one string."""
        wait_for(lambda: drive("ax-sheet", self.pid).returncode == 0, label=label)
        return " ".join(e["title"] or e["value"] for e in drive_json("ax-sheet", self.pid))

    def wait_exit(self, timeout=8):
        wait_for(lambda: not alive(self.pid), timeout=timeout, label="end of the host")

    def stop(self):
        """End of test: everything launched here stops, nothing else is touched."""
        if self.pid and alive(self.pid):
            try:
                self.quit_via_menu()
                self.wait_exit(5)
            except Exception:
                try:
                    os.kill(self.pid, signal.SIGTERM)
                    wait_for(lambda: not alive(self.pid), timeout=4)
                except Exception:
                    try:
                        os.kill(self.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
        for pid in self.known_children:
            if alive(pid) and "fake-engine" in run("ps", "-o", "command=", "-p", str(pid)).stdout:
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass


def is_near(a, b, tolerance=1.5):
    return abs(a - b) <= tolerance


# ----------------------------------------------------------------------------------------------------------------------
# Launch, window, first picture
# ----------------------------------------------------------------------------------------------------------------------
def section_launch(tmp):
    app = App(tmp, engine=False, notch=False, label="launch")
    try:
        state = app.launch()
        window, screen, web = state["window"], state["screen"], state["web"]
        visible = screen["visibleFrame"]
        check("first launch: main screen", screen["isPrimary"], screen["name"])
        check("90 % of the screen in width", is_near(window["frame"]["w"], round(visible["w"] * 0.9)), window["frame"])
        check("90 % of the screen in height", is_near(window["frame"]["h"], round(visible["h"] * 0.9)))
        check("centered", is_near(window["frame"]["x"] + window["frame"]["w"] / 2, visible["x"] + visible["w"] / 2, 2))
        check("content under the title bar", window["fullSizeContent"] and window["webViewFrame"]["h"] == window["frame"]["h"])
        check("transparent title bar, title hidden", window["titlebarTransparent"] and window["titleHidden"])
        check("buttons discreet at rest", all(a < 0.5 for a in window["buttonAlpha"]), window["buttonAlpha"])
        rgb = [round(c * 255) for c in window["backgroundRGB"]]
        check("dark window background", tuple(rgb) == SCENE_BG, rgb)
        check("test build: inspection allowed", web["inspectable"] is True)
        check("drags: only file URLs registered (DropPolicy lets image files through)", web["draggedTypes"] == ["public.file-url"], web["draggedTypes"])
        check("120 Hz preference off by default (decision 0006)", web["unlocked120Hz"] is False)
        check("test build: distinct identifier", state["bundleId"] == PRODUCT["bundleId"] + ".test" and state["dataDirName"] != PRODUCT["dataDirName"], [state["bundleId"], state["dataDirName"]])
        check("engine missing from the bundle: reported, no crash", state["supervisor"]["state"] == "absent", state["supervisor"]["state"])

        page = app.js("""const t=window.__shelltownTest; const c=document.querySelector('#scene');
            return {kind:t.transportKind, coi:t.crossOriginIsolated, secure:t.isSecureContext, frames:t.frames(),
                    w:innerWidth, h:innerHeight, cw:c.width, ch:c.height, box:[c.clientWidth, c.clientHeight], dpr:devicePixelRatio,
                    fatal:document.querySelector('.fatal')?.textContent ?? null}""")
        check("native bridge chosen", page["kind"] == "native")
        check("secure and isolated context", page["secure"] and page["coi"])
        check("no page error on screen", page["fatal"] is None, page["fatal"])
        motion = app.js("return {events:window.__shelltownTest.hostEvents.filter(e=>e.type==='motion'), media:matchMedia('(prefers-reduced-motion: reduce)').matches, search:location.search}")
        system_reduces = json.loads(run(DRIVE, "motion").stdout or "null")
        check("the host passes \"Reduce motion\" to the page", motion["events"] == [{"type": "motion", "reduce": system_reduces}], motion)
        note("the same setting seen by the page, without the host", motion["media"])
        # The Manhattan view's clock (the Mac's 12/24-hour choice, its temperature unit) and its weather, off until the person
        # turns it on and types a city: then, and only then, a request may leave (WeatherPolicy).
        manhattan = {e["type"]: e for e in app.js("return window.__shelltownTest.hostEvents.filter(e=>e.type==='clock'||e.type==='weather')")}
        check("the host passes the clock's choices to the page", isinstance(manhattan.get("clock", {}).get("h24"), bool)
              and isinstance(manhattan.get("clock", {}).get("celsius"), bool), manhattan)
        weather = app.ctl(cmd="weather-status")
        check("weather: off by default, the page told so, and not one request", manhattan.get("weather") == {"type": "weather", "state": "off"}
              and weather["on"] is False and weather["requests"] == 0 and weather["state"] == "off", [manhattan.get("weather"), weather])
        worker = app.js("return await window.__shelltownTest.workerProbe()", timeout=8)
        check("worker module under the CSP and Trusted Types", worker.get("reply") == "hello from the worker" and worker.get("transferred") == 42, worker)
        note("SharedArrayBuffer despite crossOriginIsolated", {"page": worker.get("sharedArrayBufferInPage"), "worker": worker.get("sharedArrayBufferInWorker")})
        clock = app.js("const seen=new Set(); const end=performance.now()+40; while(performance.now()<end) seen.add(performance.now()); const v=[...seen].sort((a,b)=>a-b); let m=1e9; for(let i=1;i<v.length;i++) m=Math.min(m,v[i]-v[i-1]); return m")
        note("performance.now resolution, in ms", clock)
        check("page as large as the window", page["w"] == window["frame"]["w"] and page["h"] == window["frame"]["h"], [page["w"], page["h"]])
        check("the office's canvas is drawn in device pixels", page["cw"] == round(page["box"][0] * page["dpr"]) and page["ch"] == round(page["box"][1] * page["dpr"]), [page["cw"], page["ch"], page["box"], page["dpr"]])
        link = wait_for(lambda: (lambda state: state if state != "connecting" else False)(app.js("return window.__shelltown.client.link.state")), timeout=4, label="link state")
        check("the page knows the engine is missing", link == "absent", link)
        card = wait_for(lambda: app.js("return document.querySelector('.notice:not([hidden]) .nt')?.textContent"), timeout=6, label="engine card")
        check("the page says the engine is missing", card == "Engine missing", card)
        frame = app.js("return await window.__shelltownTest.panelProbe()", timeout=12)
        check("isolated frame loaded, opaque origin", frame["origin"] == "null", frame["origin"])

        # Only a real capture proves the window is drawn: a canvas can stay black without a JavaScript test seeing it.
        stats = app.capture("01-first-launch")
        check("capture: the frame around the office is drawn", stats["distinctColors"] > 100 and stats["whiteFraction"] < 0.05, stats)
        before = app.js("return window.__shelltownTest.frames()")
        time.sleep(1.0)
        check("the render loop runs", app.js("return window.__shelltownTest.frames()") > before)
        # A quiet office is drawn at the pace of its animation, 8 times a second, 4 s after the last input (idle.ts).
        wait_for(lambda: app.js("return window.__shelltown.governor.interval") >= 100, timeout=8, label="rest pace")
        rest = app.ctl(cmd="measure", seconds=3, timeout=15)
        check("at rest, the office is drawn about 8 times a second", 6 <= rest["raf"]["fps"] <= 10, rest["raf"])
        note("processes at rest, without an engine", {k: v for k, v in rest["processes"].items() if isinstance(v, dict)})
        app.full_pace()
        measure = app.ctl(cmd="measure", seconds=3, timeout=15)
        check("at full pace, the frames follow the display (60 fps)", measure["raf"]["fps"] > 57, measure["raf"])

        # Test build: SHELLTOWN_MOTION forces both versions, whatever the Mac's setting.
        forced = App(tmp, engine=False, notch=False, env={"SHELLTOWN_MOTION": "full"}, label="motion")
        forced.launch()
        seen = forced.js("return {events:window.__shelltownTest.hostEvents.filter(e=>e.type==='motion'), search:location.search}")
        check("SHELLTOWN_MOTION=full: the page receives the option and the event", seen["search"] == "?motion=full" and seen["events"] == [{"type": "motion", "reduce": False}], seen)
        forced.stop()
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Scheme, CSP, navigation, permissions
# ----------------------------------------------------------------------------------------------------------------------
TRAVERSALS = [
    "shelltown://app/../Info.plist",
    "shelltown://app/..%2fInfo.plist",
    "shelltown://app/..%2FInfo.plist",
    "shelltown://app/%2e%2e/Info.plist",
    "shelltown://app/%2E%2E%2FInfo.plist",
    "shelltown://app/.%2e/.%2e/Info.plist",
    "shelltown://app/assets/..%2f..%2f..%2fInfo.plist",
    "shelltown://app/..%2f..%2fMacOS%2FShelltown",
    "shelltown://app/..%5c..%5cInfo.plist",
    "shelltown://app/%252e%252e/Info.plist",
    "shelltown://app//etc/passwd",
    "shelltown://app/%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2fetc%2fpasswd",
    "shelltown://app/index.html%00.png",
    "shelltown://app/.DS_Store",
    "shelltown://app/assets",
    "shelltown://app/assets/",
    "shelltown://app/missing.js",
    "shelltown://app/Info.plist",
]


class LocalPages:
    """A local server for the dock's browser: a page, one that asks for a password (HTTP Basic), a file sent as a download, a page that
    opens an alert as it loads (`/frame`, for a frame of another origin: another server's port)."""

    def __init__(self):
        import http.server

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def reply(self, status, headers, body=b""):
                self.send_response(status)
                for key, value in headers.items():
                    self.send_header(key, value)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                if self.path == "/auth":
                    self.reply(401, {"WWW-Authenticate": 'Basic realm="trial"'})
                elif self.path == "/file.bin":
                    self.reply(200, {"Content-Type": "application/octet-stream", "Content-Disposition": 'attachment; filename="file.bin"'}, b"\0" * 64)
                elif self.path == "/frame":
                    self.reply(200, {"Content-Type": "text/html; charset=utf-8"}, b"<!doctype html><title>frame</title><script>alert('from a frame')</script>")
                else:
                    self.reply(200, {"Content-Type": "text/html; charset=utf-8"}, b"<!doctype html><title>ready</title><p>trial page</p>")

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.base = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def add_frame(app, url):
    """A frame added to the dock's browser page. In a function: the page's script runs at the top level, where a second `const`
    of the same name would throw and add nothing."""
    out = app.ctl(cmd="browser-eval", js=f"(() => {{ const f = document.createElement('iframe'); f.src = {json.dumps(url)}; document.body.append(f); }})(); true")
    if not out.get("ok"):
        raise RuntimeError(out)


def browser_dialog(app, script, label):
    """Runs `script` in the dock's browser page on the next turn (a dialog blocks it), and waits for the sheet it opens."""
    before = len(app.ctl(cmd="browser")["dialogs"])
    out = app.ctl(cmd="browser-eval", js=f"setTimeout(() => {{ {script} }}, 0); true")
    if not out.get("ok"):
        raise RuntimeError(out)
    wait_for(lambda: len(app.ctl(cmd="browser")["dialogs"]) > before, label=label)
    return app.wait_sheet(label), app.ctl(cmd="browser")["dialogs"][-1]


def section_policy(tmp):
    app = App(tmp, engine=False, notch=False, label="policy")
    try:
        app.launch()
        page_id = app.js("return window.__shelltownTest.instanceId")

        # --- Types and headers ---
        served = app.js("""const out={};
            const paths=['index.html','panel-frame.html', ...[...document.querySelectorAll('script[src],link[href]')].map(e=>(e.src||e.href).split('app/')[1])];
            for (const p of new Set(paths)) { const r=await fetch('shelltown://app/'+p); out[p]={status:r.status,type:r.headers.get('content-type'),csp:r.headers.get('content-security-policy'),sniff:r.headers.get('x-content-type-options'),cache:r.headers.get('cache-control'),coep:r.headers.get('cross-origin-embedder-policy')}; }
            return out""")
        check("index.html served as HTML", served["index.html"]["status"] == 200 and served["index.html"]["type"].startswith("text/html"), served["index.html"]["type"])
        js_assets = [v for k, v in served.items() if k.endswith(".js")]
        css_assets = [v for k, v in served.items() if k.endswith(".css")]
        check("scripts as text/javascript", js_assets and all(v["type"].startswith("text/javascript") for v in js_assets), len(js_assets))
        check("styles as text/css", css_assets and all(v["type"].startswith("text/css") for v in css_assets), len(css_assets))
        check("nosniff everywhere", all(v["sniff"] == "nosniff" for v in served.values()))
        main_csp = served["index.html"]["csp"]
        panel_csp = served["panel-frame.html"]["csp"]
        (PROOF / "csp.txt").write_text(f"Main page:\n{main_csp}\n\nPanel frame:\n{panel_csp}\n")
        check("main CSP: Trusted Types", "require-trusted-types-for 'script'" in main_csp)
        check("main CSP without eval or inline", "unsafe" not in main_csp and "script-src 'self'" in main_csp, main_csp)
        check("frame CSP: sandbox and Trusted Types", "sandbox allow-scripts" in panel_csp and "require-trusted-types-for 'script'" in panel_csp, panel_csp)

        # --- Path traversal, through real requests in the page ---
        probes = app.js("""const urls=%s; const out=[];
            for (const u of urls) {
              try { const r=await fetch(u); const t=await r.text(); out.push({u, final:r.url, status:r.status, leak:/CFBundle|root:|Mach-O/.test(t), len:t.length}); }
              catch (e) { out.push({u, error:String(e)}); }
            }
            return out""" % json.dumps(TRAVERSALS))
        (PROOF / "traversal.json").write_text(json.dumps(probes, indent=1, ensure_ascii=False))
        leaks = [p for p in probes if p.get("leak") or (p.get("status") == 200 and p.get("len"))]
        check(f"path traversal: none of the {len(TRAVERSALS)} addresses leaves the folder", not leaks, leaks or "all refused")

        # --- CSP in action ---
        attacks = app.js("""const out={};
            const violations=window.__shelltownTest.violations; violations.length=0;
            try { out.newFunction=new Function('return 1')(); } catch(e) { out.newFunction='refused '+e.name; }
            try { out.eval=(0,eval)('1+1'); } catch(e) { out.eval='refused '+e.name; }
            try { const s=document.createElement('script'); s.textContent='window.__inline=1'; document.head.append(s); out.inlineScript=window.__inline===undefined?'refused':'executed'; } catch(e) { out.inlineScript='refused '+e.name; }
            const scriptAttempt=(src)=>new Promise(res=>{try{const x=document.createElement('script'); x.src=src; x.onload=()=>res('loaded'); x.onerror=()=>res('refused'); document.head.append(x);}catch(e){res('refused '+e.name)}});
            out.remoteScript=await scriptAttempt('https://example.invalid/x.js');
            out.remoteModule=await import('https://example.invalid/x.js').then(()=>'loaded',()=>'refused');
            out.dataScript=await scriptAttempt('data:text/javascript,window.__data=1');
            out.dataModule=await import('data:text/javascript,window.__data=1').then(()=>'loaded',()=>'refused');
            out.fetchRemote=await fetch('https://example.com/').then(()=>'allowed',()=>'refused');
            out.fetchLoopback=await fetch('http://127.0.0.1:9/').then(()=>'allowed',()=>'refused');
            out.webSocket=await new Promise(res=>{try{const w=new WebSocket('ws://127.0.0.1:9/'); w.onopen=()=>res('open'); w.onerror=()=>res('refused');}catch(e){res('refused '+e.name)}});
            const image=u=>new Promise(res=>{const i=new Image(); i.onload=()=>res('loaded'); i.onerror=()=>res('refused'); i.src=u;});
            out.imageRemote=await image('https://example.invalid/x.png');
            out.imageData=await image('data:image/gif;base64,R0lGODlhAQABAAAAACw=');
            out.imageBlob=await image(URL.createObjectURL(new Blob(['<svg xmlns="http://www.w3.org/2000/svg"/>'],{type:'image/svg+xml'})));
            const st=document.createElement('style'); st.textContent='body{outline:9px solid red}'; document.head.append(st); out.inlineStyle=getComputedStyle(document.body).outlineWidth==='9px'?'applied':'refused';
            const frameAttempt=async (src)=>{const f=document.createElement('iframe'); f.src=src; const p=new Promise(r=>{f.onload=()=>r(); setTimeout(r,400);}); document.body.append(f); await p; let c='refused'; try{ c=f.contentDocument&&f.contentDocument.body&&f.contentDocument.body.innerHTML.length>0?'loaded':'refused'; }catch(e){} f.remove(); return c;};
            out.frameIndex=await frameAttempt('shelltown://app/index.html');
            out.frameRemote=await frameAttempt('https://example.invalid/');
            out.workerBlob=await new Promise(res=>{try{const w=new Worker(URL.createObjectURL(new Blob(['postMessage(1)'],{type:'text/javascript'}))); w.onmessage=()=>res('launched'); w.onerror=()=>res('refused'); setTimeout(()=>res('refused'),500);}catch(e){res('refused '+e.name)}});
            await new Promise(r=>setTimeout(r,300));
            out.violations=violations.map(v=>v.directive);
            return out""", timeout=20)
        (PROOF / "csp-attacks.json").write_text(json.dumps(attacks, indent=1, ensure_ascii=False))
        for key in ["newFunction", "eval", "inlineScript", "remoteScript", "remoteModule", "dataScript", "dataModule", "fetchRemote", "fetchLoopback", "webSocket", "imageRemote", "imageData", "imageBlob", "inlineStyle", "frameIndex", "frameRemote", "workerBlob"]:
            check(f"CSP refuses: {key}", str(attacks[key]).startswith("refus"), attacks[key])
        check("the refusals are indeed CSP violations", {"script-src", "connect-src", "img-src", "style-src", "frame-src"} <= {d.split("-elem")[0] for d in attacks["violations"]}, sorted(set(attacks["violations"])))

        # --- Trusted Types and bridge, in the page ---
        trusted = app.js("""const out={};
            const d=document.createElement('div');
            try { d.innerHTML='<b>x</b>'; out.innerHTML='written'; } catch(e) { out.innerHTML='refused '+e.name; }
            try { new DOMParser().parseFromString('<b>x</b>','text/html'); out.domParser='parsed'; } catch(e) { out.domParser='refused '+e.name; }
            try { document.createElement('script').src='./x.js'; out.scriptSrc='written'; } catch(e) { out.scriptSrc='refused '+e.name; }
            try { new Worker('./x.js'); out.workerString='launched'; } catch(e) { out.workerString='refused '+e.name; }
            try { trustedTypes.createPolicy('shelltown-worker',{createScriptURL:(u)=>u}); out.policyAgain='created'; } catch(e) { out.policyAgain='refused '+e.name; }
            try { trustedTypes.createPolicy('other',{createHTML:(u)=>u}); out.policyOther='created'; } catch(e) { out.policyOther='refused '+e.name; }
            d.textContent='<b>x</b>'; out.textContent=d.textContent;
            out.pageWebkit=typeof window.webkit;
            return out""")
        (PROOF / "trusted-types.json").write_text(json.dumps(trusted, indent=1, ensure_ascii=False))
        for key in ["innerHTML", "domParser", "scriptSrc", "workerString", "policyAgain", "policyOther"]:
            check(f"Trusted Types refuses: {key}", trusted[key].startswith("refused"), trusted[key])
        check("textContent stays allowed", trusted["textContent"] == "<b>x</b>")
        check("the bridge does not exist in the page world", trusted["pageWebkit"] == "undefined", trusted["pageWebkit"])
        worker = app.js("return await window.__shelltownTest.workerProbe()", timeout=8)
        check("worker launched by the only allowed policy", worker.get("transferred") == 42, worker)

        # --- Sandboxed panel frame ---
        before = app.state()["bridge"]["refusedNotMainFrame"]
        refused_before = len(app.ctl(cmd="requests")["refusals"])
        main_asset = app.js("return [...document.querySelectorAll('script[src]')].map(e=>e.src).find(u=>u.includes('/assets/index-'))")
        probe = app.js(f"return await window.__shelltownTest.panelProbe({json.dumps(main_asset + '?trial=1')})", timeout=10)
        refusals = app.ctl(cmd="requests")["refusals"][refused_before:]
        check("opaque origin: the page code is refused by the host", probe["importMainAsset"].startswith("refused") and "opaqueOrigin" in refusals, [probe["importMainAsset"], refusals])
        (PROOF / "isolated-frame.json").write_text(json.dumps(probe, indent=1, ensure_ascii=False))
        check("frame: opaque origin", probe["origin"] == "null", probe["origin"])
        for key in ["parentDom", "innerHTML", "eval", "newFunction", "localStorage", "fetchLocal", "fetchRemote"]:
            check(f"frame refuses: {key}", probe[key].startswith("refused"), probe[key])
        check("frame: no new window", probe["windowOpen"] == "allowed: null", probe["windowOpen"])
        check("frame: no remote or data: image", probe["remoteImage"] is False and probe["dataImage"] is False)
        check("frame: blob: image allowed (intended route)", probe["blobImageAllowed"] is True)
        check("frame: the bridge does not exist there", probe["bridgeVisible"] is False and probe["webkitVisible"] is False, [probe["bridgeVisible"], probe["webkitVisible"]])
        # Even if a script ran in the bridge world of this frame, the host would refuse: native check, independent of the world.
        app.js("webkit.messageHandlers.shelltown.postMessage('{\"from\":\"the frame\"}'); webkit.messageHandlers.shelltownHost.postMessage('first-frame'); return true", frame="panel", world="bridge")
        time.sleep(0.2)
        state = app.state()
        check("frame, bridge world: the message is refused by the host", state["bridge"]["refusedNotMainFrame"] == before + 1 and state["bridge"]["accepted"] == 0, state["bridge"])
        # The relay only runs in the main frame: the frame's bridge world does not have it, and it cannot connect to the page.
        faked = app.js("""const c=new MessageChannel(); window.parent.postMessage('shelltown-bridge','*',[c.port2]); c.port1.postMessage('{"fake":"frame"}'); return true""", frame="panel")
        time.sleep(0.2)
        check("frame: cannot plug into the page relay", app.state()["bridge"]["accepted"] == 0, faked)

        # --- Forbidden navigation, without asking the user ---
        refused_before = len(app.state()["web"]["refusedNavigations"])
        for target in ["https://example.com/", "file:///etc/passwd", "data:text/html,x", "about:blank", "ftp://example.com/", "x-apple.systempreferences:"]:
            app.js(f"location.href={json.dumps(target)}; return true")
            time.sleep(0.15)
        time.sleep(0.2)
        state = app.state()
        same_page = wait_for(lambda: app.js("return window.__shelltownTest.instanceId") == page_id, timeout=3, label="same page")
        check("programmatic navigation refused, page intact", same_page and state["web"]["url"].startswith("shelltown://app/"), state["web"]["refusedNavigations"][refused_before:])
        check("no dialog without a click", not app.ctl(cmd="links").get("lastShown"), app.ctl(cmd="links"))

        # --- Clicked link: explicit request, real host ---
        def click_link(url):
            app.js(f"const a=document.createElement('a'); a.href={json.dumps(url)}; document.body.append(a); a.click(); a.remove(); return true")

        click_link("https://xn--pple-43d.com/chemin?x=1")
        wait_for(lambda: drive("ax-sheet", app.pid).returncode == 0, label="link sheet")
        sheet = drive_json("ax-sheet", app.pid)
        shown = app.ctl(cmd="links")["lastShown"]
        check("the dialog shows the real host in punycode", shown["host"] == "xn--pple-43d.com" and shown["idn"] is True, shown)
        check("the native sheet carries this text", any("xn--pple-43d.com" in e["value"] or "xn--pple-43d.com" in e["title"] for e in sheet), [e["title"] or e["value"] for e in sheet])
        app.capture("03-link-request")
        drive("ax-sheet-press", app.pid, "Cancel")
        time.sleep(1.2)
        check("Cancel: nothing is opened", app.ctl(cmd="links")["opened"] == [])

        click_link("https://example.com/page")
        wait_for(lambda: drive("ax-sheet", app.pid).returncode == 0, label="link sheet")
        drive("ax-sheet-press", app.pid, "Open")
        wait_for(lambda: app.ctl(cmd="links")["opened"] == ["https://example.com/page"], label="link opened")
        check("Open: the link goes to the browser (intercepted by the test build)", True)
        time.sleep(1.2)

        app.js("window.open('https://example.org/x','_blank','noopener'); return true")
        wait_for(lambda: drive("ax-sheet", app.pid).returncode == 0, label="window.open sheet")
        check("window.open goes through the same request", app.ctl(cmd="links")["lastShown"]["host"] == "example.org")
        drive("ax-sheet-press", app.pid, "Cancel")
        time.sleep(1.2)

        click_link("https://google.com@evil.example/")
        time.sleep(0.4)
        links = app.ctl(cmd="links")
        check("user@host refused without a dialog", "credentials" in links["refused"] and drive("ax-sheet", app.pid).returncode != 0, links["refused"])
        before = len(app.state()["web"]["refusedNavigations"])
        for target in ["file:///etc/passwd", "javascript:void(0)", "x-apple.systempreferences:"]:
            app.js(f"window.open({json.dumps(target)}); return true")
        time.sleep(0.3)
        check("window.open with another scheme: refused", drive("ax-sheet", app.pid).returncode != 0, app.state()["web"]["refusedNavigations"][before:])

        # --- Permissions ---
        # The host has the microphone entitlement (the CLIs' own dictation) and WebKit asks macOS before the host's delegate: the capture
        # APIs must not exist, in the page or in a child frame. Never called here: a call would raise the real macOS prompt.
        media = app.js("""const probe=(w)=>[typeof w.navigator.mediaDevices, typeof w.webkitSpeechRecognition, typeof w.SpeechRecognition];
            const frame=document.createElement('iframe'); document.body.appendChild(frame);
            let out;
            try { out={page:probe(window), child:probe(frame.contentWindow)}; } finally { frame.remove(); }
            out.alert=(alert('x'), 'returned'); out.confirm=confirm('x'); out.prompt=prompt('x');
            return out""", timeout=15)
        state = app.state()
        check("no capture API (microphone, camera, screen, speech) in the page or a child frame",
              media["page"] == media["child"] == ["undefined"] * 3, media)
        check("alert, confirm and prompt open no dialog", media["confirm"] is False and media["prompt"] is None and state["web"]["jsDialogsSuppressed"] == 3, state["web"]["jsDialogsSuppressed"])
        note("media requests seen by the host", state["web"]["mediaRequestsDenied"])

        # --- The dock's browser: a page's dialogs, a password, a download (issue #98) ---
        # Its pages are untrusted: a dialog is a sheet that names the page's origin, a password is never typed there, a download
        # never made there; both are a line under the page, with the person's own browser through the link prompt.
        pages, other = LocalPages(), LocalPages()
        try:
            base = pages.base

            def address(url):
                """The person types an address in the dock's address field: a navigation of their own."""
                app.js(f"""const f=document.querySelector('.br-address'); f.value={json.dumps(url)}; f.dispatchEvent(new KeyboardEvent('keydown',{{key:'Enter',bubbles:true}})); return true""")

            app.js("""const b=[...document.querySelectorAll('button.tb-btn')].find(x=>x.getAttribute('aria-label')==='Browser'); if (b.getAttribute('aria-pressed')!=='true') b.click(); return true""")
            time.sleep(0.5)
            address(base + "/")
            shown = wait_for(lambda: (lambda b: b if b["title"] == "ready" and b["shown"] else False)(app.ctl(cmd="browser")), timeout=10, label="browser page")
            check("browser: the dock shows a local page", shown["url"] == base + "/", shown["url"])

            # A dialog takes a sheet only while the person uses the page: with the keys elsewhere (Shelltown's page, a terminal), a
            # page waiting for them cannot take what they type. A prompt is then null at once, and the line under the page says so.
            # A trial app runs in the background: the test build counts it as active, its frontmost window as key (`KeyState`).
            app.ctl(cmd="assume-active", on=True)
            app.ctl(cmd="browser-focus", to="page")
            unshown = app.ctl(cmd="browser")["dialogsUnshown"]
            app.ctl(cmd="browser-eval", js="setTimeout(() => { document.title = 'prompt:' + prompt(''); }, 0); true")
            elsewhere = wait_for(lambda: (lambda b: b if b["title"] == "prompt:null" else False)(app.ctl(cmd="browser")), timeout=6, label="prompt without the keys")
            check("browser prompt, keys not in the page: null at once, no sheet", elsewhere["dialogsUnshown"] == unshown + 1 and elsewhere["dialogs"] == [] and drive("ax-sheet", app.pid).returncode != 0,
                  [elsewhere["dialogsUnshown"], unshown, elsewhere["dialogs"]])
            check("browser prompt, keys not in the page: the line under the page says its dialogs are not shown, with Show Them Again",
                  elsewhere["notice"].get("kind") == "dialogs" and elsewhere["notice"].get("action") == "showDialogs", elsewhere["notice"])
            app.ctl(cmd="browser-focus")

            sheet, record = browser_dialog(app, "alert('<b>Saved</b>\\u2028\\u200B\\u202E' + 'line\\n'.repeat(40)); document.title = 'alert-done';", "alert sheet")
            check("browser alert: a sheet that names the page's origin, its text as plain text", base in sheet and "<b>Saved</b>" in sheet and record["origin"] == base, [sheet, record])
            check("browser alert: no hidden characters, at most 12 lines, the rest cut and said",
                  not any(c in record["text"] for c in " ​‮") and record["text"].count("\n") <= 11 and record["text"].endswith("…"), record["text"])
            drive("ax-sheet-press", app.pid, "OK")
            check("browser alert: the page goes on once it is closed", wait_for(lambda: app.ctl(cmd="browser")["title"] == "alert-done", label="after the alert"))
            browser_dialog(app, "document.title = 'confirm:' + confirm('Delete the build folder?');", "confirm sheet")
            drive("ax-sheet-press", app.pid, "OK")
            check("browser confirm: OK answers true (it was always false)", wait_for(lambda: app.ctl(cmd="browser")["title"] == "confirm:true", label="confirm answered"))
            browser_dialog(app, "document.title = 'prompt:' + prompt('Name?', 'x'.repeat(5000)).length;", "prompt sheet")
            drive("ax-sheet-press", app.pid, "OK")
            check("browser prompt: the text it proposes and returns is bounded", wait_for(lambda: app.ctl(cmd="browser")["title"] == "prompt:1000", label="prompt answered"), app.ctl(cmd="browser")["title"])
            check("browser dialogs: the third since the person navigated offers to stop them, whatever the gaps", app.ctl(cmd="browser")["dialogs"][-1]["offersStop"] is True)

            # Stopped, no more sheets for the page, nor for a frame of another origin.
            unshown = app.ctl(cmd="browser")["dialogsUnshown"]
            app.ctl(cmd="browser-eval", js="setTimeout(() => { for (let i = 0; i < 4; i++) alert('again ' + i); document.title = 'loop-done'; }, 0); true")
            wait_for(lambda: drive("ax-sheet", app.pid).returncode == 0, label="loop sheet")
            offered = app.wait_sheet("loop sheet")
            sheets = len(app.ctl(cmd="browser")["dialogs"])
            stopped = app.ctl(cmd="browser-dialog-stop")
            drive("ax-sheet-press", app.pid, "OK")
            done = wait_for(lambda: (lambda b: b if b["title"] == "loop-done" else False)(app.ctl(cmd="browser")), timeout=6, label="loop stopped")
            check("browser dialogs: the sheet offers to stop them", stopped["ok"] and "Stop this page’s dialogs" in offered, offered)
            check("browser dialogs stopped: the page's next ones open no sheet", len(done["dialogs"]) == sheets and done["dialogsUnshown"] == unshown + 3 and drive("ax-sheet", app.pid).returncode != 0,
                  [len(done["dialogs"]), sheets, done["dialogsUnshown"], unshown])
            # The keys in the page and the app counted active: only the stop can keep the frame's alert from a sheet.
            focus = app.ctl(cmd="browser-focus")
            add_frame(app, other.base + '/frame')
            framed = wait_for(lambda: (lambda b: b if b["dialogsUnshown"] > done["dialogsUnshown"] else False)(app.ctl(cmd="browser")), timeout=8, label="frame's alert")
            check("browser dialogs stopped: a frame of another origin opens none either", focus["ok"] and len(framed["dialogs"]) == sheets and drive("ax-sheet", app.pid).returncode != 0
                  and framed["notice"].get("kind") == "dialogs", [focus["ok"], len(framed["dialogs"]), framed["notice"]])
            # "Show Them Again" on the line (a native click, which a page cannot make): the same frame's alert has its sheet again.
            app.ctl(cmd="browser-notice-open")
            add_frame(app, other.base + '/frame')
            wait_for(lambda: len(app.ctl(cmd="browser")["dialogs"]) > sheets, timeout=8, label="frame's alert, shown again")
            again = app.wait_sheet("frame's sheet")
            check("browser dialogs: Show Them Again ends the stop, the frame's alert has its sheet", other.base in again and app.ctl(cmd="browser")["notice"] == {}, again)
            drive("ax-sheet-press", app.pid, "OK")
            wait_for(lambda: drive("ax-sheet", app.pid).returncode != 0, label="frame's sheet closed")

            # The person navigates: dialogs may come again, but a budget ends the sheets even if Stop is never ticked.
            address(base + "/")
            wait_for(lambda: app.ctl(cmd="browser")["title"] == "ready", timeout=10, label="page again")
            app.ctl(cmd="browser-focus")
            before = app.ctl(cmd="browser")
            app.ctl(cmd="browser-eval", js="setTimeout(() => { for (let i = 0; i < 23; i++) alert('budget ' + i); document.title = 'budget-done'; }, 0); true")
            for _ in range(25):
                count = len(app.ctl(cmd="browser")["dialogs"])
                wait_for(lambda: drive("ax-sheet", app.pid).returncode == 0 or app.ctl(cmd="browser")["title"] == "budget-done", timeout=6, label="budget sheet")
                if drive("ax-sheet", app.pid).returncode != 0:
                    break
                drive("ax-sheet-press", app.pid, "OK")
                wait_for(lambda: len(app.ctl(cmd="browser")["dialogs"]) > count or app.ctl(cmd="browser")["title"] == "budget-done", timeout=6, label="next budget sheet")
            after = wait_for(lambda: (lambda b: b if b["title"] == "budget-done" else False)(app.ctl(cmd="browser")), timeout=6, label="budget done")
            check("browser dialogs: after the person navigates, sheets come again, 20 at most",
                  len(after["dialogs"]) - len(before["dialogs"]) == 20 and after["dialogsUnshown"] - before["dialogsUnshown"] == 3,
                  [len(after["dialogs"]) - len(before["dialogs"]), after["dialogsUnshown"] - before["dialogsUnshown"]])

            # The Go menu's shortcuts are the browsed page's while it has the keys (⌘K, ⌘J…), through the menu bar's real key-equivalent
            # path; a click on the item in the menu bar always runs it; Shelltown's page has the shortcuts again once it has the keys.
            app.js("window.__menuCalls = []; window.__shelltownMenu = (name) => { window.__menuCalls.push(name); }; return true")
            app.ctl(cmd="browser-focus")
            declined = [app.ctl(cmd="go-key", key=k) for k in ("k", "j")]
            check("Go menu: ⌘K and ⌘J are left to the dock's browser while it has the keys", all(d["handled"] is False for d in declined) and app.js("return window.__menuCalls") == [],
                  [declined, app.js("return window.__menuCalls")])
            check("Go menu: its items stay enabled meanwhile", declined[0]["goMenu"]["itemsEnabled"] is True, declined[0]["goMenu"])
            drive("ax-menu-press", app.pid, "Go", "Search…")
            check("Go menu: a click on Search… runs it, even with the keys in the browser", wait_for(lambda: app.js("return window.__menuCalls") == ["search"], timeout=4, label="clicked command"))
            app.ctl(cmd="browser-focus", to="page")
            taken = app.ctl(cmd="go-key", key="k")
            check("Go menu: Shelltown's page has ⌘K back", taken["handled"] is True and app.js("return window.__menuCalls") == ["search", "search"], [taken, app.js("return window.__menuCalls")])

            # A password: never typed here. Another server's challenge (a frame from elsewhere) is cancelled without a word; the page's
            # own is cancelled and said in a line that names the page and opens it in the person's browser.
            silenced = app.ctl(cmd="browser")["challengesSilenced"]
            add_frame(app, other.base + '/auth')
            quiet = wait_for(lambda: (lambda b: b if b["challengesSilenced"] > silenced else False)(app.ctl(cmd="browser")), timeout=8, label="frame's challenge")
            check("browser password: another server's challenge is cancelled without a password line", quiet["notice"].get("kind") != "password", quiet["notice"])
            app.ctl(cmd="browser-eval", js=f"location.href = {json.dumps(base + '/auth')}; true")
            notice = wait_for(lambda: (lambda n: n if n.get("kind") == "password" else False)(app.ctl(cmd="browser")["notice"]), timeout=8, label="password notice")
            check("browser password: no prompt, a line names the page and says it asks for one",
                  notice["kind"] == "password" and notice["url"] == base + "/auth" and notice["text"].startswith(base + " · ") and "password" in notice["text"], notice)
            app.ctl(cmd="browser-notice-open")
            wait_for(lambda: drive("ax-sheet", app.pid).returncode == 0, label="link sheet")
            check("browser password: the line's button goes through the link prompt, which names the host", app.ctl(cmd="links")["lastShown"].get("url") == base + "/auth", app.ctl(cmd="links")["lastShown"])
            drive("ax-sheet-press", app.pid, "Cancel")
            time.sleep(1.2)

            # A download: refused, and said.
            app.ctl(cmd="browser-eval", js=f"location.href = {json.dumps(base + '/file.bin')}; true")
            notice = wait_for(lambda: (lambda n: n if n.get("kind") == "download" else False)(app.ctl(cmd="browser")["notice"]), timeout=8, label="download notice")
            check("browser download: refused, and a line says so", notice["url"] == base + "/file.bin" and "download" in notice["text"], notice)
        finally:
            pages.close()
            other.close()

        # --- Context menu ---
        if drive("frontmost").stdout.strip() != str(app.pid):
            app.ctl(cmd="front")
            time.sleep(0.4)
        if drive("frontmost").stdout.strip() == str(app.pid):
            x, y = app.window_center_cg()
            drive("rclick", x, y)
            time.sleep(0.5)
            menu = drive("ax-context-menu", app.pid)
            titles = [i["title"] for i in json.loads(menu.stdout)] if menu.returncode == 0 else []
            if drive("frontmost").stdout.strip() == str(app.pid):
                drive("key", "escape")
            shown = app.state()["web"]["lastContextMenu"]
            check("context menu: WebKit did offer items, removed by the host", len(shown["before"]) > 0, shown)
            check("context menu without Reload or Back", not any("Reload" in t or "GoBack" in t or "OpenLink" in t for t in shown["after"]) and not any(t in ("Reload", "Back") for t in titles), shown["after"])
        else:
            note("context menu", "not tested: another app was in the foreground")
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Bridge
# ----------------------------------------------------------------------------------------------------------------------
HOSTILE_OBJECTS = [
    {"v": "');window.__pwned=1;('"},
    {"v": "\");window.__pwned=2;(\""},
    {"v": "</script><script>window.__pwned=3</script>"},
    {"v": "`${window.__pwned=4}`"},
    {"v": "<img src=x onerror=window.__pwned=5>"},
    {"v": "  "},
    {"v": "\\\\\\\""},
    {"v": "😀é𝒳漢"},
    {"v": "\u0001\u001f\u007f"},
    {"__proto__": {"x": 1}, "constructor": {"prototype": {"y": 2}}},
    {"v": "x" * 70000},
]
HOSTILE_RAW = [
    "');window.__pwned=6;('",
    "\");window.__pwned=7;//",
    "}]);window.__pwned=8;//",
    " window.__pwned=9 ",
    "not json at all",
    "\u0001control",
]


def section_bridge(tmp):
    app = App(tmp, label="bridge")
    try:
        app.launch()
        app.wait_engine()
        app.wait_status_open()

        # --- Round trip ---
        echoed = app.expect_line('{"hello":"é😀"}', "hello")
        check("round trip page, engine, page", echoed == '{"hello":"é😀"}', echoed)
        rtt = app.js("""const t=window.__shelltownTest; const times=[];
            for (let i=0;i<200;i++){ const s=performance.now(); const p=t.waitForLine('"ping":'+i+'}'); t.send('{"ping":'+i+'}'); await p; times.push(performance.now()-s); }
            times.sort((a,b)=>a-b); return {median:times[100], p99:times[197], max:times[199]}""", timeout=20)
        check("fast round trip", rtt["median"] < 20, rtt)

        # --- Environment and descriptors ---
        report = json.loads(app.expect_line('{"t":"self-report"}', '"role":"engine"'))
        (PROOF / "engine-environment.json").write_text(json.dumps(report, indent=1, ensure_ascii=False))
        env = report["env"]
        check("engine: environment reduced to HOME, PATH, LANG", set(env) == {"HOME", "PATH", "LANG"}, sorted(env))
        check("engine: system PATH", env["PATH"] == "/usr/bin:/bin:/usr/sbin:/sbin", env["PATH"])
        check("engine: HOME and LANG set", env["HOME"] == str(app.home) and env["LANG"].endswith(".UTF-8"), env["LANG"])
        fds = {f["fd"]: f for f in report["fds"]}
        client_fd = int(report["argv"][report["argv"].index("--client-fd") + 1])
        notch_fd = int(report["argv"][report["argv"].index("--notch-fd") + 1])
        host_fd = int(report["argv"][report["argv"].index("--host-fd") + 1])
        check("engine: only 0, 1, 2 and its three sockets (page, host, helper) are open", set(fds) == {0, 1, 2, client_fd, host_fd, notch_fd}, sorted(fds))
        check("engine: the sockets are indeed sockets", all(fds[fd]["type"] == "socket" for fd in (client_fd, host_fd, notch_fd)))
        check("engine: input and output to /dev/null, error to a pipe", fds[0]["type"] == "character" and fds[1]["type"] == "character" and fds[2]["type"] == "pipe")
        check("engine: its own process group", report["pgid"] == report["pid"])
        check("engine: child of the host", report["ppid"] == app.pid)
        check("engine: signals reset", report["sigpipeDefault"] is True and report["blockedSignals"] == 0)
        check("engine: the host remains its responsible process", report["responsiblePid"] == app.pid, report["responsiblePid"])

        helper = json.loads(app.expect_line('{"t":"notch-report"}', '"role":"helper"'))
        (PROOF / "helper-environment.json").write_text(json.dumps(helper, indent=1, ensure_ascii=False))
        helper_fd = int(helper["argv"][helper["argv"].index("--engine-fd") + 1])
        check("helper: reduced environment", set(helper["env"]) == {"HOME", "PATH", "LANG"}, sorted(helper["env"]))
        check("helper: responsibility disclaimed, it answers for itself before TCC", helper["responsiblePid"] == helper["pid"], [helper["responsiblePid"], helper["pid"]])
        check("helper: only 0, 1, 2 and its socket are open", {f["fd"] for f in helper["fds"]} == {0, 1, 2, helper_fd}, sorted(f["fd"] for f in helper["fds"]))
        pong = json.loads(app.expect_line('{"t":"notch-ping","nonce":7}', '"notch-pong"'))
        check("second socket: the engine reaches the helper", pong["nonce"] == 7 and pong["pid"] == helper["pid"])

        # --- Hostile strings, page to engine to page ---
        lines = [json.dumps(o, ensure_ascii=False) for o in HOSTILE_OBJECTS] + HOSTILE_RAW
        back = app.js("""const t=window.__shelltownTest; const input=%s; t.clear();
            for (const l of input) { if(!t.send(l)) throw new Error('refused '+l); }
            t.send('{"mark":"end"}'); await t.waitForLine('"mark":"end"',8000);
            return {lines:t.lines.slice(0,input.length), pwned:window.__pwned===undefined?null:window.__pwned}""" % json.dumps(lines), timeout=15)
        check("hostile strings: identical after the round trip", back["lines"] == lines, [i for i, (a, b) in enumerate(zip(back["lines"], lines)) if a != b])
        check("hostile strings: nothing was executed", back["pwned"] is None, back["pwned"])

        # --- Hostile lines written by the engine, including invalid bytes ---
        raw = app.js("""const t=window.__shelltownTest; t.clear(); const p=t.waitForLine('hostile-fin',8000); t.send('{"t":"hostile"}'); await p;
            return {lines:t.lines.slice(), pwned:window.__pwned===undefined?null:window.__pwned}""", timeout=15)
        (PROOF / "hostile-lines-received.json").write_text(json.dumps(raw, indent=1, ensure_ascii=False))
        by_n = {}
        for line in raw["lines"]:
            try:
                parsed = json.loads(line, strict=False)  # The raw NUL of line 10 is not strict JSON.
                if "n" in parsed:
                    by_n[parsed["n"]] = parsed
            except ValueError:
                pass
        check("hostile engine: nothing was executed", raw["pwned"] is None, raw["pwned"])
        check("hostile engine: quotes intact", by_n[1]["v"] == "');window.__pwned=1;('" and by_n[3]["v"].startswith("</script>"))
        check("hostile engine: U+2028 and U+2029 stay in the line", by_n[5]["v"] == "a b c")
        check("hostile engine: invalid bytes replaced by U+FFFD", set(by_n[7]["v"]) == {"�"}, len(by_n[7]["v"]))
        check("hostile engine: carriage return removed", 9 in by_n)
        check("hostile engine: non-JSON line passed as is", "not json at all" in raw["lines"])
        check("hostile engine: empty line ignored", "" not in raw["lines"])
        check("hostile engine: NUL kept in the string", by_n[10]["v"] == "a\u0000b")

        # --- Refusals by the host ---
        before = app.state()["bridge"]
        app.js("""const h=window.webkit.messageHandlers.shelltown;
            h.postMessage(123); h.postMessage({a:1}); h.postMessage(['x']);
            h.postMessage('{"a":1}\\n{"injected":2}'); h.postMessage('{"injected":3}\\r'); h.postMessage('a\\u0000{"injected":4}'); h.postMessage('');
            h.postMessage('x'.repeat(8*1024*1024+1)); h.postMessage('é'.repeat(4*1024*1024+1)); return true""", world="bridge", timeout=20)
        # The relay only passes strings: neither numbers nor objects cross the page channel.
        relayed = app.js("""const c=new MessageChannel(); window.postMessage('shelltown-bridge','*',[c.port2]); c.port1.postMessage('{"second":"plug"}'); return true""")
        marker = app.expect_line('{"mark":"after-refusal"}', "after-refusal")
        after = wait_for(lambda: (lambda s: s if s["refusedTooLong"] >= before["refusedTooLong"] + 2 else False)(app.state()["bridge"]), timeout=5, label="refusal counts")
        check("types refused: number, object, array", after["refusedType"] - before["refusedType"] == 3, after)
        check("lines refused: line break, carriage return, NUL, empty", after["refusedBadLine"] - before["refusedBadLine"] == 4, after)
        check("length limited: 8 MiB + 1, in ASCII and in UTF-8", after["refusedTooLong"] - before["refusedTooLong"] == 2, after)
        time.sleep(0.2)
        check("relay: a second plug-in is ignored", not any("second" in l for l in app.js("return window.__shelltownTest.lines")), relayed)
        seen = app.js("return window.__shelltownTest.lines.filter(l=>l.includes('injected')).length")
        check("no injected line reaches the engine", seen == 0 and marker == '{"mark":"after-refusal"}', seen)
        big = app.js("""const t=window.__shelltownTest; t.keepLines(false); const line='x'.repeat(8*1024*1024);
            const p=t.waitForLine('xxxxxxxx',15000); const s=performance.now(); t.send(line); const back=await p; t.keepLines(true);
            return {same:back===line, ms:performance.now()-s}""", timeout=25)
        check("line at the limit (8 MiB): passes, intact", big["same"], big["ms"])

        # --- Batching, order and main thread under load ---
        app.js("window.__shelltownTest.keepLines(false); window.__shelltownTest.clear(); return true")
        app.full_pace()
        # What each batch costs the page: the probe and the real protocol client both read every line.
        app.js("""const recv=window.__shelltownRecv; window.__maxBatchMs=0;
            window.__shelltownRecv=(lines)=>{ const s=performance.now(); recv(lines); window.__maxBatchMs=Math.max(window.__maxBatchMs, performance.now()-s); }; return true""")
        app.ctl(cmd="reset-delivery")
        holder = {}
        def measure():
            holder["m"] = app.ctl(cmd="measure", seconds=6, timeout=20)
        worker = threading.Thread(target=measure)
        worker.start()
        time.sleep(0.5)
        n = 300000
        started = time.monotonic()
        app.js(f"""const t=window.__shelltownTest; const p=t.waitForLine('flood-fin',40000); t.send('{{"t":"flood","n":{n},"size":64}}'); await p; return true""", timeout=50)
        elapsed = time.monotonic() - started
        worker.join()
        flood = app.js("const t=window.__shelltownTest; const b=t.batches; let min=1e9; for(let i=1;i<b.length;i++) min=Math.min(min,b[i].at-b[i-1].at); return {state:t.floodState(), batches:b.length, minGapPage:min, maxBatch:Math.max(...b.map(x=>x.count)), received:t.received()}")
        state = app.state()
        m = holder["m"]
        batch_ms = app.js("return window.__maxBatchMs")
        result = {"lines": n, "seconds": round(elapsed, 2), **flood, "deliveries": state["delivery"], "fps": m["raf"].get("fps"), "maxFrameIntervalMs": m["raf"].get("maxMs"), "mainThreadMaxMs": round(m["mainThreadMaxGapMs"], 1), "maxBatchMs": batch_ms}
        (PROOF / "flood-300000-lines.json").write_text(json.dumps(result, indent=1, ensure_ascii=False))
        check("flood: all lines, in order", flood["state"]["next"] == n and flood["state"]["outOfOrder"] == 0, flood["state"])
        check("flood: at most one delivery every 8 ms (host side)", state["delivery"]["minGapMs"] >= 7.9, state["delivery"]["minGapMs"])
        check("flood: same finding on the page side, within 1 ms rounding", flood["minGapPage"] >= 6.9, flood["minGapPage"])
        check("flood: the host's main thread does not block", m["mainThreadMaxGapMs"] < 50, round(m["mainThreadMaxGapMs"], 1))
        check("flood: the page reads each batch within the 8 ms it has to draw", batch_ms < 8, batch_ms)
        check("flood: the page keeps its pace", m["raf"].get("fps", 0) > 50, m["raf"])
        app.js("window.__shelltownTest.keepLines(true); window.__shelltownTest.clear(); return true")

        # --- Page to engine when the engine no longer reads: the host does not block ---
        app.ctl(cmd="heartbeat-start")
        burst = app.js("""const t=window.__shelltownTest; t.keepLines(false); t.clear();
            const p0=t.waitForLine('pause-ok',4000); t.send('{"t":"pause-reading","ms":1500}'); await p0;
            const pad='y'.repeat(1024); const s=performance.now(); let ok=0; for(let i=0;i<20000;i++){ if(t.send('{"burst":'+i+',"pad":"'+pad+'"}')) ok++; }
            const sendMs=performance.now()-s; const last=t.waitForLine('"burst":19999,',15000); await last; const total=t.received(); t.keepLines(true); return {ok, sendMs, total, totalMs:performance.now()-s}""", timeout=30)
        gap = app.ctl(cmd="heartbeat-stop")["mainThreadMaxGapMs"]
        check("engine that no longer reads: all lines eventually go through", burst["ok"] == 20000 and burst["total"] >= 20000, burst)
        check("engine that no longer reads: the main thread stays free", gap < 100, round(gap, 1))

        # --- Back-pressure: window closed, the page receives 4 times per second, the engine writes much faster ---
        app.js("window.__shelltownTest.keepLines(false); window.__shelltownTest.clear(); return true")
        drive("ax-window-button", app.pid, "close")
        wait_for(lambda: not app.state()["window"]["visible"], label="closing")
        n = 120000
        app.send('{"t":"flood","n":%d,"size":1000}' % n)
        time.sleep(3)
        pending = app.ctl(cmd="measure", seconds=1, timeout=10)
        host_footprint = pending["processes"]["host"]["footprintMaxMB"]
        partial = app.js("return window.__shelltownTest.floodState().next")
        check("back-pressure: the page receives only a trickle, window closed", partial < n, partial)
        check("back-pressure: the host's memory stays bounded", host_footprint < 400, host_footprint)
        app.ctl(cmd="front")
        wait_for(lambda: app.js("return window.__shelltownTest.floodState().next") == n, timeout=30, label="end of the flood")
        final_state = app.js("return window.__shelltownTest.floodState()")
        check("back-pressure: nothing is lost on reopening", final_state == {"next": n, "outOfOrder": 0}, final_state)
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Restarts
# ----------------------------------------------------------------------------------------------------------------------
def section_restart(tmp):
    app = App(tmp, label="restart")
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open(generation=1)

        # --- Crashed engine: progressive backoff, the helper restarts with it ---
        measured = []
        generation = supervisor["generation"]
        for expected in [0.25, 0.5, 1, 2, 4]:
            old = app.state()["supervisor"]
            started = time.monotonic()
            app.bridge_post("""'{"t":"crash"}'""")
            wait_for(lambda: app.state()["supervisor"]["generation"] == generation + 1, timeout=expected + 4, interval=0.01, label="new generation")
            elapsed = time.monotonic() - started
            generation += 1
            new = app.wait_engine(generation)
            measured.append({"expected": expected, "measured": round(elapsed, 3)})
            check(f"crash: restarted after {expected} s", expected * 0.9 <= elapsed <= expected + 0.8, round(elapsed, 3))
            check("crash: the old engine and the old helper are gone", not alive(old["enginePid"]) and not alive(old["notchPid"]))
            check("crash: new processes", new["enginePid"] != old["enginePid"] and new["notchPid"] != old["notchPid"] and new["notchPid"] != 0)
            app.wait_status_open(generation)
        (PROOF / "engine-backoff.json").write_text(json.dumps(measured, indent=1, ensure_ascii=False))
        statuses = app.js("return window.__shelltownTest.statuses.filter(s=>s.state==='down').map(s=>s.retryInMs)")
        check("the page sees each cut and the announced delay", statuses[:5] == [250, 500, 1000, 2000, 4000], statuses)
        # An engine that keeps stopping is said, from the third stop in a row, with a way to report it (issue #98).
        crashing = app.js("return {cuts: window.__shelltownTest.statuses.filter(s=>s.state==='down').map(s=>s.crashing===true), link: window.__shelltown.client.link.crashing}")
        check("crash loop: the host says the engine keeps stopping from the third stop in a row", crashing["cuts"][:5] == [False, False, True, True, True] and crashing["link"] is True and app.state()["supervisor"]["crashing"] is True, crashing)
        # The fake engine never answers the page's hello: the link is never synced, and the card stays up between restarts.
        card = wait_for(lambda: app.js("return document.querySelector('.notice:not([hidden]) .nt')?.textContent"), timeout=4, label="crash card")
        report = app.js("return document.querySelector('.notice:not([hidden]) .actions button')?.textContent ?? null")
        check("crash loop: the card says so and offers Report a Problem", card == "The engine keeps stopping" and report == "Report a Problem…", [card, report])
        check("round trip after restart", app.expect_line('{"after":"crash"}', "after") == '{"after":"crash"}')

        # --- Line cut by a crash: does not stick to the next one ---
        app.js("window.__shelltownTest.clear(); return true")
        app.bridge_post("""'{"t":"partial-then-crash"}'""")
        wait_for(lambda: app.state()["supervisor"]["generation"] == generation + 1, timeout=14, label="new generation")
        generation += 1
        app.wait_engine(generation)
        app.wait_status_open(generation)
        hello = wait_for(lambda: [l for l in app.js("return window.__shelltownTest.lines") if "engine-hello" in l], timeout=4, label="hello of the new engine")
        check("cut line forgotten, the new engine's hello is intact", json.loads(hello[-1])["t"] == "engine-hello" and not any("cut-line" in l for l in app.js("return window.__shelltownTest.lines")), hello)

        # --- SIGKILL from the outside ---
        old = app.state()["supervisor"]
        os.kill(old["enginePid"], signal.SIGKILL)
        wait_for(lambda: app.state()["supervisor"]["generation"] == generation + 1, timeout=25, label="restart after SIGKILL")
        generation += 1
        app.wait_engine(generation)
        check("SIGKILL: restarted", True)
        check("no zombie", all(not alive(p) for p in [old["enginePid"], old["notchPid"]]))

        # --- Helper crashed alone: the engine does not move ---
        engine_pid = app.state()["supervisor"]["enginePid"]
        app.wait_status_open(generation)
        measured = []
        for expected in [0.25, 0.5, 1]:
            old_notch = app.state()["supervisor"]["notchPid"]
            started = time.monotonic()
            app.bridge_post("""'{"t":"notch-crash"}'""")
            wait_for(lambda: not alive(old_notch), timeout=3, interval=0.01, label="helper gone")
            new_notch = wait_for(lambda: (lambda p: p if p and p != old_notch else False)(app.state()["supervisor"]["notchPid"]), timeout=expected + 3, interval=0.01, label="helper restarted")
            elapsed = time.monotonic() - started
            measured.append({"expected": expected, "measured": round(elapsed, 3)})
            check(f"helper crashed: restarted after {expected} s", expected * 0.9 <= elapsed <= expected + 0.8, round(elapsed, 3))
            state = app.state()["supervisor"]
            check("helper crashed: the engine did not restart", state["enginePid"] == engine_pid and state["generation"] == generation)
            pong = json.loads(wait_for(lambda: app.expect_line('{"t":"notch-ping","nonce":99}', '"notch-pong"', timeout_ms=1500), timeout=6, label="pong"))
            check("helper crashed: the new helper answers on the same socket", pong["pid"] == new_notch, pong["pid"])
        (PROOF / "helper-backoff.json").write_text(json.dumps(measured, indent=1, ensure_ascii=False))

        # --- During a cut, sends are cleanly refused ---
        app.bridge_post("""'{"t":"crash"}'""")
        wait_for(lambda: app.state()["supervisor"]["state"] == "down", timeout=3, interval=0.01, label="cut")
        down_send = app.js("""return await new Promise(res=>{const t=window.__shelltownTest; const iv=setInterval(()=>{ const s=t.statuses[t.statuses.length-1]; if (s.state!=='open') { clearInterval(iv); res({state:s.state, sent:t.send('{"during":"cut"}')}); } }, 2); setTimeout(()=>{clearInterval(iv);res({state:'?',sent:null});},3000);})""", timeout=6)
        check("transport: refuses to send during the cut", down_send["sent"] is False, down_send)
    finally:
        app.stop()

    # A notch helper refused at its signature check (forced by the test build) is said: nothing can be decided on the notch
    # without it, and only reinstalling repairs it (issue #98).
    refused = App(tmp, label="notch-refused", env={"SHELLTOWN_TEST_NOTCH_REFUSED": "1"})
    try:
        refused.launch()
        refused.wait_engine()
        supervisor = wait_for(lambda: (lambda s: s if s["notchRefused"] else False)(refused.state()["supervisor"]), timeout=6, label="helper refused")
        check("helper refused: never started, and the host says so", supervisor["notchPid"] == 0 and not supervisor["notchEndOpen"], supervisor)
        told = wait_for(lambda: refused.js("return window.__shelltown.client.link.notchRefused"), timeout=6, label="page told")
        check("helper refused: the page is told (its card shows once the engine has answered; the fake engine never does)", told is True)
    finally:
        refused.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Last words and long closure
# ----------------------------------------------------------------------------------------------------------------------
def section_lastwords(tmp):
    # Fresh instance: the progressive backoff restarts from zero.
    app = App(tmp, label="lastwords")
    try:
        app.launch()
        app.wait_engine()
        generation = app.wait_status_open()
        app.js("window.__shelltownTest.keepLines(false); window.__shelltownTest.clear(); return true")
        app.send('{"t":"flood","n":40000,"size":64,"then":"exit"}')
        wait_for(lambda: app.state()["supervisor"]["generation"] == generation + 1, timeout=10, label="restart")
        app.wait_status_open(generation + 1)
        last_words = wait_for(lambda: (lambda f: f if f["next"] == 40000 else False)(app.js("return window.__shelltownTest.floodState()")), timeout=5, label="end of the flood")
        check("engine gone right after writing: no line lost", last_words["outOfOrder"] == 0, last_words)
    finally:
        app.stop()


# Optional, long: tests/host/e2e.py longue
def section_longue(tmp):
    app = App(tmp, label="longue")
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        page_id = app.js("return window.__shelltownTest.instanceId")
        app.full_pace()
        drive("ax-window-button", app.pid, "close")
        wait_for(lambda: not app.state()["window"]["visible"], label="closing")
        time.sleep(90)
        measure = app.ctl(cmd="measure", seconds=5, timeout=20)
        (PROOF / "closed-90-seconds.json").write_text(json.dumps(measure, indent=1, ensure_ascii=False))
        check("closed for 90 s: still no rendering", measure["raf"]["count"] == 0, measure["raf"])
        started = time.monotonic()
        echoed = app.expect_line('{"after":"90 seconds"}', "90 seconds")
        check("closed for 90 s: the bridge answers", echoed == '{"after":"90 seconds"}', f"{time.monotonic() - started:.3f} s")
        check("closed for 90 s: engine and helper still there", alive(supervisor["enginePid"]) and alive(supervisor["notchPid"]))
        run("open", str(app.app))
        try:
            wait_for(lambda: app.state()["window"]["visible"], timeout=4, label="reopening")
        except TimeoutError:
            app.ctl(cmd="front")
            wait_for(lambda: app.state()["window"]["visible"], timeout=4, label="reopening")
        check("closed for 90 s: reopening without reload", app.js("return window.__shelltownTest.instanceId") == page_id)
        time.sleep(0.8)
        stats = app.capture("14-after-90-seconds-closed")
        check("closed for 90 s: capture drawn", stats["distinctColors"] > 100, stats)
        again = app.ctl(cmd="measure", seconds=3, timeout=15)
        check("closed for 90 s: 60 fps on return", again["raf"]["fps"] > 57, again["raf"]["fps"])
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Closing and reopening
# ----------------------------------------------------------------------------------------------------------------------
def section_lifecycle(tmp):
    app = App(tmp, label="cycle")
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        page_id = app.js("return window.__shelltownTest.instanceId")
        loads = app.state()["web"]["pageLoads"]
        app.full_pace()
        reference = app.ctl(cmd="measure", seconds=3, timeout=15)
        check("reference: window visible, 60 fps", reference["raf"]["fps"] > 57, reference["raf"]["fps"])
        note("reference: CPU", {k: round(v["cpuPct"], 1) for k, v in reference["processes"].items() if isinstance(v, dict)})

        # --- The real close button ---
        out = drive("ax-window-button", app.pid, "close")
        check("close button pressed", out.returncode == 0, out.stderr.strip() or None)
        wait_for(lambda: not app.state()["window"]["visible"], label="closing")
        time.sleep(1.0)
        closed = app.ctl(cmd="measure", seconds=5, timeout=20)
        processes = {k: v for k, v in closed["processes"].items() if isinstance(v, dict)}
        (PROOF / "closed-measure.json").write_text(json.dumps(closed, indent=1, ensure_ascii=False))
        check("window closed: rendering at zero", closed["raf"]["count"] == 0, closed["raf"])
        check("window closed: page hidden", closed["visibilityState"] == "hidden", closed["visibilityState"])
        check("window closed: page process CPU close to zero", processes["webcontent"]["cpuPct"] < 1.5, round(processes["webcontent"]["cpuPct"], 2))
        if "gpu" in processes:
            check("window closed: GPU process CPU close to zero", processes["gpu"]["cpuPct"] < 1.5, round(processes["gpu"]["cpuPct"], 2))
        check("window closed: the app keeps running", alive(app.pid))
        check("window closed: engine and helper continue", alive(supervisor["enginePid"]) and alive(supervisor["notchPid"]), [supervisor["enginePid"], supervisor["notchPid"]])
        echoed = app.expect_line('{"window":"closed"}', "window")
        check("window closed: the bridge still works", echoed == '{"window":"closed"}')
        app.ctl(cmd="reset-delivery")
        app.js("window.__shelltownTest.clear(); return true")
        app.send('{"t":"flood","n":2000,"size":16}')
        wait_for(lambda: app.js("return window.__shelltownTest.floodState().next") == 2000, timeout=10, label="flood with window closed")
        hidden_gap = app.state()["delivery"]
        check("window closed: spaced deliveries", hidden_gap["deliveries"] < 3 or hidden_gap["minGapMs"] >= 200, hidden_gap)

        # --- Return through the Dock tile ---
        time.sleep(0.3)
        out = drive("ax-dock-press", NAME)
        if out.returncode != 0:
            note("Dock tile", f"not actionable ({out.stderr.strip()}), falling back to open")
            run("open", str(app.app))
        try:
            wait_for(lambda: app.state()["window"]["visible"], timeout=4, label="reopening")
            check("reopening through the Dock tile", out.returncode == 0)
        except TimeoutError:
            # Another instance of the same bundle may hold the tile: go back through the reopen event.
            note("Dock tile", "no effect on this instance, falling back to the front command")
            app.ctl(cmd="front")
            wait_for(lambda: app.state()["window"]["visible"], timeout=4, label="reopening")
        state = app.state()
        check("reopening: no reload", app.js("return window.__shelltownTest.instanceId") == page_id and state["web"]["pageLoads"] == loads, state["web"]["pageLoads"])
        check("reopening: same engine", state["supervisor"]["enginePid"] == supervisor["enginePid"])
        check("reopening: same URL", state["web"]["url"].startswith("shelltown://app/"))
        time.sleep(0.8)
        frames_before = app.js("return window.__shelltownTest.frames()")
        time.sleep(0.5)
        check("reopening: rendering resumes", app.js("return window.__shelltownTest.frames()") > frames_before)
        stats = app.capture("04-after-reopening")
        check("reopening: capture drawn", stats["distinctColors"] > 100, stats)
        again = app.ctl(cmd="measure", seconds=3, timeout=15)
        check("reopening: 60 fps", again["raf"]["fps"] > 57, again["raf"]["fps"])
        check("round trip after reopening", app.expect_line('{"window":"reopened"}', "reopened") == '{"window":"reopened"}')

        # --- Close, then reopen through the Window menu ---
        drive("ax-window-button", app.pid, "close")
        wait_for(lambda: not app.state()["window"]["visible"], label="closing")
        out = drive("ax-menu-press", app.pid, "Window", f"Show {NAME}")
        check("Window menu: Show", out.returncode == 0, out.stderr.strip() or None)
        wait_for(lambda: app.state()["window"]["visible"], timeout=4, label="reopening through the menu")
        check("reopening through the menu: no reload", app.js("return window.__shelltownTest.instanceId") == page_id)

        # --- Minimize into the Dock, then come back ---
        drive("ax-window-button", app.pid, "minimize")
        wait_for(lambda: app.state()["window"]["miniaturized"], timeout=4, label="minimizing")
        time.sleep(1.0)
        reduced = app.ctl(cmd="measure", seconds=2, timeout=12)
        check("minimized: rendering at zero", reduced["raf"]["count"] == 0, reduced["raf"]["count"])
        run("open", str(app.app))
        try:
            wait_for(lambda: not app.state()["window"]["miniaturized"], timeout=4, label="return from minimizing")
            check("minimized: the reopen event brings it back", True)
        except TimeoutError:
            app.ctl(cmd="front")
            note("minimized", "open targeted another instance of the same bundle, brought back by the front command")

        # --- Page process crash: reload, engine intact ---
        app.wait_status_open()
        web_pid = reference["processes"]["webcontent"]["pid"]
        crashes = app.state()["web"]["webContentCrashes"]
        os.kill(web_pid, signal.SIGKILL)
        wait_for(lambda: app.state()["web"]["webContentCrashes"] == crashes + 1, timeout=5, label="crash seen")
        wait_for(lambda: app.js("return window.__shelltownTest && window.__shelltownTest.instanceId") not in (None, page_id), timeout=10, label="page reloaded")
        app.wait_ready()
        wait_for(lambda: app.js("return window.__shelltown.client.link.state") == "open", timeout=5, label="engine state given again to the new page")
        check("crashed page: reloaded, and it knows the engine state", True)
        check("crashed page: same engine", app.state()["supervisor"]["enginePid"] == supervisor["enginePid"])
        check("crashed page: the bridge works again", app.expect_line('{"page":"new"}', "new") == '{"page":"new"}')
        time.sleep(0.4)
        stats = app.capture("05-after-page-crash")
        check("crashed page: capture drawn", stats["distinctColors"] > 100, stats)
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Quit
# ----------------------------------------------------------------------------------------------------------------------
def read_log(path):
    return Path(path).read_text().splitlines() if Path(path).exists() else []


def section_quit(tmp):
    # --- Normal: end of the descriptor, each one leaves by itself ---
    app = App(tmp, label="quit1")
    log = Path(tmp) / "quitter1.log"
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line(json.dumps({"t": "log-to", "path": str(log)}), "log-to-ok")
        started = time.monotonic()
        app.quit_via_menu()
        app.wait_exit(8)
        elapsed = time.monotonic() - started
        lines = read_log(log)
        (PROOF / "quit-normal.log").write_text("\n".join(lines) + "\n")
        check("Quit through the menu: the host leaves", True, f"{elapsed:.2f} s")
        check("Quit: engine and helper gone", not alive(supervisor["enginePid"]) and not alive(supervisor["notchPid"]))
        check("Quit: the engine saw the end of the descriptor", any("engine: end of file" in l for l in lines), lines)
        check("Quit: without SIGTERM", not any("SIGTERM" in l for l in lines))
        check("Quit: the helper saw the end of its descriptor", any("helper: end of file" in l for l in lines))
        check("Quit: fast", elapsed < 1.2, f"{elapsed:.2f} s")
    finally:
        app.stop()

    # --- Engine that ignores the end of the descriptor: SIGTERM ---
    app = App(tmp, label="quit2")
    log = Path(tmp) / "quitter2.log"
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line(json.dumps({"t": "log-to", "path": str(log)}), "log-to-ok")
        app.expect_line('{"t":"ignore-eof"}', "ignore-eof-ok")
        started = time.monotonic()
        app.quit_via_menu()
        app.wait_exit(8)
        elapsed = time.monotonic() - started
        lines = read_log(log)
        (PROOF / "quit-sigterm.log").write_text("\n".join(lines) + "\n")
        check("engine deaf to the descriptor: SIGTERM after the delay", any("SIGTERM" in l for l in lines) and 1.3 <= elapsed <= 2.6, f"{elapsed:.2f} s")
        check("engine deaf to the descriptor: gone", not alive(supervisor["enginePid"]))
    finally:
        app.stop()

    # --- Engine that also ignores SIGTERM: SIGKILL as a last resort ---
    app = App(tmp, label="quit3")
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line('{"t":"ignore-eof"}', "ignore-eof-ok")
        app.expect_line('{"t":"ignore-sigterm"}', "ignore-sigterm-ok")
        started = time.monotonic()
        app.quit_via_menu()
        app.wait_exit(8)
        elapsed = time.monotonic() - started
        check("engine deaf to SIGTERM: killed after the second delay", 2.8 <= elapsed <= 4.2, f"{elapsed:.2f} s")
        check("engine deaf to SIGTERM: gone, no orphan", not alive(supervisor["enginePid"]) and not alive(supervisor["notchPid"]))
    finally:
        app.stop()

    # --- SIGTERM to the host: same path as Quit ---
    app = App(tmp, label="quit4")
    log = Path(tmp) / "quitter4.log"
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line(json.dumps({"t": "log-to", "path": str(log)}), "log-to-ok")
        os.kill(app.pid, signal.SIGTERM)
        app.wait_exit(6)
        check("SIGTERM to the host: engine and helper gone", not alive(supervisor["enginePid"]) and not alive(supervisor["notchPid"]))
        check("SIGTERM to the host: the engine saw the end of the descriptor", any("engine: end of file" in l for l in read_log(log)))
    finally:
        app.stop()

    # --- SIGKILL to the host: nobody to close cleanly, the system closes the descriptor ---
    app = App(tmp, label="quit5")
    log = Path(tmp) / "quitter5.log"
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line(json.dumps({"t": "log-to", "path": str(log)}), "log-to-ok")
        os.kill(app.pid, signal.SIGKILL)
        wait_for(lambda: not alive(supervisor["enginePid"]), timeout=4, label="engine gone by itself")
        wait_for(lambda: not alive(supervisor["notchPid"]), timeout=4, label="helper gone by itself")
        lines = read_log(log)
        (PROOF / "host-killed.log").write_text("\n".join(lines) + "\n")
        check("host killed: the engine stops by itself", any("engine: end of file" in l for l in lines), lines)
        check("host killed: the helper stops by itself", any("helper: end of file" in l for l in lines))
    finally:
        app.stop()

    # --- Work running: the host asks the engine what a quit would stop, then the person (issue #39) ---
    app = App(tmp, env={"SHELLTOWN_TEST_QUIT_CONFIRM": "ask"}, label="quit6")
    try:
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.quit_via_menu()
        app.wait_exit(6)
        check("nothing running: Quit asks nothing", not alive(supervisor["enginePid"]))

        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line('{"t":"quit-impact","sessions":2,"queuedMessages":1}', "quit-impact-ok")
        app.quit_via_menu()
        texts = app.wait_sheet("quit sheet")
        check("work running: the sheet names what a quit stops", f"Quit {NAME} and stop its running work?" in texts and "Sessions working or waiting: 2" in texts and "Messages waiting for delivery: 1" in texts and "Meetings" not in texts, texts)
        app.capture("13-quit-confirmation")
        drive("ax-sheet-press", app.pid, "Cancel")
        time.sleep(1.0)
        check("work running, Cancel: the app and the engine stay", alive(app.pid) and alive(supervisor["enginePid"]) and drive("ax-sheet", app.pid).returncode != 0)
        check("work running, Cancel: the bridge still works", app.expect_line('{"quit":"cancelled"}', "cancelled") == '{"quit":"cancelled"}')
        app.quit_via_menu()
        app.wait_sheet("quit sheet again")
        drive("ax-sheet-press", app.pid, "Quit and Stop Them")
        app.wait_exit(6)
        check("work running, Quit and Stop Them: everything leaves", not alive(supervisor["enginePid"]) and not alive(supervisor["notchPid"]))

        # A logout, a shutdown or a kill while the question is up: it ends, and the app leaves (macOS would otherwise report that
        # the app interrupted the logout).
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line('{"t":"quit-impact","sessions":2,"queuedMessages":1}', "quit-impact-ok")
        app.quit_via_menu()
        app.wait_sheet("quit sheet, then SIGTERM")
        os.kill(app.pid, signal.SIGTERM)
        app.wait_exit(6)
        check("work running, SIGTERM while the sheet is up: everything leaves", not alive(app.pid) and not alive(supervisor["enginePid"]) and not alive(supervisor["notchPid"]))

        # An engine that does not answer the question: unknown asks.
        app.launch()
        supervisor = app.wait_engine()
        app.wait_status_open()
        app.expect_line('{"t":"quit-silent"}', "quit-silent-ok")
        started = time.monotonic()
        app.quit_via_menu()
        texts = app.wait_sheet("quit sheet, engine silent")
        waited = time.monotonic() - started
        check("engine silent on the question: the sheet says it could not check, after 1.5 s", f"{NAME} could not check what is running" in texts and 1.3 <= waited <= 6, [texts, round(waited, 2)])
        drive("ax-sheet-press", app.pid, "Quit Anyway")
        app.wait_exit(6)
        check("engine silent, Quit Anyway: everything leaves", not alive(supervisor["enginePid"]))
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Screens and placement
# ----------------------------------------------------------------------------------------------------------------------
def section_placement(tmp):
    all_screens = screens()
    home = Path(tmp) / "home-placement"
    placement_file = home / "Library/Application Support" / f'{PRODUCT["dataDirName"]}-test' / "window.json"

    app = App(tmp, home=home, engine=False, notch=False, label="placement")
    try:
        state = app.launch()
        primary_uuid = state["screen"]["uuid"]
        check("first launch: no file reread, main screen", state["screen"]["isPrimary"], state["screen"]["name"])
        check("the placement file is in the product folder", state["placementFile"] == str(placement_file), state["placementFile"])

        other = next((s for s in all_screens[1:]), None)
        if other is None:
            note("second screen", "absent: not tested")
        else:
            name, x, y, w, h, notch, fps = other
            app.ctl(cmd="set-frame", x=x + 80, y=y + 60, w=w * 0.8, h=h * 0.8)
            # By the frame, not by the name: the name of a built-in screen is translated in the app, not in the driver.
            wait_for(lambda: app.state()["screen"]["frame"]["x"] == x, timeout=4, label="window on the other screen")
            time.sleep(1.0)
            on_other = app.state()
            other_uuid = on_other["screen"]["uuid"]
            other_frame = on_other["window"]["frame"]
            app.full_pace()
            measure = app.ctl(cmd="measure", seconds=3, timeout=15)
            (PROOF / f"ecran-{fps}hz-sans-preference.json").write_text(json.dumps(measure, indent=1, ensure_ascii=False))
            if fps > 60:
                check(f"{fps} Hz screen, preference off: 60 fps", 55 < measure["raf"]["fps"] < 65, measure["raf"]["fps"])
                seen_off = subprocess.run([FLASH, str(on_other["windowNumber"]), "3"], capture_output=True, text=True, timeout=30)
                note("120 Hz screen, preference off: frames seen by ScreenCaptureKit, per second", round(json.loads(seen_off.stdout)["frames"] / 3, 1))
            app.capture("06-built-in-display")
            app.quit_via_menu()
            app.wait_exit(6)
            saved = json.loads(placement_file.read_text())
            check("screen remembered in the file", saved["screen"] == other_uuid, saved)
            mode = oct(placement_file.stat().st_mode & 0o777)
            check("file at 0600, folder at 0700", mode == "0o600" and oct(placement_file.parent.stat().st_mode & 0o777) == "0o700", mode)

            state = app.launch()
            check("relaunch: same screen", state["screen"]["uuid"] == other_uuid, state["screen"]["name"])
            check("relaunch: same size", is_near(state["window"]["frame"]["w"], other_frame["w"], 2) and is_near(state["window"]["frame"]["h"], other_frame["h"], 2), state["window"]["frame"])
            app.quit_via_menu()
            app.wait_exit(6)

            # The private preference, on request, on the same screen.
            if fps > 60:
                unlocked = App(tmp, home=home, engine=False, notch=False, args=["-ShelltownUnlock120Hz", "YES"], label="placement-120")
                state = unlocked.launch()
                check("preference turned on on request", state["web"]["unlocked120Hz"] is True)
                unlocked.full_pace()
                measure = unlocked.ctl(cmd="measure", seconds=3, timeout=15)
                (PROOF / f"ecran-{fps}hz-avec-preference.json").write_text(json.dumps(measure, indent=1, ensure_ascii=False))
                check(f"{fps} Hz screen, preference on: rAF at {fps} fps", measure["raf"]["fps"] > fps * 0.9, measure["raf"]["fps"])
                seen_on = subprocess.run([FLASH, str(state["windowNumber"]), "3"], capture_output=True, text=True, timeout=30)
                note("120 Hz screen, preference on: frames seen by ScreenCaptureKit, per second (decision 0006: about 60)", round(json.loads(seen_on.stdout)["frames"] / 3, 1))
                unlocked.stop()

            # Without a saved size: 90 % of the remembered screen.
            placement_file.write_text(json.dumps({"version": 1, "screen": other_uuid}))
            state = app.launch()
            visible = state["screen"]["visibleFrame"]
            check("remembered screen without size: 90 % of that screen", state["screen"]["uuid"] == other_uuid and is_near(state["window"]["frame"]["w"], round(visible["w"] * 0.9), 2), state["window"]["frame"])
            app.quit_via_menu()
            app.wait_exit(6)

        # Screen gone: main screen.
        placement_file.write_text(json.dumps({"version": 1, "screen": "00000000-0000-0000-0000-000000000000"}))
        state = app.launch()
        check("screen gone: main screen", state["screen"]["isPrimary"], state["screen"]["name"])
        app.quit_via_menu()
        app.wait_exit(6)

        # Tampered file: default.
        placement_file.write_text('{"version":1,"screen":"../../etc/passwd","frame":{"x":1e300,"y":-5,"w":0,"h":99}}')
        state = app.launch()
        check("tampered file: ignored, main screen", state["screen"]["isPrimary"])
        app.quit_via_menu()
        app.wait_exit(6)

        # Back on the external screen, kept from one launch to the next.
        placement_file.write_text(json.dumps({"version": 1, "screen": primary_uuid}))
        state = app.launch()
        check("external screen found again", state["screen"]["uuid"] == primary_uuid, state["screen"]["name"])
        visible = state["screen"]["visibleFrame"]
        check("external screen: 90 %", is_near(state["window"]["frame"]["w"], round(visible["w"] * 0.9), 2))
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Menu and full screen
# ----------------------------------------------------------------------------------------------------------------------
def section_menu(tmp):
    app = App(tmp, engine=False, notch=False, label="menu")
    try:
        app.launch()
        tree = drive_json("ax-menu", app.pid)
        (PROOF / "menu-en.json").write_text(json.dumps(tree, indent=1, ensure_ascii=False))
        titles = {m["title"]: [i["title"] for i in m["items"]] for m in tree}
        print("   ", list(titles))
        check("app menu: About, Hide, Quit", all(t in titles.get(NAME, []) for t in [f"About {NAME}", f"Hide {NAME}", f"Quit {NAME}"]), titles.get(NAME))
        check("Edit menu: cut, copy, paste, select all", all(t in titles.get("Edit", []) for t in ["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"]), titles.get("Edit"))
        check("View menu: full screen", any("Full Screen" in t for t in titles.get("View", [])), titles.get("View"))
        check("Window menu: Dock, Close, Show", all(t in titles.get("Window", []) for t in ["Minimize", "Close", f"Show {NAME}"]), titles.get("Window"))
        keys = {i["title"]: i.get("key") for m in tree for i in m["items"]}
        check("shortcuts: Cmd-Q, Cmd-C, Cmd-V, Cmd-W", keys.get(f"Quit {NAME}") == "Q" and keys.get("Copy") == "C" and keys.get("Paste") == "V" and keys.get("Close") == "W", {k: keys.get(k) for k in [f"Quit {NAME}", "Copy", "Paste", "Close"]})
        check("no File menu and no added tabs", "File" not in titles and not any("tab" in t.lower() for t in titles.get("View", [])), list(titles))

        # About: the standard panel, with the product name.
        out = drive("ax-menu-press", app.pid, NAME, f"About {NAME}")
        time.sleep(0.5)
        windows = drive("windows-pid", app.pid).stdout.splitlines()
        check("About: the panel opens", out.returncode == 0 and len(windows) >= 2, windows)
        for line in windows:
            number, _, bounds = line.split("\t")
            if int(bounds.split()[2]) < 800:
                run("screencapture", "-x", "-o", "-l", number, str(PROOF / "07-about.png"))
        app.ctl(cmd="front")

        # Help › Report a Problem and the project's page: the browser would open them (recorded by the test build, which leaves the
        # person's clipboard alone).
        changes = app.ctl(cmd="project-pages")["pasteboardChanges"]
        drive("ax-menu-press", app.pid, "Help", "Report a Problem…")
        pages = wait_for(lambda: app.ctl(cmd="project-pages")["pages"], label="issues page")
        check("Report a Problem: opens the project's issues", pages == [PRODUCT["repository"] + "/issues"], pages)
        drive("ax-menu-press", app.pid, "Help", f"{NAME} on GitHub")
        pages = wait_for(lambda: app.ctl(cmd="project-pages")["pages"][1:], label="project page")
        check("Help menu: the project's page", pages == [PRODUCT["repository"]], pages)
        check("Help menu: the clipboard is left alone", app.ctl(cmd="project-pages")["pasteboardChanges"] == changes, changes)

        # Edit: the active element does receive the commands. The user's clipboard is not touched.
        app.js("""const t=document.createElement('textarea'); t.id='trial'; t.value='test text'; t.style.position='fixed'; t.style.left='40px'; t.style.top='60px'; document.body.append(t); t.focus(); t.select(); return true""")
        time.sleep(0.3)
        if drive("frontmost").stdout.strip() == str(app.pid):
            # The items' enabled state is brought up to date lazily: right after another menu was used (Help, above), it can read
            # stale for a moment.
            def edit_items():
                return {i["title"]: i["enabled"] for m in drive_json("ax-menu", app.pid) if m["title"] == "Edit" for i in m["items"]}
            try:
                enabled = wait_for(lambda: (lambda e: e if e.get("Copy") is True else False)(edit_items()), timeout=3, interval=0.2, label="Copy enabled")
            except TimeoutError:
                enabled = edit_items()
            check("Edit: Copy active on a selection", enabled.get("Copy") is True, enabled)
            out = drive("ax-menu-press", app.pid, "Edit", "Select All")
            check("Edit: Select All pressed", out.returncode == 0)
            note("real copy-paste", "not run: it would overwrite the user's clipboard")
        else:
            note("Edit menu", "not tested: another app was in the foreground")

        # Full screen, through the menu.
        before = app.state()["window"]["frame"]
        fullscreen_item = next(t for t in titles["View"] if "Full Screen" in t)
        drive("ax-menu-press", app.pid, "View", fullscreen_item)
        wait_for(lambda: app.state()["window"]["fullScreen"], timeout=6, label="full screen")
        time.sleep(1.0)
        state = app.state()
        check("full screen: the window covers the screen", state["window"]["frame"]["w"] == state["screen"]["frame"]["w"], state["window"]["frame"])
        page = app.js("return {w:innerWidth,h:innerHeight}")
        check("full screen: the page follows", page["w"] == state["window"]["frame"]["w"], page)
        # No toolbar band over the page's top bar (issue #105): the toolbar is hidden, and the page's top bar takes the clicks.
        check("full screen: no toolbar band over the top bar", state["window"].get("toolbarVisible") is False, state["window"].get("toolbarVisible"))
        hit = app.js("const b=[...document.querySelectorAll('.tb button')].filter(x=>x.offsetParent).at(-1); if(!b) return null; const r=b.getBoundingClientRect(); return {top:Math.round(r.top), hit:document.elementFromPoint(r.x+r.width/2, r.y+r.height/2)?.closest('.tb')!==null}")
        check("full screen: the top bar's buttons sit at the top and take the clicks", hit is not None and hit["hit"] and hit["top"] < 20, hit)
        stats = app.capture("08-full-screen")
        check("full screen: capture drawn", stats["distinctColors"] > 100, stats)
        tree = drive_json("ax-menu", app.pid)
        leave = next(i["title"] for m in tree if m["title"] == "View" for i in m["items"] if "Full Screen" in i["title"])
        drive("ax-menu-press", app.pid, "View", leave)
        wait_for(lambda: not app.state()["window"]["fullScreen"], timeout=6, label="leaving full screen")
        time.sleep(0.8)
        check("leaving full screen: same frame", is_near(app.state()["window"]["frame"]["w"], before["w"], 2), app.state()["window"]["frame"])
        check("leaving full screen: the toolbar is back", app.state()["window"].get("toolbarVisible") is True, app.state()["window"].get("toolbarVisible"))
        check("leaving full screen: buttons discreet again", all(a < 0.5 for a in app.state()["window"]["buttonAlpha"]), app.state()["window"]["buttonAlpha"])

        # Move by the title bar, with real events, only if this window is in front.
        app.ctl(cmd="front")
        time.sleep(0.3)
        if drive("frontmost").stdout.strip() == str(app.pid):
            frame = app.state()["window"]["frame"]
            primary_h = screens()[0][4]
            start_x = frame["x"] + frame["w"] / 2
            top = primary_h - (frame["y"] + frame["h"])
            app.js("window.__clicks=[]; addEventListener('mousedown',e=>window.__clicks.push(e.clientY),true); return true")
            drive("click", start_x, top + 12)
            time.sleep(0.15)
            drive("click", start_x, top + 40)
            time.sleep(0.15)
            clicks = app.js("return window.__clicks")
            check("a click under the title bar does not reach the page, a click lower down does", clicks == [40], clicks)
            drive("drag", start_x, top + 12, start_x + 60, top + 52)
            time.sleep(0.4)
            moved = app.state()["window"]["frame"]
            check("the title bar moves the window, despite the page below", is_near(moved["x"], frame["x"] + 60, 3) and is_near(moved["y"], frame["y"] - 40, 3), moved)
            page = app.js("return {w:innerWidth,h:innerHeight}")
            check("the page keeps the whole window under the drag strip", page["h"] == moved["h"], page)
            # A key that the page ignores (the arrows move the view now): no beep. We check that it reaches the place that silences it.
            silenced = app.state()["window"]["silencedKeys"]
            if drive("frontmost").stdout.strip() == str(app.pid):
                drive("key", "f19")
                time.sleep(0.3)
                check("key ignored by the page: the system beep is silenced", app.state()["window"]["silencedKeys"] == silenced + 1, app.state()["window"]["silencedKeys"])
        else:
            note("move", "not tested: another app was in the foreground")
        # The Go menu's shortcuts are not taken from the Settings window (its fields keep their keys), nor do they pull the main
        # window forward; with the main window in front, they are the page's again. Through the menu bar's real key-equivalent path,
        # the app counted active (a trial app runs in the background).
        app.ctl(cmd="assume-active", on=True)
        app.js("window.__menuCalls = []; window.__shelltownMenu = (name) => { window.__menuCalls.push(name); }; return true")
        taken = app.ctl(cmd="go-key", key="k")
        check("Go menu: ⌘K is the page's with the main window in front", taken["handled"] is True and app.js("return window.__menuCalls") == ["search"], [taken, app.js("return window.__menuCalls")])
        drive("ax-menu-press", app.pid, NAME, "Settings…")
        wait_for(lambda: app.ctl(cmd="go-menu")["goMenu"]["key"] not in ("main", ""), timeout=6, label="Settings in front")
        declined = app.ctl(cmd="go-key", key="j")
        check("Go menu: ⌘J is left to the Settings window", declined["handled"] is False and app.js("return window.__menuCalls") == ["search"] and declined["goMenu"]["itemsEnabled"] is True,
              [declined, app.js("return window.__menuCalls")])
        app.ctl(cmd="front")
        wait_for(lambda: app.ctl(cmd="go-menu")["goMenu"]["key"] == "main", timeout=6, label="main window in front")
        taken = app.ctl(cmd="go-key", key="k")
        check("Go menu: back with the main window", taken["handled"] is True and app.js("return window.__menuCalls") == ["search", "search"], [taken, app.js("return window.__menuCalls")])
        app.ctl(cmd="assume-active", on=False)
        app.quit_via_menu()
        app.wait_exit(6)

        # Another language of the app.
        french = App(tmp, engine=False, notch=False, label="menu-fr", args=["-AppleLanguages", "(fr)"])
        french.launch()
        tree = drive_json("ax-menu", french.pid)
        (PROOF / "menu-fr.json").write_text(json.dumps(tree, indent=1, ensure_ascii=False))
        titles = {m["title"]: [i["title"] for i in m["items"]] for m in tree}
        check("French: Édition, Présentation, Fenêtre", all(t in titles for t in ["Édition", "Présentation", "Fenêtre"]), list(titles))
        check("French: Quitter", f"Quitter {NAME}" in titles.get(NAME, []), titles.get(NAME))
        os.kill(french.pid, signal.SIGTERM)  # quit_via_menu presses the English item
        french.wait_exit(6)
    finally:
        app.stop()


# ----------------------------------------------------------------------------------------------------------------------
# No white flash
# ----------------------------------------------------------------------------------------------------------------------
def watch_launch(tmp, label, env):
    # The page waits 1.2 s before loading: the interval where a white would show is lengthened, and the recorder has time to start.
    app = App(tmp, engine=False, notch=False, env={"SHELLTOWN_TEST_LOAD_DELAY_MS": "1200", **env}, label=label)
    try:
        state = app.launch(wait_ready=False)
        # The view's opacity, beside the recording: hidden until the page has drawn, shown after. (The steps of the fade cannot be
        # seen from here: the page without an engine is as dark as the window behind it, and AppKit reports the opacity an
        # animation ends on.)
        alphas, recording = [], threading.Event()
        def sample():
            while not recording.wait(0.02):
                try:
                    alphas.append(round(app.state()["window"]["webViewAlpha"], 3))
                except Exception:
                    pass
        sampler = threading.Thread(target=sample)
        sampler.start()
        try:
            out = subprocess.run([FLASH, str(state["windowNumber"]), "3.5"], capture_output=True, text=True, timeout=30)
        finally:
            recording.set()
            sampler.join()
        if out.returncode != 0:
            return None, out.stdout + out.stderr
        return {**json.loads(out.stdout), "alphas": alphas}, None
    finally:
        app.stop()


def section_flash(tmp):
    report, error = watch_launch(tmp, "flash", {})
    if report is None:
        check("recorder launched", False, error)
        return
    (PROOF / "flash-with-guard.json").write_text(json.dumps(report, indent=1, ensure_ascii=False))
    check("with the guard: frames recorded", report["frames"] > 20, report["frames"])
    check("with the guard: no white on load", report["maxWhiteFraction"] < FLASH_WHITE, report["maxWhiteFraction"])
    note("with the guard, timeline", report["timeline"][:12])

    # This Mac has "Reduce motion": we force the fade to watch it too.
    report, error = watch_launch(tmp, "flash-fade", {"SHELLTOWN_MOTION": "full"})
    if report is None:
        check("recorder launched (fade)", False, error)
    else:
        (PROOF / "flash-fade.json").write_text(json.dumps(report, indent=1, ensure_ascii=False))
        check("fade: no white", report["maxWhiteFraction"] < FLASH_WHITE, report["maxWhiteFraction"])
        check("fade: the view starts hidden and ends shown, never back", report["alphas"][:1] == [0] and report["alphas"][-1:] == [1] and report["alphas"] == sorted(report["alphas"]), report["alphas"][:1] + report["alphas"][-1:])

    # The test must know how to see a flash: without the guard (test build only), we look at what the view shows.
    report, error = watch_launch(tmp, "flash-without", {"SHELLTOWN_TEST_NO_ALPHA_GUARD": "1"})
    if report is None:
        note("without the guard", error)
        return
    (PROOF / "flash-without-guard.json").write_text(json.dumps(report, indent=1, ensure_ascii=False))
    note("without the guard: maximum share of nearly white pixels", report["maxWhiteFraction"])
    note("without the guard, timeline", report["timeline"][:12])


# ----------------------------------------------------------------------------------------------------------------------
# Drag and drop
# ----------------------------------------------------------------------------------------------------------------------
def drag_file_into(app, tmp, label):
    """Real drag of a real file from a small test window, with real mouse events."""
    sample = Path(tmp) / f"{label}.txt"
    sample.write_text("test file")
    app.js("""window.__drag={enter:0,over:0,drop:0};
        for (const k of ['enter','over','drop']) document.addEventListener('drag'.concat(k==='drop'?'':k).replace('dragdrop','drop') , e=>{window.__drag[k]++; e.preventDefault();}, true);
        document.addEventListener('drop', e=>{window.__drag.drop++; e.preventDefault();}, true);
        return true""")
    page_id = app.js("return window.__shelltownTest.instanceId")
    frame = app.state()["window"]["frame"]
    primary_h = screens()[0][4]
    origin_x = frame["x"] + 60
    origin_y = frame["y"] + 60
    source = subprocess.Popen([DRAG_SOURCE, str(sample), str(origin_x), str(origin_y)], stdout=subprocess.PIPE, text=True)
    try:
        time.sleep(0.6)
        start = (origin_x + 60, primary_h - (origin_y + 60))
        target = (frame["x"] + frame["w"] / 2, primary_h - (frame["y"] + frame["h"] / 2))
        drive("drag", start[0], start[1], target[0], target[1])
        out, _ = source.communicate(timeout=6)
    finally:
        if source.poll() is None:
            source.kill()
    time.sleep(0.4)
    return {
        "source": json.loads(out) if out.strip() else None,
        "page": app.js("return window.__drag"),
        "samePage": app.js("return window.__shelltownTest.instanceId") == page_id,
        "url": app.state()["web"]["url"],
        "refusedNavigations": app.state()["web"]["refusedNavigations"],
    }


def section_drop(tmp):
    app = App(tmp, engine=False, notch=False, label="drop")
    try:
        app.launch()
        app.ctl(cmd="front")
        time.sleep(0.4)
        if drive("frontmost").stdout.strip() != str(app.pid):
            note("drag and drop", "not tested: another app was in the foreground")
            return
        check("only file URLs are registered for drags", app.state()["web"]["draggedTypes"] == ["public.file-url"], app.state()["web"]["draggedTypes"])
        result = drag_file_into(app, tmp, "drop")
        (PROOF / "drag-lock.json").write_text(json.dumps(result, indent=1, ensure_ascii=False))
        check("the drag did happen, and it is refused", result["source"] is not None and result["source"]["operation"] == 0, result["source"])
        check("the page sees nothing go by", result["page"] == {"enter": 0, "over": 0, "drop": 0}, result["page"])
        check("the page does not leave shelltown://", result["samePage"] and result["url"].startswith("shelltown://app/"), result["url"])
    finally:
        app.stop()

    # Witness: same gesture, lock lifted (test build only). If the page sees nothing here either, the test proves nothing.
    witness = App(tmp, engine=False, notch=False, env={"SHELLTOWN_TEST_ACCEPT_DROPS": "1"}, label="drop-witness")
    try:
        witness.launch()
        witness.ctl(cmd="front")
        time.sleep(0.4)
        if drive("frontmost").stdout.strip() != str(witness.pid):
            note("drag and drop witness", "not tested: another app was in the foreground")
            return
        result = drag_file_into(witness, tmp, "drop-witness")
        (PROOF / "drag-control.json").write_text(json.dumps(result, indent=1, ensure_ascii=False))
        check("witness, lock lifted: the same gesture reaches the page", result["page"]["enter"] > 0 or result["page"]["over"] > 0, result)
    finally:
        witness.stop()


# ----------------------------------------------------------------------------------------------------------------------
# Final build
# ----------------------------------------------------------------------------------------------------------------------
def final_instances():
    """Every running host with the final build's bundle identifier, wherever it lives (the installed app too): the final build
    lets only one run, so a launch hands over to it and ends without a window."""
    with open(APP_FINAL / "Contents/Info.plist", "rb") as f:
        identifier = plistlib.load(f)["CFBundleIdentifier"]
    found = []
    for pid in run("pgrep", "-f", f"{NAME}.app/Contents/MacOS/{NAME}").stdout.split():
        executable = Path(run("ps", "-o", "comm=", "-p", pid).stdout.strip())
        try:
            with open(executable.parent.parent / "Info.plist", "rb") as f:
                if plistlib.load(f).get("CFBundleIdentifier") == identifier:
                    found.append(int(pid))
        except (OSError, plistlib.InvalidFileException):
            pass
    return found


def launch_final(bundle, home, tmp, label, args=None):
    log = Path(tmp) / f"{label}.stderr"
    command = ["open", "-n", "-F", "--stderr", str(log), "--stdout", str(log), "--env", f"CFFIXED_USER_HOME={home}",
               "--env", f"SHELLTOWN_TEST_CONTROL={tmp}/{label}.sock", "--env", f"SHELLTOWN_TEST_ENGINE={FAKE}", str(bundle)]
    command += ["--args"] + (args or []) + LANGUAGE
    before = set(run("pgrep", "-f", str(bundle) + f"/Contents/MacOS/{NAME}").stdout.split())
    out = run(*command)
    if out.returncode != 0:
        raise RuntimeError(out.stderr)
    def found():
        now = set(run("pgrep", "-f", str(bundle) + f"/Contents/MacOS/{NAME}").stdout.split()) - before
        return int(next(iter(now))) if now else None
    return wait_for(found, timeout=6, label="final process")


def wait_window(pid, timeout=6):
    def visible():
        for line in drive("windows-pid", pid).stdout.splitlines():
            number, layer, bounds = line.split("\t")
            if layer == "layer=0" and int(bounds.split()[2]) > 400:
                return number
        return None
    return wait_for(visible, timeout=timeout, label="final window")


def quit_final(pid):
    drive("ax-menu-press", pid, NAME, f"Quit {NAME}")
    wait_for(lambda: not alive(pid), timeout=6, label="end of the final build")


def section_final(tmp):
    binary = APP_FINAL / f"Contents/MacOS/{NAME}"
    if not binary.exists():
        check("final build present", False, "run scripts/build-app.sh final")
        return

    # --- Signature ---
    out = run("codesign", "--verify", "--strict", "--deep", str(APP_FINAL))
    check("codesign --verify --strict --deep", out.returncode == 0, out.stderr.strip()[-200:] or None)
    details = run("codesign", "-dv", str(APP_FINAL)).stderr
    check("hardened runtime", "runtime" in details)
    entitlements = run("codesign", "-d", "--entitlements", ":-", str(APP_FINAL)).stdout
    check("no get-task-allow", "get-task-allow" not in entitlements)
    check("entitlements: automation.apple-events and device.audio-input only", entitlements.count("<key>") == 2
          and "automation.apple-events" in entitlements and "device.audio-input" in entitlements)
    strings = run("strings", "-a", str(binary), timeout=30).stdout
    for marker in ["SHELLTOWN_TEST", "commande-de-test", "responsibility_get_pid_responsible_for_pid", "__shelltownProbe", "SHELLTOWN_TEST_CONTROL"]:
        check(f"absent from the final binary: {marker}", marker not in strings)
    web_text = "".join(p.read_text(errors="ignore") for p in (APP_FINAL / "Contents/Resources/web").rglob("*") if p.suffix in (".js", ".html"))
    for marker in ["__shelltownTest", "page-probe", "frame-probe", "new WebSocket", "__shelltownProbe"]:
        check(f"absent from the final web: {marker}", marker not in web_text)
    check("no eval or new Function in the final web", "new Function(" not in web_text and not re.search(r"[^.\w]eval\(", web_text))

    # --- Copies of the final build with a fake engine, to test the checks in final conditions ---
    signing = {}
    if (ROOT / ".signing.local").exists():
        signing = dict(re.findall(r"^(SHELLTOWN_\w+)=(.+)$", (ROOT / ".signing.local").read_text(), re.M))
    identity = signing.get("SHELLTOWN_SIGN_ID")
    if not identity:
        note("final build signature checks", "not tested: no identity in .signing.local")
        return
    entitlements_file = str(ROOT / "native/Host/entitlements.plist")
    constraint = ROOT / "build/final/contrainte-parent-hote.plist"

    def fresh_copy(label):
        copy = Path(tmp) / label / f"{NAME}.app"
        copy.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(APP_FINAL, copy, symlinks=True)
        return copy

    def install_engine(copy, how):
        engine = copy / "Contents/Helpers/shelltown-engine"
        engine.parent.mkdir(exist_ok=True)
        shutil.copy(FAKE, engine)
        (copy / "Contents/Resources/report-here").write_text("")
        base = ["codesign", "--force", "--options", "runtime", "--timestamp=none", "--identifier", PRODUCT["engineIdentifier"]]
        if how == "identity":
            run(*base, "--sign", identity, str(engine))
        elif how == "constraint":
            run(*base, "--launch-constraint-parent", str(constraint), "--sign", identity, str(engine))
        elif how == "adhoc":
            run(*base, "--sign", "-", str(engine))

    def reseal(copy):
        out = run("codesign", "--force", "--options", "runtime", "--timestamp=none", "--identifier", PRODUCT["bundleId"], "--entitlements", entitlements_file, "--sign", identity, str(copy))
        if out.returncode != 0:
            raise RuntimeError(out.stderr)

    def children_named(host, needle):
        found = []
        for c in run("pgrep", "-P", str(host)).stdout.split():
            if needle in run("ps", "-o", "command=", "-p", c).stdout:
                found.append(int(c))
        return found

    def scenario(label, copy):
        """Launches the copy, returns (pid, window number). The caller quits it."""
        pid = launch_final(copy, home, tmp, label)
        return pid, wait_window(pid)


    # --- Launch: without a test command, despite the environment ---
    # On a copy without an engine: the real engine of the final build would write to the real home folder.
    home = Path(tmp) / "home-final"
    home.mkdir(parents=True, exist_ok=True)
    running = final_instances()
    if running:
        raise RuntimeError(f"{NAME} (final build identifier) already running, pid {running}: quit it, the launches would hand over to it")
    base = fresh_copy("copy-base")
    for name in ("shelltown-engine", "shelltown-hook"):
        (base / "Contents/Helpers" / name).unlink(missing_ok=True)
    reseal(base)
    pid = launch_final(base, home, tmp, "final")
    try:
        number = wait_window(pid)
        time.sleep(2.0)
        check("the final build opens no command socket", not (Path(tmp) / "final.sock").exists())
        children = [run("ps", "-o", "command=", "-p", c).stdout for c in run("pgrep", "-P", str(pid)).stdout.split()]
        check("the final build ignores SHELLTOWN_TEST_ENGINE", not any("fake-engine" in c for c in children), children)
        path = PROOF / "09-build-final.png"
        run("screencapture", "-x", "-o", "-l", number, str(path))
        stats = drive_json("imagestat", path, *SCENE_BG)
        check("final build: capture drawn", stats["distinctColors"] > 100, stats)
        # A debugger cannot attach to it: no get-task-allow, hardened runtime.
        attach = subprocess.run(["lldb", "--batch", "-p", str(pid), "-o", "detach"], capture_output=True, text=True, timeout=40)
        check("final build: a debugger does not attach to it", "error" in (attach.stdout + attach.stderr).lower(), (attach.stdout + attach.stderr).strip()[-160:])

        # Single instance.
        second = subprocess.run(["open", "-n", str(base)], capture_output=True, text=True, timeout=20)
        time.sleep(1.2)
        same = run("pgrep", "-f", str(base) + f"/Contents/MacOS/{NAME}").stdout.split()
        check("single instance: the second launch steps aside", same == [str(pid)] and second.returncode == 0, same)

        # Context menu: neither Reload nor Inspect, even if the developer argument is given.
        if drive("frontmost").stdout.strip() != str(pid):
            drive("activate", PRODUCT["bundleId"])
            time.sleep(0.5)
        if drive("frontmost").stdout.strip() == str(pid):
            bounds = next(l.split("\t")[2] for l in drive("windows-pid", pid).stdout.splitlines() if l.split("\t")[1] == "layer=0")
            x, y, w, h = [int(v) for v in bounds.split()]
            drive("rclick", x + w / 2, y + h / 2)
            time.sleep(0.5)
            menu = drive("ax-context-menu", pid)
            titles = [i["title"] for i in json.loads(menu.stdout)] if menu.returncode == 0 else []
            if drive("frontmost").stdout.strip() == str(pid):
                drive("key", "escape")
            time.sleep(0.2)
            check("final build: context menu without Inspect or Reload", not any(("nspect" in t or "eload" in t) for t in titles), titles)
        else:
            note("final build context menu", "not tested: another app was in the foreground")
        quit_final(pid)
        pid = None
    finally:
        if pid and alive(pid):
            os.kill(pid, signal.SIGTERM)


    # Engine replaced, seal not redone: the app's seal no longer holds.
    copy = fresh_copy("copy-seal")
    install_engine(copy, "none")
    pid, number = scenario("final-seal", copy)
    try:
        time.sleep(2.0)
        check("file added to the bundle, seal broken: no child launched", not children_named(pid, "shelltown-engine"))
        run("screencapture", "-x", "-o", "-l", number, str(PROOF / "10-broken-seal.png"))
        quit_final(pid)
    finally:
        if alive(pid):
            os.kill(pid, signal.SIGTERM)

    # Engine signed ad hoc, seal redone by someone who has the key: the engine's identity does not match.
    copy = fresh_copy("copy-adhoc")
    install_engine(copy, "adhoc")
    reseal(copy)
    pid, number = scenario("final-adhoc", copy)
    try:
        time.sleep(2.0)
        check("engine signed ad hoc in a re-signed bundle: refused", not children_named(pid, "shelltown-engine"))
        quit_final(pid)
    finally:
        if alive(pid):
            os.kill(pid, signal.SIGTERM)

    # Engine signed by the same identity: accepted. Environment and descriptors recorded by the fake engine itself.
    copy = fresh_copy("copy-signed")
    install_engine(copy, "identity")
    reseal(copy)
    pid, number = scenario("final-accepted", copy)
    try:
        engine = wait_for(lambda: children_named(pid, "shelltown-engine"), timeout=6, label="signed engine launched")[0]
        check("engine signed by the same identity: accepted and launched", True, engine)
        report_path = copy / "Contents/Resources/self-report.json"
        report = json.loads(wait_for(lambda: report_path.read_text() if report_path.exists() else None, timeout=5, label="engine report"))
        (PROOF / "final-engine-environment.json").write_text(json.dumps(report, indent=1, ensure_ascii=False))
        check("final build: environment reduced to HOME, PATH, LANG", set(report["env"]) == {"HOME", "PATH", "LANG"}, sorted(report["env"]))
        check("final build: HOME comes from the user database, not from the environment", report["env"]["HOME"] == os.path.expanduser("~") and report["env"]["HOME"] != str(home))
        client_fd = int(report["argv"][report["argv"].index("--client-fd") + 1])
        # The helper's socket too: the final bundle carries its notch helper.
        argv = report["argv"]
        sockets = {int(argv[argv.index(flag) + 1]) for flag in ("--client-fd", "--host-fd", "--notch-fd") if flag in argv}
        check("final build: descriptors 0, 1, 2 and its three sockets (page, host, helper)", len(sockets) == 3 and {f["fd"] for f in report["fds"]} == {0, 1, 2} | sockets, [argv[1:], sorted(f["fd"] for f in report["fds"])])
        time.sleep(1.5)
        run("screencapture", "-x", "-o", "-l", number, str(PROOF / "11-final-engine-connected.png"))
        quit_final(pid)
        wait_for(lambda: not alive(engine), timeout=4, label="engine gone")
        check("final build: Quit stops the engine", True)
    finally:
        if alive(pid):
            os.kill(pid, signal.SIGTERM)

    # Launch constraint: accepted under the host, killed by the kernel elsewhere.
    real_engine = APP_FINAL / "Contents/Helpers/shelltown-engine"
    if constraint.exists() and real_engine.exists():
        direct = subprocess.run([str(real_engine), "--client-fd", "0"], capture_output=True, timeout=10)
        check("the real engine of the final build, launched from a shell: the kernel kills it", direct.returncode == -9, direct.returncode)
    if constraint.exists():
        copy = fresh_copy("copy-constraint")
        install_engine(copy, "constraint")
        reseal(copy)
        pid, number = scenario("final-constraint", copy)
        try:
            engine = wait_for(lambda: children_named(pid, "shelltown-engine"), timeout=6, label="constrained engine launched")[0]
            check("launch constraint: the engine runs under the real host", alive(engine), engine)
            quit_final(pid)
        finally:
            if alive(pid):
                os.kill(pid, signal.SIGTERM)
        direct = subprocess.run([str(copy / "Contents/Helpers/shelltown-engine"), "--client-fd", "0"], capture_output=True, timeout=10)
        check("launch constraint: launched from a shell, the kernel kills it", direct.returncode == -9, direct.returncode)
    else:
        note("launch constraint", "not tested: no constraint file (ad hoc signature?)")

    # Web modified, seal redone: the digests compiled into the host refuse the file.
    copy = fresh_copy("copy-web")
    assets = list((copy / "Contents/Resources/web/assets").glob("index-*.js"))
    assets[0].write_text(assets[0].read_text() + "\n// modified\n")
    reseal(copy)
    out = run("codesign", "--verify", "--strict", "--deep", str(copy))
    check("web modified, bundle re-signed: the seal alone would see nothing", out.returncode == 0, out.stderr.strip()[-120:] or None)
    pid, number = scenario("final-web", copy)
    try:
        time.sleep(4.8)
        path = PROOF / "12-modified-web-refused.png"
        run("screencapture", "-x", "-o", "-l", number, str(path))
        stats = drive_json("imagestat", path, *SCENE_BG)
        check("web modified: the script is not served, the window stays on the dark background", stats["backgroundFraction"] > 0.95, stats)
        quit_final(pid)
    finally:
        if alive(pid):
            os.kill(pid, signal.SIGTERM)

    # Notch helper in the bundle, signed then ad hoc.
    def add_notch(copy, sign_with):
        helper = copy / f"Contents/Helpers/{NAME} Notch.app"
        shutil.rmtree(helper, ignore_errors=True)  # the bundle's own helper: the fake one takes its place
        (helper / "Contents/MacOS").mkdir(parents=True)
        shutil.copy(FAKE, helper / f"Contents/MacOS/{NAME} Notch")
        (helper / "Contents/Info.plist").write_text(f"""<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{PRODUCT["notchBundleId"]}</string>
<key>CFBundleExecutable</key><string>{NAME} Notch</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>
""")
        run("codesign", "--force", "--options", "runtime", "--timestamp=none", "--identifier", PRODUCT["notchBundleId"], "--sign", sign_with, str(helper))

    copy = fresh_copy("copy-helper-signed")
    install_engine(copy, "identity")
    add_notch(copy, identity)
    reseal(copy)
    pid, number = scenario("final-helper", copy)
    try:
        notch_pids = wait_for(lambda: children_named(pid, f"{NAME} Notch"), timeout=6, label="signed helper launched")
        check("helper signed by the same identity: launched with --engine-fd", "--engine-fd" in run("ps", "-o", "command=", "-p", str(notch_pids[0])).stdout, notch_pids)
        engine_args = run("ps", "-o", "command=", "-p", str(children_named(pid, "shelltown-engine")[0])).stdout
        check("engine launched with --client-fd and --notch-fd", "--client-fd" in engine_args and "--notch-fd" in engine_args)
        quit_final(pid)
        wait_for(lambda: not alive(notch_pids[0]), timeout=4, label="helper gone")
        check("Quit also stops the helper", True)
    finally:
        if alive(pid):
            os.kill(pid, signal.SIGTERM)

    copy = fresh_copy("copy-helper-adhoc")
    install_engine(copy, "identity")
    add_notch(copy, "-")
    reseal(copy)
    pid, number = scenario("final-helper-refused", copy)
    try:
        wait_for(lambda: children_named(pid, "shelltown-engine"), timeout=6, label="engine")
        time.sleep(1.0)
        check("helper signed ad hoc: never launched", not children_named(pid, f"{NAME} Notch"))
        quit_final(pid)
    finally:
        if alive(pid):
            os.kill(pid, signal.SIGTERM)


# ----------------------------------------------------------------------------------------------------------------------
# The real engine in demo mode, and the interface as it is
# ----------------------------------------------------------------------------------------------------------------------
def section_app(tmp):
    """The bundle's own engine, under its real signature check, with a temporary home and the demo's simulated sessions: never a
    real conversation. Walks through the frame around the office; the conversation is the CLI's terminal, drawn by the demo."""
    if not (APP_TEST / "Contents/Helpers/shelltown-engine").exists():
        check("the test build carries its engine", False, "scripts/build-app.sh test, without SHELLTOWN_SKIP_ENGINE")
        return
    # Under /tmp: the engine's sockets need a short path.
    home = Path(tempfile.mkdtemp(prefix="shelltown-e2e.", dir="/tmp"))
    (home / ".claude").mkdir()
    (home / "data").mkdir()
    engine_args = f"--home {home} --claude-home {home}/.claude --data-dir {home}/data --demo all-states"
    app = App(tmp, home=home, env={"SHELLTOWN_TEST_ENGINE_ARGS": engine_args, "SHELLTOWN_TEST_QUIT_CONFIRM": "ask"}, label="app")
    app.launch_real = True

    def page(code, timeout=30):
        return app.js("const $=(q)=>document.querySelector(q), $$=(q)=>[...document.querySelectorAll(q)], shown=(e)=>!!e&&!e.hidden&&e.getBoundingClientRect().width>0,"
                      " st=window.__shelltown, pause=(ms)=>new Promise(r=>setTimeout(r,ms));" + code, timeout=timeout)

    def until(code, label, timeout=8):
        return wait_for(lambda: page(code), timeout=timeout, label=label)

    try:
        state = app.launch()
        supervisor = app.wait_engine()
        check("real engine: it holds", supervisor["state"] == "up" and supervisor["engineRestarts"] == 0, supervisor)
        until("return st.client.link.synced && st.client.model.demo?.active === true && st.client.model.sessions.size", "the demo's sessions")
        model = page("""const all=[...st.client.model.sessions.values()];
            return {lang:document.documentElement.lang, sessions:all.length, states:[...new Set(all.map(s=>s.state))].sort(),
                    titles:Object.fromEntries(all.map(s=>[s.id,s.title])), fatal:$('.fatal')?.textContent ?? null}""")
        check("the page is in English and shows no error", model["lang"] == "en" and model["fatal"] is None, [model["lang"], model["fatal"]])
        check("demo: twelve simulated sessions, one per state", model["sessions"] == 12 and {"working", "waiting_permission", "waiting_answer", "stopped", "error"} <= set(model["states"]), model["states"])

        # --- The office: only a capture proves the canvas is drawn ---
        time.sleep(2.0)
        stats = app.capture("20-app-office")
        check("the office is drawn (capture)", stats["distinctColors"] > 2000 and stats["backgroundFraction"] < 0.6, stats)

        # --- Sidebar ---
        sidebar = page("""return {rows:$$('aside.sb .sb-row').filter(shown).length, first:$$('aside.sb .sb-row').slice(0,2).map(r=>r.getAttribute('aria-label')),
            waiting:$('aside.sb .pill.wait')?.textContent.trim(), places:$$('aside.sb .sb-place').filter(shown).length}""")
        check("sidebar: one row per conversation, those waiting for the person first", sidebar["rows"] == 12 and all("waiting" in (label or "") for label in sidebar["first"]), sidebar)
        check("sidebar: the waiting counter says 2", (sidebar["waiting"] or "").startswith("2"), sidebar["waiting"])

        # --- A conversation is the CLI's terminal ---
        title = model["titles"]["ses_demo0001"]
        page(f"$$('aside.sb .sb-row').find(r=>r.getAttribute('aria-label').startsWith({json.dumps(title)})).click(); return true")
        until(f"return shown($('.cw-layer')) && $('.cw-title')?.textContent === {json.dumps(title)}", "conversation panel")
        text = until("const t=window.__chat.termView.text(); return t.includes('Claude Code') && t.split('\\n').filter(l=>l.trim()).length > 8 && t", "the CLI's screen")
        check("conversation: the panel shows the CLI's terminal, with its conversation", "Claude Code" in text and "GET /sessions" in text, text[:160])
        panel = page("""return {xterm:shown($('.cw-layer .xterm')), bar:$('.cw-bar')?.textContent.trim(), tools:$$('.cw-btns .cw-ibtn').filter(shown).map(b=>b.getAttribute('aria-label')),
            bubbles:$$('.cw-layer [class*=bubble], .cw-layer textarea:not(.xterm-helper-textarea)').length}""")
        check("conversation: a status bar under the terminal, tools in the header, no chat of Shelltown's", panel["xterm"] and "Working" in panel["bar"] and len(panel["tools"]) >= 5 and panel["bubbles"] == 0, panel)
        time.sleep(0.6)
        stats = app.capture("21-app-conversation")
        check("conversation: capture drawn", stats["distinctColors"] > 2000, stats)

        # The demo's CLI draws its screen for the panel's columns and again when they change (issue #102): no line too long for
        # them (the terminal cuts none), and the person's first message wraps between words, the same words at any width.
        screen = ("const v=window.__chat.termView, m=v.measure(), t=v.text().split('\\n'), i=t.findIndex(l=>l.startsWith('\\u276f '));"
                  " const rows=[]; for(let k=i; i>=0 && k<t.length && t[k].trim(); k++) rows.push(t[k].slice(2).trim());"
                  " return {cols:m.cols, cut:m.cut, first:rows.join(' '), rows:rows.length}")
        wide = until(f"const s=(()=>{{{screen}}})(); return s.first && s", "the screen at the panel's default width")
        check("conversation: at the panel's default width no line of the demo's CLI is cut", wide["cut"] == 0 and wide["cols"] >= 40, wide)
        page("$('.cw-grip').dispatchEvent(new KeyboardEvent('keydown',{key:'Home',bubbles:true})); return true")
        until("return window.__chat.state().width === 420", "a 420 px panel")
        narrow = until(f"const s=(()=>{{{screen}}})(); return s.cols < {wide['cols']} && s.first === {json.dumps(wide['first'])} && s.cut === 0 && s",
                       "the screen drawn again for a 420 px panel")
        check("conversation: at a 420 px panel the screen is drawn again, nothing cut, words whole", narrow["rows"] >= wide["rows"], [wide, narrow])
        page("$('.cw-grip').dispatchEvent(new MouseEvent('dblclick',{bubbles:true})); return true")
        until(f"return window.__chat.termView.measure().cols === {wide['cols']}", "the panel back to its default width")

        # The review (Changes) draws untrusted content in the isolated frame only.
        page("$$('.cw-btns .cw-ibtn')[0].click(); return true")
        until("return shown($('.cw-review')) && shown($('.cw-review iframe'))", "review panel")
        frame = app.js("return await window.__shelltownTest.panelProbe()", timeout=12)
        check("review: opens over the terminal, in a frame of opaque origin", frame["origin"] == "null" and frame["parentDom"].startswith("refused"), [frame["origin"], frame["parentDom"]])
        page("$$('.cw-btns .cw-ibtn')[0].click(); return true")
        until("return !shown($('.cw-review'))", "review closed")

        # The "More" menu: named rows, closed by Escape.
        page("$('.cw-more').click(); return true")
        rows = until("const m=$$('[role=menu]').find(shown); return m && $$('[role=menu] [role=menuitem]').filter(shown).map(r=>r.textContent.trim())", "More menu")
        check("conversation: the More menu lists its named rows", len(rows) >= 4 and all(rows), rows)
        page("document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})); return true")
        until("return !$$('[role=menu]').some(shown)", "More menu closed")
        check("conversation: Escape closes the menu and keeps the panel", page("return shown($('.cw-layer'))"))

        # A Codex conversation of the demo: the same panel, Codex's own screen.
        codex = page("return [...st.client.model.sessions.values()].find(s=>s.state==='tool' && $$('aside.sb .sb-row').some(r=>r.getAttribute('aria-label').startsWith(s.title) && r.getAttribute('aria-label').includes('Codex')))?.id")
        check("demo: a Codex conversation at work", bool(codex), codex)
        if codex:
            page(f"st.world.openConversation({json.dumps(codex)}); return true")
            text = until("const t=window.__chat.termView.text(); return t.includes('Codex') && t", "Codex's screen")
            check("conversation: another agent clicked shows its own CLI in the same panel", "Codex" in text and page("return $$('.cw-layer').filter(shown).length") == 1, text[:120])

        # Closing gives the office back.
        page("$$('.cw-btns .cw-ibtn').filter(shown).at(-1).click(); return true")
        until("return !shown($('.cw-layer'))", "panel closed")
        check("conversation: the close button closes the panel", True)

        # --- Search ---
        page("st.ui.openSearch(); return true")
        until("return document.activeElement?.classList.contains('sin')", "search field")
        page("const i=$('.sin'); i.value='pagination'; i.dispatchEvent(new Event('input',{bubbles:true})); return true")
        hits = until("const r=$$('.sres .sr').filter(shown).map(e=>e.textContent); return r.length && r", "search results")
        check("search: finds a conversation by a word of its title", any("pagination" in h for h in hits), hits[:4])
        page("$('.sin').dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})); return true")
        until("return !shown($('.search'))", "search closed")
        check("search: Escape closes it", True)

        # --- Dashboard, in the left panel ---
        page("$$('aside.sb .sb-place')[0].click(); return true")
        cards = until("return shown($('.sp')) && $$('.sp .dash-room').filter(shown).map(c=>c.textContent)", "dashboard")
        check("dashboard: a card for the demo's project", len(cards) >= 1 and "atlas" in cards[0], [c[:60] for c in cards])
        page("$('.sp-close').click(); return true")
        until("return !shown($('.sp'))", "dashboard closed")

        # --- Every terminal at once ---
        page("$$('header.tb .tb-view')[1].click(); return true")
        wall = until("return shown($('.tw')) && $$('.tw .xterm').filter(shown).length", "terminals' wall")
        check("wall: several terminals side by side, the panel closed", wall >= 2 and not page("return shown($('.cw-layer'))"), wall)
        # The pointer reaches each terminal of the wall, never the office under it (issue 125).
        hits = page("return $$('.tw-pane').filter(shown).map(p=>{const b=p.querySelector('.tw-body').getBoundingClientRect(); const e=document.elementFromPoint(b.x+b.width/2,b.y+b.height/2); return e!==null && e.closest('.tw-pane')===p})")
        check("wall: the pointer reaches every terminal", len(hits) >= 2 and all(hits), hits)
        time.sleep(0.5)
        stats = app.capture("22-app-wall")
        check("wall: capture drawn", stats["distinctColors"] > 2000, stats)
        page("$$('header.tb .tb-view')[0].click(); return true")
        until("return !shown($('.tw'))", "wall closed")

        # --- The tools' dock: no shell in the demo ---
        page("$('header.tb .tb-tools .tb-btn').click(); return true")
        until("return shown($('.td-layer'))", "tools' dock")
        page("$$('.td-layer button').find(b=>b.textContent.trim()).click(); return true")
        said = until("return /demo/i.test($('.td-layer').textContent) && $('.td-layer').textContent", "the dock's answer")
        check("tools: the terminal says there is none in the demo", "No terminal in the demo" in said, said[:140])
        page("$('header.tb .tb-tools .tb-btn').click(); return true")
        until("return !shown($('.td-layer'))", "dock closed")

        # --- New session: the dialog opens and Escape closes it; nothing is created ---
        page("$('aside.sb .btn.new').click(); return true")
        until("return shown($('.mdl'))", "new session dialog")
        page("document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})); return true")
        until("return !shown($('.mdl'))", "dialog closed")
        check("new session: the dialog opens, Escape closes it, no session is created", page("return st.client.model.sessions.size") == 12)
        check("no page error after the walk", page("return $('.fatal')?.textContent ?? null") is None)

        # --- Quit: the demo's sessions are simulated and stop nothing real (continuity.rs), so the app quits at once ---
        # The question itself stays covered by the fake engine's scenarios (section `quit`).
        busy = page("return [...st.client.model.sessions.values()].filter(s=>['working','tool','waiting_permission','waiting_answer'].includes(s.state)).length")
        engine = app.state()["supervisor"]["enginePid"]
        app.quit_via_menu()
        sheet = None
        deadline = time.monotonic() + 8
        while alive(app.pid) and time.monotonic() < deadline:
            if drive("ax-sheet", app.pid).returncode == 0:
                sheet = " ".join(e["title"] or e["value"] for e in drive_json("ax-sheet", app.pid))
                break
            time.sleep(0.05)
        check("quit in the demo: no question, even with simulated sessions at work", sheet is None and busy > 0, [busy, sheet])
        if sheet is not None:
            drive("ax-sheet-press", app.pid, "Quit and Stop Them")
        app.wait_exit(8)
        check("quit: the app and its engine leave", not alive(engine))
    finally:
        app.stop()
        shutil.rmtree(home, ignore_errors=True)


SECTIONS = {
    "launch": section_launch,
    "policy": section_policy,
    "bridge": section_bridge,
    "restart": section_restart,
    "lastwords": section_lastwords,
    "lifecycle": section_lifecycle,
    "quit": section_quit,
    "placement": section_placement,
    "menu": section_menu,
    "flash": section_flash,
    "drop": section_drop,
    "final": section_final,
    "app": section_app,
}
OPTIONAL = {"longue": section_longue}


def main():
    global current_section
    names = sys.argv[1:] or list(SECTIONS)
    global FAKE
    tmp = tempfile.mkdtemp(prefix="shelltown-e2e-")
    FAKE = shutil.copy(FAKE_SOURCE, Path(tmp) / "fake-engine")
    summary_path = PROOF / "e2e.json"
    previous = []
    if summary_path.exists() and sys.argv[1:]:
        previous = [r for r in json.loads(summary_path.read_text()) if r["section"] not in names]
    for name in names:
        current_section = name
        print(f"\n=== {name}", flush=True)
        started = time.monotonic()
        try:
            {**SECTIONS, **OPTIONAL}[name](tmp)
        except Exception as error:
            check(f"section {name} finished without an exception", False, f"{error.__class__.__name__}: {error}")
            traceback.print_exc()
        print(f"--- {name}: {time.monotonic() - started:.1f} s", flush=True)
    summary_path.write_text(json.dumps(previous + results, indent=1, ensure_ascii=False, default=str))
    tested = [r for r in results if r["ok"] is not None]
    failed = [r for r in tested if not r["ok"]]
    print(f"\n{len(tested) - len(failed)}/{len(tested)} passed, {len(failed)} failure(s)")
    for r in failed:
        print(f"  FAIL [{r['section']}] {r['test']}: {r['detail']}")
    print(f"temporary folder: {tmp}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
