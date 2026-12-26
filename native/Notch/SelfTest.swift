// Headless self-check: `Shelltown Notch --selftest`. Verifies the strict reader, the fingerprint (protocol vector),
// the allowlist, neutralization and the player's text. Test build only.
import AppKit
import Security

#if SHELLTOWN_TEST_BUILD

enum SelfTest {
    static var failures = 0

    static func check(_ ok: Bool, _ what: String) {
        print("\(ok ? "ok  " : "FAIL") \(what)")
        if !ok { failures += 1 }
    }

    static func run() -> Bool {
        // JSON strict.
        check((try? StrictJSON.parse(Data(#"{"a":1,"a":2}"#.utf8))) == nil, "duplicate key refused")
        check((try? StrictJSON.parse(Data(#"{"a":"\ud800"}"#.utf8))) == nil, "lone surrogate refused")
        check((try? StrictJSON.parse(Data(#"{"a":[1,2]} x"#.utf8))) == nil, "text after the value refused")
        check((try? StrictJSON.parse(Data(String(repeating: "[", count: 40).utf8))) == nil, "depth refused")
        check((try? StrictJSON.parse(Data(#"{"a":"éé😀","b":[1.5e3,-0,true,null]}"#.utf8))) != nil, "valid JSON accepted")

        // Protocol fingerprint vector (PROTOCOL.md, section 13). Rust and Swift must find this value.
        let value = "npm run build && rm -rf dist/\\u{202E}gpj.exe"
        let fields = [
            DField(path: "command", type: "string", value: value, flag: nil),
            DField(path: "description", type: "string", value: "Reconstruit le projet", flag: nil),
            DField(path: "dangerouslyDisableSandbox", type: "boolean", value: "true", flag: nil),
            DField(path: "timeout", type: "number", value: "120000", flag: nil),
        ]
        let request = DRequest(id: "prm_5f0c9a7e2b1d48c6a3e7d90b1c2f6a48", sessionId: "ses_01JC8Z9LOC", title: nil, source: "claude-local", project: nil, branch: nil, seed: 0,
                               channel: "hook", subagentId: nil, subagentType: nil, toolName: "Bash", mcpServer: nil, mcpTool: nil, cwd: "/Users/example/projets/atlas",
                               permissionMode: "manual", fields: fields, analysisClass: "risky", action: .detailView, reasons: [], originVerified: true,
                               engineFingerprint: "", requestedAt: 0, expiresAt: nil, armDelayMs: 800)
        check(DisplayModel.fingerprint(of: request) == "5bd78b81d7556546aabec05c6607ac994ab7391de9e59c27a50d8d5231d918af", "fingerprint: protocol vector")

        // Allowlist: nothing dangerous passes as simple.
        for c in ["ls", "ls -la src", "pwd", "echo bonjour", "cat README.md"] { check(SafetyNet.isSimple(c), "simple: \(c)") }
        for c in ["ls; rm -rf /", "echo $(id)", "python3 -c 1", "npm run build", "./probe.sh none", "cat ../x", "cat /etc/passwd", "cat .env", "ls | sh", "echo a > f", "git status", "ls\nrm x", "ls  -la"] {
            check(!SafetyNet.isSimple(c), "not simple: \(c.replacingOccurrences(of: "\n", with: "\\n"))")
        }

        // Neutralization verified: a hidden character that survived makes the request be refused.
        check((try? DisplayModel.ensureNeutralized(["a\u{202E}b"])) == nil, "hidden bidi refused")
        check((try? DisplayModel.ensureNeutralized(["a\u{0}b"])) == nil, "hidden NUL refused")
        check((try? DisplayModel.ensureNeutralized(["a\u{200B}b"])) == nil, "hidden zero-width space refused")
        check((try? DisplayModel.ensureNeutralized(["a\\u{202E}b", "ligne\nsuivante"])) != nil, "visible escape accepted")

        // Unknown shape: extra key, missing key, wrong type.
        let good = #"{"id":"prm_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","session":{"id":"ses_X","title":null,"source":"claude-local","projectName":"p","branch":null,"appearanceSeed":5},"channel":"hook","agent":{"subagentId":null,"subagentType":null},"tool":{"name":"Bash","displayName":null,"mcpServer":null,"mcpTool":null},"cwd":"/tmp","permissionMode":"manual","toolUseId":null,"promptId":null,"decisionReason":null,"fields":[{"path":"command","type":"string","value":"ls","flagged":null}],"analysis":{"class":"simple","action":"one_click","reasons":[]},"originVerified":true,"agentCanSynthesizeInput":null,"fingerprint":{"algo":"sha256-jcs-v1","value":"0000000000000000000000000000000000000000000000000000000000000000"},"requestedAt":1,"expiresAt":2,"armDelayMs":800}"#
        func parses(_ text: String) -> Bool { (try? StrictJSON.parse(Data(text.utf8))).flatMap { try? DisplayModel.request($0) } != nil }
        check(parses(good), "valid request accepted")
        check(!parses(good.replacingOccurrences(of: #""armDelayMs":800"#, with: #""armDelayMs":800,"surprise":1"#)), "extra key refused")
        check(!parses(good.replacingOccurrences(of: #""channel":"hook","#, with: "")), "missing key refused")
        check(!parses(good.replacingOccurrences(of: #""one_click""#, with: #""toujours""#)), "unknown action refused")
        check(!parses(good.replacingOccurrences(of: #""path":"command""#, with: #""path":"com‮mand""#)), "hidden character in a field refused")
        check(!parses(good.replacingOccurrences(of: #""type":"string","value":"ls""#, with: #""type":"object","value":"ls""#)), "unknown field type refused")

        // A command announced as simple by the engine but which is not: the helper requires the detailed view.
        if let v = try? StrictJSON.parse(Data(good.replacingOccurrences(of: #""value":"ls""#, with: #""value":"ls; id""#).utf8)), let r = try? DisplayModel.request(v) {
            check(SafetyNet.effectiveAction(r).0 == .detailView, "false \"simple\" downgraded to the detailed view")
        } else { check(false, "request to downgrade is readable") }

        // The player's text comes from any app: what `clean` lets through, the strict check of the requests accepts too.
        let hostile = "Allow\u{202E}\u{0}\u{200B}\u{2028}\u{E000}\u{00A0}all\n\u{FEFF}"
        check((try? DisplayModel.ensureNeutralized([hostile])) == nil, "player text: the raw text would be refused")
        check((try? DisplayModel.ensureNeutralized([NowPlaying.clean(hostile, max: 80)])) != nil, "player text: cleaned, nothing hidden is left")

        // What the helper launches inherits none of its descriptors (the decision channel is one of them).
        // Held at high numbers, so that they cannot be mistaken for descriptors the tool opens itself.
        var pair: [Int32] = [0, 0]
        socketpair(AF_UNIX, SOCK_STREAM, 0, &pair)
        let held = [fcntl(pair[0], F_DUPFD, 200), fcntl(pair[1], F_DUPFD, 200)]
        let seen = MediaBridge.capture("/bin/ls", ["/dev/fd"]).flatMap { String(data: $0, encoding: .utf8) }?.split(separator: "\n").map(String.init)
        check(held[0] >= 200 && seen != nil && seen?.contains(String(held[0])) == false && seen?.contains(String(held[1])) == false, "a launched tool sees none of the helper's descriptors: \(seen ?? [])")
        check(MediaBridge.capture("/usr/bin/false", []) == nil && MediaBridge.capture("/nowhere/tool", []) == nil, "a tool that fails or does not exist gives nothing")
        (pair + held).forEach { close($0) }

        // The decision panel's layout: the buttons never overlap, however long their titles (this build shows raw keys), Allow and
        // Deny keep their whole width, and the working directory is never cut.
        func panel(cwd: String, expanded: Bool, accept: String = "Allow with a rather long title") -> DecisionContentView {
            let view = DecisionContentView(seed: 1, title: "t", subtitle: "s", tool: "Tool: Bash", cwd: cwd, badge: ("b", Palette.info), fields: [], notes: [],
                                           isGesture: false, acceptTitle: accept, denyTitle: "Deny with a long title too",
                                           showsConversationButtons: true, expanded: expanded, showsDetailsToggle: true)
            view.frame = NSRect(x: 0, y: 0, width: NotchSurface.bodyWidth - 2 * NotchContentLayout.sideInset, height: expanded ? 330 : 210)
            view.layoutSubtreeIfNeeded()
            return view
        }
        let crowded = panel(cwd: "Folder: /tmp/x", expanded: false)
        let row = [crowded.acceptButton, crowded.denyButton, crowded.openButton, crowded.terminalButton, crowded.detailsButton].filter { !$0.isHidden }
        let overlap = row.enumerated().contains { i, a in row.dropFirst(i + 1).contains { $0.frame.intersects(a.frame) } }
        check(!overlap && row.allSatisfy { $0.frame.minX >= 0 && $0.frame.maxX <= crowded.bounds.width }, "buttons: no overlap on a crowded row: \(row.map(\.frame))")
        check(crowded.acceptButton.frame.width >= crowded.acceptButton.width(atLeast: 96) && crowded.denyButton.frame.width >= crowded.denyButton.width(atLeast: 80), "buttons: Allow and Deny keep their whole width")
        check(!panel(cwd: "Folder: /Users/example/projets/atlas", expanded: false).cwdInText, "working directory: a short one stays in the header")
        let longFolder = "Folder: /" + Array(repeating: "deeply/nested/folder", count: 40).joined(separator: "/")
        check(panel(cwd: longFolder, expanded: true).cwdInText, "working directory: a very long one opens the text, whole")
        let contentWidth = NotchSurface.bodyWidth - 2 * NotchContentLayout.sideInset
        check(DecisionContentView.folderNeedsDetail(longFolder, contentWidth: contentWidth) && !DecisionContentView.folderNeedsDetail("Folder: /Users/example/projets/atlas", contentWidth: contentWidth),
              "working directory: too long for the collapsed header, the request opens in the detailed view")
        // In the text, the folder comes after the warnings (read first) and before the fields.
        let ordered = fieldText([DField(path: "FIELD-PATH", type: "string", value: "ls", flag: nil)], notes: ["Chains several commands"], notesAreWarnings: true, folder: "FOLDER-LINE").string
        let at = { (s: String) in ordered.range(of: s)?.lowerBound }
        check(at("Chains several commands").map { w in at("FOLDER-LINE").map { w < $0 } ?? false } == true
              && at("FOLDER-LINE").map { f in at("FIELD-PATH").map { f < $0 } ?? false } == true, "working directory in the text: after the warnings, before the fields")
        // Details is never hidden, however crowded the row: it is the only way to enlarge the panel.
        let packed = panel(cwd: "Folder: /tmp/x", expanded: false, accept: String(repeating: "Allow ", count: 40))
        check(!packed.detailsButton.isHidden && packed.terminalButton.isHidden, "buttons: on a packed row the terminal goes, Details stays")
        // A hidden button is not offered to VoiceOver.
        check(!packed.terminalButton.isAccessibilityElement() && packed.detailsButton.isAccessibilityElement(), "buttons: a hidden one is no accessibility element")

        // The panel fits its request (`DecisionContentView.fit`): as tall as the header, the text and the buttons need, within the
        // limit of its view and its screen, the text scrolling beyond. A short request whose whole text fits reports everything
        // displayed, on a screen with a hardware notch too; the evidence stays truthful: a request longer than its panel reports
        // what is below the fold.
        func decisionPanel(_ fields: [DField], band: CGFloat, expanded: Bool = false, screenHeight: CGFloat = 982) -> (view: DecisionContentView, shape: CGFloat) {
            let view = DecisionContentView(seed: 1, title: "Corrige le fil de connexion", subtitle: "atlas · main", tool: N("notch.tool", "Bash"), cwd: N("notch.folder", "/Users/example/projets/atlas"),
                                           badge: (N("notch.badge.simple"), Palette.accept), fields: fields, notes: [], isGesture: false,
                                           acceptTitle: N("notch.accept"), denyTitle: N("notch.deny"), showsConversationButtons: true, expanded: expanded, showsDetailsToggle: !expanded)
            let shape = view.fit(clearBand: band, screenHeight: screenHeight)
            view.scrollToTop()
            return (view, shape)
        }
        // A gesture's confirmation, like a more permissive mode for a new conversation: a title, its sentence, a few short fields.
        func gesturePanel(_ fields: [DField], notes: [String] = [], band: CGFloat) -> (view: DecisionContentView, shape: CGFloat) {
            let view = DecisionContentView(seed: 7, title: "Lancer avec un mode plus permissif ?", subtitle: "Claude Code pourra modifier les fichiers du projet sans demander.",
                                           tool: "", cwd: "", badge: (N("notch.kind.mode"), Palette.caution), fields: fields, notes: notes, isGesture: true,
                                           acceptTitle: "Lancer", denyTitle: "Annuler", showsConversationButtons: false, expanded: true, showsDetailsToggle: false)
            return (view, view.fit(clearBand: band, screenHeight: 982))
        }
        // Inside the panel's black shape: the content, its buttons at its bottom edge, nothing below the body.
        func inside(_ view: DecisionContentView, _ shape: CGFloat, band: CGFloat) -> Bool {
            view.frame.minY >= NotchSurface.size.height - shape && view.frame.maxY <= NotchSurface.size.height - band
                && [view.acceptButton, view.denyButton].allSatisfy { $0.frame.minY >= 0 && $0.frame.maxY <= view.bounds.height }
        }
        let simpleFields = [DField(path: "command", type: "string", value: "echo bonjour", flag: nil),
                            DField(path: "description", type: "string", value: "Essai de l'encoche", flag: Flag(code: "field.agent_claim", text: "Dit par l'agent"))]
        let longFields = (0..<30).map { DField(path: "edits[\($0)].old_string", type: "string", value: "ligne \($0)", flag: nil) }
        for band: CGFloat in [0, 32, 38] {
            let simpleLimit = NotchContentLayout.requestShapeLimit(expanded: false, clearBand: band, screenHeight: 982)
            let detailedLimit = NotchContentLayout.requestShapeLimit(expanded: true, clearBand: band, screenHeight: 982)
            let (simple, simpleShape) = decisionPanel(simpleFields, band: band)
            check(simple.fullyDisplayed && !simple.cwdInText, "a short request fits whole: everything displayed (clear band \(band))")
            check(simpleShape < simpleLimit && inside(simple, simpleShape, band: band), "a short request: the shape fits it, shorter than the simple view (\(simpleShape) < \(simpleLimit), band \(band))")
            check(simple.detailsButton.superview == nil && !simple.openButton.isHidden, "a short request: no Details, which would change nothing; the other buttons keep their place")
            // Fitted again to the height it was given, it keeps it: nothing was left empty, nothing was cut.
            check(simple.fit(clearBand: band, screenHeight: 982) == simpleShape, "a short request: fitting is stable (band \(band))")
            let (long, longShape) = decisionPanel(longFields, band: band)
            check(!long.fullyDisplayed, "a long request is not reported as fully displayed (clear band \(band))")
            check(longShape == simpleLimit && long.detailsButton.superview != nil && inside(long, longShape, band: band), "a long simple request: the simple view's height, Details to see more (band \(band))")
            let (detailed, detailedShape) = decisionPanel(longFields, band: band, expanded: true)
            check(detailedShape == detailedLimit && !detailed.fullyDisplayed && inside(detailed, detailedShape, band: band), "a long request in the detailed view: the screen's limit, the text scrolls (band \(band))")
            // A question asked in a terminal: nothing to read, no empty text box, the header and the buttons only.
            let (question, questionShape) = decisionPanel([], band: band, expanded: true)
            check(question.fullyDisplayed && questionShape < band + NotchContentLayout.requestContentFloor + 26 && inside(question, questionShape, band: band),
                  "a question without text: no empty box, the shape holds the header and the buttons (\(questionShape), band \(band))")
            // A short confirmation (the mode of a new conversation): far shorter than the detailed view it used to open in.
            let mode = gesturePanel([DField(path: "mode", type: "string", value: "auto", flag: nil), DField(path: "projet", type: "string", value: "atlas", flag: nil)], band: band)
            check(mode.view.fullyDisplayed && mode.shape < simpleLimit && inside(mode.view, mode.shape, band: band),
                  "a short confirmation: the shape fits its two fields (\(mode.shape) < \(simpleLimit), band \(band))")
            // The smallest content with text is the floor that no limit goes under.
            let oneLine = gesturePanel([], notes: ["Une note"], band: band)
            check(oneLine.view.fullyDisplayed && oneLine.shape == band + NotchContentLayout.requestContentFloor + 26, "one line of text: the floor of every limit (\(oneLine.shape), band \(band))")
        }
        // A small or scaled screen: a long request covers no more than its share of it, and still shows the header and the buttons.
        let (small, smallShape) = decisionPanel(longFields, band: 0, expanded: true, screenHeight: 640)
        check(smallShape == 256 && inside(small, smallShape, band: 0) && !small.fullyDisplayed, "a 640 pt screen: a long request takes 40 % of it (\(smallShape)) and scrolls")

        // VoiceOver reads the kind of request and the place in the queue.
        let pill = PillLabel(color: Palette.info)
        pill.text = "2 of 3"
        check(pill.isAccessibilityElement() && pill.accessibilityLabel() == "2 of 3", "tag: read by VoiceOver")

        // The folder picker ends: the app that was in front gets the keyboard back, never the helper, never an app that quit, and
        // not when the person already went elsewhere.
        check(FocusHandBack.after(previous: 501, previousRunning: true, own: 900, helperActive: true) == .activate(501), "focus: back to the app that was in front")
        check(FocusHandBack.after(previous: 900, previousRunning: true, own: 900, helperActive: true) == .stepAside, "focus: the helper itself was in front, it steps aside")
        check(FocusHandBack.after(previous: 501, previousRunning: false, own: 900, helperActive: true) == .stepAside, "focus: the app in front quit meanwhile, the helper steps aside")
        check(FocusHandBack.after(previous: nil, previousRunning: false, own: 900, helperActive: true) == .stepAside, "focus: no app was in front, the helper steps aside")
        check(FocusHandBack.after(previous: 501, previousRunning: true, own: 900, helperActive: false) == .nothing, "focus: the person went to another app, it keeps the focus")

        // Layer 3 matches a press at the time it took place as well as at its delivery: a click delivered late by a busy main thread
        // is still the real one (issue 109); a press far from both is not, and the latest one near is the one used.
        check(HIDWitness.match([10.00, 20.00], near: [20.40, 20.02], tolerance: 0.15) == 1, "witness: a late delivery matches by the event's own time")
        check(HIDWitness.match([10.00, 20.00], near: [20.40], tolerance: 0.15) == nil, "witness: a press far from the click is not it")
        check(HIDWitness.match([19.95, 20.05], near: [20.00], tolerance: 0.15) == 1, "witness: the latest press near the click is used")
        check(HIDWitness.match([], near: [20.00, 20.00], tolerance: 0.15) == nil, "witness: no press seen, no match")

        // Layer 3: a click the witness did not see is refused, and the access is checked again; never a click without the witness.
        var asked = 0
        let granted = { asked += 1; return true }, withdrawn = { asked += 1; return false }
        check(WitnessVerdict.of(running: true, sawClick: true, granted: withdrawn) == .confirmed && asked == 0, "witness: a click it saw counts, the access is not asked")
        check(WitnessVerdict.of(running: true, sawClick: false, granted: granted) == .unseen, "witness: unseen with the access granted, refused and started again")
        check(WitnessVerdict.of(running: true, sawClick: false, granted: withdrawn) == .accessLost, "witness: unseen with Input Monitoring withdrawn, refused and stopped")
        check(WitnessVerdict.of(running: false, sawClick: true, granted: granted) == .unseen && WitnessVerdict.of(running: false, sawClick: true, granted: withdrawn) == .accessLost,
              "witness: a witness that does not run confirms nothing")
        check(HIDWitness.hears(opening: kIOReturnSuccess) && HIDWitness.hears(opening: kIOReturnExclusiveAccess)
              && HIDWitness.hears(opening: kIOReturnNoDevice) && !HIDWitness.hears(opening: kIOReturnNotPermitted)
              && !HIDWitness.hears(opening: kIOReturnNotPrivileged),
              "witness: one device it cannot open (held by another program, unplugged) leaves it hearing the others; no access, it does not run")
        check(WitnessUpkeep.of(running: true, granted: true) == .none && WitnessUpkeep.of(running: true, granted: false) == .stop
              && WitnessUpkeep.of(running: false, granted: true) == .start && WitnessUpkeep.of(running: false, granted: false) == .none,
              "witness: the open panel stops it when the access goes, starts it when it comes back")
        // Withdrawn while the helper runs, then given back: refused and stopped, Allow asks for the access (the witness does not run),
        // then it starts again on the next check, and the next click counts. No restart of the helper.
        var running = true
        if WitnessVerdict.of(running: running, sawClick: false, granted: withdrawn) == .accessLost { running = false }
        let idle = WitnessUpkeep.of(running: running, granted: false)
        if WitnessUpkeep.of(running: running, granted: true) == .start { running = true }
        check(idle == .none && running && WitnessVerdict.of(running: running, sawClick: true, granted: granted) == .confirmed, "witness: access withdrawn then given back, decisions work again")

        // Layer 2: who holds an interception comes from the code signature, never from the name (issue 130). Read on the files
        // first, then on running processes: a fake agent, signed ad hoc with Apple's identifier, is started from a temporary folder.
        func signed(_ path: String) -> (String) -> Bool {
            { requirement in
                var code: SecStaticCode?, compiled: SecRequirement?
                guard SecStaticCodeCreateWithPath(URL(fileURLWithPath: path) as CFURL, [], &code) == errSecSuccess, let code,
                      SecRequirementCreateWithString(requirement as CFString, [], &compiled) == errSecSuccess, let compiled else { return false }
                return SecStaticCodeCheckValidity(code, [], compiled) == errSecSuccess
            }
        }
        let agent = TapOwner.agents[0].path, dockPath = "/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock"
        check(TapOwner.of(path: agent, satisfies: signed(agent)) == .exempt, "interception: Apple's accessibility agent, at its place, is exempt")
        check(TapOwner.of(path: "/Users/Shared/AXVisualSupportAgent", satisfies: signed(agent)) == .other, "interception: Apple's agent run from elsewhere is not exempt")
        check(TapOwner.of(path: dockPath, satisfies: signed(dockPath)) == .macOS, "interception: another part of macOS is refused, as macOS")
        check(TapOwner.of(path: "/bin/sleep", satisfies: signed("/bin/sleep")) == .other, "interception: an Apple tool outside /System/Library is to be quit")
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("shelltown-selftest-\(getpid())")
        let fake = folder.appendingPathComponent("AXVisualSupportAgent").path
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? FileManager.default.copyItem(atPath: "/bin/sleep", toPath: fake)
        check(MediaBridge.capture("/usr/bin/codesign", ["-f", "-s", "-", "-i", TapOwner.agents[0].identifier, fake]) != nil,
              "interception: the fake agent is signed ad hoc with Apple's identifier")
        check(TapOwner.of(path: agent, satisfies: signed(fake)) == .other, "interception: the fake agent is refused, even claiming the agent's place")
        let child = Process()
        child.executableURL = URL(fileURLWithPath: fake)
        child.arguments = ["30"]
        if (try? child.run()) != nil {
            check(TapOwner.of(pid: child.processIdentifier) == .other, "interception: the fake agent running is refused, to be quit")
            child.terminate()
            child.waitUntilExit()
            check(TapOwner.of(pid: child.processIdentifier) == .other, "interception: a process that ended is refused")
        } else { check(false, "interception: the fake agent starts") }
        try? FileManager.default.removeItem(at: folder)
        check(TapOwner.of(pid: getpid()) == .other, "interception: this helper, not Apple's, is refused")
        if let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first?.processIdentifier {
            check(TapOwner.of(pid: dock) == .macOS, "interception: the running Dock is part of macOS")
            let asked = CACurrentMediaTime()
            check(TapOwner.of(pid: dock) == .macOS && CACurrentMediaTime() - asked < 0.005, "interception: the second time, from the cache")
        } else { check(false, "interception: the Dock runs") }

        // Layer 2 refuses while a program that is not exempt holds an interception, and names every one once, cleaned.
        func tap(_ id: UInt32, _ path: String, _ owner: TapOwner) -> TapInfo {
            var info = TapInfo(id: id, pid: 1, targetPid: 0, isActiveFilter: true, isEnabled: true, seesLeftButton: true, path: path)
            info.owner = owner
            return info
        }
        let exemptTap = tap(1, agent, .exempt), tool = tap(2, "/Applications/Tool.app/Contents/MacOS/mousetool", .other)
        let again = tap(3, tool.path, .other), other = tap(4, "/usr/local/bin/clicker", .other)
        let system = tap(5, "/System/Library/CoreServices/SomeAgent", .macOS), named = tap(6, "/tmp/AXVisualSupportAgent", .other)
        check(InterceptionVerdict.refusal(current: [], traces: []) == nil, "layer 2: no interception, no refusal")
        check(InterceptionVerdict.refusal(current: [exemptTap], traces: [exemptTap]) == nil, "layer 2: the exempt agent alone refuses nothing")
        let one = InterceptionVerdict.refusal(current: [exemptTap, named], traces: [])
        check(one?.notice == N("notch.refused.interception", "AXVisualSupportAgent") && one?.reason == "active interception: AXVisualSupportAgent",
              "layer 2: a program named like the agent but not exempt is refused, to be quit")
        let several = InterceptionVerdict.refusal(current: [tool], traces: [other, again])
        check(several?.notice == N("notch.refused.interceptions", "mousetool, clicker"), "layer 2: every program is named, once: \(several?.notice ?? "nil")")
        let trace = InterceptionVerdict.refusal(current: [exemptTap], traces: [system])
        check(trace?.notice == N("notch.refused.system", "SomeAgent") && trace?.reason == "interception trace: SomeAgent",
              "layer 2: a part of macOS seen since the panel opened refuses, its feature to turn off")
        check(InterceptionVerdict.refusal(current: [system, tool], traces: [])?.notice == N("notch.refused.mixed", "mousetool", "SomeAgent"),
              "layer 2: programs to quit and a part of macOS, both said")
        let odd = InterceptionVerdict.refusal(current: [tap(7, "/tmp/evil\u{202E}gpj\nname", .other)], traces: [])?.notice ?? ""
        check(!odd.contains("\u{202E}") && !odd.contains("\n"), "layer 2: the program's name is cleaned before it is shown")

        // A decision the engine never answers: the panel waits, then a cancel closes the card and an accept can be tried again.
        let limit = UnansweredWait.limit
        check(UnansweredWait.of(sentAt: 100, now: 100 + limit - 0.1, accepting: false) == .wait && UnansweredWait.of(sentAt: nil, now: 1000, accepting: true) == .wait,
              "unanswered: waits for the answer, and never while the system picker is open")
        check(UnansweredWait.of(sentAt: 100, now: 100 + limit, accepting: false) == .close && UnansweredWait.of(sentAt: 100, now: 100 + limit, accepting: true) == .retry,
              "unanswered: a cancel closes the card, an accept goes back to waiting")

        // Screens without a notch: the strip that opens the summary is no window; the pointer's moves say when it is there.
        let screenStrip = NotchScreenChoice.hoverZone(screenFrame: CGRect(x: 0, y: 0, width: 2560, height: 1440), housing: nil, notchWidth: 185)
        let otherStrip = NotchScreenChoice.hoverZone(screenFrame: CGRect(x: 2560, y: 200, width: 1920, height: 1080), housing: nil, notchWidth: 185)
        let both = [screenStrip, otherStrip]
        check(NotchScreenChoice.strip(at: CGPoint(x: 1280, y: 1440), in: both) == 0, "strip: a pointer pushed against the top edge is in it")
        check(NotchScreenChoice.strip(at: CGPoint(x: 1280, y: 1437), in: both) == 0 && NotchScreenChoice.strip(at: CGPoint(x: 1280, y: 1436), in: both) == nil,
              "strip: 4 points high, its bottom edge out")
        check(NotchScreenChoice.strip(at: CGPoint(x: 1187.5, y: 1440), in: both) == 0 && NotchScreenChoice.strip(at: CGPoint(x: 1372.5, y: 1440), in: both) == nil,
              "strip: as wide as a notch, at the centre")
        check(NotchScreenChoice.strip(at: CGPoint(x: 3520, y: 1280), in: both) == 1 && NotchScreenChoice.strip(at: CGPoint(x: 1280, y: 1440.5), in: both) == nil,
              "strip: the one of each screen, and none on the screen above")
        let watch = PointerStrips()
        var moves: [String] = []
        watch.onEnter = { moves.append("enter \($0)") }
        watch.onExit = { moves.append("exit") }
        // Far from any real screen; the pointer is given, never read.
        let far = [PointerStrips.Strip(frame: CGRect(x: 100_000, y: 100_000, width: 185, height: 4), display: 7),
                   PointerStrips.Strip(frame: CGRect(x: 200_000, y: 100_000, width: 185, height: 4), display: 8)]
        let away = CGPoint(x: 0, y: 0), inSeven = CGPoint(x: 100_050, y: 100_004)
        watch.set(far, pointer: away)
        check(!watch.watching, "strip: no pointer monitor until the summary may open")
        watch.setActive(true, pointer: away)
        check(watch.watching, "strip: watched once the summary may open")
        for p in [CGPoint(x: 100_050, y: 99_000), inSeven, CGPoint(x: 100_060, y: 100_002), CGPoint(x: 200_050, y: 100_004), away] {
            watch.moved(to: p)
        }
        check(moves == ["enter 7", "exit", "enter 8", "exit"], "strip: entering, moving inside and leaving say so once each: \(moves)")
        moves = []
        watch.setActive(false, pointer: away)
        check(!watch.watching, "strip: a request waits, the screen locks: no pointer monitor")
        watch.setActive(true, pointer: inSeven)
        watch.moved(to: CGPoint(x: 100_070, y: 100_003))
        check(moves.isEmpty, "strip: the pointer already in a strip when watching starts opens nothing: \(moves)")
        watch.setActive(false, pointer: inSeven)
        check(moves == ["exit"], "strip: watching stops with the pointer in a strip, it is left: \(moves)")
        watch.setActive(true, pointer: away)
        watch.set([], pointer: away)
        check(!watch.watching, "strip: no strip, no pointer monitor")

        // Layer 3 hears a Force Touch trackpad through its frames: a press near the click's press, a finger still on it at the release.
        check(nil != TrackpadWitness.matched(presses: [99.98], touches: [99.98, 100.1, 100.2], downAt: [100], upAt: [100.2], tolerance: 0.15), "trackpad: a press then a finger at the release")
        check(nil == TrackpadWitness.matched(presses: [], touches: [99.98, 100.1, 100.2], downAt: [100], upAt: [100.2], tolerance: 0.15), "trackpad: a finger at rest is no press")
        check(nil == TrackpadWitness.matched(presses: [99.98], touches: [99.98], downAt: [100], upAt: [100.6], tolerance: 0.15), "trackpad: no finger at the release")
        check(nil == TrackpadWitness.matched(presses: [98], touches: [98, 100.2], downAt: [100], upAt: [100.2], tolerance: 0.15), "trackpad: a press long before the click")
        check(TrackpadWitness.threshold(forSetting: nil) == 90 && TrackpadWitness.threshold(forSetting: 0) == 90 && TrackpadWitness.threshold(forSetting: 2) > 90, "trackpad: the threshold follows the click pressure")

        // Layer 3 starts the witness again only when that can help, and never twice within ten seconds.
        check(!WitnessRestart.due(running: true, lastPress: 99.8, clickDown: 100, lastRestart: nil, now: 100.2), "witness restart: it heard a press around the click, it hears")
        check(WitnessRestart.due(running: true, lastPress: 40, clickDown: 100, lastRestart: nil, now: 100.2)
              && WitnessRestart.due(running: true, lastPress: nil, clickDown: 100, lastRestart: nil, now: 100.2), "witness restart: nothing heard around the click, it may be deaf")
        check(!WitnessRestart.due(running: true, lastPress: nil, clickDown: 100, lastRestart: 99.5, now: 100.2), "witness restart: a click missed while it reopens does not reopen it again")
        check(WitnessRestart.due(running: true, lastPress: 40, clickDown: 100, lastRestart: 85, now: 100.2), "witness restart: ten seconds later, again")
        check(WitnessRestart.due(running: false, lastPress: 99.9, clickDown: 100, lastRestart: nil, now: 100.2) && !WitnessRestart.due(running: false, lastPress: nil, clickDown: 100, lastRestart: 95, now: 100.2),
              "witness restart: one that does not run is started, within the same ten seconds")

        // The witness's thread ends whenever it is stopped: before its run loop runs (a bare CFRunLoopStop is lost there), while it
        // runs, and through several restarts in a row. No device needed: a timer far away keeps each run loop alive.
        func loopEnds(_ name: String, _ body: (RunLoopGate, @escaping (Int, @escaping () -> Void) -> Void) -> Void) {
            let gate = RunLoopGate(), ended = DispatchGroup()
            body(gate) { start, hook in
                ended.enter()
                Thread {
                    let keep = CFRunLoopTimerCreateWithHandler(nil, CFAbsoluteTimeGetCurrent() + 1e6, 0, 0, 0) { _ in }
                    CFRunLoopAddTimer(CFRunLoopGetCurrent(), keep, .defaultMode)
                    gate.run(start, beforeEachRun: hook)
                    ended.leave()
                }.start()
            }
            check(ended.wait(timeout: .now() + 2) == .success, "witness thread: \(name)")
        }
        loopEnds("stopped just before its run loop runs, it ends") { gate, spawn in
            let start = gate.begin()
            var first = true
            spawn(start) { if first { first = false; gate.end() } }
        }
        loopEnds("stopped while its run loop runs, it ends") { gate, spawn in
            spawn(gate.begin()) {}
            usleep(100_000)
            gate.end()
        }
        loopEnds("restarted three times in a row, every thread ends") { gate, spawn in
            for _ in 0..<3 { spawn(gate.begin()) {} }
            usleep(50_000)
            spawn(gate.begin()) {}
            usleep(50_000)
            gate.end()
        }

        // Sound: the file is synthesized, not shipped.
        check((Sound.bank?.wav("request").count ?? 0) > 100, "sound synthesized by code")
        print(failures == 0 ? "all good" : "\(failures) failure(s)")
        return failures == 0
    }
}
#endif
