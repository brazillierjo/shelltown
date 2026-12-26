import sys, os, json, time, glob, threading, collections
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *

add_scenarios({
 "t1-parent": {"steps": [
   {"blocks":[{"type":"text","text":"I look at the folder."}, bash("ls")]},
   {"blocks":[{"type":"tool_use","name":"Agent","input":{"description":"Test subagent","prompt":"SCENARIO:t1-child Run ls then ./probe.sh allow then report back.","subagent_type":"general-purpose"}}]},
   {"blocks":[bash("./probe.sh slow")]},
   {"blocks":[bash("cat missing-file.txt")]},
   {"blocks":[bash("./probe.sh none")]},
  ], "final":"Done t1."},
 "t1-child": {"steps": [
   {"blocks":[bash("ls")]},
   {"blocks":[bash("./probe.sh allow")]},
  ], "final":"Subagent report: nothing to report."},
})

PROMPT_TXT="SCENARIO:t1-parent Run these steps: ls ; a subagent ; ./probe.sh slow ; cat missing-file.txt ; ./probe.sh none. Then finish."

def scan_live(run, stop, out):
    """While the slow command runs: where can its partial output be found?"""
    while not stop.is_set():
        ran = run.ran_log()
        if any(' ran slow ' in l for l in ran):
            found = {}
            for root in (run.tmp, run.config, "/tmp/claude-%d/%s" % (os.getuid(), run.proj.replace("/", "-"))):
                for base, _d, files in os.walk(root):
                    if '/plugins/' in base: continue
                    for f in files:
                        p = os.path.join(base, f)
                        try:
                            if os.path.getsize(p) > 20_000_000: continue
                            data = open(p, 'rb').read()
                        except OSError:
                            continue
                        n = data.count(b'tick ')
                        if n:
                            found[p.replace(run.dir, '')] = n
            out.append((time.time(), found))
        time.sleep(0.7)

def summarize(run, label, scan, t0):
    c = collections.Counter()
    for h in run.hook_log():
        if h['k']=='start': c[h['event']]+=1
    print(label, 'hooks:', dict(c))
    sub=[h for h in run.hook_log() if h['k']=='start' and h['event'] in ('SubagentStart','SubagentStop')]
    for h in sub: print(' ',h['event'], json.dumps({k:v for k,v in h['stdin'].items() if k in ('agent_id','agent_type','agent_transcript_path','last_assistant_message')},ensure_ascii=False)[:300])
    perm=[h for h in run.hook_log() if h['k']=='start' and h['event']=='PermissionRequest']
    for h in perm: print('  PermissionRequest', h['stdin'].get('tool_input',{}).get('command'), 'agent_id' in h['stdin'], h['stdin'].get('agent_type'))
    print('  ran', run.ran_log())
    print('  transcripts', [p.replace(run.config,'') for p in run.transcripts()])
    if scan:
        for t,f in scan: print('  live %.1f'%(t-t0), f)

which=sys.argv[1]
if which=='p':
    run=Run('t1p')
    s=run.settings(extra={"permissions":{"allow":["Bash(./probe.sh slow)"]}})
    argv=[CLAUDE,"-p",PROMPT_TXT,"--model","haiku","--max-turns","6","--settings",s,"--permission-mode","manual","--output-format","stream-json","--verbose","--include-partial-messages","--include-hook-events"]
    st=Stream(argv,run.env(),run.proj,run.logs,name="stream")
    st.proc.stdin.close()
    stop=threading.Event(); scan=[]
    threading.Thread(target=scan_live,args=(run,stop,scan),daemon=True).start()
    t0=st.t0
    st.proc.wait(90)
    stop.set()
    time.sleep(0.5)
    summarize(run,'-p',scan,t0)
    types=collections.Counter()
    for t,m in st.msgs:
        k=m.get('type')+'/'+str(m.get('subtype') or m.get('event',{}).get('type') or '')
        types[k]+=1
    print(types)
    res=[m for t,m in st.msgs if m.get('type')=='result']
    if res:
        r=res[-1]; print({k:r.get(k) for k in ('subtype','is_error','num_turns','total_cost_usd','terminal_reason','stop_reason')}, 'denials',r.get('permission_denials'))
    print('rc',st.proc.returncode, 'stderr', st.stderr_lines[:5])
    run.close()
else:
    run=Run('t1i')
    s=run.settings(extra={"permissions":{"allow":["Bash(./probe.sh slow)"]}})
    argv=[CLAUDE,PROMPT_TXT,"--model","haiku","--settings",s,"--permission-mode","manual"]
    term=Term(argv,run.env(),run.proj,run.logs,name="term",watch={"prompt":r"Do you want to proceed","tick":r"tick \d"})
    stop=threading.Event(); scan=[]
    threading.Thread(target=scan_live,args=(run,stop,scan),daemon=True).start()
    term.accept_trust()
    t0=term.t0
    # The first expected request: ./probe.sh none, after the slow command.
    if term.wait_for(r"probe\.sh none[\s\S]*Do you want to proceed",timeout=45,label="prompt none"):
        print('prompt none seen at',round(time.time()-t0,2))
        term.snapshot('prompt-none')
        time.sleep(7.5)  # for the permission_prompt Notification
        term.send('1',label='1')
    term.wait_for(r"Done t1",timeout=20)
    time.sleep(1.5)
    stop.set()
    term.send('/exit\r',label='/exit')
    print('exit',term.wait_exit(10))
    term.stop()
    summarize(run,'interactive',scan,t0)
    print(open(term.timeline_path).read()[:1800])
    run.close()
