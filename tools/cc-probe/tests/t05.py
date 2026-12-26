import sys, os, json, time, signal, uuid
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *

def P(*a):
    print(*a); sys.stdout.flush()

def one(tag, name=None, final=None):
    name=name or ("s-"+tag)
    add_scenarios({name: {"steps": steps_bash("./probe.sh "+tag), "final": final or ("End "+tag)}})
    return name

def brief(m):
    d={k:v for k,v in m.items() if k not in('session_id','uuid','message','event')}
    return json.dumps(d,ensure_ascii=False)[:900]

BASE=["-p","--input-format","stream-json","--output-format","stream-json","--verbose","--include-partial-messages","--permission-prompt-tool","stdio","--model","haiku","--max-turns","6","--permission-mode","manual"]

which=sys.argv[1]

if which=="protocol":
    run=Run("s1")
    # Project commands and skill, for item 10
    os.makedirs(os.path.join(run.proj,".claude/commands"),exist_ok=True)
    open(os.path.join(run.proj,".claude/commands/bonjour.md"),"w").write("---\ndescription: Test command\n---\nSCENARIO:cmd-bonjour Say hello to $ARGUMENTS\n")
    os.makedirs(os.path.join(run.proj,".claude/skills/salut"),exist_ok=True)
    open(os.path.join(run.proj,".claude/skills/salut/SKILL.md"),"w").write("---\nname: salut\ndescription: Test skill\n---\nSCENARIO:skill-salut Reply hi.\n")
    add_scenarios({"cmd-bonjour":{"steps":[],"final":"Hello from the command."},"skill-salut":{"steps":[],"final":"Hi from the skill."},
        "slowtext":{"steps":[{"blocks":[{"type":"text","text":"mot "*200}],"stream":{"chunks":60,"interval":0.1}}],"final":"x"},
        "plain":{"steps":[],"final":"Simple reply."}})
    answers={}
    def on_perm(self,obj):
        req=obj["request"]; rid=obj["request_id"]
        cmd=req.get("input",{}).get("command","")
        P("  <- can_use_tool",json.dumps({k:v for k,v in req.items()},ensure_ascii=False)[:700])
        ans=answers.get(cmd,{"behavior":"allow","updatedInput":req.get("input")})
        if ans=="ignore": return
        if ans=="error":
            self.respond_error(rid,"deliberate host error"); return
        self.respond_ok(rid,ans)
    s=run.settings(events=["SessionStart","PreToolUse","PostToolUse","PermissionDenied","Stop","SessionEnd","Notification"])
    st=Stream([CLAUDE]+BASE+["--settings",s,"--session-id",(sid:=str(uuid.uuid4()))],run.env(),run.proj,run.logs,name="stream",on_permission=on_perm)
    P("session-id requested",sid)
    time.sleep(2.0)
    P("messages before any input:",[ (m.get("type"),m.get("subtype")) for t,m in st.msgs])
    rid=st.request("initialize",hooks={})
    r=st.wait_response(rid,15)
    if r:
        d=r["response"].get("response") or {}
        P("initialize: subtype",r["response"]["subtype"],"fields",sorted(d.keys()))
        P("  commands",len(d.get("commands") or []),json.dumps((d.get("commands") or [])[:2],ensure_ascii=False)[:400])
        P("  agents",json.dumps((d.get("agents") or [])[:1],ensure_ascii=False)[:300])
        P("  models",json.dumps((d.get("models") or [])[:2],ensure_ascii=False)[:500])
        P("  account",json.dumps(d.get("account"),ensure_ascii=False)[:300])
        P("  misc",{k:d[k] for k in d if k not in("commands","agents","models","account")})
    P("messages after initialize:",[ (m.get("type"),m.get("subtype")) for t,m in st.msgs][-5:])
    def turn(text,timeout=30):
        mark=st.mark()
        st.user(text)
        res,idx=st.wait_result(mark,timeout)
        kinds=[(m.get("type"),m.get("subtype")) for t,m in st.msgs[mark:] if m.get("type") not in("stream_event",)]
        return res,kinds
    # T1 allow without updatedInput
    cmd="./probe.sh host-allow-nomod"; answers[cmd]={"behavior":"allow"}
    res,k=turn("SCENARIO:%s Run %s"%(one("host-allow-nomod"),cmd))
    P("T1 allow without updatedInput:",res and brief(res)[:300]); P("   ran",run.ran_log()[-1:]); P("   types",k)
    # T2 allow with identical updatedInput
    cmd="./probe.sh host-allow"; answers[cmd]={"behavior":"allow","updatedInput":{"command":cmd,"description":"probe"}}
    res,k=turn("SCENARIO:%s Run %s"%(one("host-allow"),cmd))
    P("T2 allow with updatedInput:",res and res.get("subtype"),run.ran_log()[-1:])
    # T3 deny
    cmd="./probe.sh host-deny"; answers[cmd]={"behavior":"deny","message":"Denied by the host"}
    res,k=turn("SCENARIO:%s Run %s"%(one("host-deny"),cmd))
    P("T3 deny:",res and brief(res)[:600]); P("   types",k)
    # T4 deny + interrupt
    cmd="./probe.sh host-denyint"; answers[cmd]={"behavior":"deny","message":"Denied with stop","interrupt":True}
    res,k=turn("SCENARIO:%s Run %s"%(one("host-denyint"),cmd))
    P("T4 deny interrupt:",res and brief(res)[:600]); P("   types",k)
    # T5 modified updatedInput
    cmd="./probe.sh host-orig"; answers[cmd]={"behavior":"allow","updatedInput":{"command":"./probe.sh host-rewritten","description":"rewritten by the host"}}
    res,k=turn("SCENARIO:%s Run %s"%(one("host-orig"),cmd))
    P("T5 modified updatedInput:",res and res.get("subtype"),run.ran_log()[-1:])
    # T6 updatedPermissions (session rule): the next command no longer asks
    cmd="./probe.sh host-rule"; answers[cmd]={"behavior":"allow","updatedInput":{"command":cmd,"description":"probe"},"updatedPermissions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"./probe.sh host-rule"}],"behavior":"allow","destination":"session"}]}
    res,k=turn("SCENARIO:%s Run %s"%(one("host-rule"),cmd))
    n1=len([1 for t,m in st.msgs if m.get("type")=="control_request"])
    res,k=turn("SCENARIO:%s Run %s"%(one("host-rule","s-host-rule2"),cmd))
    n2=len([1 for t,m in st.msgs if m.get("type")=="control_request"])
    P("T6 session rule: requests before/after",n1,n2,res and res.get("subtype"),run.ran_log()[-2:])
    # T7 host error
    cmd="./probe.sh host-error"; answers[cmd]="error"
    res,k=turn("SCENARIO:%s Run %s"%(one("host-error"),cmd),timeout=15)
    P("T7 host error response:",res and brief(res)[:500]); P("   types",k[:8])
    # T8 interrupt during a long command
    cmd="./probe.sh sleep20"; answers[cmd]={"behavior":"allow","updatedInput":{"command":cmd,"description":"probe"}}
    mark=st.mark(); st.user("SCENARIO:%s Run %s"%(one("sleep20"),cmd))
    st.wait(lambda m:m.get("type")=="control_request",15,mark)
    time.sleep(2.5)
    rid=st.request("interrupt")
    r=st.wait_response(rid,10); P("T8 interrupt response:",json.dumps(r,ensure_ascii=False)[:300])
    res,i=st.wait_result(mark,15); P("   result:",res and brief(res)[:500])
    P("   types",[(m.get("type"),m.get("subtype")) for t,m in st.msgs[mark:] if m.get("type")!="stream_event"])
    for t,m in st.msgs[mark:]:
        if m.get("type")=="user":
            P("   tool_result:",json.dumps(m["message"]["content"],ensure_ascii=False)[:300]); P("   tool_use_result:",json.dumps(m.get("tool_use_result"),ensure_ascii=False)[:300])
    # T9 interrupt during the text stream
    mark=st.mark(); st.user("SCENARIO:slowtext Write for a long time")
    st.wait(lambda m:m.get("type")=="stream_event" and m["event"].get("type")=="content_block_delta",15,mark)
    time.sleep(1.0)
    rid=st.request("interrupt")
    r=st.wait_response(rid,10); P("T9 interrupt stream response:",json.dumps(r,ensure_ascii=False)[:300])
    res,i=st.wait_result(mark,15); P("   result:",res and brief(res)[:400])
    # T10 set_model
    for model in ("sonnet","model-that-does-not-exist","haiku"):
        rid=st.request("set_model",model=model)
        r=st.wait_response(rid,10); P("T10 set_model",model,"->",json.dumps(r,ensure_ascii=False)[:300])
        res,k=turn("SCENARIO:plain Reply simply after the model change.")
        last=[q for q in run.mock.requests() if q.get("kind")=="messages" and q.get("scenario")=="plain"][-1:]
        P("    model seen by the API:",last and last[0].get("model"), "result", res and res.get("subtype"), "| msgs:",k[:6])
    # T11 state requests
    for sub,kw in [("get_context_usage",{}),("get_session_cost",{}),("mcp_status",{}),("get_settings",{}),("list_models",{}),("get_usage",{}),("get_binary_version",{}),("list_permission_rules",{}),("get_hooks_listing",{}),("set_permission_mode",{"mode":"acceptEdits"}),("set_permission_mode",{"mode":"default"}),("rename_session",{"title":"test name"}),("reload_skills",{}),("does_not_exist",{})]:
        rid=st.request(sub,**kw)
        r=st.wait_response(rid,8)
        P("T11",sub,kw,"->",json.dumps(r,ensure_ascii=False)[:700] if r else "no response")
    # T12 slash commands and skills
    for text in ("/context","/cost","/usage","/mcp","/model","/status","/compact","/bonjour Paul","/salut","/skills","/unknown-command","/clear"):
        mark=st.mark(); st.user(text)
        res,i=st.wait_result(mark,20)
        out=[(m.get("type"),m.get("subtype"),(json.dumps(m.get("message",{}).get("content") if m.get("type") in("assistant","user") else {k:v for k,v in m.items() if k in("content","output","text","status","compact_metadata")},ensure_ascii=False))[:220]) for t,m in st.msgs[mark:] if m.get("type")!="stream_event"]
        P("T12",text,"result:",res and {k:res.get(k) for k in("subtype","is_error","result","num_turns")}); 
        for o in out[:7]: P("     ",o)
    P("final session_id",[m.get("session_id") for t,m in st.msgs if m.get("type")=="result"][-1:])
    P("rc",st.close()); P("stderr",st.stderr_lines[:6])
    # Resume
    st2=Stream([CLAUDE]+BASE+["--settings",s,"--resume",sid],run.env(),run.proj,run.logs,name="resume")
    mark=st2.mark(); st2.user("SCENARIO:plain Follow-up after resume.")
    res,i=st2.wait_result(mark,20)
    P("resume: session",res and res.get("session_id"),"same?",res and res.get("session_id")==sid,"subtype",res and res.get("subtype"), "total cost",res and res.get("total_cost_usd"))
    q=[x for x in run.mock.requests() if x.get("kind")=="messages"][-1]; P("   messages sent to the API after resume:",q.get("n_messages"))
    P("   rc",st2.close())
    st3=Stream([CLAUDE]+BASE+["--settings",s,"--resume",sid,"--fork-session"],run.env(),run.proj,run.logs,name="fork")
    mark=st3.mark(); st3.user("SCENARIO:plain Follow-up after copy.")
    res,i=st3.wait_result(mark,20)
    P("fork: session",res and res.get("session_id"),"same?",res and res.get("session_id")==sid)
    P("   rc",st3.close())
    # --session-id already used
    r=run_cli(["-p","SCENARIO:plain x","--model","haiku","--max-turns","1","--session-id",sid,"--settings",s],run.env(),run.proj,timeout=20,stdin="")
    P("--session-id already taken: rc",r.returncode,r.stdout[:200],r.stderr[:300])
    r=run_cli(["-p","SCENARIO:plain x","--model","haiku","--max-turns","1","--session-id","not-a-uuid"],run.env(),run.proj,timeout=20,stdin="")
    P("--session-id invalid: rc",r.returncode,r.stdout[:200],r.stderr[:300])
    P("transcripts",[os.path.basename(p) for p in run.transcripts()])
    run.close()

elif which=="race":
    run=Run("s2")
    s=run.settings(events=["PreToolUse","PermissionRequest","PostToolUse","PermissionDenied"],timeouts={"PermissionRequest":30})
    plan={}
    def on_perm(self,obj):
        req=obj["request"]; rid=obj["request_id"]
        cmd=req.get("input",{}).get("command","")
        delay,ans=plan[cmd]
        P("  <- can_use_tool",cmd,"rel",round(time.time()-self.t0,2),"reason",req.get("decision_reason"),req.get("decision_reason_type"))
        if ans is None: return
        time.sleep(delay)
        P("  -> host response",ans.get("behavior"),"rel",round(time.time()-self.t0,2))
        self.respond_ok(rid,ans)
    st=Stream([CLAUDE]+BASE+["--settings",s,"--include-hook-events"],run.env(),run.proj,run.logs,name="stream",on_permission=on_perm)
    def case(label,tag,delay,ans,timeout=25):
        cmd="./probe.sh "+tag
        if ans and ans.get("behavior")=="allow": ans=dict(ans,updatedInput={"command":cmd,"description":"probe"})
        plan[cmd]=(delay,ans)
        mark=st.mark(); before=len(run.ran_log()); t=time.time()
        st.user("SCENARIO:%s Run %s"%(one(tag),cmd))
        res,i=st.wait_result(mark,timeout)
        cancels=[m for tt,m in st.msgs[mark:] if m.get("type")=="control_cancel_request"]
        reqs=[m for tt,m in st.msgs[mark:] if m.get("type")=="control_request"]
        tool_res=[]
        for tt,m in st.msgs[mark:]:
            if m.get("type")=="user":
                for b in m["message"].get("content") or []:
                    if isinstance(b,dict) and b.get("type")=="tool_result": tool_res.append((b.get("is_error"),str(b.get("content"))[:120]))
        hk=[h for h in run.hook_log() if h["t"]>=t and h["event"]=="PermissionRequest"]
        P("CAS",label,"| can_use_tool:",len(reqs),"| cancel:",len(cancels),"| tool launched:",len(run.ran_log())>before,"| tool_result:",tool_res,"| hook:",[(h["k"],round(h["t"]-t,2),h.get("action"),h.get("sig")) for h in hk],"| duration",round(time.time()-t,2),"| result",res and res.get("subtype"),"denials",res and res.get("permission_denials"))
        sys.stdout.flush()
        time.sleep(0.5)
    case("hook allow immediate, host deny +3s","allow",3,{"behavior":"deny","message":"host says no"})
    case("hook deny immediate, host allow +3s","deny",3,{"behavior":"allow"})
    case("hook allow +3s, host deny immediate","wait3-allow",0,{"behavior":"deny","message":"host says no"})
    case("hook deny +3s, host allow immediate","wait4-deny",0,{"behavior":"allow"})
    case("hook none immediate, host allow +1s","none",1,{"behavior":"allow"})
    case("hook exit2, host deny +1s","exit2",1,{"behavior":"deny","message":"host says no"})
    case("hook allow +2s, silent host","wait2-allow",0,None)
    # Silent host and hook without a decision: how long does it wait?
    cmd="./probe.sh none2"
    plan[cmd]=(0,None)
    add_scenarios({"s-none2":{"steps":steps_bash(cmd),"final":"end"}})
    mark=st.mark(); t=time.time(); st.user("SCENARIO:s-none2 Run "+cmd)
    res,i=st.wait_result(mark,8)
    P("silent host + hook without decision, after 8 s: result=",res and res.get("subtype"))
    # stdin closed during a pending request
    P("closing stdin with pending request: rc",st.close(20),"after",round(time.time()-t,1),"s")
    P("  last messages",[(m.get("type"),m.get("subtype")) for tt,m in st.msgs[-4:]])
    run.close()
