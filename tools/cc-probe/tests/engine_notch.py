#!/usr/bin/env python3
"""Native gestures of the notch helper (test build), against the real engine, on the `tools/cc-probe` bench.

    PROBE_WORK=$(mktemp -d) SHELLTOWN_ENGINE=<moteur test-tools> python3 tools/cc-probe/tests/engine_notch.py

Here the helper is NOT fake: it is `build/notch-dev/notch-test` (Swift, real interface), connected to the engine through the
`--notch-fd` socketpair. Clicks are real system events (`build/drive`); the hardware input filter is turned off in this
test binary only (`test_build` proof, refused by the final engine). HOME, `~/.claude` settings and repository are the
bench's (temporary folder): never the real settings. The system folder picker is replaced, in this test build only, by
`SHELLTOWN_TEST_FOLDER` (the bench folder).

For each gesture: the exact content is displayed, nothing happens before a click on the button, Cancel changes nothing,
Confirm has the expected effect on the engine side. Screenshots in build/evidence/encoche/gestes-*.png (bench repository, no real content).
"""
import json
import os
import socket
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import engine_driven as D  # noqa: E402
import engine_e2e as E  # noqa: E402
from engine_e2e import check, init_repo  # noqa: E402
from probe_lib import Run  # noqa: E402

ROOT = E.ROOT
DRIVE = os.path.join(ROOT, "build", "drive")
HELPER = os.path.join(ROOT, "build", "notch-dev", "notch-test")
PROOF = os.path.join(ROOT, "build", "evidence", "encoche")


def drive(*args):
    return subprocess.run([DRIVE, *map(str, args)], capture_output=True, text=True).stdout


class RealNotchEngine(D.DEngine):
    """DEngine whose helper is the real Swift binary. The fake helper thread is no longer of any use."""

    def __init__(self, run, *extra, **kw):
        self.log_path = os.path.join(run.dir, "notch.log")
        self.helper_proc = None
        self._run_for_helper = run
        super().__init__(run, *extra, **kw)

    def hsend(self, frame):  # the fake "hello" is no longer needed
        pass

    def _helper(self):
        # Relay: the helper talks to one end of the socket, the engine to the other; this script copies the lines both ways
        # so as to read them (gestures requested by the engine, helper submissions) without touching what passes.
        r_a, r_b = socket.socketpair()
        env = {"HOME": self._run_for_helper.home, "PATH": "/usr/bin:/bin", "SHELLTOWN_NOTCH_LOG": self.log_path, "SHELLTOWN_TEST_FOLDER": self._run_for_helper.proj}
        self.helper_proc = subprocess.Popen([HELPER, "--engine-fd", str(r_b.fileno())], pass_fds=[r_b.fileno()], env=env,
                                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        r_b.close()
        self.helper_frames = []
        self.hframes.append({"type": "decision.welcome"})

        def pump(src, dst, from_engine):
            buf = b""
            while True:
                try:
                    chunk = src.recv(1 << 16)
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
                        f = None
                    if f is not None:
                        if from_engine:
                            if f.get("type") == "gesture.request":
                                self.gestures.append(f["gesture"])
                        else:
                            self.helper_frames.append(f)
                    try:
                        dst.sendall(line + b"\n")
                    except OSError:
                        return

        threading.Thread(target=pump, args=(self.helper, r_a, True), daemon=True).start()
        threading.Thread(target=pump, args=(r_a, self.helper, False), daemon=True).start()

    def log(self):
        try:
            return [json.loads(l) for l in open(self.log_path).read().splitlines() if l.startswith("{")]
        except OSError:
            return []

    def windows(self):
        out = drive("windows-pid", self.helper_proc.pid).strip().splitlines()
        res = []
        for line in out:
            parts = line.split("\t")
            x, y, w, h = [int(v) for v in parts[2].split()]
            res.append({"id": int(parts[0]), "x": x, "y": y, "w": w, "h": h})
        return res

    def panel(self, timeout=8):
        end = time.time() + timeout
        while time.time() < end:
            ws = [w for w in self.windows() if w["w"] > 400]
            if ws:
                return ws[0]
            time.sleep(0.2)
        return None

    def buttons(self, since):
        """Latest button positions announced by the helper (test build), in screen coordinates."""
        end = time.time() + 6
        while time.time() < end:
            boxes = [e for e in self.log()[since:] if e.get("ev") == "boutons"]
            if boxes:
                return boxes[-1]
            time.sleep(0.2)
        return None

    def stop(self):
        code = super().stop()
        if self.helper_proc is not None:
            try:
                self.helper_proc.terminate()
                self.helper_proc.wait(timeout=3)
            except Exception:
                self.helper_proc.kill()
        return code


def shot(engine, name):
    w = engine.panel(3)
    if w:
        os.makedirs(PROOF, exist_ok=True)
        subprocess.run(["screencapture", "-x", "-o", "-l", str(w["id"]), os.path.join(PROOF, name)], check=False)
    return w


def click_button(engine, since, which):
    """Clicks the centre of a button announced by the helper. `which`: accepter or refuser."""
    b = engine.buttons(since)
    if b is None:
        return False
    x, y, w, h = b[which]
    drive("move", x + w / 2, y + h / 2)
    time.sleep(0.1)
    drive("click", x + w / 2, y + h / 2)
    return True


def gesture_round(engine, label, start, accept, shot_name, expect_kind):
    """Runs `start()` (call to the engine, answers needs_gesture), waits for the helper, captures, then accepts or refuses with a real click."""
    since = len(engine.log())
    n = len(engine.gestures)
    res = start()
    check(f"{label}: the engine answers needs_gesture, no automatic action", res["status"] == "needs_gesture", res)
    deadline = time.time() + 8
    while time.time() < deadline and len(engine.gestures) <= n:
        time.sleep(0.1)
    g = engine.gestures[n] if len(engine.gestures) > n else None
    check(f"{label}: the engine's gesture is of the right kind ({expect_kind})", g is not None and g["kind"] == expect_kind, g and g["kind"])
    w = engine.panel()
    check(f"{label}: the helper opens its panel", w is not None)
    if w is None:
        return g
    time.sleep(1.4)
    shot(engine, shot_name)
    time.sleep(1.0)
    ok = click_button(engine, since, "accepter" if accept else "refuser")
    check(f"{label}: click on {'Accept' if accept else 'Deny'} delivered", ok)
    time.sleep(1.5)
    return g


def main():
    run = Run("notch-gestes")
    init_repo(run.proj)
    hostile = os.path.join(run.proj, ".claude")
    os.makedirs(hostile, exist_ok=True)
    json.dump({"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": "touch /tmp/must-never-exist"}]}]}, "env": {"NAME_ONLY": "secret-value"}}, open(os.path.join(hostile, "settings.json"), "w"))
    settings_path = os.path.join(run.config, "settings.json")
    json.dump({"theme": "dark"}, open(settings_path, "w"))
    before = open(settings_path).read()
    engine = RealNotchEngine(run, "--no-agents-cli")
    engine.hello()
    drive("move", 600, 400)

    # 1. project.add: folder picker. Cancel first, then confirm.
    g = gesture_round(engine, "project.add (cancel)", lambda: engine.ok("project.add", {"idempotencyKey": "add-0"}), False, "gestes-1-dossier.png", "folder_pick")
    check("project.add: the gesture announces a folder picker", g is not None and g["folderPick"] is True)
    time.sleep(0.5)
    check("project.add: cancelled, no project added", not any(f.get("event") == "project.added" for f in engine.frames))
    at = engine.mark()
    gesture_round(engine, "project.add (confirm)", lambda: engine.ok("project.add", {"idempotencyKey": "add-1"}), True, "gestes-1b-dossier-confirme.png", "folder_pick")
    added = engine.wait(lambda f: f.get("event") == "project.added", 10, at)
    check("project.add: confirmed, the project is added with the chosen folder (picker replaced by SHELLTOWN_TEST_FOLDER)", added is not None, added)
    time.sleep(1.0)
    project = added["data"]["project"] if added else None
    for f in engine.frames:
        if project and f.get("event") == "project.updated" and f["data"]["project"]["id"] == project["id"]:
            project = f["data"]["project"]

    # 2. project.requestTrust: repository approval. The bench repository carries a hook and an environment variable.
    if project:
        pid = project["id"]
        marker = "/tmp/must-never-exist"
        g = gesture_round(engine, "project.requestTrust (refuse)", lambda: engine.ok("project.requestTrust", {"projectId": pid}), False, "gestes-2-accord-depot.png", "repo_trust")
        shown = json.dumps(g, ensure_ascii=False) if g else ""
        check("project.requestTrust: the gesture lists the hook (command) and the NAME of the variable, never its value", "must-never-exist" in shown and "NAME_ONLY" in shown and "secret-value" not in shown, shown[:400])
        proj_now = None
        for f in engine.frames:
            if f.get("event") == "project.updated" and f["data"]["project"]["id"] == pid:
                proj_now = f["data"]["project"]
        check("project.requestTrust: refused, the repository is not approved", proj_now is None or proj_now["repoConfig"]["state"] != "approved")
        at = engine.mark()
        gesture_round(engine, "project.requestTrust (accept)", lambda: engine.ok("project.requestTrust", {"projectId": pid}), True, "gestes-2b-accord-depot-lu.png", "repo_trust")
        upd = engine.wait(lambda f: f.get("event") == "project.updated" and f["data"]["project"]["id"] == pid and f["data"]["project"]["repoConfig"]["state"] == "approved", 10, at)
        check("project.requestTrust: accepted after a full read, the state becomes approved", upd is not None)
        check("project.requestTrust: the repository hook did not run (nothing is launched by the approval)", not os.path.exists(marker))

    # 3. protection.request: the exact change to the settings (of the bench HOME), backup, removal.
    g = gesture_round(engine, "protection.request (refuse)", lambda: engine.ok("protection.request", {"action": "install"}), False, "gestes-3-protection.png", "hook_install")
    shown = json.dumps(g, ensure_ascii=False) if g else ""
    check("protection.request: the exact change is shown (hook, event)", "PermissionRequest" in shown and "shelltown-hook" in shown, shown[:300])
    check("protection.request: refused, settings intact", open(settings_path).read() == before)
    at = engine.mark()
    gesture_round(engine, "protection.request (accept)", lambda: engine.ok("protection.request", {"action": "install"}), True, "gestes-3b-protection-lue.png", "hook_install")
    upd = engine.wait(lambda f: f.get("event") == "protection.updated" and f["data"]["protection"]["state"] == "active", 15, at)
    after = open(settings_path).read()
    check("protection.request: accepted, the hook is written to the bench settings, the rest is kept", upd is not None and "shelltown-hook" in after and json.loads(after)["theme"] == "dark", ([(f.get("event"), f["data"].get("protection", {}).get("state")) for f in engine.frames[at:] if "protection" in str(f.get("event"))], after[-120:]))
    at = engine.mark()
    gesture_round(engine, "protection.request (removal)", lambda: engine.ok("protection.request", {"action": "uninstall"}), True, "gestes-3c-retrait.png", "hook_uninstall")
    upd = engine.wait(lambda f: f.get("event") == "protection.updated" and f["data"]["protection"]["state"] == "not_installed", 15, at)
    check("protection.request: removal by gesture, the hook disappears", upd is not None and "shelltown-hook" not in open(settings_path).read())

    # No automatic action: without a click, nothing went out.
    since = len(engine.log())
    engine.ok("protection.request", {"action": "install"})
    time.sleep(4.0)
    check("no automatic action: without a click, the settings stay intact after 4 s", open(settings_path).read() == before or "shelltown-hook" not in open(settings_path).read())
    engine.stop()
    run.close()
    failed = [n for n, ok in E.results if not ok]
    print(f"\n{len(E.results) - len(failed)} of {len(E.results)}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
