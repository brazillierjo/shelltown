import sys, os, json, time, subprocess
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
LIB=os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
def P(*a):
    print(*a); sys.stdout.flush()
add_scenarios({
 "d-plain":{"steps":[],"final":"Hello, I am a discussion."},
 "d-web":{"steps":[{"blocks":[{"type":"tool_use","name":"WebSearch","input":{"query":"weather new york"}}]}],"final":"End search."},
 "d-fetch":{"steps":[{"blocks":[{"type":"tool_use","name":"WebFetch","input":{"url":"https://example.com/","prompt":"Summary"}}]}],"final":"End fetch."},
 "d-mcp":{"steps":[{"blocks":[{"type":"tool_use","name":"mcp__user_srv__ping","input":{}}]}],"final":"End mcp."},
})
def setup(run):
    w=os.path.join(run.dir,"witness"); os.makedirs(w,exist_ok=True)
    cfg=json.load(open(os.path.join(run.config,".claude.json")))
    cfg["mcpServers"]={"user_srv":{"type":"stdio","command":PY,"args":[os.path.join(LIB,"fake_mcp.py"),os.path.join(w,"user-mcp.txt"),"user_srv"]}}
    json.dump(cfg,open(os.path.join(run.config,".claude.json"),"w"))
    os.unlink(os.path.join(run.proj,"probe.sh"))
    return w
VAR=[
 ("default",[],"d-plain"),
 ("tools-web",["--tools","WebSearch,WebFetch"],"d-plain"),
 ("tools-empty",["--tools",""],"d-plain"),
 ("strict-mcp",["--strict-mcp-config"],"d-plain"),
 ("tools-web+strict",["--tools","WebSearch,WebFetch","--strict-mcp-config"],"d-plain"),
 ("sources-user",["--setting-sources","user"],"d-plain"),
 ("websearch-without-permission",["--tools","WebSearch,WebFetch"],"d-web"),
 ("websearch-allowed",["--tools","WebSearch,WebFetch","--allowedTools","WebSearch"],"d-web"),
 ("webfetch-allowed",["--tools","WebSearch,WebFetch","--allowedTools","WebFetch"],"d-fetch"),
 ("mcp-without-permission",["--tools","WebSearch"],"d-mcp"),
 ("mcp-allowed",["--tools","WebSearch","--allowedTools","mcp__user_srv__ping"],"d-mcp"),
]
for name,flags,scen in VAR:
    run=Run("d-"+name); w=setup(run)
    st=Stream([CLAUDE,"-p","SCENARIO:%s Free discussion."%scen,"--model","haiku","--max-turns","6","--permission-mode","manual","--output-format","stream-json","--verbose"]+flags,run.env(),run.proj,run.logs,name="stream")
    st.proc.stdin.close()
    try: st.proc.wait(45)
    except subprocess.TimeoutExpired: st.proc.kill()
    time.sleep(0.3)
    init=next((m for t,m in st.msgs if m.get("subtype")=="init"),{})
    res=next((m for t,m in st.msgs if m.get("type")=="result"),{})
    reqs=[q for q in run.mock.requests() if q.get("kind")=="messages"]
    main=[q for q in reqs if q.get("tool_names")] or reqs
    trs=[]
    for t,m in st.msgs:
        if m.get("type")=="user":
            for b in (m["message"].get("content") if isinstance(m["message"].get("content"),list) else []):
                if b.get("type")=="tool_result": trs.append((b.get("is_error"),str(b.get("content"))[:170]))
    P(json.dumps({"variant":name,"tools_init":init.get("tools"),"tools_api":(main[0].get("tool_names") if main else None),"mcp":[(s["name"],s["status"],s.get("source")) for s in init.get("mcp_servers",[])],"n_req":len(reqs),"models":sorted({str(q.get('model')) for q in reqs}),"side":[(q.get("scenario"),q.get("max_tokens"),q.get("tool_names")) for q in reqs if (q.get("scenario") or "").startswith("side") or not q.get("tool_names")][:3],"tool_results":trs,"denials":[d.get("tool_name") for d in res.get("permission_denials") or []],"result":res.get("result"),"mcp_launched":os.path.exists(os.path.join(w,"user-mcp.txt"))},ensure_ascii=False))
    if name=="websearch-allowed":
        side=[q for q in reqs if q.get("n_messages")==1 and not q.get("scenario")=="d-web"]
        for q in reqs[:3]:
            b=json.load(open(os.path.join(run.mock.log_dir,"requests","%04d.json"%q["n"])))
            P("   request",q["n"],"scenario",q.get("scenario"),"raw tools:",json.dumps([ {k:v for k,v in t.items() if k in("type","name","max_uses")} for t in (b.get("tools") or []) if t.get("type") or t.get("name") in("WebSearch",)],ensure_ascii=False)[:300],"messages:",json.dumps(b["messages"][-1],ensure_ascii=False)[:200])
    run.close()
