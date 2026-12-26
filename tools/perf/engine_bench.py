#!/usr/bin/env python3
"""Engine measurements, outside the app: budgets C4, M-moteur, D4, D5, T-2, T-10, R1, R2, R7, R8, L1 to L3, L6 to L8, P1, P2-o, P4.

    engine_bench.py --engine engine/target/release/shelltown-engine --work "$(mktemp -d)" [--output f.json] [phase…]

Binary: `cargo build --release -p shelltown-engine --features test-tools`. Everything happens in the working folder, on fabricated
data, except the `reel` phase, which reads the real `~/.claude` with `--count-only` and writes only counts.
No model is called. No real content is displayed or kept.
"""
import argparse
import glob
import json
import os
import random
import resource
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
PROCSTAT = os.path.join(HERE, "procstat.py")
ARGS = None


def pct(values, p):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(len(ordered) * p))]


def stats_ms(values):
    return {"n": len(values), "p50": round(pct(values, 0.5), 3), "p95": round(pct(values, 0.95), 3), "p99": round(pct(values, 0.99), 3), "max": round(max(values), 3)}


def uuid_for(n):
    return "%08x-9c02-4528-8ad5-f8fea6e1f6ff" % n


class Bench:
    def __init__(self, name):
        self.root = os.path.realpath(os.path.join(ARGS.work, name))
        shutil.rmtree(self.root, ignore_errors=True)
        self.home = os.path.join(self.root, "home")
        self.claude = os.path.join(self.home, ".claude")
        self.data = os.path.join(self.root, "data")
        self.sleepers = []
        for path in (os.path.join(self.claude, "sessions"), os.path.join(self.claude, "projects")):
            os.makedirs(path, exist_ok=True)

    def repo(self, name):
        path = os.path.join(self.root, "code", name)
        os.makedirs(os.path.join(path, ".git"), exist_ok=True)
        with open(os.path.join(path, ".git", "HEAD"), "w") as handle:
            handle.write("ref: refs/heads/main\n")
        return path

    def transcript_path(self, cwd, uuid):
        name = "".join(c if c.isascii() and c.isalnum() else "-" for c in cwd)
        folder = os.path.join(self.claude, "projects", name)
        os.makedirs(folder, exist_ok=True)
        return os.path.join(folder, uuid + ".jsonl")

    def session(self, uuid, cwd, status="idle"):
        sleeper = subprocess.Popen(["/bin/sleep", "100000"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.sleepers.append(sleeper)
        now = int(time.time() * 1000)
        doc = {"pid": sleeper.pid, "sessionId": uuid, "cwd": cwd, "startedAt": now, "version": "2.1.292", "kind": "interactive", "entrypoint": "cli", "name": "banc", "status": status, "updatedAt": now, "statusUpdatedAt": now}
        path = os.path.join(self.claude, "sessions", "%d.json" % sleeper.pid)
        with open(path + ".tmp", "w") as handle:
            json.dump(doc, handle)
        os.replace(path + ".tmp", path)
        return sleeper

    def close(self):
        for sleeper in self.sleepers:
            sleeper.kill()
            sleeper.wait()
        shutil.rmtree(self.root, ignore_errors=True)


class Engine:
    def __init__(self, bench, *extra, real=False):
        ours, theirs = socket.socketpair()
        self.sock = ours
        args = [ARGS.engine, "--client-fd", str(theirs.fileno())]
        if not real:
            args += ["--data-dir", bench.data, "--claude-home", bench.claude, "--home", bench.home]
        args += list(extra)
        self.stderr_path = os.path.join(ARGS.work, "engine-%d.err" % time.time_ns())
        self.t0 = time.perf_counter()
        self.proc = subprocess.Popen(args, pass_fds=[theirs.fileno()], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(self.stderr_path, "w"))
        theirs.close()
        self.buf = b""
        self.next_id = 0
        self.frames = 0
        self.events = 0
        self.bytes = 0
        self.keep = None

    def _lines(self, timeout):
        self.sock.settimeout(timeout)
        try:
            chunk = self.sock.recv(1 << 18)
        except socket.timeout:
            return []
        if not chunk:
            raise EOFError
        self.bytes += len(chunk)
        self.buf += chunk
        if b"\n" not in self.buf:
            return []
        parts = self.buf.split(b"\n")
        self.buf = parts.pop()
        self.frames += len(parts)
        return parts

    def send(self, frame):
        self.sock.sendall(json.dumps(frame).encode() + b"\n")

    def hello(self):
        self.send({"type": "hello", "protocol": {"major": 1, "minor": 0}, "client": {"kind": "other", "name": "mesure", "version": "0"}, "locale": "fr", "features": [], "resume": None, "auth": None})
        first_welcome = None
        snapshot = None
        while True:
            for line in self._lines(10):
                if line.startswith(b'{"type":"welcome"'):
                    first_welcome = time.perf_counter()
                if line.startswith(b'{"type":"snapshot"'):
                    snapshot = line
                if line.startswith(b'{"type":"synced"'):
                    return first_welcome, snapshot, time.perf_counter()

    def request(self, method, params=None):
        """Round trip, in milliseconds. The JSON is read only once the timer is stopped."""
        self.next_id += 1
        needle = ('{"type":"response","id":"m%d"' % self.next_id).encode()
        self.send({"type": "request", "id": "m%d" % self.next_id, "method": method, "params": params or {}})
        start = time.perf_counter()
        while True:
            for line in self._lines(30):
                if line.startswith(needle):
                    return (time.perf_counter() - start) * 1000, line

    def result(self, method, params=None):
        _, line = self.request(method, params)
        frame = json.loads(line)
        if not frame.get("ok"):
            raise RuntimeError("%s : %s" % (method, frame.get("error", {}).get("code")))
        return frame["result"]

    def drain(self, seconds):
        end = time.time() + seconds
        while time.time() < end:
            for line in self._lines(0.05):
                if b'"type":"event"' in line[:30]:
                    self.events += 1

    def wait_total(self, session, total, timeout=240):
        end = time.time() + timeout
        while time.time() < end:
            if self.result("transcript.page", {"sessionId": session, "limit": 1})["total"] >= total:
                return True
            time.sleep(0.2)
        return False

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        self.sock.close()


def procstat(pid, seconds):
    out = subprocess.run([sys.executable, PROCSTAT, "--root", str(pid), "--seconds", str(seconds)], capture_output=True, text=True)
    report = json.loads(out.stdout)
    for name, row in report["processus"].items():
        if "(%d)" % pid in name:
            return {"dureeS": report["dureeS"], "cpuPct": row.get("cpuPct"), "cpuPctPs": row.get("cpuPctPs"), "reveilsParS": row.get("reveilsParS"), "empreinteMo": row.get("empreinteMo"), "disque": row.get("disqueOctetsParS")}
    return report


def background_procstat(pid, seconds):
    box = {}

    def run():
        box["r"] = procstat(pid, seconds)

    thread = threading.Thread(target=run)
    thread.start()
    return thread, box


def human(n, text):
    return {"type": "user", "uuid": "u%d" % n, "timestamp": "2026-11-07T00:00:%02d.000Z" % (n % 60), "message": {"role": "user", "content": text}, "origin": {"kind": "human"}, "entrypoint": "cli"}


WORDS = "cadastre fenêtre moteur salle bureau lampe rideau tuile escalier balcon palier verrou fichier tableau colonne requête serveur planche chaise étagère".split()


def phrase(rng, chars):
    out = []
    size = 0
    while size < chars:
        word = rng.choice(WORDS)
        out.append(word)
        size += len(word) + 1
    return " ".join(out)


def phase_demarrage():
    """D4: from launch to `welcome`, empty, 20 times. D5: `hello` to `synced` with 100 sessions."""
    bench = Bench("demarrage")
    welcome = []
    for _ in range(20):
        engine = Engine(bench, "--no-agents-cli", "--no-history", "--no-local")
        first, _, _ = engine.hello()
        welcome.append((first - engine.t0) * 1000)
        engine.stop()
    # Two descriptors: the first starts the demo, the second measures its `hello`.
    second = []
    size = 0
    ours_a, theirs_a = socket.socketpair()
    ours_b, theirs_b = socket.socketpair()
    args = [ARGS.engine, "--client-fd", str(theirs_a.fileno()), "--client-fd", str(theirs_b.fileno()), "--data-dir", bench.data, "--claude-home", bench.claude, "--home", bench.home, "--no-agents-cli", "--no-history", "--no-local"]
    proc = subprocess.Popen(args, pass_fds=[theirs_a.fileno(), theirs_b.fileno()], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    theirs_a.close()
    theirs_b.close()

    class Side(Engine):
        def __init__(self, sock):  # noqa: D401
            self.sock = sock
            self.buf = b""
            self.next_id = 0
            self.frames = 0
            self.events = 0
            self.bytes = 0

    a = Side(ours_a)
    b = Side(ours_b)
    a.hello()
    a.result("demo.start", {"scenario": "load-100-30", "seed": 42, "speed": 0})
    a.drain(0.3)
    start = time.perf_counter()
    _, snapshot, end = b.hello()
    second.append((end - start) * 1000)
    size = len(snapshot)
    proc.terminate()
    proc.wait(10)
    bench.close()
    return {"D4_lancementAWelcomeMs": stats_ms(welcome), "D5_helloASyncedMsAvec100Sessions": round(second[0], 2), "instantaneOctets": size, "note": "D5: round trip seen from the client, hence an upper bound on the build; a single measurement"}


def phase_charge():
    """C4, M-moteur, P1, P2-o, P4: `load-100-30` at speed 1, 60 s, one client that reads everything."""
    bench = Bench("charge")
    engine = Engine(bench, "--no-agents-cli", "--no-history", "--no-local")
    engine.hello()
    engine.result("demo.start", {"scenario": "load-100-30", "seed": 42, "speed": 1})
    engine.drain(5)
    before = engine.result("diag.stats")["stats"]
    engine.frames = engine.events = engine.bytes = 0
    thread, box = background_procstat(engine.proc.pid, 60)
    start = time.time()
    while thread.is_alive():
        engine.drain(0.5)
    took = time.time() - start
    after = engine.result("diag.stats")["stats"]
    report = {
        "procstat": box.get("r"),
        "P1_evenementsParS": round((after["events"]["emitted"] - before["events"]["emitted"]) / took, 1),
        "tramesRecuesParS": round(engine.frames / took, 1),
        "P2o_octetsParS": round(engine.bytes / took),
        "fusionnesParS": round((after["events"]["coalesced"] - before["events"]["coalesced"]) / took, 1),
        "P4_resets": after["events"]["resets"],
    }
    engine.stop()
    bench.close()
    return report


def phase_repos(seconds):
    """R1, R2, R8: 100 known sessions, with real processes, all idle, database open."""
    bench = Bench("repos")
    rng = random.Random(1)
    for n in range(100):
        repo = bench.repo("projet%02d" % (n % 30))
        uuid = uuid_for(n)
        with open(bench.transcript_path(repo, uuid), "w") as handle:
            for i in range(50):
                handle.write(json.dumps(human(i, phrase(rng, 200))) + "\n")
        bench.session(uuid, repo)
    engine = Engine(bench, "--no-agents-cli", "--no-history")
    engine.hello()
    engine.result("settings.set", {"scope": "engine", "values": {"breakAfterMs": 1000}})
    end = time.time() + 120
    while time.time() < end:
        engine.drain(1)
        stats = engine.result("diag.stats")["stats"]
        if stats["transcripts"]["filesWatched"] >= 100 and stats["transcripts"]["linesParsed"] >= 5000:
            break
    engine.drain(5)
    before = engine.result("diag.stats")["stats"]
    engine.frames = engine.bytes = 0
    thread, box = background_procstat(engine.proc.pid, seconds)
    while thread.is_alive():
        engine.drain(1)
    after = engine.result("diag.stats")["stats"]
    report = {"procstat": box.get("r"), "sessions": 100, "tramesRecues": engine.frames, "octetsEnvoyes": engine.bytes, "evenementsEmis": after["events"]["emitted"] - before["events"]["emitted"], "fichiersSuivis": after["transcripts"]["filesWatched"]}
    engine.stop()
    bench.close()
    return report


def phase_memoire():
    """L6: engine footprint per tracked transcript. The SQLite cache fills up first: the slope is also examined."""
    bench = Bench("memoire")
    engine = Engine(bench, "--no-agents-cli", "--no-history")
    engine.hello()
    engine.drain(1)
    points = {0: procstat(engine.proc.pid, 3)["empreinteMo"]["p50"]}
    rng = random.Random(2)
    made = 0
    for target in (100, 300):
        for n in range(made, target):
            repo = bench.repo("projet%02d" % (n % 30))
            uuid = uuid_for(n)
            with open(bench.transcript_path(repo, uuid), "w") as handle:
                for i in range(100):
                    handle.write(json.dumps(human(i, phrase(rng, 1900))) + "\n")
            bench.session(uuid, repo)
        made = target
        end = time.time() + 180
        while time.time() < end:
            engine.drain(1)
            if engine.result("diag.stats")["stats"]["transcripts"]["linesParsed"] >= target * 100:
                break
        engine.drain(4)
        points[target] = procstat(engine.proc.pid, 3)["empreinteMo"]["p50"]
    engine.stop()
    bench.close()
    return {"empreinteMo": points, "koParTranscriptionMoyenne": round((points[300] - points[0]) * 1000 / 300, 1), "koParTranscriptionEntre100Et300": round((points[300] - points[100]) * 1000 / 200, 1), "note": "Includes the session, its room, its cursors and the SQLite cache: beyond reading alone"}


def phase_lecture():
    """L1, L2, L3: lines appended to a tracked transcript, written in two pieces like a slow write."""
    bench = Bench("lecture")
    repo = bench.repo("lecture")
    uuid = uuid_for(1)
    bench.session(uuid, repo, "busy")
    engine = Engine(bench, "--no-agents-cli", "--no-history")
    _, snapshot, _ = engine.hello()
    session = json.loads(snapshot)["data"]["sessions"][0]["id"]
    engine.result("transcript.subscribe", {"sessionId": session})
    rng = random.Random(3)
    path = bench.transcript_path(repo, uuid)
    latency = []
    with open(path, "ab", buffering=0) as handle:
        for n in range(1000):
            text = (json.dumps(human(n, phrase(rng, 400))) + "\n").encode()
            cut = len(text) // 2
            handle.write(text[:cut])
            time.sleep(0.001)
            handle.write(text[cut:])
            start = time.perf_counter()
            seen = False
            while not seen:
                for line in engine._lines(5):
                    if b'"event":"message.upserted"' in line[:80]:
                        seen = True
            latency.append((time.perf_counter() - start) * 1000)
    stats = engine.result("diag.stats")["stats"]["transcripts"]
    engine.stop()
    bench.close()
    return {"L1_lusSurAjoutes": round(stats["bytesRead"] / max(1, stats["bytesAppended"]), 4), "L2_relecturesCompletes": stats["fullRereads"], "L3_ligneAMessageMs": stats_ms(latency), "lignesLues": stats["linesParsed"], "note": "L3: time seen from the client, from write to message received, engine in release, merge window not involved"}


def phase_page():
    """T-2: `transcript.page` of 100 messages on a conversation of 10,000 messages of 2 KB."""
    bench = Bench("page")
    repo = bench.repo("page")
    uuid = uuid_for(1)
    rng = random.Random(4)
    with open(bench.transcript_path(repo, uuid), "w") as handle:
        for i in range(10_000):
            handle.write(json.dumps(human(i, phrase(rng, 2000))) + "\n")
    bench.session(uuid, repo)
    engine = Engine(bench, "--no-agents-cli", "--no-history")
    _, snapshot, _ = engine.hello()
    session = json.loads(snapshot)["data"]["sessions"][0]["id"]
    start = time.time()
    if not engine.wait_total(session, 10_000):
        raise RuntimeError("incomplete conversation")
    ingest = time.time() - start
    times = []
    bytes_seen = 0
    for _ in range(300):
        cursor = "o:%d" % rng.randint(101, 9_999)
        took, line = engine.request("transcript.page", {"sessionId": session, "limit": 100, "cursor": cursor})
        times.append(took)
        bytes_seen = len(line)
    report = {"T2_pageMs": stats_ms(times), "octetsParPage": bytes_seen, "lectureInitialeS": round(ingest, 2), "note": "Round trip seen from the client"}
    engine.stop()
    bench.close()
    return report


def phase_recherche():
    """T-10: full-text search over 100,000 messages of 300 bytes."""
    bench = Bench("recherche")
    repo = bench.repo("recherche")
    uuid = uuid_for(1)
    rng = random.Random(5)
    with open(bench.transcript_path(repo, uuid), "w") as handle:
        for i in range(100_000):
            handle.write(json.dumps(human(i, phrase(rng, 300))) + "\n")
    bench.session(uuid, repo)
    engine = Engine(bench, "--no-agents-cli", "--no-history")
    _, snapshot, _ = engine.hello()
    session = json.loads(snapshot)["data"]["sessions"][0]["id"]
    start = time.time()
    if not engine.wait_total(session, 100_000, 600):
        raise RuntimeError("incomplete conversation")
    ingest = time.time() - start
    times = []
    for i in range(60):
        query = rng.choice(WORDS) if i % 2 else "%s %s" % (rng.choice(WORDS), rng.choice(WORDS))
        took, line = engine.request("search", {"query": query, "limit": 20})
        times.append(took)
    size = os.path.getsize(os.path.join(bench.data, "shelltown.db"))
    memory = procstat(engine.proc.pid, 2)["empreinteMo"]
    engine.stop()
    bench.close()
    return {"T10_rechercheMs": stats_ms(times), "indexation100000MessagesS": round(ingest, 1), "baseMo": round(size / 1e6, 1), "empreinteMo": memory, "note": "Frequent words: the worst case for ranking. Round trip seen from the client"}


def phase_historique():
    """L7: 10,000 existing transcripts, scanned without reading. L8: CPU of background indexing."""
    bench = Bench("historique")
    folder = os.path.join(bench.claude, "projects", "-ancien")
    os.makedirs(folder)
    rng = random.Random(6)
    line = json.dumps(human(1, phrase(rng, 500))) + "\n"
    for n in range(10_000):
        with open(os.path.join(folder, uuid_for(n) + ".jsonl"), "w") as handle:
            handle.write(line)
    engine = Engine(bench, "--no-agents-cli")
    first, _, _ = engine.hello()
    welcome = (first - engine.t0) * 1000
    engine.drain(3)
    scan = None
    for text in open(engine.stderr_path):
        if text.startswith("shelltown-engine: history.scan"):
            scan = text.strip().split(" ", 2)[2]
    engine.stop()
    # L8: real large transcripts.
    bench2 = Bench("historique2")
    folder = os.path.join(bench2.claude, "projects", "-gros")
    os.makedirs(folder)
    for n in range(8):
        with open(os.path.join(folder, uuid_for(n) + ".jsonl"), "w") as handle:
            for i in range(10_000):
                handle.write(json.dumps(human(i, phrase(rng, 2000))) + "\n")
    engine = Engine(bench2, "--no-agents-cli")
    engine.hello()
    engine.drain(3)
    thread, box = background_procstat(engine.proc.pid, 30)
    while thread.is_alive():
        engine.drain(1)
    latency = [engine.request("settings.get")[0] for _ in range(50)]
    stats = engine.result("search", {"query": "cadastre", "limit": 1})
    engine.stop()
    bench.close()
    bench2.close()
    return {"L7_welcomeMsAvec10000Fichiers": round(welcome, 1), "L7_parcours": scan, "L8_procstat": box.get("r"), "L8_requeteMsPendantIndexation": stats_ms(latency), "L8_encoreEnCours": stats["indexing"]}


def phase_agents():
    """R7: cost of a `claude agents --json --all` call, real binary, isolated HOME, ten times."""
    claude = shutil.which("claude")
    if not claude:
        return {"note": "claude missing"}
    bench = Bench("agents")
    env = {"HOME": bench.home, "CLAUDE_CONFIG_DIR": bench.claude, "PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "en_US.UTF-8", "DISABLE_AUTOUPDATER": "1", "DISABLE_TELEMETRY": "1", "DISABLE_ERROR_REPORTING": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    walls = []
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    for _ in range(10):
        start = time.perf_counter()
        subprocess.run([claude, "agents", "--json", "--all"], env=env, cwd=bench.root, stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
        walls.append((time.perf_counter() - start) * 1000)
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = ((after.ru_utime - before.ru_utime) + (after.ru_stime - before.ru_stime)) / 10
    bench.close()
    return {"tempsMs": stats_ms(walls), "cpuSParAppel": round(cpu, 3), "cpuPctSi1Par5Min": round(cpu / 300 * 100, 4), "note": "Engine pace: 1 call every 5 min, plus at most one every 30 s after a process ends"}


def phase_reel(seconds):
    """Real `~/.claude`, read-only, `--count-only`: in-memory database, no text retained. Counts only."""
    home = os.path.expanduser("~")
    files = glob.glob(os.path.join(home, ".claude", "sessions", "*.json"))
    engine = Engine(None, "--count-only", "--no-agents-cli", "--no-history", real=True)
    _, snapshot, _ = engine.hello()
    world = json.loads(snapshot)["data"]
    seen = {"sessions": len(world["sessions"]), "vivantes": sum(1 for s in world["sessions"] if s.get("processAlive") is True), "sallesVisibles": sum(1 for r in world["rooms"] if r["kind"] != "break"), "projets": len(world["projects"])}
    states = {}
    for row in world["sessions"]:
        states[row["state"]] = states.get(row["state"], 0) + 1
    del world
    del snapshot
    start = time.time()
    last = -1
    while time.time() - start < 120:
        engine.drain(1)
        stats = engine.result("diag.stats")["stats"]["transcripts"]
        if stats["bytesRead"] == last and last > 0:
            break
        last = stats["bytesRead"]
    catch_up = time.time() - start
    before = engine.result("diag.stats")["stats"]
    thread, box = background_procstat(engine.proc.pid, seconds)
    while thread.is_alive():
        engine.drain(1)
    after = engine.result("diag.stats")["stats"]
    transcripts = after["transcripts"]
    report = {
        "fichiersSessionsPresents": len(files),
        "vu": seen,
        "etats": states,
        "rattrapageS": round(catch_up, 1),
        "procstat": box.get("r"),
        "pendantLaMesure": {"octetsAjoutes": transcripts["bytesAppended"] - before["transcripts"]["bytesAppended"], "lignes": transcripts["linesParsed"] - before["transcripts"]["linesParsed"], "evenements": after["events"]["emitted"] - before["events"]["emitted"]},
        "transcriptions": {"suivies": transcripts["filesWatched"], "octetsLus": transcripts["bytesRead"], "lignes": transcripts["linesParsed"], "ignorees": transcripts["linesIgnored"], "cassees": transcripts["linesBroken"], "plusLongueLigne": transcripts["longestLineBytes"], "relectures": transcripts["fullRereads"]},
        "appelsClaudeAgents": after["agentListCalls"],
    }
    engine.stop()
    if os.path.exists(engine.stderr_path):
        report["lignesDuJournal"] = sum(1 for _ in open(engine.stderr_path))
    return report


PHASES = {
    "demarrage": phase_demarrage,
    "charge": phase_charge,
    "repos": lambda: phase_repos(ARGS.repos),
    "memoire": phase_memoire,
    "lecture": phase_lecture,
    "page": phase_page,
    "recherche": phase_recherche,
    "historique": phase_historique,
    "agents": phase_agents,
    "reel": lambda: phase_reel(ARGS.reel),
}


def main():
    global ARGS
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--engine", required=True)
    parser.add_argument("--work", required=True)
    parser.add_argument("--output")
    parser.add_argument("--repos", type=float, default=120)
    parser.add_argument("--reel", type=float, default=120)
    parser.add_argument("phases", nargs="*")
    ARGS = parser.parse_args()
    ARGS.engine = os.path.abspath(ARGS.engine)
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    report = {}
    for name in ARGS.phases or [p for p in PHASES if p != "reel"]:
        started = time.time()
        report[name] = PHASES[name]()
        report[name]["_dureePhaseS"] = round(time.time() - started, 1)
        print(json.dumps({name: report[name]}, ensure_ascii=False))
        sys.stdout.flush()
    if ARGS.output:
        with open(ARGS.output, "w") as handle:
            json.dump(report, handle, ensure_ascii=False, indent=1)


if __name__ == "__main__":
    main()
