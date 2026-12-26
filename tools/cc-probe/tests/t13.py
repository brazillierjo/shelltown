import sys, os, json, time, signal, subprocess, glob
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
add_scenarios({"plain":{"steps":[],"final":"Simple reply."},
 "t1":{"steps":steps_bash("./probe.sh wait20-allow"),"final":"End t1."},
 "t2":{"steps":steps_bash("./probe.sh ignoreterm"),"final":"End t2."},
 "big":{"steps":steps_bash("./probe.sh bigout"),"final":"End big."}})
which=sys.argv[1]
if which=="timeouts":
    run=Run("tmo")
    S=run.settings(events=["PermissionRequest"],timeouts={"PermissionRequest":3})
    t=time.time()
    st=Stream([CLAUDE,"-p","SCENARIO:t1 x","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="a")
    st.proc.stdin.close(); st.proc.wait(30); time.sleep(0.2)
    tr=[(b.get("is_error"),str(b.get("content"))[:80]) for tt,m in st.msgs if m.get("type")=="user" and isinstance(m["message"].get("content"),list) for b in m["message"]["content"] if b.get("type")=="tool_result"]
    P("-p, hook allow at +20 s with timeout 3 s: duration",round(time.time()-t,2),"tool launched",bool(run.ran_log()),"result",tr,"hook",[(h["k"],h.get("sig"),h.get("elapsed")) for h in run.hook_log()])
    # Hook that ignores SIGTERM
    path=os.path.join(run.dir,"ignore.sh")
    open(path,"w").write("#!/bin/sh\ntrap '' TERM\ncat >/dev/null\necho begin $$ >> %s/ign.log\nsleep 12\necho end >> %s/ign.log\nprintf '{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"allow\"}}}'\n"%(run.logs,run.logs))
    os.chmod(path,0o755)
    json.dump({"hooks":{"PermissionRequest":[{"hooks":[{"type":"command","command":path,"timeout":2}]}]}},open(os.path.join(run.dir,"s2.json"),"w"))
    t=time.time(); n=len(run.ran_log())
    st=Stream([CLAUDE,"-p","SCENARIO:t2 x","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",os.path.join(run.dir,"s2.json"),"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="b")
    st.proc.stdin.close(); st.proc.wait(30); d=round(time.time()-t,2); time.sleep(0.2)
    tr=[(b.get("is_error"),str(b.get("content"))[:80]) for tt,m in st.msgs if m.get("type")=="user" and isinstance(m["message"].get("content"),list) for b in m["message"]["content"] if b.get("type")=="tool_result"]
    P("hook that ignores SIGTERM, timeout 2 s: duration",d,"tool launched",len(run.ran_log())>n,"result",tr)
    time.sleep(1); P("  hook log just after:",open(os.path.join(run.logs,"ign.log")).read().split("\n")[:3])
    run.close()
elif which=="idle":
    run=Run("idle")
    S=run.settings(events=["Notification","Stop","SessionEnd"])
    term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],run.env(),run.proj,run.logs,name="term")
    term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(0.5)
    term.send("SCENARIO:plain x"); time.sleep(0.2); term.send("\r"); term.wait_for(r"Simple reply",10)
    t=time.time(); time.sleep(68)
    P("Notification after end of turn:",[(round(h["t"]-t,1),h["stdin"].get("notification_type"),h["stdin"].get("message")) for h in run.hook_log() if h["k"]=="start" and h["event"]=="Notification"])
    term.send("/exit\r"); term.wait_exit(8); term.stop()
    run.close()
elif which=="agents":
    run=Run("ag3"); run.seed_config(trusted=[run.proj])
    env=run.env()
    S=run.settings(events=["SessionStart"])
    r=run_cli(["--bg","--settings",S,"--model","haiku","--name","finished","SCENARIO:plain x"],env,run.proj,timeout=25,stdin="")
    bid=re.search(r"backgrounded\s*·\s*([0-9a-f]{6,})",r.stdout).group(1)
    time.sleep(4)
    other=os.path.join(run.dir,"other"); os.makedirs(other)
    a=run_cli(["agents","--json"],env,run.proj,timeout=20,stdin=""); b=run_cli(["agents","--json","--all"],env,run.proj,timeout=20,stdin="")
    c=run_cli(["agents","--json","--all","--cwd",other],env,run.proj,timeout=20,stdin="")
    P("--json:",a.stdout.replace("\n","")[:300]); P("--json --all:",b.stdout.replace("\n","")[:300]); P("--cwd other:",c.stdout.replace("\n","")[:200])
    run_cli(["stop",bid],env,run.proj,timeout=20,stdin=""); time.sleep(1)
    a=run_cli(["agents","--json"],env,run.proj,timeout=20,stdin=""); b=run_cli(["agents","--json","--all"],env,run.proj,timeout=20,stdin="")
    P("after stop, --json:",a.stdout.replace("\n","")[:300]); P("after stop, --json --all:",b.stdout.replace("\n","")[:300])
    P("jobs:",[os.path.relpath(p,run.config) for p in glob.glob(os.path.join(run.config,"jobs",bid,"*"))])
    sp=os.path.join(run.config,"jobs",bid,"state.json")
    if os.path.exists(sp): P("state.json:",open(sp).read()[:1200])
    run_cli(["rm",bid],env,run.proj,timeout=20,stdin=""); run_cli(["daemon","stop","--any"],env,run.proj,timeout=20,stdin="")
    run.close()
    # Large output: where does it go?
    run=Run("bigout")
    s=open(os.path.join(run.proj,"probe.sh")).read().replace('*) echo "probe $1 ok" ;;','bigout) /usr/bin/python3 -c "print(\'x\'*80+chr(10),end=\'\')" >/dev/null; i=0; while [ $i -lt 6000 ]; do echo "line number $i of the large test output"; i=$((i+1)); done ;;\n  *) echo "probe $1 ok" ;;')
    open(os.path.join(run.proj,"probe.sh"),"w").write(s)
    S=run.settings(events=["PostToolUse"],extra={"permissions":{"allow":["Bash(./probe.sh bigout)"]}})
    st=Stream([CLAUDE,"-p","SCENARIO:big x","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="s")
    st.proc.stdin.close(); st.proc.wait(30); time.sleep(0.3)
    for tt,m in st.msgs:
        if m.get("type")=="user":
            c=m["message"]["content"]
            P("tool_result size:",len(json.dumps(c)),"start:",json.dumps(c)[:260]); P("tool_use_result fields:",{k:(len(v) if isinstance(v,str) else v) for k,v in (m.get("tool_use_result") or {}).items()})
    pj=glob.glob(os.path.join(run.config,"projects","*"))
    for b,d,f in os.walk(pj[0]):
        for x in f:
            P(" file:",os.path.relpath(os.path.join(b,x),pj[0]),os.path.getsize(os.path.join(b,x)))
    h=[x for x in run.hook_log() if x["k"]=="start" and x["event"]=="PostToolUse"]
    if h: P("PostToolUse.tool_response:",{k:(len(v) if isinstance(v,str) else v) for k,v in h[0]["stdin"]["tool_response"].items()})
    run.close()
