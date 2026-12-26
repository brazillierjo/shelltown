import sys, os, json, time
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
ASK={"questions":[{"question":"Which color?","header":"Color","options":[{"label":"Red","description":"The red"},{"label":"Blue","description":"The blue"}],"multiSelect":False}]}
add_scenarios({
 "q1":{"steps":[{"blocks":[{"type":"tool_use","name":"AskUserQuestion","input":ASK}]}],"final":"Thanks."},
 "n1":{"steps":steps_bash("./probe.sh none"),"final":"End n1."},
 "pn":{"steps":steps_bash("./probe.sh allow","./probe.sh none"),"final":"End pn."},
 "plan":{"steps":[{"blocks":[{"type":"tool_use","name":"ExitPlanMode","input":{"plan":"Single step."}}]}],"final":"End plan."},
 "plain":{"steps":[],"final":"Simple reply."},
})
which=sys.argv[1]
if which=="stream":
    run=Run("q-stream")
    S=run.settings(events=["PreToolUse","PermissionRequest","PostToolUse","Notification"],timeouts={"PermissionRequest":30})
    answers=[]
    def on_perm(self,obj):
        req=obj["request"]; answers.append(obj)
        P("  <- can_use_tool",json.dumps({k:req[k] for k in req if k!="permission_suggestions"},ensure_ascii=False)[:600])
        if req["tool_name"]=="AskUserQuestion":
            u=dict(req["input"]); u["answers"]={"Which color?":"Blue"}
            self.respond_ok(obj["request_id"],{"behavior":"allow","updatedInput":u})
        elif req["tool_name"]=="ExitPlanMode":
            self.respond_ok(obj["request_id"],{"behavior":"allow","updatedInput":req["input"]})
        else:
            time.sleep(8)
            self.respond_ok(obj["request_id"],{"behavior":"allow"})
    env=run.env(CLAUDE_CODE_ENABLE_ASK_USER_QUESTION_TOOL="1")
    st=Stream([CLAUDE,"-p","--input-format","stream-json","--output-format","stream-json","--verbose","--permission-prompt-tool","stdio","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S],env,run.proj,run.logs,name="stream",on_permission=on_perm)
    mark=st.mark(); st.user("SCENARIO:q1 Ask a question.")
    res,_=st.wait_result(mark,25)
    init=next(m for t,m in st.msgs if m.get("subtype")=="init")
    P("AskUserQuestion in init (with variable):","AskUserQuestion" in init["tools"], "ExitPlanMode:", "ExitPlanMode" in init["tools"])
    for t,m in st.msgs[mark:]:
        if m.get("type")=="user": P("  tool result:",json.dumps(m["message"]["content"],ensure_ascii=False)[:400]); P("  tool_use_result:",json.dumps(m.get("tool_use_result"),ensure_ascii=False)[:400])
    P("hooks:",[(h["k"],h["event"],(h.get("stdin") or {}).get("tool_name")) for h in run.hook_log() if h["k"]=="start"])
    # Notification in host mode: host silent for 8 s
    mark=st.mark(); t0=time.time(); st.user("SCENARIO:n1 Run ./probe.sh none")
    res,_=st.wait_result(mark,25)
    P("Notification in host mode:",[(round(h["t"]-t0,2),h["stdin"].get("notification_type"),h["stdin"].get("message")) for h in run.hook_log() if h["k"]=="start" and h["event"]=="Notification"])
    st.close(); run.close()
    # Without the variable
    run=Run("q-stream2")
    st=Stream([CLAUDE,"-p","--input-format","stream-json","--output-format","stream-json","--verbose","--permission-prompt-tool","stdio","--model","haiku","--max-turns","6","--permission-mode","manual"],run.env(),run.proj,run.logs,name="stream",on_permission=on_perm)
    mark=st.mark(); st.user("SCENARIO:q1 Ask a question.")
    res,_=st.wait_result(mark,25)
    init=next(m for t,m in st.msgs if m.get("subtype")=="init")
    P("AskUserQuestion in init (without variable, stdio host):","AskUserQuestion" in init["tools"])
    for t,m in st.msgs[mark:]:
        if m.get("type")=="user": P("  tool result:",json.dumps(m["message"]["content"],ensure_ascii=False)[:300])
    st.close(); run.close()
    # -p without host, without variable
    run=Run("q-p")
    st=Stream([CLAUDE,"-p","SCENARIO:plain x","--model","haiku","--max-turns","6","--permission-mode","manual","--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="stream")
    st.proc.stdin.close(); st.proc.wait(20); time.sleep(0.2)
    init=next(m for t,m in st.msgs if m.get("subtype")=="init")
    P("AskUserQuestion in init (-p without host):","AskUserQuestion" in init["tools"])
    run.close()
    # --permission-prompts none and dontAsk, with hook
    for label,flags in (("prompts-none+host",["--permission-prompts","none","--permission-prompt-tool","stdio","--permission-mode","manual"]),("dontAsk",["--permission-mode","dontAsk"]),("manual-without-host",["--permission-mode","manual"])):
        run=Run("pn-"+label)
        S=run.settings(events=["PermissionRequest","PermissionDenied"],timeouts={"PermissionRequest":10})
        reqs=[]
        st=Stream([CLAUDE,"-p","--input-format","stream-json","--output-format","stream-json","--verbose","--model","haiku","--max-turns","6","--settings",S]+flags,run.env(),run.proj,run.logs,name="stream",on_permission=lambda self,o:reqs.append(o))
        mark=st.mark(); st.user("SCENARIO:pn Two commands")
        res,_=st.wait_result(mark,20)
        trs=[]
        for t,m in st.msgs[mark:]:
            if m.get("type")=="user":
                c=m["message"]["content"]
                if isinstance(c,list):
                    trs+= [(b.get("is_error"),str(b.get("content"))[:140]) for b in c if b.get("type")=="tool_result"]
        P(json.dumps({"variant":label,"can_use_tool":len(reqs),"hooks":[(h["event"],(h.get("stdin") or {}).get("tool_input",{}).get("command")) for h in run.hook_log() if h["k"]=="start"],"ran":[l.split()[2] for l in run.ran_log()],"tool_results":trs,"denials":[(d.get("tool_name"),d.get("tool_input",{}).get("command")) for d in (res or {}).get("permission_denials",[])],"sys":[m.get("subtype") for t,m in st.msgs[mark:] if m.get("type")=="system" and m.get("subtype") in("permission_denied",)]},ensure_ascii=False))
        st.close(); run.close()
elif which=="pty":
    run=Run("q-pty")
    S=run.settings(events=["PreToolUse","PermissionRequest","PostToolUse","Notification","Stop","SessionStart","SessionEnd","UserPromptSubmit"],timeouts={"PermissionRequest":30},extra={"statusLine":{"type":"command","command":"%s %s StatusLine %s"%(PY,os.path.join(HERE,"hook_logger.py"),run.logs)}})
    env=run.env()
    term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],env,run.proj,run.logs,name="term",watch={"question":r"Which color"})
    term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(1)
    term.send("SCENARIO:q1 Ask a question."); time.sleep(0.2); term.send("\r")
    ok=term.wait_for(r"Which color",12); time.sleep(1)
    P("question visible",ok); P(term.snapshot("question"))
    r=run_cli(["agents","--json","--all"],env,run.proj,timeout=20,stdin=""); P("agents:",r.stdout[:500])
    P("hooks:",[(h["event"],(h.get("stdin") or {}).get("tool_name")) for h in run.hook_log() if h["k"]=="start" and h["event"] in("PreToolUse","PermissionRequest","Notification")])
    time.sleep(7)
    P("after 8 s:",[(h["event"],(h.get("stdin") or {}).get("tool_name"),(h.get("stdin") or {}).get("notification_type")) for h in run.hook_log() if h["k"]=="start" and h["event"] in("PreToolUse","PermissionRequest","Notification")])
    term.send("2",label="2"); time.sleep(0.7); P(term.snapshot("after 2"))
    if re.search(r"Submit|Review your answers",term.text()):
        term.send("1",label="1"); time.sleep(0.5); term.send("\r",label="enter")
    term.wait_for(r"Thanks\.",8); time.sleep(0.7); P(term.snapshot("after answer"))
    st=[h for h in run.hook_log() if h["k"]=="start" and h["event"]=="StatusLine"]
    P("statusLine calls:",len(st)); 
    if st: P(json.dumps(st[-1]["stdin"],ensure_ascii=False)[:1800])
    term.send("/exit\r",label="/exit"); P("exit",term.wait_exit(8)); term.stop()
    se=[h for h in run.hook_log() if h["k"]=="start" and h["event"]=="SessionEnd"]
    P("SessionEnd:",[h["stdin"].get("reason") for h in se])
    run.close()
