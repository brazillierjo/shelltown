import sys, os, json, time, signal
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
add_scenarios({
 "bg1": {"steps": [{"blocks":[{"type":"text","text":"I begin."},bash("./probe.sh sleep25")]}], "final":"Done bg1."},
 "bg2": {"steps": steps_bash("./probe.sh none"), "final":"Done bg2."},
 "ag-i": {"steps": steps_bash("./probe.sh none"), "final":"Done ag-i."},
 "ag-p": {"steps": steps_bash("./probe.sh none"), "final":"Done ag-p."},
 "bg3": {"steps": [], "final":"Done bg3 right away."},
})
run = Run("bg")
out = os.path.join(run.logs,"agents")
os.makedirs(out,exist_ok=True)
run.seed_config(trusted=[run.proj])
s = run.settings(extra={"permissions":{"allow":["Bash(./probe.sh sleep25)"]}})
env = run.env()
log = open(os.path.join(run.logs,"t04.log"),"a",buffering=1)
def P(*a):
    print(*a); sys.stdout.flush()
def cli(*args, timeout=40):
    r = run_cli(list(args), env, run.proj, timeout=timeout, stdin="")
    P("$ claude "+" ".join(args)[:150]); P("  rc=%d out=%s err=%s"%(r.returncode, r.stdout[:1500], r.stderr[:500]))
    return r
n=[0]
def agents(label, *extra):
    r = run_cli(["agents","--json","--all",*extra], env, run.proj, timeout=30, stdin="")
    n[0]+=1
    try:
        data=json.loads(r.stdout)
    except ValueError:
        data=r.stdout
    with open(os.path.join(out,"%02d-%s.json"%(n[0],label)),"w") as h: json.dump(data,h,ensure_ascii=False,indent=1)
    P("agents[%s] rc=%d err=%s %s"%(label,r.returncode,r.stderr[:200],json.dumps(data,ensure_ascii=False)[:1800]))
    return data

cli("daemon","status")
agents("vide")
# 1. Interactive session waiting for a permission, and -p session waiting for its host
term=Term([CLAUDE,"--settings",s,"--model","haiku","--permission-mode","manual","--name","probe-inter","SCENARIO:ag-i Run ./probe.sh none then reply."],env,run.proj,run.logs,name="inter",watch={"prompt":r"Do you want to proceed"})
P("inter prompt", term.wait_for(r"Do you want to proceed",20))
pending=[]
st=Stream([CLAUDE,"-p","--model","haiku","--max-turns","6","--settings",s,"--input-format","stream-json","--output-format","stream-json","--verbose","--permission-prompt-tool","stdio","--permission-mode","manual"],env,run.proj,run.logs,name="pstream",on_permission=lambda self,obj: pending.append(obj))
st.user("SCENARIO:ag-p Run ./probe.sh none then reply.")
m,_=st.wait(lambda m: m.get("type")=="control_request",15)
P("-p pending", bool(m))
time.sleep(0.5)
agents("inter-et-p-en-attente")
# 2. --bg session
r=cli("--bg","--settings",s,"--model","haiku","--max-turns","6","--name","probe-bg","SCENARIO:bg1 Run ./probe.sh sleep25 then reply.")
mid=re.search(r"backgrounded\s*·\s*([0-9a-f]{6,})",r.stdout)
bg=mid.group(1) if mid else None
P("bg id",bg)
time.sleep(3)
d=agents("bg-en-cours")
cli("daemon","status")
if bg:
    cli("logs",bg)
    # 3. attach in a pseudo-terminal, without ever sending a key
    before=len(run.mock.requests())
    a=Term([CLAUDE,"attach",bg],env,run.proj,run.logs,name="attach",watch={"sleep":r"sleep25","done":r"Done bg1"})
    time.sleep(4)
    P("=== attach screen +4s"); P(a.snapshot("attach4"))
    time.sleep(10)
    P("=== attach screen +14s"); P(a.snapshot("attach14"))
    agents("bg-attache")
    a.wait_for(r"Done bg1",30,label="end of bg1 seen in attach")
    time.sleep(1)
    P("=== attach screen end"); P(a.snapshot("attachfin"))
    after=[q for q in run.mock.requests()[before:] if q.get("kind")=="messages"]
    P("model requests during attach:",[(q.get("scenario"),q.get("step"),q.get("last_user","")[:80],q.get("n_messages")) for q in after])
    # Close the attach terminal: does the session survive?
    a.stop(signal.SIGHUP)
    time.sleep(1.5)
    agents("bg-apres-fermeture-attach")
    cli("logs",bg)
# 4. Background session blocked on a permission
r=cli("--bg","--settings",s,"--model","haiku","--name","probe-blocked","SCENARIO:bg2 Run ./probe.sh none then reply.")
mid=re.search(r"backgrounded\s*·\s*([0-9a-f]{6,})",r.stdout)
bg2=mid.group(1) if mid else None
time.sleep(4)
agents("bg-bloquee")
if bg2:
    cli("logs",bg2)
    # Did the hook see the request for a background session?
    P("PermissionRequest seen:",[ (h["stdin"].get("tool_input",{}).get("command"),h["stdin"].get("session_id")) for h in run.hook_log() if h["k"]=="start" and h["event"]=="PermissionRequest"])
    cli("stop",bg2)
    time.sleep(1.5)
    agents("bg-arretee-sans-processus")
    cli("logs",bg2)
    cli("rm",bg2)
    time.sleep(0.5)
    agents("bg-supprimee")
    P("transcripts:",[p.replace(run.config,"") for p in run.transcripts()])
if bg:
    cli("stop",bg)
    time.sleep(1)
    agents("bg1-arretee")
    cli("rm",bg)
# 5. Close the others, see what remains
term.send("1",label="1"); time.sleep(1)
term.send("/exit\r",label="/exit"); P("inter exit",term.wait_exit(8)); term.stop()
st.respond_ok(pending[0]["request_id"],{"behavior":"deny","message":"end of the test","toolUseID":pending[0]["request"].get("tool_use_id")}) if pending else None
st.wait_result(timeout=8)
P("-p rc",st.close())
time.sleep(1)
agents("tout-ferme")
# 6. Agent view disabled
r=run_cli(["agents","--json","--all"],run.env(CLAUDE_CODE_DISABLE_AGENT_VIEW="1"),run.proj,timeout=20,stdin="")
P("agent view off: rc",r.returncode,r.stdout[:300],r.stderr[:300])
r=run_cli(["--bg","SCENARIO:bg3 end"],run.env(CLAUDE_CODE_DISABLE_AGENT_VIEW="1"),run.proj,timeout=20,stdin="")
P("bg with agent view off: rc",r.returncode,r.stdout[:300],r.stderr[:300])
# 7. -p and --bg together
r=run_cli(["-p","--bg","SCENARIO:bg3 end","--model","haiku"],env,run.proj,timeout=20,stdin="")
P("-p --bg rc",r.returncode,r.stdout[:300],r.stderr[:300])
# 8. Clean stop of the supervisor of THIS config folder (never the real one)
cli("daemon","status")
P("daemon config: ", env["CLAUDE_CONFIG_DIR"])
cli("daemon","stop","--any")
cli("daemon","status")
run.close()
