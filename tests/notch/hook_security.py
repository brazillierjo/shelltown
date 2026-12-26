#!/usr/bin/env python3
"""Attacks against shelltown-hook.
The hook must: send no byte to a peer that is not the engine, write nothing on the output at the slightest doubt,
exit with code 0, never create a decision. Writes build/evidence/encoche/hook-securite.txt.
"""
import json, os, shutil, signal, socket, subprocess, sys, tempfile, threading, time
sys.path.insert(0, os.path.dirname(__file__))
from lib import ROOT, PREUVES

RUST = os.path.join(ROOT, "build", "notch-dev", "rust")
HOOK = os.path.join(RUST, "hook-test")
HOOK_FINAL = os.path.join(RUST, "hook-final")
results = []
WORK = tempfile.mkdtemp(prefix="mthk", dir="/tmp")


def check(ok, what):
    results.append((bool(ok), what))
    print(("ok    " if ok else "FAIL  ") + what, flush=True)


PAYLOAD = json.dumps({"session_id": "0606b045-8167-4a08-be8c-9177ab39be04", "cwd": "/tmp", "hook_event_name": "PermissionRequest", "permission_mode": "default",
                      "tool_name": "Bash", "tool_input": {"command": "echo essai", "description": "essai"}, "permission_suggestions": []})
ALLOW = '{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}\n'


def run_hook(sock, payload=PAYLOAD, mode="permission", binary=HOOK, timeout=20, cwd=None, env=None, extra=None):
    args = [binary, mode] + ([] if binary == HOOK_FINAL else ["--socket", sock]) + (extra or [])
    t = time.time()
    p = subprocess.run(args, input=payload.encode() if isinstance(payload, str) else payload, capture_output=True, timeout=timeout, cwd=cwd or WORK, env=env if env is not None else {})
    return p.returncode, p.stdout.decode(), p.stderr.decode(), time.time() - t


def fake(sock, mode, journal=None, binary=None, ident="app.shelltown.mac.engine.test"):
    binary = binary or os.path.join(RUST, "fake-engine")
    args = [binary, sock, mode] + ([journal] if journal else [])
    proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    assert proc.stdout.readline().strip() == "ready"
    return proc


def got_bytes(journal):
    """The fake engine logs "recu N octets" on each connection. True if a connection delivered anything to it."""
    if not os.path.exists(journal):
        return False
    return any(l.startswith("recu") and not l.startswith("recu 0 ") for l in open(journal).read().splitlines())


def sock_path(name):
    return os.path.join(WORK, name + ".sock")


class Listener:
    """Fake server written in Python: not signed with the engine identifier. Records everything it receives."""

    def __init__(self, path):
        self.path = path
        self.received = b""
        self.conns = 0
        self.srv = socket.socket(socket.AF_UNIX)
        self.srv.bind(path)
        self.srv.listen(4)
        self.srv.settimeout(0.2)
        self.stop = False
        threading.Thread(target=self.loop, daemon=True).start()

    def loop(self):
        while not self.stop:
            try:
                c, _ = self.srv.accept()
            except socket.timeout:
                continue
            except OSError:
                return
            self.conns += 1
            c.settimeout(1.0)
            try:
                while True:
                    d = c.recv(4096)
                    if not d:
                        break
                    self.received += d
                    c.sendall(b'{"type":"hook.verdict","requestId":"x","challenge":"x","inputSha256":"x","decision":"allow"}\n')
            except OSError:
                pass

    def close(self):
        self.stop = True
        self.srv.close()


# 1. Unsigned fake engine (Python): no byte sent, nothing on the output, code 0.
s = sock_path("py")
L = Listener(s)
code, out, err, dt = run_hook(s)
time.sleep(0.3)
check(code == 0 and out == "" and L.received == b"" and L.conns >= 1, "unsigned Python fake server: the hook connects, sends it NO byte, exits 0 without writing anything (connections=%d, bytes received=%d)" % (L.conns, len(L.received)))
code, out, err, dt = run_hook(s, mode="observe", payload=json.dumps({"hook_event_name": "UserPromptSubmit", "prompt": "secret de la conversation", "session_id": "x"}))
time.sleep(0.2)
check(code == 0 and out == "" and L.received == b"", "same for observation: the content of a prompt does not go to a fake server")
L.close()

# 2. Fake engine signed with another identifier.
evil = os.path.join(WORK, "evil-engine")
shutil.copy(os.path.join(RUST, "fake-engine"), evil)
subprocess.run(["codesign", "--force", "--sign", "-", "--identifier", "evil.engine", evil], capture_output=True)
s = sock_path("evil"); j = os.path.join(WORK, "evil.log")
p = fake(s, "good", j, binary=evil)
code, out, err, dt = run_hook(s)
p.kill(); p.wait()
check(code == 0 and out == "" and not got_bytes(j), "fake engine with another identifier: nothing received, nothing on the output")

# 3. Real identifier, hostile response behaviours.
for mode in ("wrong-challenge", "wrong-sha", "swap", "verdict-first", "silent"):
    s = sock_path(mode)
    p = fake(s, mode)
    code, out, err, dt = run_hook(s)
    p.kill(); p.wait()
    check(code == 0 and out == "", "hostile response '%s': the hook exits 0 without writing anything (%.2f s)" % (mode, dt))
s = sock_path("good"); p = fake(s, "good")
code, out, err, dt = run_hook(s)
p.kill(); p.wait()
check(code == 0 and out == ALLOW, "control: correct engine, the hook writes exactly the allow string and nothing else (%.0f ms)" % (dt * 1000))
check("updatedInput" not in out and "updatedPermissions" not in out and "interrupt" not in out, "the output never contains updatedInput, updatedPermissions or interrupt")

# 4. No acknowledgement within 500 ms: the normal request stays alone.
s = sock_path("silent2"); p = fake(s, "silent")
code, out, err, dt = run_hook(s)
p.kill(); p.wait()
check(code == 0 and out == "" and 0.4 < dt < 1.0, "no acknowledgement: the hook exits without a decision after %.2f s (500 ms expected)" % dt)

# 5. SIGTERM while waiting: exit 0 without writing anything, withdrawal announced.
s = sock_path("hold"); j = os.path.join(WORK, "hold.log")
p = fake(s, "hold", j)
h = subprocess.Popen([HOOK, "permission", "--socket", s], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=WORK, env={})
h.stdin.write(PAYLOAD.encode()); h.stdin.close()
time.sleep(0.8)
alive = h.poll() is None
h.send_signal(signal.SIGTERM)
out = h.stdout.read().decode(); code = h.wait(timeout=5)
time.sleep(0.2)
p.kill(); p.wait()
log = open(j).read()
check(alive and code == 0 and out == "" and "hook.withdraw" in log, "SIGTERM ('No' at the terminal): the hook was waiting, exits 0 without writing anything and announces the withdrawal")

# 6. Observation: fast and silent.
s = sock_path("obs"); j = os.path.join(WORK, "obs.log"); p = fake(s, "silent", j)
code, out, err, dt = run_hook(s, mode="observe", payload=json.dumps({"hook_event_name": "PreToolUse", "session_id": "0606b045-8167-4a08-be8c-9177ab39be04", "tool_name": "Bash"}))
time.sleep(0.2)
p.kill(); p.wait()
check(code == 0 and out == "" and dt < 0.25 and "hook.observe" in open(j).read(), "observation: sent, silent, immediate exit (%.0f ms)" % (dt * 1000))

# 7. Abnormal inputs: nothing, code 0, no connection.
for name, payload in (("invalid JSON", "pas du json"), ("too big (> 1 MiB)", "{\"a\":\"" + "x" * (1 << 20) + "\"}"), ("other event", json.dumps({"hook_event_name": "PreToolUse"})), ("empty", "")):
    s = sock_path("anormal"); L = Listener(s)
    code, out, err, dt = run_hook(s, payload=payload)
    time.sleep(0.1)
    check(code == 0 and out == "" and L.conns == 0, "abnormal input (%s): no connection, nothing on the output, code 0" % name)
    L.close(); os.unlink(s)

# 8. Engine pinning by cdhash (final build): a fake engine with the same identifier but another binary is refused.
legit = os.path.join(WORK, "legit-engine"); attacker = os.path.join(WORK, "attacker-engine")
shutil.copy(os.path.join(RUST, "fake-engine"), legit); shutil.copy(os.path.join(RUST, "fake-engine"), attacker)
subprocess.run(["codesign", "--force", "--sign", "-", "--identifier", "app.shelltown.mac.engine.test", legit], capture_output=True)
# Same identifier, another signature (hardened runtime): another cdhash.
subprocess.run(["codesign", "--force", "--sign", "-", "--options", "runtime", "--identifier", "app.shelltown.mac.engine.test", attacker], capture_output=True)
def cdhash(b):
    out = subprocess.run(["codesign", "-dvvv", b], capture_output=True, text=True).stderr
    return [l.split("=")[1] for l in out.splitlines() if l.startswith("CDHash=")][0]
check(cdhash(legit) != cdhash(attacker), "both engines have the same identifier and different cdhashes")
env = dict(os.environ, SHELLTOWN_ENGINE_ID="app.shelltown.mac.engine.test", SHELLTOWN_DATA_DIR_NAME="Shelltown Test", SHELLTOWN_PIN_ENGINE_CDHASH=cdhash(legit),
           PATH="/opt/homebrew/opt/rustup/bin:" + os.environ["PATH"], CARGO_TARGET_DIR=os.path.join(ROOT, "build", "cargo-target-notch-pin"))
subprocess.run(["cargo", "build", "--offline", "--locked", "-p", "shelltown-hook", "--features", "test-tools"], cwd=os.path.join(ROOT, "engine"), env=env, capture_output=True, check=True)
pinned = os.path.join(WORK, "hook-pinned")
shutil.copy(os.path.join(env["CARGO_TARGET_DIR"], "debug", "shelltown-hook"), pinned)
subprocess.run(["codesign", "--force", "--sign", "-", pinned], capture_output=True)
s = sock_path("pin1"); p = fake(s, "good", binary=legit)
code, out, _, _ = run_hook(s, binary=pinned)
p.kill(); p.wait()
check(out == ALLOW, "pinned cdhash: the original engine is accepted")
s = sock_path("pin2"); j = os.path.join(WORK, "pin2.log"); p = fake(s, "good", j, binary=attacker)
code, out, _, _ = run_hook(s, binary=pinned)
p.kill(); p.wait()
check(code == 0 and out == "" and not got_bytes(j), "pinned cdhash: same identifier, another binary (A5, B5): nothing sent, nothing written")

# 9. The hook ignores HOME (final build: no path argument): it does not look for the socket in $HOME.
fakehome = os.path.join(WORK, "fakehome"); d = os.path.join(fakehome, "Library", "Application Support", "Shelltown", "run")
os.makedirs(d); s = os.path.join(d, "hook.sock")
L = Listener(s)
code, out, err, dt = run_hook(s, binary=HOOK_FINAL, env={"HOME": fakehome, "TMPDIR": fakehome}, cwd=fakehome)
time.sleep(0.2)
check(code == 0 and out == "" and L.conns == 0, "forged HOME (final build): the hook looks up the socket via getpwuid, it does not connect to the one in $HOME")
L.close()
final_bytes = open(HOOK_FINAL, "rb").read()
for option in (b"--socket", b"--home"):
    check(option not in final_bytes, f"the final hook does not contain the {option.decode()} option")

os.makedirs(PREUVES, exist_ok=True)
with open(os.path.join(PREUVES, "hook-securite.txt"), "w") as f:
    for ok, what in results:
        f.write(("ok    " if ok else "FAIL  ") + what + "\n")
shutil.rmtree(WORK, ignore_errors=True)
bad = [w for ok, w in results if not ok]
print("\n%d checks, %d failure(s)" % (len(results), len(bad)))
sys.exit(1 if bad else 0)
