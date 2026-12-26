import sys, os, json, time
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
add_scenarios({"smoke": {"steps": [{"blocks":[{"type":"text","text":"I start a trial."}, bash("ls")]}], "final":"Finished."}})
run = Run("smoke")
settings = run.settings()
res = run_cli(["-p","SCENARIO:smoke List the folder then reply.","--model","haiku","--max-turns","6","--settings",settings,"--output-format","json","--permission-mode","manual"], run.env(), run.proj, timeout=60)
print("rc",res.returncode)
print("stdout",res.stdout[:1500])
print("stderr",res.stderr[:800])
reqs = run.mock.requests()
print(len(reqs),"mock requests")
for r in reqs:
    print({k:r.get(k) for k in ("method","path","kind","model","stream","max_tokens","n_messages","scenario","step","stop","auth_scheme")}, len(r.get("tool_names") or []))
for h in run.hook_log():
    print(h.get("k"),h.get("event"),h.get("elapsed"))
print(run.transcripts())
run.close()
