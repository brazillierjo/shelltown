#!/usr/bin/env python3
"""A fake interactive `claude` or `codex` for the hosted-session tests (decision 0030). It behaves like the real TUIs on a
pseudo-terminal, as seen in the bench (tools/cc-probe/tests/t15.py, t16.py): alternate screen, bracketed paste, an input box,
a busy footer, a numbered dialog. No model, no network.

Environment: FAKE_CLI=claude|codex, FAKE_LOG=<file> (JSON lines of what happened and what it was written).
A message containing SLOW stays busy for 2.5 s, NEVER_ENDS stays busy until the Escape key, NEEDS_DIALOG opens a dialog instead of a turn
(NEEDS_QUESTION too, after Codex's question tool `request_user_input` in its rollout), QUIET is a turn that
writes nothing to the transcript, FINDINGS is a turn whose reply is a numbered list of two points, CRASH_AT_REST is a turn after which
the CLI exits with code 3, at rest. A pasted message beginning with `/`
is a command: no user line, no turn; `/clear` starts a new conversation identifier, as the real CLI does. FAKE_TRUST=1 opens
on a trust question that no paste answers. FAKE_SESSION_FILE=1 writes `sessions/<pid>.json` like the real CLI.
FAKE_CODEX_EARLY_ROLLOUT=1 writes the Codex rollout's first line at start, before any message. `claude --resume` of a
conversation without a transcript ends at once, like the real CLI.
"""
import json, os, re, select, signal, sys, termios, time, tty, uuid as uuidlib

# The crash test deliberately leaves a stubborn child behind after its pty closes.
KEEP_AFTER_HUP = os.environ.get("FAKE_KEEP_AFTER_HUP") == "1"
if KEEP_AFTER_HUP:
    signal.signal(signal.SIGHUP, signal.SIG_IGN)

CLI = os.environ.get("FAKE_CLI", "claude")
LOG = os.environ["FAKE_LOG"]
ARGV = sys.argv[1:]


def log(kind, **kw):
    kw.update(kind=kind, t=time.time())
    with open(LOG, "a") as f:
        f.write(json.dumps(kw) + "\n")


def arg_after(flag):
    return ARGV[ARGV.index(flag) + 1] if flag in ARGV and ARGV.index(flag) + 1 < len(ARGV) else None


if CLI == "codex" and ARGV[:1] == ["app-server"]:
    # `codex app-server` as the unarchive helper uses it (conversations never go through it): JSON lines in, JSON lines out, what
    # it was asked is logged.
    import glob, shutil
    log("app_server", argv=ARGV)

    def reply(obj):
        sys.stdout.write(json.dumps(obj) + "\n")
        sys.stdout.flush()

    for raw in sys.stdin:
        try:
            m = json.loads(raw)
        except ValueError:
            continue
        method, mid, p = m.get("method"), m.get("id"), m.get("params") or {}
        if method:
            log("rpc", method=method, params=p)
        if method == "initialize":
            reply({"id": mid, "result": {"userAgent": "fake"}})
        elif method == "thread/unarchive":
            for f in glob.glob(os.path.join(os.environ.get("HOME", ""), ".codex", "archived_sessions", "rollout-*-%s.jsonl" % p.get("threadId"))):
                day = os.path.join(os.environ.get("HOME", ""), ".codex", "sessions", "2026", "11", "01")
                os.makedirs(day, exist_ok=True)
                moved = os.path.join(day, os.path.basename(f))
                shutil.move(f, moved)
                # Codex writes the thread as it brings it back: its date moves.
                os.utime(moved, None)
            # `~/.codex/fake-unarchive-slow` holds how long the answer takes after the move (seconds).
            slow = os.path.join(os.environ.get("HOME", ""), ".codex", "fake-unarchive-slow")
            if os.path.exists(slow):
                time.sleep(float(open(slow).read().strip() or "0"))
            reply({"id": mid, "result": {"thread": {"id": p.get("threadId")}}})
    sys.exit(0)

SESSION = arg_after("--session-id") or arg_after("--resume")
if CLI == "codex" and ARGV[:1] == ["resume"]:
    SESSION = ARGV[1]
if CLI == "codex" and not SESSION:
    SESSION = str(uuidlib.uuid4())
log("start", argv=ARGV, cwd=os.getcwd(), session=SESSION, term=os.environ.get("TERM"))

CONFIG = os.environ.get("CLAUDE_CONFIG_DIR", "")
HOME = os.environ.get("HOME", "")

if CLI == "codex" and "-p" in ARGV:
    # `-p <name>` layers `~/.codex/<name>.config.toml` (codex-cli 0.167): read it with a real TOML parser, as Codex would, and log
    # the `developer_instructions` that would reach the model (or why there are none).
    try:
        import tomllib
        with open(os.path.join(HOME, ".codex", arg_after("-p") + ".config.toml"), "rb") as f:
            log("profile", developer_instructions=tomllib.load(f).get("developer_instructions"))
    except ImportError:
        log("profile", error="python3 3.11 or later is needed (tomllib)")
    except Exception as e:  # noqa: BLE001 - the test reads the reason
        log("profile", error="%s: %s" % (type(e).__name__, e))


def iso():
    t = time.time()
    return time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(t)) + ".%03dZ" % int((t % 1) * 1000)


def claude_path():
    d = os.path.join(CONFIG, "projects", re.sub(r"[^A-Za-z0-9]", "-", os.getcwd()))
    os.makedirs(d, exist_ok=True)
    return os.path.join(d, SESSION + ".jsonl")


def codex_path():
    d = os.path.join(HOME, ".codex", "sessions", time.strftime("%Y/%m/%d"))
    os.makedirs(d, exist_ok=True)
    return os.path.join(d, "rollout-%s-%s.jsonl" % (time.strftime("%Y-%m-%dT%H-%M-%S"), SESSION))


ROLLOUT = None


def write_session_file():
    """`sessions/<pid>.json`, replaced atomically: how the engine learns the conversation identifier of a process."""
    if CLI != "claude" or os.environ.get("FAKE_SESSION_FILE") != "1":
        return
    d = os.path.join(CONFIG, "sessions")
    os.makedirs(d, exist_ok=True)
    now = int(time.time() * 1000)
    doc = {"pid": os.getpid(), "sessionId": SESSION, "cwd": os.getcwd(), "startedAt": STARTED, "version": "2.1.292", "kind": "interactive",
           "entrypoint": "cli", "status": "idle", "updatedAt": now, "statusUpdatedAt": now}
    path = os.path.join(d, "%d.json" % os.getpid())
    with open(path + ".tmp", "w") as f:
        f.write(json.dumps(doc))
    os.rename(path + ".tmp", path)


STARTED = int(time.time() * 1000)
write_session_file()

if CLI == "claude" and arg_after("--resume") and not os.path.exists(claude_path()):
    # As the real CLI does: a resume of a conversation that has no transcript ends at once.
    log("no_conversation", session=SESSION)
    sys.stdout.write("No conversation found with session ID: %s\r\n" % SESSION)
    sys.stdout.flush()
    sys.exit(1)


def append_claude(role, text, n):
    with open(claude_path(), "a") as f:
        if role == "user":
            f.write(json.dumps({"type": "user", "uuid": "u-%d" % n, "timestamp": iso(), "message": {"role": "user", "content": text},
                                "origin": {"kind": "human"}, "entrypoint": "cli", "cwd": os.getcwd()}) + "\n")
        else:
            f.write(json.dumps({"type": "assistant", "uuid": "t-%d" % n, "timestamp": iso(), "entrypoint": "cli",
                                "message": {"id": "m-%d" % n, "role": "assistant", "model": "claude-haiku-4-5-20251001", "stop_reason": "end_turn",
                                            "usage": {"input_tokens": 1, "output_tokens": 1, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0},
                                            "content": [{"type": "text", "text": text}]}}) + "\n")


def append_claude_raw(obj):
    obj.setdefault("timestamp", iso())
    obj.setdefault("entrypoint", "cli")
    with open(claude_path(), "a") as f:
        f.write(json.dumps(obj) + "\n")


def assistant_step(n, k, content, stop="tool_use"):
    """One response of the model inside turn `n` (its own message id, its own usage)."""
    append_claude_raw({"type": "assistant", "uuid": "t-%d-%d" % (n, k),
                       "message": {"id": "m-%d-%d" % (n, k), "role": "assistant", "model": "claude-haiku-4-5-20251001", "stop_reason": stop,
                                   "usage": {"input_tokens": 1, "output_tokens": 1, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0},
                                   "content": content}})


def open_rollout():
    global ROLLOUT
    if ROLLOUT is None:
        ROLLOUT = codex_path()
        with open(ROLLOUT, "a") as f:
            f.write(json.dumps({"type": "session_meta", "payload": {"id": SESSION, "cwd": os.getcwd(), "timestamp": iso(), "originator": "codex_cli_rs", "base_instructions": {"text": "x" * 22000}}}) + "\n")  # the real first line is about 22 KB


def append_codex(role, text):
    open_rollout()
    with open(ROLLOUT, "a") as f:
        # A turn is bracketed like the real CLI's: `task_started`, ..., `task_complete` (or `turn_aborted` after Escape).
        def event(payload):
            f.write(json.dumps({"timestamp": iso(), "type": "event_msg", "payload": payload}) + "\n")
        if role == "user":
            event({"type": "task_started", "turn_id": "t%d" % turn})
            event({"type": "user_message", "message": text})
        elif role == "aborted":
            event({"type": "turn_aborted", "reason": "interrupted"})
        elif role == "question":
            f.write(json.dumps({"timestamp": iso(), "type": "response_item", "payload": {"type": "function_call", "name": "request_user_input", "call_id": "call_q%d" % turn, "arguments": "{}"}}) + "\n")
        else:
            event({"type": "agent_message", "message": text})
            event({"type": "task_complete", "turn_id": "t%d" % turn})


out = sys.stdout.buffer


def put(s):
    out.write(s.encode() if isinstance(s, str) else s)
    out.flush()


state = "dialog" if os.environ.get("FAKE_TRUST") == "1" else "idle"  # idle | busy | dialog
buf = ""
busy_until = 0.0
pending_reply = None
turn = 0
crash_at = None
HEIGHT = 30


def draw():
    lines = []
    if CLI == "claude":
        lines = [" ▐▛███▛█   Claude Code (fake)", "▝▜██████▀  " + os.getcwd()]
    else:
        lines = ["  >_ OpenAI Codex (fake)", "     " + os.getcwd()]
    lines += LOGLINES[-10:]
    mark = "❯" if CLI == "claude" else "›"
    if state == "dialog":
        if CLI == "claude":
            lines += ["────────────", " Bash command", " touch x", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]
        else:
            lines += ["  Would you like to run the following command?", "  $ touch x", "› 1. Yes, proceed (y)", "  2. No (esc)", "  Press enter to confirm or esc to cancel"]
    else:
        if state == "busy":
            lines += ["· Working… (1s)" if CLI == "claude" else "Working (1s • esc to interrupt)"]
        shown = buf
        if "\n" in buf:
            shown = "[Pasted text #1 +%d lines]" % buf.count("\n")
        if CLI == "claude":
            lines += ["────────────", mark + (" " + shown if shown else ""), "────────────",
                      "  ⏸ manual mode on · " + ("esc to interrupt" if state == "busy" else "? for shortcuts")]
        else:
            lines += [mark + " " + (shown if shown else "Ask Codex to do anything"), "  gpt-fake · " + os.getcwd(), "  ← for agents · ? for shortcuts"]
    put("\x1b[H\x1b[2J" + "\r\n".join(lines))


LOGLINES = []


IMAGE_PATH = re.compile(r"(^|\s)(/\S+\.(?:png|jpe?g|gif|webp))(?=\s|$)")


def with_image_markers(text):
    """Claude Code turns the path of an image file in the message into `[Image #n]`, in front of the rest."""
    found = []
    out = IMAGE_PATH.sub(lambda m: found.append(m.group(2)) or m.group(1), text)
    if not found:
        return text
    return "".join("[Image #%d]" % (i + 1) for i in range(len(found))) + out.strip()


def submit():
    global state, buf, busy_until, turn
    text = buf.strip()
    buf = ""
    if not text:
        return
    log("submit", text=text)
    if CLI == "claude":
        text = with_image_markers(text)
    if "QUIET" in text:
        # A CLI that submits without leaving any trace: no user line, no hook.
        return
    if text.startswith("/"):
        LOGLINES.append("command: " + text)
        if text == "/clear" and CLI == "claude":
            # A new conversation in the same process: a new identifier, a new transcript.
            global SESSION
            SESSION = str(uuidlib.uuid4())
            log("clear", session=SESSION)
            write_session_file()
        return
    LOGLINES.append(("❯ " if CLI == "claude" else "› ") + text.split("\n")[0])
    turn += 1
    if CLI == "claude":
        append_claude("user", text, turn)
    else:
        append_codex("user", text)
    if "NEEDS_QUESTION" in text and CLI == "codex":
        append_codex("question", "")
    if "NEEDS_DIALOG" in text or "NEEDS_QUESTION" in text:
        state = "dialog"
    else:
        state = "busy"
        busy_until = time.time() + (3600 if "NEVER_ENDS" in text else 2.5 if "SLOW" in text else 0.5)
    globals()["last_text"] = text


def finish_turn():
    global state, crash_at
    text = globals().get("last_text", "")
    # FINDINGS: a reviewer's answer, a numbered list of points (the handover tests hand them back).
    reply = "Two problems:\n\n1. The cache never expires.\n2. `get()` ignores its TTL argument." if "FINDINGS" in text else "Done."
    if "NEVER_ENDS" in text:
        # Only Escape ends this turn: interrupted, it has no reply.
        if CLI == "codex":
            append_codex("aborted", "")
        LOGLINES.append("interrupted")
        state = "idle"
        return
    if "QUIET" not in text:
        if CLI == "claude":
            append_claude("assistant", reply, turn)
        else:
            append_codex("assistant", reply)
    LOGLINES.append("⏺ Done.")
    state = "idle"
    if "CRASH_AT_REST" in text:
        # The CLI leaves on its own a moment after its turn, at rest, with an error code.
        crash_at = time.time() + 0.3


put("\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[6n\x1b[c")
fd = sys.stdin.fileno()


def window_size():
    size = os.get_terminal_size(fd)
    return size.lines, size.columns


# As Node and Bun do: SIGWINCH is handled on the next turn of the loop, and the size read then is a `resize` only if it differs
# from the last one read. Two size changes before that turn that end where they started are never seen.
winched = False
size_seen = window_size()


def on_winch(*_):
    global winched
    winched = True


signal.signal(signal.SIGWINCH, on_winch)
if CLI == "codex" and os.environ.get("FAKE_CODEX_EARLY_ROLLOUT") == "1":
    open_rollout()
old = termios.tcgetattr(fd)
tty.setraw(fd)
draw()
paste = None
rest = b""
try:
    while True:
        r, _, _ = select.select([fd], [], [], 0.05)
        if winched:
            winched = False
            if window_size() != size_seen:
                size_seen = window_size()
                log("resize", rows=size_seen[0], cols=size_seen[1])
                draw()
        if state == "busy" and time.time() >= busy_until:
            finish_turn()
            draw()
        if crash_at is not None and time.time() >= crash_at:
            log("crash")
            raise SystemExit(3)
        if not r:
            continue
        try:
            data = os.read(fd, 65536)
        except OSError:
            data = b""
        if not data:
            if KEEP_AFTER_HUP:
                log("orphan_wait")
                while True:
                    time.sleep(1)
            break
        rest += data
        changed = False
        while rest:
            if paste is not None:
                end = rest.find(b"\x1b[201~")
                if end < 0:
                    paste += rest.decode("utf-8", "replace")
                    rest = b""
                    break
                paste += rest[:end].decode("utf-8", "replace")
                rest = rest[end + 6:]
                log("paste", text=paste, state=state)
                if state == "idle":
                    buf += paste
                paste = None
                changed = True
                continue
            if rest.startswith(b"\x1b[200~"):
                paste = ""
                rest = rest[6:]
                continue
            if rest[0:1] == b"\x1b":
                m = re.match(rb"\x1b\[[0-9;?<>]*[A-Za-z~]", rest)
                if m:
                    seq = m.group(0)
                    rest = rest[len(seq):]
                    # A reply to our own queries is what the real CLI never receives from a page.
                    log("escape", seq=seq.decode("latin1"))
                    continue
                if len(rest) == 1:
                    log("key", key="esc")
                    if state == "busy" and "NEVER_ENDS" in globals().get("last_text", ""):
                        busy_until = 0.0  # the interrupted turn ends now
                    rest = b""
                    continue
                rest = rest[1:]
                continue
            ch = rest[0:1]
            rest = rest[1:]
            if ch in (b"\r", b"\n"):
                log("enter", state=state, buf=buf)
                if state == "dialog":
                    state = "busy"
                    busy_until = time.time() + 0.3
                    LOGLINES.append("dialog answered")
                elif state == "idle" and buf.endswith("\\"):
                    # As the real CLI does: backslash + Enter continues on the next line, nothing is submitted.
                    buf = buf[:-1] + "\n"
                    log("continuation")
                elif state == "idle":
                    submit()
                changed = True
            elif ch == b"\x03":
                log("key", key="ctrl-c")
                raise SystemExit(0)
            elif ch == b"\x7f":
                buf = buf[:-1]
                log("key", key="backspace")
                changed = True
            else:
                try:
                    c = ch.decode()
                except UnicodeDecodeError:
                    continue
                if c.isprintable() and state == "idle":
                    buf += c
                    log("typed", ch=c)
                    changed = True
                elif state == "dialog":
                    log("dialog_key", ch=c)
        if changed:
            draw()
finally:
    termios.tcsetattr(fd, termios.TCSADRAIN, old)
    put("\x1b[?1049l\x1b[?2004l")
