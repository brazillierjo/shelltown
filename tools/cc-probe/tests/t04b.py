import sys, os, json, time, signal, socket
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
add_scenarios({
 "b1":{"steps":[{"blocks":[{"type":"text","text":"I begin."},bash("./probe.sh sleep6")]}],"final":"Done b1."},
 "b2":{"steps":steps_bash("./probe.sh wait3-allow"),"final":"Done b2 by the hook."},
 "b3":{"steps":[],"final":"Follow-up received by the mailbox."},
 "b4":{"steps":[],"final":"Resumed in the background."},
 "b5":{"steps":steps_bash("./probe.sh none"),"final":"Done b5."},
 "plain":{"steps":[],"final":"Simple reply."},
})
run=Run("bg2")
out=os.path.join(run.logs,"agents"); os.makedirs(out,exist_ok=True)
run.seed_config(trusted=[run.proj])
S=run.settings(extra={"permissions":{"allow":["Bash(./probe.sh sleep6)"]}},timeouts={"PermissionRequest":30})
env=run.env()
n=[0]
def cli(*a,timeout=30,show=600):
    r=run_cli(list(a),env,run.proj,timeout=timeout,stdin="")
    P("$ claude",*[x[:60] for x in a]); P("   rc=%d out=%s err=%s"%(r.returncode,r.stdout[:show].replace("\n"," | "),r.stderr[:300].replace("\n"," | ")))
    return r
def agents(label):
    r=run_cli(["agents","--json","--all"],env,run.proj,timeout=30,stdin="")
    n[0]+=1
    data=json.loads(r.stdout) if r.stdout.strip().startswith("[") else r.stdout
    json.dump(data,open(os.path.join(out,"%02d-%s.json"%(n[0],label)),"w"),ensure_ascii=False,indent=1)
    P("agents[%s]"%label,[{k:e.get(k) for k in e if k in("id","state","status","waitingFor","name","pid","kind")} for e in data] if isinstance(data,list) else data)
    return data
def bgid(r):
    m=re.search(r"backgrounded\s*·\s*([0-9a-f]{6,})",r.stdout); return m.group(1) if m else None
# 1. bg1 until done
r=cli("--bg","--settings",S,"--model","haiku","--permission-mode","manual","--name","pb1","SCENARIO:b1 Run ./probe.sh sleep6"); b1=bgid(r)
time.sleep(2); agents("b1-en-cours")
time.sleep(7); agents("b1-fin-tour")
time.sleep(3); agents("b1-fin-tour-3s")
P("side requests:",[(q.get("scenario"),q.get("max_tokens")) for q in run.mock.requests() if (q.get("scenario") or "").startswith("side")])
# 2. attach without a terminal
r=run_cli(["attach",b1],env,run.proj,timeout=15,stdin="")
P("attach without terminal: rc",r.returncode,r.stdout[:200],r.stderr[:300])
# 3. The mailbox of a background session
hk=[h for h in run.hook_log() if h["k"]=="start" and h["event"]=="SessionStart"]
P("env hook bg:",{k:v for k,v in hk[0]["env"].items() if k in("CLAUDE_CODE_MESSAGING_SOCKET","CLAUDE_JOB_DIR","CLAUDE_CODE_ENTRYPOINT")}, "SESSION_KIND" )
sock=hk[0]["env"].get("CLAUDE_CODE_MESSAGING_SOCKET")
s=socket.socket(socket.AF_UNIX); s.connect(sock); s.sendall((json.dumps({"type":"user","message":{"role":"user","content":"SCENARIO:b3 message via the mailbox"},"from":"shelltown"})+"\n").encode()); time.sleep(0.2); s.close()
time.sleep(4); agents("b1-apres-boite")
P("received:",[q.get("scenario") for q in run.mock.requests() if q.get("scenario")=="b3"])
# 4. Allow hook on a background session, with nobody attached
r=cli("--bg","--settings",S,"--model","haiku","--permission-mode","manual","--name","pb2","SCENARIO:b2 Run ./probe.sh wait3-allow"); b2=bgid(r)
time.sleep(1.8); agents("b2-pendant-hook")
time.sleep(4); agents("b2-apres-hook")
P("ran",run.ran_log())
# 5. bg session without a decision: blocked, then answer via a written attach
r=cli("--bg","--settings",S,"--model","haiku","--permission-mode","manual","--name","pb5","SCENARIO:b5 Run ./probe.sh none"); b5=bgid(r)
time.sleep(3); agents("b5-bloquee")
a=Term([CLAUDE,"attach",b5],env,run.proj,run.logs,name="attach-b5",rows=30,cols=100,watch={"prompt":r"Do you want to proceed"})
a.wait_for(r"Do you want to proceed",8); P("=== attach b5"); P(a.snapshot("attach-b5"))
a.send("1",label="1 via attach"); a.wait_for(r"Done b5",10); time.sleep(1); P(a.snapshot("attach-b5-fin"))
# detach cleanly: Ctrl+Z
a.send("\x1a",label="ctrl-z"); P("attach exit",a.wait_exit(5)); a.stop()
time.sleep(1); agents("b5-apres-attach")
# 6. stop then attach: does the process restart?
cli("stop",b2); time.sleep(1); agents("b2-stop")
a=Term([CLAUDE,"attach",b2],env,run.proj,run.logs,name="attach-b2",rows=30,cols=100)
time.sleep(4); P("=== attach on a stopped session"); P(a.snapshot("attach-b2"))
agents("b2-apres-attach-sur-arretee")
a.send("\x1a",label="ctrl-z"); P("attach exit",a.wait_exit(5)); a.stop()
time.sleep(0.5)
# 7. --resume on a live session
sid=[e for e in agents("avant-resume") if e.get("id")==b1][0]["sessionId"]
r=cli("--resume",sid,"--bg","--settings",S,"--model","haiku","SCENARIO:b4 resume"); 
time.sleep(3); agents("apres-resume-vivante")
# 8. -p resume of a live bg session: two writers?
r=run_cli(["-p","--resume",sid,"SCENARIO:plain in parallel","--model","haiku","--max-turns","1","--output-format","json","--settings",S],env,run.proj,timeout=25,stdin="")
P("-p --resume on live bg: rc",r.returncode,r.stdout[:300],r.stderr[:300])
# 9. End of the supervisor process: do the sessions disappear?
agents("avant-arret-superviseur")
cli("daemon","stop","--any")
time.sleep(2)
agents("apres-arret-superviseur")
P("logs:");cli("logs",b1,show=120)
# Erase everything in this test HOME
for e in agents("final"):
    if e.get("id"): cli("rm",e["id"])
agents("apres-rm")
run_cli(["daemon","stop","--any"],env,run.proj,timeout=20,stdin="")
run.close()
