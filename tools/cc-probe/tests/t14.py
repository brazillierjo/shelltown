import sys, os, json, time, glob
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
add_scenarios({"w":{"steps":steps_bash("./probe.sh sleep9"),"final":"End w."},"w2":{"steps":steps_bash("./probe.sh sleep7"),"final":"End w2."}})
run=Run("watch")
S=run.settings(events=["PreToolUse","PermissionRequest","PostToolUse","Stop"],timeouts={"PermissionRequest":30})
term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],run.env(),run.proj,run.logs,name="term",watch={"prompt":r"Do you want to proceed"})
term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(0.5)
sess=glob.glob(os.path.join(run.config,"sessions","*.json"))[0]
last={}
log=[]
t0=time.time()
def sample():
    try:
        d=json.load(open(sess))
    except (OSError,ValueError):
        return
    k=(d.get("status"),d.get("waitingFor"))
    if last.get("k")!=k:
        last["k"]=k; log.append((round(time.time()-t0,2),"sessions.json",d.get("status"),d.get("waitingFor")))
    tr=run.transcripts()
    if tr:
        n=sum(1 for _ in open(tr[0]))
        if last.get("n")!=n:
            last["n"]=n
            rows=[json.loads(l) for l in open(tr[0])]
            log.append((round(time.time()-t0,2),"transcript",n,rows[-1].get("type"),(rows[-1].get("attachment") or {}).get("type")))
    base="/tmp/claude-%d/%s"%(os.getuid(),run.proj.replace("/","-"))
    outs=glob.glob(base+"/*/tasks/*.output")
    if last.get("o")!=len(outs):
        last["o"]=len(outs); log.append((round(time.time()-t0,2),"tasks/*.output",len(outs)))
term.send("SCENARIO:w x"); time.sleep(0.2); term.send("\r",label="enter")
end=time.time()+4
while time.time()<end: sample(); time.sleep(0.05)
log.append((round(time.time()-t0,2),"-> key 1 in the terminal"))
term.send("1",label="1")
end=time.time()+14
while time.time()<end: sample(); time.sleep(0.05)
for r in log: P(r)
P("hooks",[(round(h["t"]-t0,2),h["k"],h["event"]) for h in run.hook_log() if h["event"] in("PreToolUse","PermissionRequest","PostToolUse","Stop")])
t=time.time(); r=run_cli(["agents","--json","--all"],run.env(),run.proj,timeout=20,stdin=""); P("duration of an agents --json --all call: %.2f s"%(time.time()-t))
P("full sessions.json:",open(sess).read()[:800])
term.send("/exit\r"); term.wait_exit(8); term.stop(); run.close()
