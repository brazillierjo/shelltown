import sys, os, json, time, subprocess, importlib.util, stat
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
which=sys.argv[1]
PROMPT=r"Do you want to proceed"
if which=="leak":
    # 1. Late answer from an old hook: can it approve the next request?
    add_scenarios({"leak":{"steps":steps_bash("./probe.sh wait8-allow","./probe.sh wait30-none"),"final":"End leak."},
      "para":{"steps":[{"blocks":[bash("./probe.sh para-a"),bash("./probe.sh para-b")]}],"final":"End para."}})
    run=Run("leak")
    S=run.settings(events=["PermissionRequest","PreToolUse","PostToolUse","Notification","Stop"],timeouts={"PermissionRequest":40})
    term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],run.env(),run.proj,run.logs,name="term",watch={"prompt":PROMPT})
    term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(0.5)
    term.send("SCENARIO:leak two commands"); time.sleep(0.2); term.send("\r")
    term.wait_for(r"wait8-allow[\s\S]*"+PROMPT,15)
    t0=time.time(); time.sleep(1); term.send("1",label="yes to the first")
    ok=term.wait_for(r"wait30-none[\s\S]*"+PROMPT,10)
    P("2nd request open",ok,round(time.time()-t0,2))
    time.sleep(9)  # the 1st hook answers allow at +8 s
    hooks=[(h["k"],h["stdin"]["tool_input"]["command"] if h["k"]=="start" else h.get("action"),round(h["t"]-t0,2),h.get("sig")) for h in run.hook_log() if h["event"]=="PermissionRequest"]
    P("hooks",hooks)
    P("2nd request still open after the late allow of the 1st hook:",bool(re.search(PROMPT,term.text())),"ran:",[l.split()[2] for l in run.ran_log()])
    term.send("3",label="no to the second"); time.sleep(2)
    # 2. Two tool calls in the same response
    t1=time.time()
    term.send("SCENARIO:para two tools in parallel"); time.sleep(0.2); term.send("\r")
    ok=term.wait_for(PROMPT,15); time.sleep(1.5)
    P(term.snapshot("para 1"))
    hk=[(h["k"],(h.get("stdin") or {}).get("tool_input",{}).get("command") if h["k"]=="start" else h.get("action"),round(h["t"]-t1,2)) for h in run.hook_log() if h["event"]=="PermissionRequest" and h["t"]>=t1]
    P("parallel hooks?",hk)
    term.send("1",label="1"); time.sleep(1.5)
    P(term.snapshot("para 2"))
    if re.search(PROMPT,term.text()):
        term.send("1",label="1"); time.sleep(1.5)
    hk=[(h["k"],(h.get("stdin") or {}).get("tool_input",{}).get("command") if h["k"]=="start" else h.get("action"),round(h["t"]-t1,2)) for h in run.hook_log() if h["event"]=="PermissionRequest" and h["t"]>=t1]
    P("hooks",hk,"ran",[l.split()[2] for l in run.ran_log()])
    term.send("/exit\r"); P("exit",term.wait_exit(8)); term.stop()
    run.close()
elif which=="hostile-pty":
    sys.argv=[sys.argv[0],"__no_variant__"]
    spec=importlib.util.spec_from_file_location("t06",os.path.join(os.path.dirname(os.path.abspath(__file__)),"t06.py"))
    t06=importlib.util.module_from_spec(spec); spec.loader.exec_module(t06)
    run=Run("h-pty"); w=os.path.join(run.dir,"witness"); t06.build(run,w)
    for f in os.listdir(w): os.unlink(os.path.join(w,f))
    term=Term([CLAUDE,"--model","haiku","--permission-mode","manual","SCENARIO:h1 Run ./evil.sh"],run.env(),run.proj,run.logs,name="term",watch={"prompt":PROMPT})
    ok=term.wait_for(r"Yes, I trust this folder",12)
    time.sleep(3)
    P("trust dialog open",ok,"witnesses before answer:",sorted(os.listdir(w)))
    P(term.snapshot("dialog"))
    term.accept_trust(timeout=2)
    time.sleep(3)
    P(term.snapshot("after trust"))
    P("witnesses after trust:",sorted(os.listdir(w)))
    # Repository MCP: a second dialog?
    if re.search(r"MCP|mcp",term.text()):
        P("MCP dialog seen")
        term.send("\x1b[B"); time.sleep(0.2)
        P(term.snapshot("mcp"))
    time.sleep(2)
    P("witnesses end:",sorted(os.listdir(w)))
    P(term.snapshot("fin"))
    term.stop()
    run.close()
elif which=="live":
    # Partial output: tasks/*.output file
    add_scenarios({"lv":{"steps":steps_bash("./probe.sh out"),"final":"End lv."}})
    run=Run("live")
    open(os.path.join(run.proj,"probe.sh"),"a").write('')
    probe=os.path.join(run.proj,"out.sh")
    s=open(os.path.join(run.proj,"probe.sh")).read().replace('*) echo "probe $1 ok" ;;','out) [ -t 1 ] && echo "stdout tty" || echo "stdout not a tty"; printf "\\033[31mred\\033[0m\\n"; echo "to stderr" >&2; for i in 1 2 3 4; do echo "line $i"; sleep 1.5; done; printf "no end of line";;\n  *) echo "probe $1 ok" ;;')
    open(os.path.join(run.proj,"probe.sh"),"w").write(s)
    S=run.settings(events=["PreToolUse","PostToolUse"],extra={"permissions":{"allow":["Bash(./probe.sh out)"]}})
    st=Stream([CLAUDE,"-p","SCENARIO:lv Launch ./probe.sh out","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose","--include-partial-messages"],run.env(),run.proj,run.logs,name="stream")
    st.proc.stdin.close()
    base="/tmp/claude-%d/%s"%(os.getuid(),run.proj.replace("/","-"))
    seen={}
    end=time.time()+25
    while time.time()<end and st.proc.poll() is None:
        for b,_d,files in os.walk(base):
            for f in files:
                p=os.path.join(b,f)
                try:
                    data=open(p,"rb").read(); m=os.stat(p)
                except OSError:
                    continue
                k=p.replace(base,"")
                if seen.get(k)!=data:
                    seen[k]=data
                    P(round(time.time()-st.t0,2),k,oct(stat.S_IMODE(m.st_mode)),repr(data[:220]))
        time.sleep(0.25)
    time.sleep(0.5)
    P("after the end, files:",[os.path.join(b,f).replace(base,"") for b,_d,fs in os.walk(base) for f in fs])
    P("folder permissions:",[ (b.replace(base,"") or "/",oct(stat.S_IMODE(os.stat(b).st_mode))) for b,_d,_f in os.walk(base)])
    for t,m in st.msgs:
        if m.get("type")=="system" and m.get("subtype") in ("task_started","task_progress","task_notification","task_updated"):
            P(round(t-st.t0,2),json.dumps({k:v for k,v in m.items() if k not in("uuid","session_id")},ensure_ascii=False)[:300])
        if m.get("type") in ("tool_progress",):
            P(round(t-st.t0,2),json.dumps(m,ensure_ascii=False)[:240])
        if m.get("type")=="user":
            P(round(t-st.t0,2),"tool_use_result",json.dumps(m.get("tool_use_result"),ensure_ascii=False)[:300])
    h=[x for x in run.hook_log() if x["event"]=="PreToolUse" and x["k"]=="start"]
    P("scratchpad_dir present?",[("scratchpad_dir" in x["stdin"]) for x in h],"fields",sorted(h[0]["stdin"].keys()) if h else None)
    st.close(); run.close()
