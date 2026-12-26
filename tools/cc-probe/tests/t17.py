"""Shelltown's MCP server given on the command line, and its four tools pre-approved (issue #90).

Real `claude` binary, fake API (no model, no quota), isolated HOME. Each MCP server is `fake_mcp.py`, which leaves a witness
file per definition (`user`, `local`, `project`, `flag`): when it starts, and when its tool is called.
- `precedence`: a `shelltown` server in the person's user, local and project scopes, and another on the command line
  (`--mcp-config`, as Shelltown gives it): which one starts, and which one a call to `mcp__shelltown__ping` reaches, with
  `--setting-sources user` (an unapproved repository) and `user,project,local` (an approved one).
- `allow`: the allow rule of the settings file passed with `--settings` (`permissions.allow`): an allowed MCP tool runs without
  a `PermissionRequest` hook (Shelltown's notch is that hook), an MCP tool without a rule asks; the server-wide form
  (`mcp__shelltown`) also matches a server named `shelltown__x`, the exact tool name does not.
- `pty`: interactive in a pseudo-terminal, as Shelltown hosts it, with the person's user, local and project `shelltown`: the
  controls without `--mcp-config` (theirs starts), then with it: only the command line's starts; without a rule the CLI's
  dialog and the hook come, with the rule in `--settings` or as Shelltown gives it (`--allowedTools`) neither does.
Re-run all three whenever the supported Claude Code version changes: Shelltown relies on this behaviour (CONTRIBUTING.md).
Usage: t17.py precedence|allow|pty
"""
import sys, os, json, time
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *

LIB = os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def P(*a):
    print(*a); sys.stdout.flush()


def call(tool):
    return [{"blocks": [{"type": "tool_use", "name": tool, "input": {}}]}]


add_scenarios({
    "mcp-ping": {"steps": call("mcp__shelltown__ping"), "final": "End mcp-ping."},
    "mcp-other": {"steps": call("mcp__shelltown__x__ping"), "final": "End mcp-other."},
})


def server(run, label):
    return {"type": "stdio", "command": PY, "args": ["-I", os.path.join(LIB, "fake_mcp.py"), os.path.join(run.dir, "witness-" + label), label]}


def scopes(run, names):
    """The person's own `shelltown` definitions: user scope and local scope in `.claude.json`, project scope in `.mcp.json`."""
    path = os.path.join(run.config, ".claude.json")
    cfg = json.load(open(path))
    if "user" in names:
        cfg["mcpServers"] = {"shelltown": server(run, "user")}
    if "other" in names:
        cfg.setdefault("mcpServers", {})["shelltown__x"] = server(run, "other")
    if "local" in names:
        cfg.setdefault("projects", {}).setdefault(run.proj, {})["mcpServers"] = {"shelltown": server(run, "local")}
    json.dump(cfg, open(path, "w"))
    if "project" in names:
        json.dump({"mcpServers": {"shelltown": server(run, "project")}}, open(os.path.join(run.proj, ".mcp.json"), "w"))
        # Approved by the person: the project's servers would load.
        json.dump({"enableAllProjectMcpServers": True}, open(os.path.join(run.config, "settings.json"), "w"))
        os.makedirs(os.path.join(run.proj, ".claude"), exist_ok=True)
        json.dump({"enableAllProjectMcpServers": True}, open(os.path.join(run.proj, ".claude", "settings.local.json"), "w"))


def witnesses(run):
    out = {}
    for name in sorted(os.listdir(run.dir)):
        if name.startswith("witness-"):
            lines = open(os.path.join(run.dir, name)).read().split("\n")
            out[name[8:]] = {"started": sum(" started " in l for l in lines), "called": sum(" call " in l for l in lines)}
    return out


def flag_config(run):
    return json.dumps({"mcpServers": {"shelltown": server(run, "flag")}})


def one(name, names, sources, allow, scenario="mcp-ping", flag=True):
    run = Run("t17-" + name)
    scopes(run, names)
    extra = {"permissions": {"allow": allow}} if allow else None
    settings = run.settings(events=["PreToolUse", "PermissionRequest"], extra=extra)
    args = [CLAUDE, "-p", "SCENARIO:%s call the tool" % scenario, "--model", "haiku", "--max-turns", "4", "--permission-mode", "manual",
            "--output-format", "stream-json", "--verbose", "--settings", settings, "--setting-sources", sources]
    if flag:
        args += ["--mcp-config", flag_config(run)]
    st = Stream(args, run.env(), run.proj, run.logs, name="stream")
    st.proc.stdin.close()
    try:
        st.proc.wait(45)
    except subprocess.TimeoutExpired:
        st.proc.kill()
    time.sleep(0.5)
    init = next((m for _t, m in st.msgs if m.get("subtype") == "init"), {})
    result = next((m for _t, m in st.msgs if m.get("type") == "result"), {})
    reqs = [q for q in run.mock.requests() if q.get("kind") == "messages"]
    tools = sorted({t for q in reqs for t in (q.get("tool_names") or []) if t.startswith("mcp__")})
    events = [h["event"] for h in run.hook_log() if h.get("k") == "start"]
    row = {
        "variant": name,
        "sources": sources,
        "allow": allow,
        "init_mcp": [(s.get("name"), s.get("status")) for s in init.get("mcp_servers", [])],
        "mcp_tools_sent": tools,
        "witnesses": witnesses(run),
        "PermissionRequest": events.count("PermissionRequest"),
        "PreToolUse": events.count("PreToolUse"),
        "denials": len(result.get("permission_denials") or []),
        "result": str(result.get("result"))[:60],
    }
    P(json.dumps(row, ensure_ascii=False))
    run.close()
    return row


which = sys.argv[1]
if which == "precedence":
    rule = ["mcp__shelltown__ping"]
    # Without the command line's definition, each of the person's own would start (the controls).
    one("user-alone", ["user"], "user", rule, flag=False)
    one("all-alone-sources-all", ["user", "local", "project"], "user,project,local", rule, flag=False)
    one("user-project-alone-sources-all", ["user", "project"], "user,project,local", rule, flag=False)
    one("user+flag", ["user"], "user", rule)
    one("all+flag-sources-user", ["user", "local", "project"], "user", rule)
    one("all+flag-sources-all", ["user", "local", "project"], "user,project,local", rule)
elif which == "allow":
    one("no-rule", [], "user", None)
    one("exact-rule", [], "user", ["mcp__shelltown__ping"])
    one("server-wide-rule-other-server", ["other"], "user", ["mcp__shelltown"], scenario="mcp-other")
    one("exact-rule-other-server", ["other"], "user", ["mcp__shelltown__ping"], scenario="mcp-other")
elif which == "pty":
    def pty(name, rule, names, sources, flag=True):
        """Interactive, as Shelltown hosts it: the person's own `shelltown` in `names` scopes, the command line's (`flag`), and
        the rule given in the settings file (`settings`), on the command line as Shelltown gives it (`flag`: one comma-separated
        value before `--mcp-config`), or not at all (`none`, the control: the CLI's dialog and the `PermissionRequest` hook)."""
        run = Run("t17-pty-" + name)
        run.seed_config(trusted=[run.proj])
        scopes(run, names)
        extra = {"permissions": {"allow": ["mcp__shelltown__ping"]}} if rule == "settings" else None
        settings = run.settings(events=["PreToolUse", "PermissionRequest", "Stop"], extra=extra)
        argv = [CLAUDE, "--settings", settings, "--model", "haiku", "--permission-mode", "manual", "--setting-sources", sources]
        if rule == "flag":
            argv += ["--allowedTools", "mcp__shelltown__other,mcp__shelltown__ping"]
        if flag:
            argv += ["--mcp-config", flag_config(run)]
        term = Term(argv, run.env(), run.proj, run.logs, name="term")
        term.wait_for(r"manual mode on|\? for shortcuts", 25)
        time.sleep(1.5)
        term.send("\x1b[200~SCENARIO:mcp-ping call the tool\x1b[201~", label="paste")
        time.sleep(0.5)
        term.send("\r", label="enter")
        ended = term.wait_for(r"End mcp-ping\.|Do you want to proceed", 40)
        dialog = "Do you want to proceed" in term.text()
        time.sleep(1.0)
        events = [h["event"] for h in run.hook_log() if h.get("k") == "start"]
        P(json.dumps({"variant": "pty " + name, "scopes": names, "sources": sources, "flag": flag, "rule": rule, "ended": ended,
                      "dialog_seen": dialog, "witnesses": witnesses(run), "PermissionRequest": events.count("PermissionRequest"),
                      "PreToolUse": events.count("PreToolUse")}))
        term.stop()
        run.close()

    every = ["user", "local", "project"]
    # The controls: without the command line's definition, the person's project one starts (approved), the local one wins over it.
    pty("project-alone", "settings", ["user", "project"], "user,project,local", flag=False)
    pty("all-alone", "settings", every, "user,project,local", flag=False)
    # With it, in an unapproved repository (`user`) and an approved one (`user,project,local`): only the command line's starts.
    for rule in ("none", "settings", "flag"):
        pty("all+flag-" + rule, rule, every, "user")
    pty("all+flag-sources-all", "flag", every, "user,project,local")
