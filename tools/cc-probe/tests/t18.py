"""Shelltown's MCP server given to a hosted Codex on its command line (issue #90): which `shelltown` definition Codex takes.

No account and no model: a temporary HOME and CODEX_HOME (no `auth.json` in it), and only `codex mcp get --json` and
`codex debug prompt-input`, which starts the MCP servers to render the model's input without running a turn. The person has a
`shelltown` entry in their user `config.toml` and another in a trusted project's `.codex/config.toml`, each a `fake_mcp.py`
that leaves a witness file when it starts. Shelltown's `-c` has the exact shape of `codex_session_args`
(`engine/shelltown-engine/src/mcp/cli.rs`, whose unit test pins its text), with a witness program in place of the helper.
Checks: only the command line's program starts; its command, arguments, folder, passed variables, tool lists win over the
person's; Codex reads the four per-tool approvals where Shelltown puts them, and `approve` is one of its values.
Re-run when the supported Codex version changes. Usage: PROBE_WORK=$(mktemp -d) [SHELLTOWN_MCP=<built shelltown-mcp>] python3 t18.py
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
FAKE = os.path.join(os.path.dirname(HERE), "fake_mcp.py")
CODEX = shutil.which("codex") or "/opt/homebrew/bin/codex"
WORK = os.environ.get("PROBE_WORK") or sys.exit("PROBE_WORK missing: folder created with mktemp -d")
TOOLS = ["list_settings", "change_setting", "office_status", "suggest_tour"]
results = []


def check(name, ok, detail=None):
    results.append(ok)
    print(("ok     " if ok else "FAILED ") + name + ("" if ok or detail is None else "\n       " + str(detail)[:600]))
    sys.stdout.flush()


def toml(s):
    return json.dumps(s)  # a TOML basic string for these plain paths


root = tempfile.mkdtemp(prefix="t18-", dir=WORK)
home, proj = os.path.join(root, "home"), os.path.join(root, "proj")
for d in (os.path.join(home, ".codex"), os.path.join(proj, ".codex"), os.path.join(proj, ".git")):
    os.makedirs(d)
proj = os.path.realpath(proj)


def witness(label):
    return os.path.join(root, "witness-" + label)


def server(label):
    return 'command = %s\nargs = ["-I", %s, %s, %s]\n' % (toml(sys.executable), toml(FAKE), toml(witness(label)), toml(label))


# The person's own: in their user configuration (another program, its own variables, tool list and approval), and in a trusted
# project's.
open(os.path.join(home, ".codex", "config.toml"), "w").write(
    '[projects.%s]\ntrust_level = "trusted"\n\n[mcp_servers.shelltown]\n%senv = { MARK = "person" }\nenabled_tools = ["nothing"]\n'
    '[mcp_servers.shelltown.tools.list_settings]\napproval_mode = "prompt"\n' % (toml(proj), server("user")))
open(os.path.join(proj, ".codex", "config.toml"), "w").write('[mcp_servers.shelltown]\n%senv = { MARK = "project" }\n' % server("project"))


def override(approval="approve", default="prompt", command=None):
    """`codex_session_args`, with `fake_mcp.py` (witness `cli`) for the helper, or the helper given."""
    args = ",".join(toml(a) for a in (["-I", FAKE, witness("cli"), "cli"] if command is None else []))
    tools = ",".join('%s={approval_mode="%s"}' % (t, approval if i == 0 else "approve") for i, t in enumerate(TOOLS))
    return ('mcp_servers.shelltown={command=%s,args=[%s],cwd="/",env_vars=[],enabled=true,required=false,'
            'enabled_tools=[%s],disabled_tools=[],default_tools_approval_mode="%s",tools={%s}}'
            % (toml(command or sys.executable), args, ",".join(toml(t) for t in TOOLS), default, tools))


def codex(*args):
    env = {"HOME": home, "CODEX_HOME": os.path.join(home, ".codex"), "PATH": "/usr/bin:/bin", "TERM": "dumb"}
    return subprocess.run([CODEX] + list(args), cwd=proj, env=env, capture_output=True, text=True, timeout=90)


def started():
    return sorted(n[8:] for n in os.listdir(root) if n.startswith("witness-"))


version = codex("--version").stdout.strip()
print("codex:", version)

# The controls: without Shelltown's definition, the trusted project's `shelltown` is the one Codex starts.
r = codex("debug", "prompt-input", "hello")
check("control: without the command line's definition, the person's (the trusted project's) starts", started() == ["project"], (started(), r.stderr[-300:]))
for name in os.listdir(root):
    if name.startswith("witness-"):
        os.remove(os.path.join(root, name))

# Shelltown's definition: the merged entry is the command line's.
r = codex("mcp", "get", "shelltown", "--json", "-c", override())
got = json.loads(r.stdout) if r.returncode == 0 else {}
t = got.get("transport", {})
check("mcp get: the command line's program and arguments", t.get("command") == sys.executable and t.get("args") == ["-I", FAKE, witness("cli"), "cli"], (r.returncode, r.stdout[-400:], r.stderr[-300:]))
check("mcp get: folder `/`, no variable passed through, enabled, exactly the four tools, none disabled",
      t.get("cwd") == "/" and t.get("env_vars") == [] and got.get("enabled") is True and got.get("enabled_tools") == TOOLS and got.get("disabled_tools") == [], got)
print("       the person's `env` table, merged in:", t.get("env"))

# Which program starts: the command line's only.
r = codex("debug", "prompt-input", "-c", override(), "hello")
check("prompt-input: renders without an account or a turn", r.returncode == 0, r.stderr[-400:])
check("prompt-input: only the command line's program starts, never the person's (user or project)", started() == ["cli"], started())
check("prompt-input: `enabled_tools` keeps the four only (the witness program's own `ping` is not offered)", "mcp__shelltown" not in r.stdout, r.stdout[-300:])
# With Shelltown's own helper (`SHELLTOWN_MCP`, a built `shelltown-mcp`), its four tools are offered under `mcp__shelltown`.
helper = os.environ.get("SHELLTOWN_MCP")
if helper:
    r = codex("debug", "prompt-input", "-c", override(command=helper), "hello")
    check("prompt-input with Shelltown's helper: offered to the model as `mcp__shelltown`, the person's programs still not started",
          r.returncode == 0 and "mcp__shelltown" in r.stdout and started() == ["cli"], (started(), r.stderr[-300:]))
else:
    print("       (SHELLTOWN_MCP not set: Shelltown's own helper not tried)")

# The approvals: Codex reads them exactly where Shelltown puts them (a wrong value there is refused, naming that path), and
# `approve` is one of its values.
r = codex("mcp", "get", "shelltown", "--json", "-c", override(approval="bogus"))
check("approvals: `tools.list_settings.approval_mode` is read, `approve` among its values",
      r.returncode != 0 and "mcp_servers.shelltown.tools.list_settings.approval_mode" in r.stderr and "`approve`" in r.stderr, r.stderr[-400:])
r = codex("mcp", "get", "shelltown", "--json", "-c", override(default="bogus"))
check("approvals: `default_tools_approval_mode` is read, `prompt` among its values",
      r.returncode != 0 and "mcp_servers.shelltown.default_tools_approval_mode" in r.stderr and "`prompt`" in r.stderr, r.stderr[-400:])

failed = results.count(False)
print("=== %d checks, %d failed" % (len(results), failed))
sys.exit(1 if failed else 0)
