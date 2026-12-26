import sys, os, json, time, signal, subprocess, glob, stat
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
SJ=["-p","--input-format","stream-json","--output-format","stream-json","--verbose","--model","haiku","--max-turns","6","--permission-mode","manual"]
add_scenarios({
 "plain":{"steps":[],"final":"Simple reply."},
 "r1":{"steps":steps_bash("./probe.sh sleep3"),"final":"End r1."},
 "r2":{"steps":steps_bash("./probe.sh sleep5"),"final":"End r2."},
 "rule-deny":{"steps":steps_bash("./probe.sh denied"),"final":"End rule-deny."},
 "rule-ask":{"steps":steps_bash("./probe.sh asked-allow"),"final":"End rule-ask."},
 "two-allow-none":{"steps":steps_bash("./probe.sh x-allow-none"),"final":"End."},
 "two-allow-deny":{"steps":steps_bash("./probe.sh x-allow-deny"),"final":"End."},
 "second":{"steps":[],"final":"Second message processed."},
 "sterm":{"steps":steps_bash("./probe.sh sleep30"),"final":"x"},
})
which=sys.argv[1]
if which=="rules":
    # Deny and ask rules against the hook
    run=Run("rules")
    S=run.settings(events=["PermissionRequest","PreToolUse"],extra={"permissions":{"deny":["Bash(./probe.sh denied)"],"ask":["Bash(./probe.sh asked-allow)"]}})
    for name,cmd in (("rule-deny","denied"),("rule-ask","asked-allow")):
        t=time.time()
        st=Stream([CLAUDE,"-p","SCENARIO:%s Run ./probe.sh %s"%(name,cmd),"--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="stream-"+name)
        st.proc.stdin.close(); st.proc.wait(25); time.sleep(0.2)
        tr=[(b.get("is_error"),str(b.get("content"))[:150]) for tt,m in st.msgs if m.get("type")=="user" and isinstance(m["message"].get("content"),list) for b in m["message"]["content"] if b.get("type")=="tool_result"]
        P(name,"hooks:",[(h["event"],h.get("action")) for h in run.hook_log() if h["k"]=="end" and h["t"]>=t],"ran:",[l.split()[2] for l in run.ran_log()],"result:",tr)
    # Ask rule + allow hook: does it decide? (the command contains "allow" but the action comes from the script)
    # Several hooks on the same event
    run2=Run("multi")
    HL=os.path.join(HERE,"hook_logger.py")
    def cmd(action):
        return {"type":"command","command":"%s -c 'import json,sys;json.load(sys.stdin);print(json.dumps({\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":%s}}))'"%(PY,action)}
    allow='{\"behavior\":\"allow\"}'; deny='{\"behavior\":\"deny\",\"message\":\"no\"}'
    for label,hooks in (("allow+nothing",[cmd(allow),{"type":"command","command":"/usr/bin/true"}]),("allow+deny",[cmd(allow),cmd(deny)]),("deny+allow",[cmd(deny),cmd(allow)])):
        path=os.path.join(run2.dir,"s-%s.json"%label.replace("+","_"))
        json.dump({"hooks":{"PermissionRequest":[{"hooks":hooks}]}},open(path,"w"))
        before=len(run2.ran_log())
        add_scenarios({"mh":{"steps":steps_bash("./probe.sh multi"),"final":"End."}})
        st=Stream([CLAUDE,"-p","SCENARIO:mh x","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",path,"--output-format","stream-json","--verbose"],run2.env(),run2.proj,run2.logs,name="m")
        st.proc.stdin.close(); st.proc.wait(25); time.sleep(0.2)
        tr=[(b.get("is_error"),str(b.get("content"))[:100]) for tt,m in st.msgs if m.get("type")=="user" and isinstance(m["message"].get("content"),list) for b in m["message"]["content"] if b.get("type")=="tool_result"]
        P("several hooks",label,"tool launched:",len(run2.ran_log())>before,"result:",tr)
    run.close(); run2.close()
elif which=="flags":
    run=Run("flags")
    for label,args in (("stream-json without --verbose",["-p","x","--output-format","stream-json"]),("input stream-json without output stream-json",["-p","--input-format","stream-json"]),("partial without stream-json",["-p","x","--include-partial-messages"]),("permission-prompt-tool without input stream",["-p","SCENARIO:plain x","--permission-prompt-tool","stdio","--output-format","stream-json","--verbose","--model","haiku","--max-turns","1"])):
        r=run_cli(args,run.env(),run.proj,timeout=20,stdin="")
        P(label,"-> rc",r.returncode,"| out:",r.stdout[:160].replace("\n"," "),"| err:",r.stderr[:200].replace("\n"," "))
    # --replay-user-messages and lifecycle of an input
    st=Stream([CLAUDE]+SJ+["--replay-user-messages","--include-partial-messages"],run.env(),run.proj,run.logs,name="replay")
    mark=st.mark(); st.user("SCENARIO:plain with uuid",uuid_value="11111111-1111-4111-8111-111111111111")
    res,_=st.wait_result(mark,15)
    for t,m in st.msgs[mark:]:
        if m.get("type") in("user","command_lifecycle"): P(" ",json.dumps({k:v for k,v in m.items() if k!="session_id"},ensure_ascii=False)[:300])
    P(" first stream_event events:",[m["event"].get("type") for t,m in st.msgs[mark:] if m.get("type")=="stream_event"][:8])
    # Second message sent during a running turn
    S=run.settings(events=["PreToolUse"],extra={"permissions":{"allow":["Bash(./probe.sh sleep5)"]}})
    st.close()
    st=Stream([CLAUDE]+SJ+["--settings",S],run.env(),run.proj,run.logs,name="queue")
    mark=st.mark(); st.user("SCENARIO:r2 Run ./probe.sh sleep5",uuid_value="22222222-2222-4222-8222-222222222222")
    st.wait(lambda m:m.get("type")=="assistant",10,mark); time.sleep(1)
    t=time.time(); st.user("SCENARIO:second second message during the turn",uuid_value="33333333-3333-4333-8333-333333333333")
    r1,i=st.wait_result(mark,20); P(" first result after",round(time.time()-t,2),"s:",r1 and r1.get("result"),"num_turns",r1 and r1.get("num_turns"))
    r2,j=st.wait_result(i+1,10); P(" second result:",r2 and r2.get("result"))
    for tt,m in st.msgs[mark:]:
        if m.get("type") in("command_lifecycle","result") or (m.get("type")=="system" and m.get("subtype")=="init"):
            P("  ",round(tt-t,2),json.dumps({k:m.get(k) for k in("type","subtype","state","uuid","status","result")},ensure_ascii=False)[:200])
    q=[x for x in run.mock.requests() if x.get("kind")=="messages" and "second message during" in json.dumps(x)]
    P(" requests containing the 2nd message:",[(x.get("scenario"),x.get("step"),x.get("n_messages")) for x in q][:3])
    st.close()
    run.close()
elif which=="hooks2":
    run=Run("multi2")
    def cmd(action,delay=0):
        return {"type":"command","command":"%s -c 'import json,sys,time;json.load(sys.stdin);time.sleep(%s);print(json.dumps({\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":%s}}))'"%(PY,delay,action)}
    allow='{\"behavior\":\"allow\"}'; deny='{\"behavior\":\"deny\",\"message\":\"no\"}'
    add_scenarios({"mh":{"steps":steps_bash("./probe.sh multi"),"final":"End."}})
    for label,hooks in (("deny alone",[cmd(deny)]),("allow alone",[cmd(allow)]),("allow+deny simultaneous",[cmd(allow),cmd(deny)]),("deny+allow simultaneous",[cmd(deny),cmd(allow)]),("deny immediate, allow +1s",[cmd(deny),cmd(allow,1)]),("allow immediate, deny +1s",[cmd(allow),cmd(deny,1)])):
        path=os.path.join(run.dir,"s.json")
        json.dump({"hooks":{"PermissionRequest":[{"hooks":hooks}]}},open(path,"w"))
        before=len(run.ran_log()); t=time.time()
        st=Stream([CLAUDE,"-p","SCENARIO:mh x","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",path,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="m")
        st.proc.stdin.close(); st.proc.wait(25); time.sleep(0.2)
        tr=[(b.get("is_error"),str(b.get("content"))[:60]) for tt,m in st.msgs if m.get("type")=="user" and isinstance(m["message"].get("content"),list) for b in m["message"]["content"] if b.get("type")=="tool_result"]
        P(label,"-> tool launched:",len(run.ran_log())>before,"result:",tr,"duration",round(time.time()-t,2))
    run.close()
    # Ask rule and allow hook
    run=Run("ask-allow")
    S=run.settings(events=["PermissionRequest"],extra={"permissions":{"ask":["Bash(./probe.sh allow)","Bash(./probe.sh wait4-allow)"]}})
    add_scenarios({"aa":{"steps":steps_bash("./probe.sh allow"),"final":"End aa."},"ab":{"steps":steps_bash("./probe.sh wait4-allow"),"final":"End ab."}})
    st=Stream([CLAUDE,"-p","SCENARIO:aa x","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="s")
    st.proc.stdin.close(); st.proc.wait(25); time.sleep(0.2)
    tr=[(b.get("is_error"),str(b.get("content"))[:100]) for tt,m in st.msgs if m.get("type")=="user" and isinstance(m["message"].get("content"),list) for b in m["message"]["content"] if b.get("type")=="tool_result"]
    P("-p, ask rule + allow hook: tool launched",bool(run.ran_log()),"result",tr)
    n=len(run.ran_log())
    term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],run.env(),run.proj,run.logs,name="term",watch={"prompt":r"Do you want to proceed"})
    term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(0.5)
    term.send("SCENARIO:ab x"); time.sleep(0.2); term.send("\r")
    ok=term.wait_for(r"Do you want to proceed",10); t=time.time(); time.sleep(6)
    P("interactive, ask rule + allow hook +4s: request seen",ok,"still open at +6s:",bool(re.search(r"Do you want to proceed",term.text())),"tool launched:",len(run.ran_log())>n)
    term.snapshot("ask-allow")
    if re.search(r"Do you want to proceed",term.text()): term.send("1"); time.sleep(1)
    term.send("/exit\r"); term.wait_exit(8); term.stop()
    run.close()
elif which=="end":
    # Session ends: SessionEnd, sockets, list
    res={}
    for label,how in (("hup","hup"),("term","term"),("kill","kill")):
        run=Run("end-"+label)
        S=run.settings(events=["SessionStart","SessionEnd","Stop"])
        term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual","--name","end-"+label],run.env(),run.proj,run.logs,name="term")
        term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(1)
        files=glob.glob(os.path.join(run.config,"sessions","*.json"))
        if label=="hup" and files:
            P("sessions/<pid>.json:",os.path.basename(files[0]),open(files[0]).read()[:700],"permissions",oct(stat.S_IMODE(os.stat(files[0]).st_mode)))
        sid=None
        for h in run.hook_log():
            if h["event"]=="SessionStart" and h["k"]=="start": sid=h["stdin"]["session_id"]; sock=h["env"].get("CLAUDE_CODE_MESSAGING_SOCKET")
        pid=term.pid
        if how=="hup":
            os.close(term.fd)  # the terminal closes
        elif how=="term":
            os.kill(pid,signal.SIGTERM)
        else:
            os.kill(pid,signal.SIGKILL)
        time.sleep(3)
        try:
            done,_st=os.waitpid(pid,os.WNOHANG)
        except ChildProcessError:
            done=pid
        term.exit_status=0
        alive=(done==0)
        r=run_cli(["agents","--json","--all"],run.env(),run.proj,timeout=20,stdin="")
        P(json.dumps({"end":label,"process_alive":alive,"SessionEnd":[h["stdin"].get("reason") for h in run.hook_log() if h["k"]=="start" and h["event"]=="SessionEnd"],"socket_remains":bool(sock and os.path.exists(sock)),"agents":r.stdout.strip()[:160],"sessions_file":[os.path.basename(f) for f in glob.glob(os.path.join(run.config,"sessions","*.json"))]},ensure_ascii=False))
        run.close()
    # -p --resume on a live interactive session
    run=Run("two-writers")
    S=run.settings(events=["SessionStart"])
    term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],run.env(),run.proj,run.logs,name="term")
    term.accept_trust(); term.wait_for(r"manual mode on",15); time.sleep(0.5)
    term.send("SCENARIO:plain first"); time.sleep(0.2); term.send("\r"); term.wait_for(r"Simple reply",10); time.sleep(0.5)
    sid=[h["stdin"]["session_id"] for h in run.hook_log() if h["event"]=="SessionStart" and h["k"]=="start"][0]
    r=run_cli(["-p","--resume",sid,"SCENARIO:plain second from -p","--model","haiku","--max-turns","1","--output-format","json"],run.env(),run.proj,timeout=25,stdin="")
    P("-p --resume on live interactive: rc",r.returncode,"| out:",r.stdout[:220],"| err:",r.stderr[:300])
    term.send("/exit\r"); term.wait_exit(8); term.stop()
    t=run.transcripts()
    P("transcripts:",[os.path.basename(x) for x in t])
    if t:
        rows=[json.loads(l) for l in open(t[0])]
        P("uuid->parent:",[(r.get("type"),(r.get("parentUuid") or "")[:6],(r.get("uuid") or "")[:6]) for r in rows if r.get("type") in("user","assistant")][:10])
    run.close()
    # SIGTERM and SIGINT on -p during a command
    for sig in (signal.SIGTERM,signal.SIGINT):
        run=Run("sig-%d"%sig)
        S=run.settings(events=["SessionEnd","Stop","PostToolUse"],extra={"permissions":{"allow":["Bash(./probe.sh sleep30)"]}})
        st=Stream([CLAUDE,"-p","SCENARIO:sterm Run ./probe.sh sleep30","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="stream")
        st.proc.stdin.close()
        st.wait(lambda m:m.get("type")=="assistant",15)
        time.sleep(2)
        t=time.time(); st.proc.send_signal(sig)
        try: rc=st.proc.wait(15)
        except subprocess.TimeoutExpired: rc="no exit"; st.proc.kill()
        time.sleep(0.3)
        P(json.dumps({"signal":int(sig),"rc":rc,"duration":round(time.time()-t,2),"result":[(m.get("subtype"),m.get("terminal_reason")) for tt,m in st.msgs if m.get("type")=="result"],"hooks":[(h["event"],h["stdin"].get("reason")) for h in run.hook_log() if h["k"]=="start"]},ensure_ascii=False))
        run.close()
    # Transcript write delay
    run=Run("lag")
    S=run.settings(events=["PreToolUse","PostToolUse","Stop"],extra={"permissions":{"allow":["Bash(./probe.sh sleep3)"]}})
    st=Stream([CLAUDE,"-p","SCENARIO:r1 Run ./probe.sh sleep3","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S,"--output-format","stream-json","--verbose"],run.env(),run.proj,run.logs,name="stream")
    st.proc.stdin.close()
    seen={}; path=None
    end=time.time()+15
    while time.time()<end and st.proc.poll() is None:
        tr=run.transcripts()
        if tr:
            for i,l in enumerate(open(tr[0])):
                if i not in seen and l.endswith("\n"):
                    d=json.loads(l); seen[i]=(time.time(),d.get("type"),(d.get("attachment") or {}).get("type"),d.get("timestamp"))
        time.sleep(0.03)
    hk={h["event"]:h["t"] for h in run.hook_log() if h["k"]=="start"}
    t0=hk.get("PreToolUse")
    P("transcript delay relative to the PreToolUse hook (s):",[(round(v[0]-t0,3),v[1],v[2]) for k,v in sorted(seen.items()) if v[1] in("user","assistant")])
    P("PostToolUse at",round(hk.get("PostToolUse",0)-t0,3),"Stop at",round(hk.get("Stop",0)-t0,3))
    run.close()
