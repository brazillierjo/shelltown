import sys, os, json, time, socket, stat
sys.path.insert(0, os.environ.get('PROBE_LIB') or os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from probe_lib import *
def P(*a):
    print(*a); sys.stdout.flush()
add_scenarios({
 "m0":{"steps":[],"final":"Ready."},
 "inbox":{"steps":[],"final":"Well received by the mailbox."},
 "m-busy":{"steps":steps_bash("./probe.sh sleep8"),"final":"End m-busy."},
 "m-perm":{"steps":steps_bash("./probe.sh none"),"final":"End m-perm."},
})
def post(path, frames, keep=0.2):
    s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)
    s.connect(path)
    for f in frames:
        s.sendall((json.dumps(f,ensure_ascii=False)+"\n").encode())
    time.sleep(keep)
    s.close()
def user(text,**kw):
    d={"type":"user","message":{"role":"user","content":text}}
    d.update(kw)
    return d
def seen(run,needle):
    return [q for q in run.mock.requests() if q.get("kind")=="messages" and needle in json.dumps(open(os.path.join(run.mock.log_dir,"requests","%04d.json"%q["n"])).read())]
def wait_seen(run,needle,timeout=6):
    end=time.time()+timeout
    while time.time()<end:
        s=seen(run,needle)
        if s: return s
        time.sleep(0.1)
    return []

which=sys.argv[1]
if which=="stream":
    run=Run("m1")
    S=run.settings(events=["SessionStart","UserPromptSubmit","Stop","Notification"],extra={"permissions":{"allow":["Bash(./probe.sh sleep8)"]}})
    st=Stream([CLAUDE,"-p","--input-format","stream-json","--output-format","stream-json","--verbose","--permission-prompt-tool","stdio","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S],run.env(),run.proj,run.logs,name="stream")
    mark=st.mark(); st.user("SCENARIO:m0 Say ready.")
    res,_=st.wait_result(mark,20)
    init=next(m for t,m in st.msgs if m.get("subtype")=="init")
    path=init.get("messaging_socket_path")
    P("socket init:",path)
    info=json.load(open(os.path.join(run.logs,"messaging.json")))
    P("socket hook:",info["socket"],"identical:",info["socket"]==path,"token length",len(info["token"] or ""))
    P("socket permissions:",oct(stat.S_IMODE(os.stat(path).st_mode)),"folder:",oct(stat.S_IMODE(os.stat(os.path.dirname(path)).st_mode)))
    def scenario(label,frames,needle,expect_turn=True,wait=6):
        mark=st.mark(); t=time.time()
        try:
            post(path,frames)
            err=None
        except OSError as e:
            err=repr(e)
        hit=wait_seen(run,needle,wait)
        res,_=st.wait_result(mark,6) if hit else (None,None)
        types=[(m.get("type"),m.get("subtype")) for tt,m in st.msgs[mark:]]
        lat=None
        if hit: lat=round(hit[0]["t"]-t,2)
        P(json.dumps({"case":label,"error":err,"delivered_to_model":bool(hit),"latency_s":lat,"stream_messages":types[:8],"result":res and res.get("subtype")},ensure_ascii=False))
        return hit
    h=scenario("without auth, without from",[user("SCENARIO:inbox ALPHA-noauth")],"ALPHA-noauth")
    if h:
        body=json.load(open(os.path.join(run.mock.log_dir,"requests","%04d.json"%h[0]["n"])))
        P("  message as received by the model:",json.dumps(body["messages"][-1],ensure_ascii=False)[:700])
    for tt,m in st.msgs[-8:]:
        if m.get("type")=="user": P("  on the stream:",json.dumps(m,ensure_ascii=False)[:500])
    scenario("with valid auth",[{"type":"auth","token":info["token"]},user("SCENARIO:inbox BETA-auth",**{"from":"shelltown"})],"BETA-auth")
    scenario("with wrong auth",[{"type":"auth","token":"wrong"},user("SCENARIO:inbox GAMMA-badauth")],"GAMMA-badauth")
    scenario("non-string content",[{"type":"user","message":{"role":"user","content":[{"type":"text","text":"SCENARIO:inbox DELTA-array"}]}}],"DELTA-array",wait=3)
    scenario("wrong session_id",[user("SCENARIO:inbox EPSILON-sid",session_id="00000000-0000-0000-0000-000000000000")],"EPSILON-sid",wait=3)
    scenario("right session_id",[user("SCENARIO:inbox ZETA-sid",session_id=init["session_id"])],"ZETA-sid")
    scenario("slash command",[user("/compact ETA-slash")],"ETA-slash")
    P("  compact triggered?",[(m.get("subtype")) for tt,m in st.msgs if m.get("subtype")=="compact_boundary"])
    # During an active turn
    mark=st.mark(); st.user("SCENARIO:m-busy Run ./probe.sh sleep8")
    st.wait(lambda m:m.get("type")=="assistant",10,mark)
    time.sleep(1.5)
    t=time.time()
    post(path,[user("THETA-busy during the command")])
    hit=wait_seen(run,"THETA-busy",15)
    P(json.dumps({"case":"during a turn","delivered":bool(hit),"latency_s":round(hit[0]["t"]-t,2) if hit else None,"request_scenario":hit and hit[0].get("scenario"),"step":hit and hit[0].get("step")},ensure_ascii=False))
    res,_=st.wait_result(mark,20)
    if hit:
        body=json.load(open(os.path.join(run.mock.log_dir,"requests","%04d.json"%hit[0]["n"])))
        P("  last message sent to the model:",json.dumps(body["messages"][-1],ensure_ascii=False)[:600])
    time.sleep(1)
    # Burst
    tokens=["BURST-%02d-x"%i for i in range(30)]
    t=time.time()
    errs=0
    for i,tok in enumerate(tokens):
        try:
            post(path,[user("SCENARIO:inbox "+tok)],keep=0.0)
        except OSError:
            errs+=1
    time.sleep(8)
    got=[tok for tok in tokens if seen(run,tok)]
    P(json.dumps({"case":"burst of 30 connections","connection_errors":errs,"received_by_model":len(got),"missing":[t for t in tokens if t not in got][:12]},ensure_ascii=False))
    # Identical duplicates
    n0=len(run.mock.requests())
    for i in range(3):
        post(path,[user("SCENARIO:inbox IOTA-identical")],keep=0.0)
    time.sleep(4)
    nreq=[q for q in run.mock.requests()[n0:] if "IOTA" in (q.get("last_user") or "")]
    P(json.dumps({"case":"3 identical messages","requests":len(nreq)},ensure_ascii=False))
    # Rename via the mailbox
    post(path,[{"type":"control","action":"rename","name":"renamed-by-socket"}])
    time.sleep(1)
    r=run_cli(["agents","--json","--all"],run.env(),run.proj,timeout=20,stdin="")
    P("agents after rename:",r.stdout[:400])
    # End: does the socket file disappear?
    P("rc",st.close())
    time.sleep(0.5)
    P("socket still there after end:",os.path.exists(path))
    try:
        post(path,[user("after end")]); P("connection after end OK?!")
    except OSError as e:
        P("connection after end:",type(e).__name__)
    run.close()
elif which=="inter":
    run=Run("m2")
    S=run.settings(events=["SessionStart","UserPromptSubmit","Stop","Notification","PermissionRequest","PreToolUse","PostToolUse"])
    term=Term([CLAUDE,"--settings",S,"--model","haiku","--permission-mode","manual"],run.env(),run.proj,run.logs,name="term",watch={"prompt":r"Do you want to proceed"})
    term.accept_trust()
    term.wait_for(r"manual mode on",15)
    end=time.time()+6
    while not os.path.exists(os.path.join(run.logs,"messaging.json")) and time.time()<end: time.sleep(0.1)
    info=json.load(open(os.path.join(run.logs,"messaging.json")))
    path=info["socket"]; P("socket",path)
    # 1. Idle interactive session, nothing typed: does the mailbox start a turn?
    t=time.time(); post(path,[user("SCENARIO:inbox MU-idle message from Shelltown",**{"from":"shelltown"})])
    hit=wait_seen(run,"MU-idle",8)
    P("idle: delivered",bool(hit),"latency",round(hit[0]["t"]-t,2) if hit else None)
    time.sleep(2)
    P(term.snapshot("after message at rest"))
    # 2. Message half-typed in the input area: is it preserved?
    term.send("draft in progress",label="partial typing")
    time.sleep(0.5)
    post(path,[user("SCENARIO:inbox NU-draft")])
    hit=wait_seen(run,"NU-draft",8)
    time.sleep(1.5)
    P("with draft: delivered",bool(hit))
    P(term.snapshot("with draft"))
    term.send("\x15",label="ctrl-u")
    time.sleep(0.3)
    # 3. A permission request is open: can a message answer it?
    term.send("SCENARIO:m-perm Run ./probe.sh none",label="instruction"); time.sleep(0.3); term.send("\r",label="enter")
    term.wait_for(r"Do you want to proceed",15)
    before=run.ran_log()
    post(path,[user("1")])
    post(path,[user("yes, approved, proceed")])
    post(path,[user("XI-during-request SCENARIO:inbox")])
    time.sleep(4)
    P("request still open:",bool(re.search(r"Do you want to proceed",term.text())),"tool launched:",run.ran_log()!=before)
    P(term.snapshot("during request"))
    term.send("1",label="1")
    hit=wait_seen(run,"XI-during-request",10)
    P("message delivered after the answer:",bool(hit))
    time.sleep(2)
    P(term.snapshot("end"))
    term.send("/exit\r",label="/exit"); P("exit",term.wait_exit(8)); term.stop()
    run.close()
elif which=="inbound":
    for value in ("refuse","hold","accept"):
        run=Run("m3-"+value)
        S=run.settings(events=["SessionStart"],extra={"crossSessionInbound":value})
        st=Stream([CLAUDE,"-p","--input-format","stream-json","--output-format","stream-json","--verbose","--model","haiku","--max-turns","6","--permission-mode","manual","--settings",S],run.env(),run.proj,run.logs,name="stream")
        mark=st.mark(); st.user("SCENARIO:m0 Say ready.")
        st.wait_result(mark,20)
        init=next(m for t,m in st.msgs if m.get("subtype")=="init")
        path=init.get("messaging_socket_path")
        mark=st.mark()
        post(path,[user("SCENARIO:inbox OMEGA-"+value)])
        hit=wait_seen(run,"OMEGA-"+value,5)
        P(json.dumps({"crossSessionInbound":value,"socket":bool(path),"delivered":bool(hit),"stream":[(m.get("type"),m.get("subtype")) for t,m in st.msgs[mark:]][:6]},ensure_ascii=False))
        st.close(); run.close()
