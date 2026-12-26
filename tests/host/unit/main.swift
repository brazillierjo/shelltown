// Tests of the host's pure logic: paths, links, navigation, line framing, environment, placement.
// Run by tests/host/run-unit.sh. Non-zero exit on the slightest failure.
import CoreGraphics
import Darwin
import Foundation

var failures = 0
var checks = 0

func check(_ condition: Bool, _ label: String, file: StaticString = #fileID, line: UInt = #line) {
    checks += 1
    if !condition {
        failures += 1
        print("FAIL \(line): \(label)")
    }
}

func equal<T: Equatable>(_ a: T, _ b: T, _ label: String, line: UInt = #line) {
    check(a == b, "\(label): \(a) instead of \(b)", line: line)
}

func url(_ text: String) -> URL {
    guard let u = URL(string: text) else { fatalError("unreadable address: \(text)") }
    return u
}

// MARK: - Paths

func refusedPath(_ path: String) -> Bool {
    if case .failure = ResourcePolicy.validate(encodedPath: path) { return true }
    return false
}

// Traversal, in all its forms. The path stays encoded: `%` is enough to refuse.
for hostile in [
    "/..", "/../", "/../../etc/passwd", "/assets/../../Info.plist", "/./index.html", "/assets/./x.js",
    "/%2e%2e/%2e%2e/etc/passwd", "/%2E%2E/Info.plist", "/..%2f..%2fetc/passwd", "/..%2F..%2FInfo.plist", "/%2e%2e%2fInfo.plist",
    "/.%2e/Info.plist", "/%252e%252e/Info.plist", "/..%5c..%5cInfo.plist", "/..\\..\\Info.plist", "/assets\\x.js",
    "//etc/passwd", "/assets//x.js", "/assets/", "/index.html/", "/index.html%00.png", "/index.html\u{0}", "/a b.js", "/a%20b.js",
    "/.git/config", "/.DS_Store", "/assets/.hidden.js", "/~/x.js", "/$HOME/x.js", "/x.js;y", "/x.js?", "/é.js", "/%C3%A9.js",
] {
    check(refusedPath(hostile), "must be refused: \(hostile)")
}
// Extensions: only the allowlist passes.
for unknown in ["/app.plist", "/run.sh", "/x", "/x.", "/a.exe", "/index.HTML5", "/Info.plist", "/shelltown-engine"] {
    check(refusedPath(unknown), "unknown type refused: \(unknown)")
}
equal(try! ResourcePolicy.validate(encodedPath: "/").get(), "index.html", "root")
equal(try! ResourcePolicy.validate(encodedPath: "").get(), "index.html", "empty")
equal(try! ResourcePolicy.validate(encodedPath: "/assets/index-AbC_12-x.js").get(), "assets/index-AbC_12-x.js", "Vite file")
equal(try! ResourcePolicy.validate(encodedPath: "/panel-frame.html").get(), "panel-frame.html", "frame")
check(refusedPath("/" + String(repeating: "a", count: 600) + ".js"), "path too long")
check(refusedPath("/" + Array(repeating: "a", count: 13).joined(separator: "/") + ".js"), "too deep")

// Full address.
func refusal(_ text: String, method: String? = "GET") -> ResourcePolicy.Refusal? {
    if case .failure(let r) = ResourcePolicy.relativePath(for: url(text), method: method) { return r }
    return nil
}
equal(refusal("shelltown://app/index.html"), nil, "normal address")
equal(refusal("shelltown://app/index.html?renderer=webgl#x"), nil, "query and fragment ignored")
equal(refusal("shelltown://other/index.html"), .wrongHost, "other host")
equal(refusal("shelltown://app:8080/index.html"), .wrongHost, "port")
equal(refusal("shelltown://user:" + "pw@app/index.html"), .credentials, "credentials")
equal(refusal("https://app/index.html"), .wrongScheme, "other scheme")
equal(refusal("shelltown://app/index.html", method: "POST"), .badMethod, "POST")
equal(refusal("shelltown://app/..%2f..%2fetc/passwd"), .badPath, "encoded traversal in an address")

// Correct MIME types.
equal(ResourcePolicy.mimeType(forRelativePath: "index.html"), "text/html; charset=utf-8", "html")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.js"), "text/javascript; charset=utf-8", "js")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.mjs"), "text/javascript; charset=utf-8", "mjs")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.css"), "text/css; charset=utf-8", "css")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.json"), "application/json; charset=utf-8", "json")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.png"), "image/png", "png")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.wasm"), "application/wasm", "wasm")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.woff2"), "font/woff2", "woff2")
equal(ResourcePolicy.mimeType(forRelativePath: "assets/a.svg"), "image/svg+xml", "svg")
equal(ResourcePolicy.mimeType(forRelativePath: "a.exe"), nil, "unknown")

// Disk: symbolic link and leaving the folder. Disposable temporary folder.
let base = NSTemporaryDirectory() + "shelltown-host-unit-\(getpid())"
let rootDir = base + "/web"
try! FileManager.default.createDirectory(atPath: rootDir + "/assets", withIntermediateDirectories: true)
try! Data("secret".utf8).write(to: URL(fileURLWithPath: base + "/secret.js"))
try! Data("hello".utf8).write(to: URL(fileURLWithPath: rootDir + "/index.html"))
try! Data("x".utf8).write(to: URL(fileURLWithPath: rootDir + "/assets/a.js"))
try! FileManager.default.createSymbolicLink(atPath: rootDir + "/link.js", withDestinationPath: base + "/secret.js")
try! FileManager.default.createSymbolicLink(atPath: rootDir + "/internal.js", withDestinationPath: rootDir + "/assets/a.js")
try! FileManager.default.createSymbolicLink(atPath: rootDir + "/out", withDestinationPath: base)
try! FileManager.default.createDirectory(atPath: rootDir + "/folder.js", withIntermediateDirectories: true)
let root = ResourcePolicy.canonicalRoot(rootDir)!

func loaded(_ relative: String) -> Result<Data, ResourcePolicy.Refusal> { ResourcePolicy.load(root: root, relative: relative) }
equal(try? loaded("index.html").get(), Data("hello".utf8), "regular file")
equal(try? loaded("assets/a.js").get(), Data("x".utf8), "subfolder")
if case .failure(let r) = loaded("link.js") { equal(r, .badPath, "link to the outside") } else { check(false, "link followed outside the folder") }
if case .failure(let r) = loaded("internal.js") { equal(r, .badPath, "internal link") } else { check(false, "internal link followed") }
if case .failure(let r) = loaded("out/secret.js") { equal(r, .badPath, "link folder") } else { check(false, "link folder followed") }
if case .failure(let r) = loaded("missing.js") { equal(r, .notFound, "missing") } else { check(false, "missing file found") }
if case .failure(let r) = loaded("folder.js") { equal(r, .notRegularFile, "folder") } else { check(false, "folder served") }
try? FileManager.default.removeItem(atPath: base)

// Headers.
let headers = ResourcePolicy.responseHeaders(relativePath: "index.html", mime: "text/html; charset=utf-8", length: 7)
equal(headers["Content-Length"], "7", "length")
equal(headers["X-Content-Type-Options"], "nosniff", "nosniff")
check(headers["Access-Control-Allow-Origin"] == nil, "no CORS by default")
let main = headers["Content-Security-Policy"] ?? ""
for needed in ["default-src 'none'", "script-src 'self'", "style-src 'self'", "connect-src 'self'", "frame-src shelltown://app/panel-frame.html", "base-uri 'none'", "form-action 'none'", "frame-ancestors 'none'", "require-trusted-types-for 'script'", "trusted-types shelltown-worker"] {
    check(main.contains(needed), "main CSP: \(needed)")
}
for forbidden in ["unsafe-eval", "unsafe-inline", "wasm-unsafe-eval", "http:", "https:", "*", "blob:", "data:"] {
    check(!main.contains(forbidden), "main CSP does not contain \(forbidden)")
}
let panel = ResourcePolicy.contentSecurityPolicy(forRelativePath: "panel-frame.html")
for needed in ["sandbox allow-scripts", "default-src 'none'", "require-trusted-types-for 'script'", "trusted-types 'none'", "img-src blob:", "frame-ancestors shelltown://app", "script-src shelltown://app/assets/"] {
    check(panel.contains(needed), "frame CSP: \(needed)")
}
for forbidden in ["unsafe-eval", "unsafe-inline", "allow-same-origin", "allow-popups", "allow-top-navigation", "allow-forms", "connect-src", "data:", "http:", "https:"] {
    check(!panel.contains(forbidden), "frame CSP does not contain \(forbidden)")
}
equal(ResourcePolicy.responseHeaders(relativePath: "assets/a.js", mime: "x", length: 0, opaqueOriginAllowed: true)["Access-Control-Allow-Origin"], "null", "opaque frame allowed")
check(ResourcePolicy.responseHeaders(relativePath: "assets/a.js", mime: "x", length: 0)["Access-Control-Allow-Origin"] == nil, "otherwise, no CORS header")

// Digests of the compiled list.
let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" // SHA-256 of "abc", a NIST test vector.
check(ResourcePolicy.matchesDigest(Data("abc".utf8), sha256: digest), "correct digest")
check(!ResourcePolicy.matchesDigest(Data("abd".utf8), sha256: digest), "modified content")
check(!ResourcePolicy.matchesDigest(Data(), sha256: digest), "empty content")
equal(ResourcePolicy.Refusal.opaqueOrigin.httpStatus, 403, "opaque origin refused")
equal(ResourcePolicy.Refusal.tampered.httpStatus, 403, "modified file refused")

// MARK: - Navigation

func decide(_ text: String, main: Bool?, click: Bool) -> NavigationDecision {
    NavigationPolicy.decide(url: URL(string: text), isMainFrame: main, userActivated: click)
}
equal(decide("shelltown://app/index.html", main: true, click: false), .allow, "main page")
equal(decide("shelltown://app/", main: true, click: false), .allow, "root")
equal(decide("shelltown://app/index.html?renderer=webgl", main: true, click: false), .allow, "query")
equal(decide("shelltown://app/panel-frame.html", main: false, click: false), .allow, "frame")
equal(decide("shelltown://app/panel-frame.html", main: true, click: false), .refuse, "the frame is not allowed in the main frame")
equal(decide("shelltown://app/index.html", main: false, click: false), .refuse, "the page is not allowed in the subframe")
equal(decide("shelltown://app/assets/a.js", main: true, click: false), .refuse, "a script is not navigated to")
equal(decide("shelltown://other/index.html", main: true, click: false), .refuse, "other host")
equal(decide("shelltown://app/index.html", main: nil, click: false), .refuse, "new internal window")
equal(decide("https://example.com/", main: true, click: true), .askExternal, "clicked link")
equal(decide("HTTP://example.com/", main: false, click: true), .askExternal, "uppercase")
equal(decide("https://example.com/", main: true, click: false), .refuse, "location without click")
equal(decide("https://example.com/", main: false, click: false), .refuse, "frame without click")
equal(decide("https://example.com/", main: nil, click: false), .askExternal, "window.open")
for scheme in ["file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "blob:shelltown://app/x", "about:blank", "about:srcdoc", "ftp://x/", "mailto:a@b.c", "tel:123", "ssh://x", "x-apple.systempreferences:", "vscode://x", "claude://x"] {
    equal(decide(scheme, main: true, click: true), .refuse, "scheme refused, click: \(scheme)")
    equal(decide(scheme, main: nil, click: false), .refuse, "scheme refused, window: \(scheme)")
}
equal(NavigationPolicy.decide(url: nil, isMainFrame: true, userActivated: true), .refuse, "no address")

// MARK: - External links

func link(_ text: String) -> ExternalLink? { try? ExternalLinkPolicy.evaluate(url(text)).get() }
func linkRefusal(_ text: String) -> ExternalLinkPolicy.Refusal? {
    if case .failure(let r) = ExternalLinkPolicy.evaluate(url(text)) { return r }
    return nil
}
equal(link("https://example.com/a?b=c")?.host, "example.com", "plain host")
equal(link("HTTPS://EXAMPLE.COM/")?.host, "example.com", "lowercase host")
equal(link("http://example.com:8080/")?.host, "example.com:8080", "visible port")
equal(link("https://example.com:443/")?.host, "example.com", "default port")
equal(link("http://127.0.0.1:3000/")?.host, "127.0.0.1:3000", "visible local address")
equal(link("http://[::1]:3000/")?.host, "[::1]:3000", "IPv6")
equal(linkRefusal("https://google.com@evil.example/"), .credentials, "the user@host trick is refused")
equal(linkRefusal("https://google.com:" + "pw@evil.example/"), .credentials, "with password")
equal(linkRefusal("javascript:alert(1)"), .scheme, "javascript")
equal(linkRefusal("file:///etc/passwd"), .scheme, "file")
equal(linkRefusal("shelltown://app/"), .scheme, "internal")
equal(linkRefusal("https:///x"), .noHost, "no host")
equal(linkRefusal("https://exa%6Dple.com/"), .badHost, "encoded host")
check(linkRefusal("https://example.com/" + String(repeating: "a", count: 5000)) == .tooLong, "too long")
let idn = link("https://xn--pple-43d.com/")
equal(idn?.host, "xn--pple-43d.com", "visible punycode")
equal(idn?.isInternationalized, true, "punycode flagged")
equal(link("https://example.com/")?.isInternationalized, false, "ASCII not flagged")
// Homograph: a Cyrillic а must never be displayed as a Latin a.
equal(link("https://\u{0430}pple.com/")?.host, "xn--pple-43d.com", "homograph shown as punycode")
equal(link("https://\u{0430}pple.com/")?.isInternationalized, true, "homograph flagged")
let long = link("https://example.com/" + String(repeating: "a", count: 1000))
check((long?.displayURL.count ?? 0) <= ExternalLinkPolicy.maxDisplayCharacters + 1, "truncated display")
equal(long?.host, "example.com", "host never truncated")
// Formatting and control Unicode: refused. These addresses are built by hand, URL(string:) would encode them.
if let hidden = URL(dataRepresentation: Data("https://example.com/\u{202E}moc.live".utf8), relativeTo: nil) {
    check(linkRefusal(hidden.absoluteString) != nil || !hidden.absoluteString.unicodeScalars.contains("\u{202E}"), "bidirectional control")
}

// MARK: - Bridge

let world = BridgePolicy.worldName
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "shelltown", host: "app", port: 0, isOurWebView: true, worldName: world), .accepted, "main page")
equal(BridgePolicy.checkFrame(isMainFrame: false, scheme: "shelltown", host: "app", port: 0, isOurWebView: true, worldName: world), .notMainFrame, "subframe")
equal(BridgePolicy.checkFrame(isMainFrame: false, scheme: "", host: "", port: 0, isOurWebView: true, worldName: world), .notMainFrame, "opaque frame")
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "https", host: "app", port: 0, isOurWebView: true, worldName: world), .wrongOrigin, "other scheme")
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "shelltown", host: "evil", port: 0, isOurWebView: true, worldName: world), .wrongOrigin, "other host")
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "shelltown", host: "app", port: 80, isOurWebView: true, worldName: world), .wrongOrigin, "port")
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "shelltown", host: "app", port: 0, isOurWebView: false, worldName: world), .wrongWebView, "other view")
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "shelltown", host: "app", port: 0, isOurWebView: true, worldName: nil), .wrongWorld, "page world")
equal(BridgePolicy.checkFrame(isMainFrame: true, scheme: "shelltown", host: "app", port: 0, isOurWebView: true, worldName: "other"), .wrongWorld, "other world")

equal(BridgePolicy.checkLine(Data("{\"a\":1}".utf8)), .accepted, "normal line")
equal(BridgePolicy.checkLine(Data()), .empty, "empty")
equal(BridgePolicy.checkLine(Data("{\"a\":1}\n{\"b\":2}".utf8)), .containsLineBreak, "injection of a second line")
equal(BridgePolicy.checkLine(Data("{\"a\":1}\r".utf8)), .containsLineBreak, "carriage return")
equal(BridgePolicy.checkLine(Data([0x7B, 0x00, 0x7D])), .containsNul, "NUL")
equal(BridgePolicy.checkLine(Data(count: BridgePolicy.maxOutgoingLineBytes + 1)), .tooLong, "too long")
var justRight = Data(repeating: 0x61, count: BridgePolicy.maxOutgoingLineBytes)
equal(BridgePolicy.checkLine(justRight), .accepted, "exactly the limit")
justRight.removeAll()

// MARK: - Line framing

func frame(_ chunks: [[UInt8]], max: Int = 1024) -> (lines: [String], dropped: Int) {
    var framer = LineFramer(maxLineBytes: max)
    var lines = [String]()
    for chunk in chunks { chunk.withUnsafeBytes { raw in framer.feed(raw) { lines.append($0) } } }
    return (lines, framer.droppedLines)
}
func bytes(_ s: String) -> [UInt8] { Array(s.utf8) }

equal(frame([bytes("a\nb\n")]).lines, ["a", "b"], "two lines")
equal(frame([bytes("a"), bytes("b\nc"), bytes("d\n")]).lines, ["ab", "cd"], "spanning packets")
equal(frame([bytes("no ending")]).lines, [], "incomplete line kept")
equal(frame([bytes("a\r\n")]).lines, ["a"], "CRLF")
equal(frame([bytes("\n\n\na\n\n")]).lines, ["a"], "empty lines ignored")
equal(frame([bytes("\r\n")]).lines, [], "CRLF only")
equal(frame([bytes("a\r"), bytes("\n")]).lines, ["a"], "CR and LF separate")
equal(frame([bytes("😀é\n")]).lines, ["😀é"], "UTF-8")
// A character split in two between two packets.
let smile = bytes("😀")
equal(frame([Array(smile[0..<2]), Array(smile[2...]) + [0x0A]]).lines, ["😀"], "split character")
// Invalid bytes.
let invalid = frame([[0xFF, 0x61, 0x0A]]).lines
equal(invalid.count, 1, "invalid bytes: one line")
equal(invalid.first, "\u{FFFD}a", "invalid bytes replaced")
equal(frame([[0x61, 0x00, 0x62, 0x0A]]).lines, ["a\u{0}b"], "NUL kept")
// Hostile: the line stays a string, nothing is interpreted.
equal(frame([bytes("');alert(1);//\n")]).lines, ["');alert(1);//"], "quotes")
equal(frame([bytes("a\u{2028}b\u{2029}c\n")]).lines, ["a\u{2028}b\u{2029}c"], "U+2028 is not an NDJSON line ending")
// Limit.
let over = frame([Array(repeating: 0x61, count: 2000) + [0x0A, 0x62, 0x0A]], max: 1024)
equal(over.lines, ["b"], "line too long dropped, the next one passes")
equal(over.dropped, 1, "counted")
let overSplit = frame([Array(repeating: 0x61, count: 700), Array(repeating: 0x61, count: 700), Array(repeating: 0x61, count: 700), [0x0A, 0x62, 0x0A]], max: 1024)
equal(overSplit.lines, ["b"], "too long over several packets")
equal(overSplit.dropped, 1, "counted only once")
equal(frame([Array(repeating: 0x61, count: 1024) + [0x0A]], max: 1024).lines.first?.utf8.count, 1024, "exactly the limit")
var framerReset = LineFramer(maxLineBytes: 1024)
var resetLines = [String]()
bytes("cut").withUnsafeBytes { raw in framerReset.feed(raw) { resetLines.append($0) } }
framerReset.reset()
bytes("nine\n").withUnsafeBytes { raw in framerReset.feed(raw) { resetLines.append($0) } }
equal(resetLines, ["nine"], "reset: the cut line of a dead engine does not stick to the next one")

// MARK: - Backoff

equal(Backoff.delay(failures: 1), 0.25, "first")
equal(Backoff.delay(failures: 2), 0.5, "second")
equal(Backoff.delay(failures: 3), 1, "third")
equal(Backoff.delay(failures: 8), 30, "cap")
equal(Backoff.delay(failures: 100), 30, "stays at the cap")
equal(Backoff.delay(failures: 0), 0.25, "zero")
// An engine that keeps stopping is said, after a few stops in a row; a healthy run ends the streak.
var crashes = CrashLoop()
check(!crashes.stopped(at: 100, ran: 1) && !crashes.stopped(at: 101, ran: 0.5), "crash loop: two stops are not a loop yet")
check(crashes.stopped(at: 103, ran: 1), "crash loop: the third stop in a row is")
check(crashes.stopped(at: 110, ran: 2), "crash loop: and stays one while it goes on")
check(crashes.healthy() && !crashes.looping, "crash loop: a healthy run ends it, and says it did")
check(!crashes.healthy(), "crash loop: healthy again changes nothing")
var spread = CrashLoop()
spread.stopped(at: 0, ran: 1); spread.stopped(at: 100, ran: 1)
check(!spread.stopped(at: 200, ran: 1), "crash loop: stops further apart than the window are not a loop")
var afterHealthyRun = CrashLoop()
afterHealthyRun.stopped(at: 0, ran: 1); afterHealthyRun.stopped(at: 1, ran: 1)
check(!afterHealthyRun.stopped(at: 40, ran: Backoff.stableAfter), "crash loop: a stop after a healthy run starts a new streak")
check(!afterHealthyRun.stopped(at: 41, ran: 1) && afterHealthyRun.stopped(at: 42, ran: 1), "crash loop: which needs three stops again")
var backwards = CrashLoop()
backwards.stopped(at: 500, ran: 1); backwards.stopped(at: 501, ran: 1)
check(!backwards.stopped(at: 10, ran: 1), "crash loop: a clock that went back drops the stops it cannot place")
var refusedAfterStreak = CrashLoop()
for t in [0.0, 1, 2] { refusedAfterStreak.stopped(at: t, ran: 1) }
check(refusedAfterStreak.saysCrashing(retried: true), "crash loop: said while the engine is retried")
check(!refusedAfterStreak.saysCrashing(retried: false), "crash loop: not said once the engine is refused, missing or stopped: the page says that instead")

// MARK: - Environment

equal(SpawnEnvironment.entries(home: "/Users/x", localeIdentifier: "fr_FR"), ["HOME=/Users/x", "PATH=/usr/bin:/bin:/usr/sbin:/sbin", "LANG=fr_FR.UTF-8"], "allowlist")
equal(SpawnEnvironment.lang(fromLocale: "fr_FR@rg=frzzzz"), "fr_FR.UTF-8", "suffix removed")
equal(SpawnEnvironment.lang(fromLocale: "en"), "en_US.UTF-8", "no country")
equal(SpawnEnvironment.lang(fromLocale: "fr_FR;rm -rf /"), "en_US.UTF-8", "unknown form")
equal(SpawnEnvironment.lang(fromLocale: ""), "en_US.UTF-8", "empty")
equal(SpawnEnvironment.lang(fromLocale: "zh-Hans_CN"), "en_US.UTF-8", "script")

// MARK: - Placement

let primary = ScreenDescriptor(uuid: "AAAA", visibleFrame: CGRect(x: 0, y: 30, width: 2560, height: 1380))
let builtin = ScreenDescriptor(uuid: "BBBB", visibleFrame: CGRect(x: 2560, y: 75, width: 1728, height: 1085))
let screens = [primary, builtin]

let first = WindowPlacement.frame(saved: nil, screens: screens)!
equal(first.screen, primary, "first launch: main screen")
equal(first.frame.width, 2304, "90 % in width")
equal(first.frame.height, 1242, "90 % in height")
check(primary.visibleFrame.contains(first.frame), "entirely in the screen")
equal(first.frame.midX, primary.visibleFrame.midX, "centered")

let remembered = WindowPlacement.frame(saved: SavedPlacement(screen: "BBBB", frame: nil), screens: screens)!
equal(remembered.screen, builtin, "remembered screen")
check(builtin.visibleFrame.contains(remembered.frame), "in the remembered screen")
equal(remembered.frame.width, (1728 * 0.9).rounded(), "90 % of the remembered screen")

let gone = WindowPlacement.frame(saved: SavedPlacement(screen: "CCCC", frame: nil), screens: screens)!
equal(gone.screen, primary, "screen gone: main screen")

let moved = CGRect(x: 2700, y: 200, width: 900, height: 600)
let fractions = WindowPlacement.fractions(of: moved, in: builtin.visibleFrame)!
let restored = WindowPlacement.frame(saved: SavedPlacement(screen: "BBBB", frame: fractions), screens: screens)!
equal(restored.frame, moved, "user-chosen size restored")

// Smaller screen on return, or tampered file: always inside the screen, never below the minimum.
let huge = WindowPlacement.restore(.init(x: 1.5, y: 1.5, w: 1.9, h: 1.9), in: builtin.visibleFrame)
check(builtin.visibleFrame.contains(huge), "off-screen brought back in")
let tiny = WindowPlacement.restore(.init(x: 0, y: 0, w: 0.001, h: 0.001), in: builtin.visibleFrame)
check(tiny.width >= WindowPlacement.minimumSize.width && tiny.height >= WindowPlacement.minimumSize.height, "never below the minimum")

// MARK: - Notch screen choice

// A built-in display with the menu bar on the left, an external one on the right (CoreGraphics coordinates, origin at the top left of the main display).
let laptop = NotchScreenInfo(frame: CGRect(x: 0, y: 0, width: 1728, height: 1117), isBuiltIn: true)
let external = NotchScreenInfo(frame: CGRect(x: 1728, y: -300, width: 2560, height: 1440), isBuiltIn: false)
let both = [laptop, external]
let onLaptop = CGRect(x: 100, y: 80, width: 1200, height: 800)
let onExternal = CGRect(x: 2000, y: 0, width: 1400, height: 900)

equal(NotchScreenChoice.index(preference: .shelltown, screens: both, windows: [onLaptop]), 0, "shelltown: window on the built-in display")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both, windows: [onExternal]), 1, "shelltown: window on the external display")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both, windows: [CGRect(x: 1400, y: 100, width: 800, height: 600)]), 1, "shelltown: a window across two screens goes to the one that holds most of it")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both, windows: [onExternal, onLaptop]), 1, "shelltown: the first (biggest) window decides")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both, windows: []), 0, "shelltown: no visible window, main display")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both, windows: [CGRect(x: 9000, y: 9000, width: 400, height: 300)]), 0, "shelltown: a window on no screen, main display")
equal(NotchScreenChoice.index(preference: .shelltown, screens: [external, laptop], windows: []), 0, "shelltown: the main display is the first of the list, whichever it is")
equal(NotchScreenChoice.index(preference: .main, screens: both, windows: [onExternal]), 0, "main: always the main display")
equal(NotchScreenChoice.index(preference: .builtin, screens: both, windows: [onExternal]), 0, "builtin: the Mac's display")
equal(NotchScreenChoice.index(preference: .builtin, screens: [external, laptop], windows: []), 1, "builtin: found when it is not the main one (lid open, external as main)")
equal(NotchScreenChoice.index(preference: .builtin, screens: [external], windows: []), 0, "builtin: lid closed, the only screen")
equal(NotchScreenChoice.index(preference: .shelltown, screens: [], windows: [onLaptop]), nil, "no screen at all")
equal(NotchScreenChoice.index(preference: .shelltown, screens: [external], windows: [onLaptop]), 0, "shelltown: the window's screen was unplugged, the one left")
// The host says where its window is (another Space, full screen, minimized): no window is visible, the screen is still right.
let laptopId = NotchScreenInfo(frame: laptop.frame, isBuiltIn: true, displayID: 1)
let externalId = NotchScreenInfo(frame: external.frame, isBuiltIn: false, displayID: 2)
let both2 = [laptopId, externalId]
equal(NotchScreenChoice.index(preference: .shelltown, screens: both2, windows: [], hostDisplay: 2), 1, "shelltown: the host's display wins with no visible window (another Space)")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both2, windows: [onLaptop], hostDisplay: 2), 1, "shelltown: the host's display wins over a window list that disagrees")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both2, windows: [onExternal], hostDisplay: 99), 1, "shelltown: an unknown display is ignored, the visible window decides")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both2, windows: [], hostDisplay: 99), 0, "shelltown: an unknown display and no window, main display")
equal(NotchScreenChoice.index(preference: .shelltown, screens: both2, windows: [], hostDisplay: nil), 0, "shelltown: not reported, main display")
equal(NotchScreenChoice.index(preference: .main, screens: both2, windows: [], hostDisplay: 2), 0, "main: the host's display changes nothing")
equal(NotchScreenChoice.index(preference: .builtin, screens: both2, windows: [], hostDisplay: 2), 0, "builtin: the host's display changes nothing")
// Every screen at once (the default): the same request on each, in the order of the screens; the other choices keep one.
equal(NotchScreenChoice.indices(preference: .all, screens: both2, windows: [onLaptop], hostDisplay: 1), [0, 1], "all: every screen, the main display first")
equal(NotchScreenChoice.indices(preference: .all, screens: [external, laptop], windows: []), [0, 1], "all: whichever screen is the main one")
equal(NotchScreenChoice.indices(preference: .all, screens: [laptop], windows: []), [0], "all: a single screen")
equal(NotchScreenChoice.indices(preference: .all, screens: [], windows: []), [], "all: no screen at all")
equal(NotchScreenChoice.index(preference: .all, screens: both, windows: [onExternal]), 0, "all: asked for one screen, the main display")
equal(NotchScreenChoice.indices(preference: .shelltown, screens: both2, windows: [], hostDisplay: 2), [1], "shelltown: one screen, Shelltown's")
equal(NotchScreenChoice.indices(preference: .main, screens: both, windows: [onExternal]), [0], "main: one screen")
equal(NotchScreenChoice.indices(preference: .builtin, screens: [external, laptop], windows: []), [1], "builtin: one screen, the Mac's")
equal(NotchScreenChoice.indices(preference: .shelltown, screens: [], windows: [onLaptop]), [], "one screen chosen, but none at all")
// Where resting the pointer opens the summary, in AppKit coordinates (origin at the bottom left): the built-in display right of a
// 2560 × 1440 main display without a notch.
let housing = CGRect(x: 3331.5, y: 1160, width: 185, height: 32)
let mainNoNotch = CGRect(x: 0, y: 0, width: 2560, height: 1440)
equal(NotchScreenChoice.hoverZone(screenFrame: CGRect(x: 2560, y: 75, width: 1728, height: 1117), housing: housing, notchWidth: 185), housing, "zone: a hardware notch is its own zone")
let strip = NotchScreenChoice.hoverZone(screenFrame: mainNoNotch, housing: nil, notchWidth: 185)
equal(strip, CGRect(x: 1187.5, y: 1440 - NotchScreenChoice.edgeStrip, width: 185, height: NotchScreenChoice.edgeStrip), "zone: without a notch, a strip as wide along the top edge, at the centre")
check(strip.height <= 4, "zone: thin enough to take no click from a window that reaches the top edge (a full-screen app)")
let leftScreen = CGRect(x: -1920, y: 200, width: 1920, height: 1080)
let leftZone = NotchScreenChoice.hoverZone(screenFrame: leftScreen, housing: nil, notchWidth: 200)
check(leftZone.midX == leftScreen.midX && leftZone.maxY == leftScreen.maxY && leftZone.width == 200, "zone: at the top centre of its own screen, whatever its origin")
let reportLine = String(decoding: HostScreenReport.requestLine(display: 2, sequence: 7), as: UTF8.self)
equal(reportLine, "{\"type\":\"request\",\"id\":\"host-screen-7\",\"method\":\"host.windowScreen\",\"params\":{\"display\":2}}", "the report is one request line")
check(String(decoding: HostScreenReport.requestLine(display: nil, sequence: 1), as: UTF8.self).contains("\"display\":null"), "no window: null")
// An input that reached the page, told to the engine: nothing about it, and not more often than needed.
equal(String(decoding: NativeInput.requestLine(sequence: 3, kind: .wheel), as: UTF8.self), "{\"type\":\"request\",\"id\":\"host-input-3\",\"method\":\"host.input\",\"params\":{\"kind\":\"wheel\"}}", "input: one request line, nothing about the input but its kind")
equal(NativeInput.Kind.insertedText.attests, .key, "input: inserted text counts as keys")
equal(NativeInput.Kind.menuAction.attests, .key, "input: a menu action counts as keys")
equal(NativeInput.Kind.pointer.attests, .pointer, "input: a click attests the pointer only")
equal(NativeInput.Kind.wheel.attests, .wheel, "input: the wheel attests the wheel only")
check(NativeInput.due(now: 10, last: nil), "input: the first one is told")
check(!NativeInput.due(now: 10.1, last: 10), "input: a burst is told once")
check(NativeInput.due(now: 10.25, last: 10), "input: told again after the interval")
check(NativeInput.due(now: 5, last: 10), "input: a clock that went back never silences it")
// The Go menu's shortcuts are the page's only while the page has the keys.
check(MenuKeys.pageCommandsEnabled(keyWindow: .main, focus: .page), "go menu: the page has the keys")
check(MenuKeys.pageCommandsEnabled(keyWindow: .main, focus: .other), "go menu: the main window itself has them")
check(!MenuKeys.pageCommandsEnabled(keyWindow: .main, focus: .pane), "go menu: the dock's browser keeps its ⌘K")
check(!MenuKeys.pageCommandsEnabled(keyWindow: .main, focus: .textField), "go menu: a native field keeps its keys")
check(!MenuKeys.pageCommandsEnabled(keyWindow: .other, focus: .textField) && !MenuKeys.pageCommandsEnabled(keyWindow: .other, focus: .other), "go menu: nothing taken from Settings or a sheet")
check(MenuKeys.pageCommandsEnabled(keyWindow: .none, focus: .other), "go menu: with the main window closed, a command brings it back")
// Which key presses are a Go item's shortcut, the only ones the menu bar may decline (its items stay clickable).
check(MenuKeys.isShortcut(itemKey: "k", eventKey: "k", command: true, controlOrOption: false), "go menu: ⌘K is Search's shortcut")
check(MenuKeys.isShortcut(itemKey: "?", eventKey: "?", command: true, controlOrOption: false), "go menu: ⌘⇧/ gives ? with Shift kept, Help's shortcut")
check(MenuKeys.isShortcut(itemKey: "j", eventKey: "j", command: true, controlOrOption: false), "go menu: ⌘J is Next Waiting's shortcut")
check(!MenuKeys.isShortcut(itemKey: "k", eventKey: "K", command: true, controlOrOption: false), "go menu: ⌘⇧K is not ⌘K")
check(!MenuKeys.isShortcut(itemKey: "k", eventKey: "k", command: false, controlOrOption: false), "go menu: K alone is typing")
check(!MenuKeys.isShortcut(itemKey: "k", eventKey: "k", command: true, controlOrOption: true), "go menu: ⌘⌥K is another shortcut")
check(!MenuKeys.isShortcut(itemKey: "", eventKey: "", command: true, controlOrOption: false), "go menu: an item without a shortcut (the tour) has none")
check(!MenuKeys.isShortcut(itemKey: "c", eventKey: "x", command: true, controlOrOption: false), "go menu: Edit's ⌘X is not a Go shortcut")
equal(NotchScreenPreference(rawValue: "main"), .main, "preference read from the engine")
equal(NotchScreenPreference(rawValue: "all"), .all, "the default preference read from the engine")
check(NotchScreenPreference(rawValue: "elsewhere") == nil, "an unknown preference is refused")

func entry(pid: Int32, layer: Int = 0, alpha: Double = 1, _ r: CGRect) -> [String: Any] {
    [kCGWindowOwnerPID as String: pid, kCGWindowLayer as String: layer, kCGWindowAlpha as String: alpha, kCGWindowBounds as String: r.dictionaryRepresentation]
}
let listed = NotchScreenChoice.windows(from: [
    entry(pid: 7, onLaptop), entry(pid: 8, onExternal), entry(pid: 7, layer: 25, CGRect(x: 0, y: 0, width: 1728, height: 24)),
    entry(pid: 7, alpha: 0, onExternal), entry(pid: 7, CGRect(x: 10, y: 10, width: 60, height: 30)), entry(pid: 7, CGRect(x: 2000, y: 0, width: 1500, height: 1000)),
], pid: 7)
equal(listed, [CGRect(x: 2000, y: 0, width: 1500, height: 1000), onLaptop], "windows: this process only, ordinary layer, visible, not tiny, biggest first")

// MARK: - Notch content layout (hardware notch)

let panelSz = CGSize(width: 640, height: 470)
let notchBand = NotchContentLayout.clearBand(safeAreaTop: 32)
equal(notchBand, 32, "a notched screen keeps its safe-area inset clear")
equal(NotchContentLayout.clearBand(safeAreaTop: 0), 0, "no notch, nothing to keep clear")
equal(NotchContentLayout.clearBand(safeAreaTop: -5), 0, "a negative inset is ignored")
for height in [CGFloat(282), 410] {
    let withNotch = NotchContentLayout.contentFrame(panelSize: panelSz, bodyWidth: 560, shapeHeight: height, clearBand: notchBand)
    let without = NotchContentLayout.contentFrame(panelSize: panelSz, bodyWidth: 560, shapeHeight: height, clearBand: 0)
    // The housing is the band of `notchBand` points at the top of the panelSz (y from 470 - 32 up to 470): the content stays under it.
    check(withNotch.maxY <= panelSz.height - notchBand, "content (\(height) pt) entirely below the notch")
    equal(withNotch.maxY, panelSz.height - 42, "content starts 10 pt under the notch (\(height) pt)")
    equal(without.maxY, panelSz.height - 10, "without a notch the content starts 10 pt under the top edge (\(height) pt)")
    equal(withNotch.minY, without.minY, "the bottom of the content does not move")
    equal(withNotch.height, without.height - 32, "the notched screen gives the content less height, never more width")
    equal(withNotch.width, 512, "width of the content")
    check(withNotch.minX >= 0 && withNotch.maxX <= panelSz.width, "content inside the panelSz")
}
check(NotchContentLayout.contentFrame(panelSize: panelSz, bodyWidth: 560, shapeHeight: 30, clearBand: 32).height == 0, "a body too short for the clearBand0 gives an empty content, never a negative one")

// MARK: - Notch request shape: fitted to its content, within a share of the screen

// A 14-inch MacBook Pro at its default resolution: 982 pt tall, a 32 pt notch.
let laptopHeight: CGFloat = 982
func shapeLimit(_ expanded: Bool, band: CGFloat = 32, screen: CGFloat = laptopHeight) -> CGFloat {
    NotchContentLayout.requestShapeLimit(expanded: expanded, clearBand: band, screenHeight: screen)
}
func shapeFit(_ content: CGFloat, expanded: Bool, details: Bool, band: CGFloat = 32, screen: CGFloat = laptopHeight) -> (shapeHeight: CGFloat, details: Bool) {
    NotchContentLayout.requestFit(contentHeight: content, expanded: expanded, detailsOffered: details, clearBand: band, screenHeight: screen)
}
equal(shapeLimit(true), 392, "detailed view on a 982 pt notched screen: 40 % of it, no longer the 442 pt it always took")
equal(shapeLimit(false), 314, "simple view on that screen: the 282 pt and the band it always had")
equal(shapeLimit(true, band: 0, screen: 1440), 410, "a tall screen: never more than the 410 pt of the detailed view")
equal(shapeLimit(false, band: 0, screen: 1440), 282, "a tall screen, simple view: 282 pt")
equal(shapeLimit(true, band: 0, screen: 640), 256, "a scaled 640 pt screen: 40 % of it")
equal(shapeLimit(false, band: 0, screen: 640), 256, "a scaled 640 pt screen: the simple view is no taller than the detailed one")
equal(shapeLimit(true, screen: 300), NotchContentLayout.requestContentFloor + 32 + 26, "a tiny screen: never under the floor (header, a line of text, the buttons)")
for screen: CGFloat in [300, 640, 768, 900, 982, 1117, 1440, 2160] {
    for band: CGFloat in [0, 32, 38] {
        // The window is fixed: the tallest shape leaves room for its spring's overshoot (about 4 % of the way it travels).
        check(shapeLimit(true, band: band, screen: screen) + 20 <= panelSz.height, "the tallest shape fits the window with its spring (screen \(screen), band \(band))")
        check(shapeLimit(false, band: band, screen: screen) <= shapeLimit(true, band: band, screen: screen), "the simple view is never taller than the detailed one (screen \(screen), band \(band))")
    }
}
// A case seen in use: a confirmation with two short fields took 442 pt of a 982 pt screen, mostly empty.
let confirmation = shapeFit(215.4, expanded: true, details: false)
equal(confirmation.shapeHeight, 216 + 32 + 26, "a short confirmation: its content (rounded up), the band and the gaps")
check(!confirmation.details, "a gesture offers no Details")
equal(shapeFit(900, expanded: true, details: false).shapeHeight, 392, "a long request: the screen's limit, the text scrolls")
equal(shapeFit(900, expanded: true, details: false, band: 0, screen: 1440).shapeHeight, 410, "a long request on a tall screen: 410 pt")
// A simple request: Details only where it changes the height.
let fitsSimple = shapeFit(200, expanded: false, details: true)
check(fitsSimple == (258, false), "a short simple request: fitted, no Details (it would change nothing): \(fitsSimple)")
let overSimple = shapeFit(300, expanded: false, details: true)
check(overSimple == (314, true), "a simple request taller than the simple view: that view's height, Details to see more: \(overSimple)")
check(shapeFit(300, expanded: true, details: true) == (358, true), "the same, Details pressed: fitted to all of it, Less to come back")
check(shapeFit(600, expanded: true, details: true) == (392, true), "a long one, Details pressed: the screen's limit")
check(shapeFit(600, expanded: false, details: true, band: 0, screen: 640) == (256, false), "a small screen where both views are as tall: no Details")

// Strict reading of the file.
func decode(_ text: String) -> SavedPlacement? { WindowPlacement.decode(Data(text.utf8)) }
check(decode(#"{"version":1,"screen":"A1B2-C3"}"#) != nil, "normal file")
check(decode(#"{"version":1,"screen":"A1","frame":{"x":0,"y":0,"w":0.9,"h":0.9}}"#) != nil, "with frame")
check(decode(#"{"version":2,"screen":"A1"}"#) == nil, "other version")
check(decode(#"{"version":1,"screen":"../../etc"}"#) == nil, "screen outside the alphabet")
check(decode(#"{"version":1,"screen":"A1","frame":{"x":0,"y":0,"w":1e308,"h":1}}"#) == nil, "huge value")
check(decode(#"{"version":1,"screen":"A1","frame":{"x":0,"y":0,"w":-1,"h":1}}"#) == nil, "negative width")
check(decode(#"{"version":1,"screen":"A1","frame":{"x":0,"y":0,"w":0,"h":0}}"#) == nil, "zero width")
check(decode("not json") == nil, "unreadable")
check(decode(String(repeating: " ", count: 5000) + #"{"version":1,"screen":"A1"}"#) == nil, "too big")
let encoded = try! JSONEncoder().encode(SavedPlacement(screen: "ABCD", frame: .init(x: 0.1, y: 0.2, w: 0.3, h: 0.4)))
equal(WindowPlacement.decode(encoded), SavedPlacement(screen: "ABCD", frame: .init(x: 0.1, y: 0.2, w: 0.3, h: 0.4)), "round trip")

// Language of the native strings: the page's signal is read strictly.
equal(Language.parseSignal("lang:de").code, "de", "known language")
equal(Language.parseSignal("lang:system").valid, true, "system")
equal(Language.parseSignal("lang:system").code, nil, "system: no language imposed")
check(!Language.parseSignal("lang:xx").valid, "unknown language refused")
check(!Language.parseSignal("lang:zh-Hans").valid, "the code is zh, not zh-Hans")
check(!Language.parseSignal("open-settings").valid, "other signal")
equal(Language.folder("zh"), "zh-Hans", "Simplified Chinese: zh-Hans folder")
equal(Language.folder("de"), "de", "folder = code")
equal(Language.supported.count, 8, "eight languages")

// Quitting while work is running: when to ask, and how the engine's answer is read.
check(QuitPolicy.needsProbe(systemQuit: false, forced: false, engineUp: true), "the person quits with the engine up: ask the engine")
check(!QuitPolicy.needsProbe(systemQuit: true, forced: false, engineUp: true), "shutdown never waits for a dialog")
check(!QuitPolicy.needsProbe(systemQuit: false, forced: true, engineUp: true), "SIGTERM ends at once")
check(!QuitPolicy.needsProbe(systemQuit: false, forced: false, engineUp: false), "no engine, nothing to stop")
check(QuitImpact(sessions: 0, meetings: 0, queuedMessages: 2).isBusy, "queued sends alone require confirmation")
equal(QuitImpact(sessions: 0, meetings: 0, queuedMessages: 2).lines.map { $0.key }, ["quit.queuedMessages"], "queued count is shown")
equal(QuitPolicy.decision(for: QuitImpact(sessions: 0, meetings: 0)), .quitNow, "nothing busy: quit at once")
equal(QuitPolicy.decision(for: QuitImpact(sessions: 2, meetings: 0)), .confirm(QuitImpact(sessions: 2, meetings: 0)), "busy: ask")
equal(QuitPolicy.decision(for: QuitImpact(sessions: 0, meetings: 1)), .confirm(QuitImpact(sessions: 0, meetings: 1)), "a meeting alone is work")
equal(QuitPolicy.decision(for: nil), .confirmUnknown, "no answer: ask without counts")
equal(QuitImpact(sessions: 2, meetings: 0, queuedMessages: 1).lines.map { $0.key }, ["quit.sessions", "quit.queuedMessages"], "only what is not zero")
equal(QuitImpact(sessions: 2, meetings: 0, queuedMessages: 1).lines.map { $0.count }, [2, 1], "counts")

let quitID = QuitPolicy.newRequestID()
check(quitID.hasPrefix("host-quit-") && quitID.count == 10 + 32, "identifier: prefix and 128 random bits")
check(quitID != QuitPolicy.newRequestID(), "identifier: not repeated")
let quitRequest = String(decoding: QuitPolicy.requestLine(id: quitID), as: UTF8.self)
check(!quitRequest.contains("\n") && quitRequest.contains("\"method\":\"host.quitImpact\"") && quitRequest.contains(quitID), "request: one line, our method and identifier")
let okLine = #"{"type":"response","id":"\#(quitID)","ok":true,"result":{"sessions":3,"meetings":1}}"#
equal(QuitPolicy.answer(in: okLine, id: quitID), QuitImpact(sessions: 3, meetings: 1), "answer read")
check(QuitPolicy.answer(in: okLine, id: "host-quit-other") == nil, "another identifier is not our answer")
check(QuitPolicy.answer(in: #"{"type":"response","id":"\#(quitID)","ok":false,"error":{"code":"not_synced"}}"#, id: quitID) == nil, "an error is no answer")
check(QuitPolicy.answer(in: #"{"type":"response","id":"\#(quitID)","ok":true,"result":{"sessions":-1,"meetings":0}}"#, id: quitID) == nil, "negative count refused")
check(QuitPolicy.answer(in: #"{"type":"response","id":"\#(quitID)","ok":true,"result":{"sessions":1}}"#, id: quitID) == nil, "missing counts refused")
check(QuitPolicy.answer(in: #"{"type":"event","id":"\#(quitID)","ok":true,"result":{"sessions":1,"meetings":0}}"#, id: quitID) == nil, "only a response counts")
check(QuitPolicy.answer(in: "not json \(quitID)", id: quitID) == nil, "unreadable line")

// The probe: lines untouched without a question; our answer taken out; exactly one completion; timeout means unknown.
let probeIdle = QuitProbe()
equal(probeIdle.filter(["a", "b"]), ["a", "b"], "no question: lines untouched")
let probe = QuitProbe()
var sent = [Data](), completions = [QuitImpact?]()
probe.ask(send: { sent.append($0) }, timeout: 30, deliver: { $0() }, completion: { completions.append($0) })
equal(sent.count, 1, "one request sent")
let asked = String(decoding: sent[0], as: UTF8.self)
let askedID = asked.components(separatedBy: "\"id\":\"")[1].components(separatedBy: "\"")[0]
equal(probe.filter(["x", #"{"type":"response","id":"w-1","ok":true,"result":{}}"#]).count, 2, "other responses pass")
equal(completions.count, 0, "no completion yet")
let passed = probe.filter(["before", #"{"type":"response","id":"\#(askedID)","ok":true,"result":{"sessions":1,"meetings":0}}"#, "after"])
equal(passed, ["before", "after"], "our answer is taken out of the stream")
equal(completions.count, 1, "completion once")
equal(completions.first ?? nil, QuitImpact(sessions: 1, meetings: 0), "completion carries the counts")
equal(probe.filter(["late"]), ["late"], "after the answer: lines untouched again")
let probeSilent = QuitProbe()
var silent = [QuitImpact?]()
var silentDone = false
probeSilent.ask(send: { _ in }, timeout: 0.05, deliver: { $0() }, completion: { silent.append($0); silentDone = true })
for _ in 0..<100 where !silentDone { Thread.sleep(forTimeInterval: 0.02) }
check(silentDone && silent.count == 1 && silent[0] == nil, "timeout: completion with no answer")
let probeError = QuitProbe()
var errored = [QuitImpact?]()
var errorID = ""
probeError.ask(send: { errorID = String(decoding: $0, as: UTF8.self).components(separatedBy: "\"id\":\"")[1].components(separatedBy: "\"")[0] }, timeout: 30, deliver: { $0() }, completion: { errored.append($0) })
equal(probeError.filter([#"{"type":"response","id":"\#(errorID)","ok":false,"error":{"code":"not_synced"}}"#]), [], "an error answer is taken out too")
check(errored.count == 1 && errored[0] == nil, "an error answer means unknown")

// MARK: - Drag strip holes

let win = CGSize(width: 1000, height: 700)
equal(DragHoles.parseSignal("holes:[[10,12,100,32],[200.5,12,40,32]]", windowSize: win), [CGRect(x: 10, y: 12, width: 100, height: 32), CGRect(x: 200.5, y: 12, width: 40, height: 32)], "holes: two rectangles")
equal(DragHoles.parseSignal("holes:[]", windowSize: win), [], "holes: empty list is valid (clears the holes)")
equal(DragHoles.parseSignal("holes:[[950,-10,200,40]]", windowSize: win), [CGRect(x: 950, y: 0, width: 50, height: 30)], "holes: clamped to the window")
equal(DragHoles.parseSignal("holes:[[2000,0,10,10]]", windowSize: win), [], "holes: outside the window is dropped")
equal(DragHoles.parseSignal("holes:[[5,5,0,10]]", windowSize: win), [], "holes: empty rectangle is dropped")
check(DragHoles.parseSignal("lang:de", windowSize: win) == nil, "holes: other signal")
check(DragHoles.parseSignal("holes:", windowSize: win) == nil, "holes: no JSON")
check(DragHoles.parseSignal("holes:{\"a\":1}", windowSize: win) == nil, "holes: not an array")
check(DragHoles.parseSignal("holes:[[1,2,3]]", windowSize: win) == nil, "holes: three numbers")
check(DragHoles.parseSignal("holes:[[1,2,3,4,5]]", windowSize: win) == nil, "holes: five numbers")
check(DragHoles.parseSignal("holes:[[1,2,3,\"4\"]]", windowSize: win) == nil, "holes: a string instead of a number")
check(DragHoles.parseSignal("holes:[[1,2,3,true]]", windowSize: win) == nil, "holes: a boolean instead of a number")
check(DragHoles.parseSignal("holes:[[1,2,3,null]]", windowSize: win) == nil, "holes: null")
check(DragHoles.parseSignal("holes:[[1,2,-3,4]]", windowSize: win) == nil, "holes: negative size")
check(DragHoles.parseSignal("holes:[[1,2,1e999,4]]", windowSize: win) == nil, "holes: infinite")
check(DragHoles.parseSignal("holes:[[NaN,2,3,4]]", windowSize: win) == nil, "holes: NaN is not JSON")
check(DragHoles.parseSignal("holes:[[1,2,3,4]]", windowSize: CGSize(width: 0, height: 0)) == nil, "holes: no window")
let manyHoles = "holes:[" + Array(repeating: "[1,1,2,2]", count: DragHoles.maxRects).joined(separator: ",") + "]"
equal(DragHoles.parseSignal(manyHoles, windowSize: win)?.count, DragHoles.maxRects, "holes: exactly the maximum")
let tooManyHoles = "holes:[" + Array(repeating: "[1,1,2,2]", count: DragHoles.maxRects + 1).joined(separator: ",") + "]"
check(DragHoles.parseSignal(tooManyHoles, windowSize: win) == nil, "holes: one too many")
check(DragHoles.parseSignal("holes:[" + String(repeating: " ", count: DragHoles.maxSignalBytes) + "]", windowSize: win) == nil, "holes: message too long")

let band = [CGRect(x: 100, y: 12, width: 80, height: 32)]
// Not flipped (bottom-left origin) view 700 high: page y = 700 - point.y.
check(DragHoles.contains(band, point: CGPoint(x: 120, y: 700 - 14), flipped: false, height: 700), "contains: top edge of a button, not flipped")
check(!DragHoles.contains(band, point: CGPoint(x: 120, y: 700 - 5), flipped: false, height: 700), "contains: above the button, not flipped")
check(!DragHoles.contains(band, point: CGPoint(x: 120, y: 14), flipped: false, height: 700), "contains: bottom of a not-flipped view is not the band")
check(DragHoles.contains(band, point: CGPoint(x: 120, y: 14), flipped: true, height: 700), "contains: flipped view, same y as the page")
check(!DragHoles.contains(band, point: CGPoint(x: 99, y: 14), flipped: true, height: 700), "contains: left of the button")
check(!DragHoles.contains(band, point: CGPoint(x: 180, y: 14), flipped: true, height: 700), "contains: right edge is outside")
check(!DragHoles.contains([], point: CGPoint(x: 120, y: 14), flipped: true, height: 700), "contains: no holes")

// Sound synthesis and admission are pure: never open an app or an audio device in unit tests.
if let path = CommandLine.arguments.dropFirst().first,
   let data = FileManager.default.contents(atPath: path),
   let bank = try? JSONDecoder().decode(SoundBank.self, from: data) {
    for name in bank.sounds.keys.sorted() {
        let samples = bank.samples(name)
        check(!samples.isEmpty && samples.count < bank.sampleRate, "sound: short samples")
        equal(samples.first, Int16(0), "sound: zero attack")
        equal(samples.last, Int16(0), "sound: zero release")
        check(samples.map { abs(Int($0)) }.max()! < 3277, "sound: quiet headroom")
        equal(bank.wav(name).count, 44 + samples.count * 2, "sound: WAV header")
    }
    var policy = SoundPolicy()
    check(!policy.allow(category: "needsYou", now: 0, foreground: true, looking: true, bank: bank), "sound: already looking")
    check(!policy.allow(category: "finished", now: 0, foreground: false, looking: false, bank: bank), "sound: background finish")
    var admitted = 0
    for i in 0..<100 {
        if policy.allow(category: "needsYou", now: Double(i), foreground: false, looking: false, bank: bank) { admitted += 1 }
    }
    equal(admitted, 1, "sound: request burst")
    check(!policy.allow(category: "finished", now: 1499, foreground: true, looking: false, bank: bank), "sound: global gap")
    check(policy.allow(category: "needsYou", now: 5000, foreground: false, looking: false, bank: bank), "sound: next request after gap")
    check(policy.allow(category: "interface", now: 7000, foreground: false, looking: false, bank: bank, ownAction: true), "sound: own notch action in the background")
    check(policy.allow(category: "needsYou", now: 7100, foreground: false, looking: false, bank: bank) == false, "sound: request keeps its own category gap")
    check(policy.allow(category: "needsYou", now: 12_001, foreground: false, looking: false, bank: bank), "sound: next request after its gap")
    check(policy.allow(category: "finished", now: 12_500, foreground: true, looking: false, bank: bank) == false, "sound: other cues keep the global gap")
    check(policy.allow(category: "interface", now: 12_600, foreground: true, looking: false, bank: bank), "sound: interface feedback ignores the global gap")
    var fresh = SoundPolicy()
    _ = fresh.allow(category: "interface", now: 0, foreground: true, looking: false, bank: bank)
    check(fresh.allow(category: "needsYou", now: 100, foreground: false, looking: false, bank: bank), "sound: a request is not dropped by another cue's global gap")
    var own = SoundPolicy()
    _ = own.allow(category: "interface", now: 0, foreground: true, looking: false, bank: bank)
    check(own.allow(category: "finished", now: 100, foreground: true, looking: false, bank: bank), "sound: interface feedback holds no other cue back")
} else { check(false, "sound: shared bank available") }

// Drops: only local image files reach the page, 1 to 10 of them.
let img = { (name: String) in URL(fileURLWithPath: "/tmp/\(name)") }
let plain = { (_: URL) in true }
check(DropPolicy.accepts([img("a.png"), img("b.JPG"), img("c.webp"), img("d.gif"), img("e.jpeg")], isPlainFile: plain), "drop: images pass")
check(!DropPolicy.accepts([], isPlainFile: plain), "drop: nothing is not a drop")
check(!DropPolicy.accepts([img("a.png"), img("notes.txt")], isPlainFile: plain), "drop: one other file refuses the whole drag")
check(!DropPolicy.accepts([img("a.svg")], isPlainFile: plain), "drop: SVG is not one of the four types")
check(!DropPolicy.accepts([URL(fileURLWithPath: "/tmp/folder.png", isDirectory: true)], isPlainFile: plain), "drop: a folder named like an image")
check(!DropPolicy.accepts([URL(string: "https://example.com/a.png")!], isPlainFile: plain), "drop: a link is not a file")
check(!DropPolicy.accepts(Array(repeating: img("a.png"), count: 11), isPlainFile: plain), "drop: 11 images are too many")
// On disk: a real file passes; a symbolic link, a folder named like an image and a missing file do not.
let dropDir = FileManager.default.temporaryDirectory.appendingPathComponent("shelltown-drop-\(getpid())")
try? FileManager.default.createDirectory(at: dropDir, withIntermediateDirectories: true)
let realPng = dropDir.appendingPathComponent("real.png"), linkPng = dropDir.appendingPathComponent("link.png"), dirPng = dropDir.appendingPathComponent("dir.png")
try? Data([0x89, 0x50, 0x4E, 0x47]).write(to: realPng)
try? FileManager.default.createSymbolicLink(at: linkPng, withDestinationURL: realPng)
try? FileManager.default.createDirectory(at: dirPng, withIntermediateDirectories: true)
check(DropPolicy.accepts([realPng]), "drop: a real image file on disk")
check(!DropPolicy.accepts([linkPng]), "drop: a symbolic link named like an image")
check(!DropPolicy.accepts([URL(fileURLWithPath: dirPng.path)]), "drop: a folder named like an image, without a trailing slash")
check(!DropPolicy.accepts([dropDir.appendingPathComponent("missing.png")]), "drop: a file that does not exist")
try? FileManager.default.removeItem(at: dropDir)


// MARK: - Problem report

equal(ProblemReport.issuesURL(repository: "https://github.com/someone/shelltown")?.absoluteString, "https://github.com/someone/shelltown/issues", "report: the project's issues")
for bad in ["", "github.com/a/b", "http://github.com/a/b", "https://github.com", "https://github.com/a/b?x=1", "https://github.com/a/b#x",
            "https://user@github.com/a/b", "https://github.com/a b", "https://github.com/a/b\n", "https://github.com/a//b", "javascript:x", "file:///etc"] {
    check(ProblemReport.issuesURL(repository: bad) == nil, "report: not a plain https page (\(bad.debugDescription))")
}
check(ProblemReport.due(now: 100, last: nil), "feedback: the page's first request opens the issues")
check(!ProblemReport.due(now: 101.9, last: 100), "feedback: a second request within 2 s opens nothing")
check(ProblemReport.due(now: 102, last: 100), "feedback: after 2 s a request opens the issues again")
check(ProblemReport.due(now: 5, last: 100), "feedback: a clock that went back does not block the button for good")

// MARK: - Notch hover summary: where the pointer still counts as on it

// A panel stuck to the top of a built-in display placed to the right of the main one; its housing is at the top centre.
let summaryPanel = CGRect(x: 3104, y: 722, width: 640, height: 470)
// The summary under a 32 pt notch: lines alone (as before the player), the player alone, the player above the lines.
let onlyLines = NotchContentLayout.summary(panelSize: panelSz, bodyWidth: 560, clearBand: 32, playerHeight: nil, lineCount: 1)
check(onlyLines.player == nil, "summary: no player when nothing plays")
equal(onlyLines.lines, CGRect(x: 68, y: 391, width: 504, height: 23), "summary: one line, where it always was")
equal(onlyLines.shapeHeight, 83, "summary: one line, the height it always had")
let onlyPlayer = NotchContentLayout.summary(panelSize: panelSz, bodyWidth: 560, clearBand: 32, playerHeight: 52, lineCount: 0)
check(onlyPlayer.lines == nil, "summary: no text when there is none to show")
equal(onlyPlayer.player, CGRect(x: 68, y: 374, width: 504, height: 52), "summary: the player 12 pt under the notch")
equal(onlyPlayer.shapeHeight, 110, "summary: the shape around the player alone")
let playerAndLines = NotchContentLayout.summary(panelSize: panelSz, bodyWidth: 560, clearBand: 32, playerHeight: 52, lineCount: 2)
equal(playerAndLines.player, onlyPlayer.player, "summary: lines do not move the player")
equal(playerAndLines.lines, CGRect(x: 68, y: 324, width: 504, height: 40), "summary: the lines 10 pt under the player")
equal(playerAndLines.shapeHeight, 150, "summary: the shape around both")
for layout in [onlyLines, onlyPlayer, playerAndLines] {
    for frame in [layout.player, layout.lines].compactMap({ $0 }) {
        check(frame.maxY <= panelSz.height - 32 && frame.minY >= panelSz.height - layout.shapeHeight, "summary: everything under the notch and inside the shape")
    }
}
let reach = NotchContentLayout.summaryReach(panelFrame: summaryPanel, bodyWidth: 560, shapeHeight: onlyPlayer.shapeHeight)
check(reach.contains(CGPoint(x: summaryPanel.midX, y: summaryPanel.maxY - 1)), "summary: the pointer in the notch is on it")
check(reach.contains(CGPoint(x: summaryPanel.midX, y: summaryPanel.maxY)), "summary: the very top edge of the screen is on it")
check(reach.contains(CGPoint(x: summaryPanel.midX + 270, y: summaryPanel.maxY - 100)), "summary: a button at the right of the player is on it")
check(reach.contains(CGPoint(x: summaryPanel.midX, y: summaryPanel.maxY - 130)), "summary: just under the shape, still on it")
check(!reach.contains(CGPoint(x: summaryPanel.midX, y: summaryPanel.maxY - 140)), "summary: further down, the pointer has left")
check(!reach.contains(CGPoint(x: summaryPanel.midX - 310, y: summaryPanel.maxY - 10)), "summary: in the menu bar beside it, the pointer has left")
check(!reach.contains(CGPoint(x: summaryPanel.midX, y: summaryPanel.minY + 10)), "summary: the bottom of the (transparent) panel is not the summary")

// MARK: - Notch player: what the Mac plays

func nowPlaying(_ json: String) -> NowPlaying? { NowPlaying.parse(Data(json.utf8), now: 1000) }
let song = nowPlaying(#"{"v":1,"app":"Player","playing":true,"title":"Night Shift","artist":"The Band","duration":200,"elapsed":40,"rate":1,"at":990}"#)
equal(song, NowPlaying(title: "Night Shift", artist: "The Band", playing: true, duration: 200, elapsed: 40, at: 990, rate: 1), "player: a track is read")
equal(song?.position(now: 1000), 50, "player: the position moves with the clock")
equal(song?.progress(now: 1000), 0.25, "player: progress")
equal(song?.position(now: 5000), 200, "player: never past the end")
equal(song?.position(now: 900), 40, "player: a time in the future does not rewind")
check(nowPlaying(#"{"v":1}"#) == nil, "player: nothing playing")
check(nowPlaying(#"{"v":1,"playing":true,"title":" \n "}"#) == nil, "player: a blank title is nothing")
check(nowPlaying(#"{"v":1,"playing":true,"title":5}"#) == nil, "player: a title that is not text")
check(nowPlaying(#"{"v":2,"playing":true,"title":"x"}"#) == nil, "player: another version")
check(nowPlaying("[1]") == nil && nowPlaying("not json") == nil && nowPlaying("") == nil, "player: not the bridge's line")
check(nowPlaying(String(repeating: " ", count: NowPlaying.maxOutput) + #"{"v":1,"title":"x"}"#) == nil, "player: a line too long is not read")
let pausedSong = nowPlaying(#"{"v":1,"playing":false,"title":"x","elapsed":30,"rate":1,"at":0}"#)
equal(pausedSong?.position(now: 1000), 30, "player: paused, the clock stands still")
// A press on play/pause, shown before the player answers: stopped where it is, started again from there.
let stopped = song?.toggled(now: 1000)
check(stopped?.playing == false && stopped?.position(now: 1000) == 50 && stopped?.position(now: 2000) == 50, "player: pausing keeps the position")
let resumed = nowPlaying(#"{"v":1,"playing":false,"title":"x","duration":200,"elapsed":30,"rate":0,"at":0}"#)?.toggled(now: 1000)
check(resumed?.playing == true && resumed?.position(now: 1000) == 30 && resumed?.position(now: 1010) == 40, "player: resuming starts the clock again from there")
let stream = nowPlaying(#"{"v":1,"playing":true,"title":"Radio","artist":null,"app":"Browser","duration":0,"elapsed":"x","rate":50}"#)
equal(stream?.artist, "Browser", "player: without an artist, the app's name")
check(stream != nil && stream?.duration == nil && stream?.progress(now: 2000) == nil, "player: a stream has no duration, so no progress")
equal(stream?.elapsed, 0, "player: an unreadable position is the start")
equal(stream?.at, 1000, "player: without a time, now")
equal(stream?.rate, 4, "player: a speed is bounded")
// The text is untrusted: one line of visible characters, bounded.
equal(NowPlaying.clean("  a\u{202E}b\n\tc\u{0}\u{E000}  ", max: 80), "a b c", "player text: controls, bidi and line breaks become one space")
equal(NowPlaying.clean("a\u{200B}\u{00A0}\u{2028}b", max: 80), "a b", "player text: invisible and odd spaces collapse")
equal(NowPlaying.clean("été 東京 🎵 #1 (live)", max: 80), "été 東京 🎵 #1 (live)", "player text: ordinary text is kept")
equal(NowPlaying.clean(String(repeating: "x", count: 200), max: 10), "xxxxxxxxx…", "player text: bounded")
equal(NowPlaying.clean("e" + String(repeating: "\u{0301}", count: 50), max: 80).unicodeScalars.count, 3, "player text: stacked marks are capped")
equal(NowPlaying.clean("\u{0301}a", max: 80), "a", "player text: a mark with no letter is dropped")
equal(nowPlaying(#"{"v":1,"title":"\#(String(repeating: "t", count: 500))"}"#)?.title.count, NowPlaying.maxTitle, "player: a long title is cut")
equal(NowPlaying.clock(72), "1:12", "clock: minutes")
equal(NowPlaying.clock(3723), "1:02:03", "clock: hours")
equal(NowPlaying.clock(-5), "0:00", "clock: never negative")
equal(NowPlaying.clock(.nan), "0:00", "clock: not a number")

// MARK: - Notch: what the helper refuses, the engine escapes

// The engine makes visible every scalar listed in hidden_scalars.txt (strict.rs, `needs_escape`). Each scalar the helper's own
// rule refuses must be in that list, or a request carrying it would be refused with no acknowledgement and fall back to the terminal.
let hiddenListPath = CommandLine.arguments.dropFirst(2).first ?? ""
let hiddenRanges: [ClosedRange<UInt32>] = ((try? String(contentsOfFile: hiddenListPath, encoding: .utf8)) ?? "")
    .split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
    .filter { !$0.isEmpty && !$0.hasPrefix("#") }
    .compactMap { line in
        let ends = line.split(separator: "-").compactMap { UInt32($0, radix: 16) }
        return ends.count == 2 && ends[0] <= ends[1] ? ends[0]...ends[1] : nil
    }
check(hiddenRanges.count > 20, "hidden scalars: the engine's list is read (\(hiddenListPath))")
var unescaped: [String] = []
for value in UInt32(0)...0x10FFFF {
    guard let scalar = Unicode.Scalar(value), DisplayModel.isHidden(scalar) else { continue }
    if !hiddenRanges.contains(where: { $0.contains(value) }) { unescaped.append(String(value, radix: 16, uppercase: true)) }
}
check(unescaped.isEmpty, "hidden scalars: the helper refuses scalars the engine does not escape: \(unescaped.prefix(20))")

// MARK: - The dock's browser

equal(BrowserPolicy.parseSignal(#"browser:{"op":"open","url":"http://localhost:5173/"}"#), .open(URL(string: "http://localhost:5173/")!), "browser: open a local server")
equal(BrowserPolicy.parseSignal(#"browser:{"op":"open","url":"https://claude.ai/artifact/abc"}"#), .open(URL(string: "https://claude.ai/artifact/abc")!), "browser: open https")
for bad in ["file:///etc/passwd", "shelltown://app/index.html", "javascript:alert(1)", "data:text/html,hi", "about:blank", "ftp://example.com/", "http://", "https:///path"] {
    check(BrowserPolicy.parseSignal(#"browser:{"op":"open","url":"\#(bad)"}"#) == nil, "browser: refuses \(bad)")
}
check(BrowserPolicy.parseSignal(#"browser:{"op":"open","url":"https://example.com/\#(String(repeating: "a", count: 2100))"}"#) == nil, "browser: an address too long")
check(BrowserPolicy.parseSignal(#"browser:{"op":"open"}"#) == nil, "browser: open without an address")
equal(BrowserPolicy.parseSignal(#"browser:{"op":"back"}"#), .back, "browser: back")
equal(BrowserPolicy.parseSignal(#"browser:{"op":"forward"}"#), .forward, "browser: forward")
equal(BrowserPolicy.parseSignal(#"browser:{"op":"reload"}"#), .reload, "browser: reload")
equal(BrowserPolicy.parseSignal(#"browser:{"op":"stop"}"#), .stop, "browser: stop")
check(BrowserPolicy.parseSignal(#"browser:{"op":"evaluate","url":"https://example.com"}"#) == nil, "browser: an unknown operation")
check(BrowserPolicy.parseSignal("browser:not json") == nil, "browser: not JSON")
check(BrowserPolicy.parseSignal("holes:[]") == nil, "browser: another signal")
check(BrowserPolicy.parseSignal("browser:" + String(repeating: " ", count: BrowserPolicy.maxSignalBytes)) == nil, "browser: message too long")
equal(BrowserPolicy.parsePane(#"pane:{"kind":"browser","rect":[600,38,400,662]}"#, kind: "browser", windowSize: win), .some(CGRect(x: 600, y: 38, width: 400, height: 662)), "pane: a rectangle")
equal(BrowserPolicy.parsePane(#"pane:{"kind":"browser","rect":null}"#, kind: "browser", windowSize: win), .some(nil), "pane: hidden")
equal(BrowserPolicy.parsePane(#"pane:{"kind":"browser","rect":[900,38,400,900]}"#, kind: "browser", windowSize: win), .some(CGRect(x: 900, y: 38, width: 100, height: 662)), "pane: clamped to the window")
check(BrowserPolicy.parsePane(#"pane:{"kind":"browser","rect":[990,38,400,900]}"#, kind: "browser", windowSize: win) == nil, "pane: too small once clamped")
check(BrowserPolicy.parsePane(#"pane:{"kind":"simulator","rect":null}"#, kind: "browser", windowSize: win) == nil, "pane: another kind")
check(BrowserPolicy.parsePane(#"pane:{"kind":"browser","rect":[1,2,3,true]}"#, kind: "browser", windowSize: win) == nil, "pane: a boolean")
check(BrowserPolicy.parsePane(#"pane:{"kind":"browser","rect":[1,2,-3,4]}"#, kind: "browser", windowSize: win) == nil, "pane: negative size")
check(BrowserPolicy.parsePane(#"pane:{"kind":"browser"}"#, kind: "browser", windowSize: win) == nil, "pane: no rectangle")
let state = BrowserPolicy.stateEvent(url: URL(string: "http://localhost:5173/a"), title: "App\u{202E}\u{7}x", canGoBack: true, canGoForward: false, loading: true)
equal(state["url"] as? String, "http://localhost:5173/a", "browser state: the address")
equal(state["title"] as? String, "Appx", "browser state: the title without controls or direction marks")
check(state["type"] as? String == "browser" && state["canGoBack"] as? Bool == true && state["loading"] as? Bool == true, "browser state: flags")
equal(BrowserPolicy.stateEvent(url: URL(string: "file:///Users/x/secret"), title: nil, canGoBack: false, canGoForward: false, loading: false)["url"] as? String, "", "browser state: never a file path")
equal(BrowserPolicy.clean(String(repeating: "t", count: 500), max: BrowserPolicy.maxTitleCharacters).count, BrowserPolicy.maxTitleCharacters, "browser state: a long title is cut")
check(state["failure"] is NSNull, "browser state: no failure")
equal(BrowserPolicy.stateEvent(url: URL(string: "http://127.0.0.1:9/"), title: nil, canGoBack: false, canGoForward: false, loading: false, failure: .connect)["failure"] as? String, "connect", "browser state: a failure")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorCannotConnectToHost), .connect, "browser failure: a server stopped")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorTimedOut), .connect, "browser failure: no answer")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorCannotFindHost), .host, "browser failure: an unknown host")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorServerCertificateUntrusted), .certificate, "browser failure: an untrusted certificate")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorServerCertificateHasBadDate), .certificate, "browser failure: an expired certificate")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorAppTransportSecurityRequiresSecureConnection), .insecure, "browser failure: plain http refused")
equal(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorBadServerResponse), .other, "browser failure: another reason")
equal(BrowserPolicy.failure(domain: "NSPOSIXErrorDomain", code: 1), .other, "browser failure: another domain")
check(BrowserPolicy.failure(domain: NSURLErrorDomain, code: NSURLErrorCancelled) == nil, "browser failure: a cancelled load says nothing")
check(BrowserPolicy.failure(domain: "WebKitErrorDomain", code: 102) == nil, "browser failure: a load we refused (download, scheme) says nothing")
equal(BrowserPolicy.Failure.allCases.map(\.rawValue), ["connect", "host", "certificate", "insecure", "crashed", "other"], "browser failure: the names the page translates")
// A browsed page's dialogs name its origin, as plain bounded text; a page that loops on them can be stopped.
equal(BrowserPolicy.dialogOrigin(scheme: "http", host: "localhost", port: 5173), "http://localhost:5173", "browser dialog: the origin with its port")
equal(BrowserPolicy.dialogOrigin(scheme: "HTTPS", host: "example.com", port: 0), "https://example.com", "browser dialog: the default port is not shown")
equal(BrowserPolicy.dialogOrigin(scheme: "http", host: "::1", port: 8000), "http://[::1]:8000", "browser dialog: an IPv6 host in brackets")
equal(BrowserPolicy.dialogOrigin(scheme: "http", host: "web_1", port: 3000), "http://web_1:3000", "browser dialog: a container's name, underscore included")
check({ if case .failure(.badHost) = ExternalLinkPolicy.evaluate(URL(string: "http://web_1:3000/")!) { return true }; return false }(), "links: opening web_1 elsewhere stays refused (the line then has no button)")
// Only a challenge that would make the person type a password is cancelled; single sign-on and certificates keep WebKit's handling.
for method in [NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodDefault] {
    check(BrowserPolicy.asksForPassword(method: method), "browser password: \(method) asks for one, cancelled")
}
for method in [NSURLAuthenticationMethodNegotiate, NSURLAuthenticationMethodNTLM, NSURLAuthenticationMethodClientCertificate, NSURLAuthenticationMethodServerTrust] {
    check(!BrowserPolicy.asksForPassword(method: method), "browser password: \(method) keeps WebKit's own handling")
}
for (scheme, host) in [("", ""), ("file", ""), ("data", ""), ("shelltown", "app"), ("http", ""), ("https", "аpple.com"), ("http", "a b"), ("http", "x\u{202E}y")] {
    check(BrowserPolicy.dialogOrigin(scheme: scheme, host: host, port: 0) == nil, "browser dialog: no sheet for the origin \(scheme)://\(host)")
}
equal(BrowserPolicy.dialogText("<b>Saved</b>\u{202E}\u{7}\nnext"), "<b>Saved</b>\nnext", "browser dialog: markup shown as text, controls and direction marks gone, lines kept")
equal(BrowserPolicy.dialogText(String(repeating: "a", count: 5000)), String(repeating: "a", count: BrowserPolicy.maxDialogCharacters) + "…", "browser dialog: a long text is cut, and says so")
equal(BrowserPolicy.dialogText(String(repeating: "a", count: BrowserPolicy.maxDialogCharacters)).count, BrowserPolicy.maxDialogCharacters, "browser dialog: a text at the limit is whole")
// What a reader cannot see, or that changes how the rest reads, never reaches a sheet (nor the page).
for (hidden, name) in [("\u{061C}", "Arabic letter mark"), ("\u{2028}", "line separator"), ("\u{2029}", "paragraph separator"), ("\u{200B}", "zero-width space"),
                       ("\u{FEFF}", "byte order mark"), ("\u{180E}", "Mongolian vowel separator"), ("\u{E0041}", "tag character"), ("\u{E000}", "private use"),
                       ("\u{0378}", "unassigned"), ("\u{2067}", "direction isolate"), ("\u{9}", "tab")] {
    equal(BrowserPolicy.dialogText("a\(hidden)b"), "ab", "browser dialog: no \(name)")
}
equal(BrowserPolicy.clean("e" + String(repeating: "\u{301}", count: 40) + "x\u{20DD}\u{20DD}\u{20DD}", max: 100), "e\u{301}\u{301}x\u{20DD}\u{20DD}", "clean: at most two combining marks on a character")
equal(BrowserPolicy.clean("é è ü ñ 漢字 😀 क्षि", max: 100), "é è ü ñ 漢字 😀 क्षि", "clean: ordinary accents, scripts and emoji stay")
equal(BrowserPolicy.dialogText(String(repeating: "line\n", count: 1000)), Array(repeating: "line", count: BrowserPolicy.maxDialogLines).joined(separator: "\n") + "…", "browser dialog: at most 12 lines, the rest cut and said")
equal(BrowserPolicy.dialogText("one\ntwo\n\nthree"), "one\ntwo\n\nthree", "browser dialog: a few lines stay whole")
check(BrowserPolicy.dialogText(String(repeating: "e\u{301}", count: 600)).hasSuffix("…"), "browser dialog: a text of combined characters that was cut says so")
equal(BrowserPolicy.dialogText(String(repeating: "e\u{301}", count: 500)).unicodeScalars.count, 1000, "browser dialog: one at the limit, counted as clean counts, is whole")
let millionScalars = String(repeating: "word ", count: 200_000)
let cleanStarted = Date()
equal(DictationPolicy.clean(millionScalars).count, DictationPolicy.maxText, "clean: a million characters with no cap, then cut")
check(Date().timeIntervalSince(cleanStarted) < 5, "clean: in linear time (it took \(Date().timeIntervalSince(cleanStarted)) s)")
// A dialog takes a sheet only while the person is using that page: never the keys of a terminal, Shelltown's page or another app.
for active in [false, true] { for key in [false, true] { for inPane in [false, true] { for onScreen in [false, true] {
    equal(BrowserPolicy.dialogMayShow(appActive: active, mainWindowKey: key, keysInPane: inPane, paneOnScreen: onScreen), active && key && inPane && onScreen,
          "browser dialog: active \(active), main window key \(key), keys in the pane \(inPane), pane on screen \(onScreen)")
} } } }
// Stop: offered from the third dialog since the person last navigated the pane, whatever the gaps; it covers the whole pane, and a
// budget ends the sheets anyway.
var count = BrowserPolicy.DialogCount()
equal(count.opening(), false, "browser dialogs: the first offers no stop")
equal(count.opening(), false, "browser dialogs: nor the second")
equal(count.opening(), true, "browser dialogs: the third offers to stop them, however long after the others")
equal(count.opening(), true, "browser dialogs: and every one after it")
count.stop()
check(count.opening() == nil && count.opening() == nil, "browser dialogs: stopped, no more sheets, for any frame or origin")
count.reset()
equal(count.opening(), false, "browser dialogs: the person navigates the pane, they may come again")
var budget = BrowserPolicy.DialogCount()
for _ in 0..<BrowserPolicy.maxDialogsPerNavigation { _ = budget.opening() }
check(budget.opening() == nil, "browser dialogs: past the budget, no more sheets, as if stopped")
budget.reset()
equal(budget.opening(), false, "browser dialogs: \"Show Them Again\" (or the person's navigation) gives the budget back")
var stoppedThenShown = BrowserPolicy.DialogCount()
stoppedThenShown.stop()
stoppedThenShown.reset()
check(!stoppedThenShown.stopped && stoppedThenShown.opening() == false, "browser dialogs: and ends the stop")
// The password line: only for the page's own server, never for a sub-resource or a frame from elsewhere.
let requested = URL(string: "http://localhost:8080/admin/?x=1")!
equal(BrowserPolicy.passwordPage(page: requested, scheme: "http", host: "localhost", port: 8080), requested, "browser password: the page's own server, the page opens in the person's browser")
equal(BrowserPolicy.passwordPage(page: URL(string: "https://example.com/a")!, scheme: "https", host: "example.com", port: 443)?.absoluteString, "https://example.com/a", "browser password: the default port matches")
check(BrowserPolicy.passwordPage(page: requested, scheme: "http", host: "api.local", port: 9000) == nil, "browser password: another server's challenge says nothing")
check(BrowserPolicy.passwordPage(page: requested, scheme: "http", host: "localhost", port: 9000) == nil, "browser password: another port's challenge says nothing")
check(BrowserPolicy.passwordPage(page: requested, scheme: "https", host: "localhost", port: 8080) == nil, "browser password: another scheme's challenge says nothing")
check(BrowserPolicy.passwordPage(page: nil, scheme: "http", host: "localhost", port: 8080) == nil, "browser password: no page, nothing said")
check(BrowserPolicy.passwordPage(page: requested, scheme: "ftp", host: "localhost", port: 21) == nil, "browser password: never another scheme")

// MARK: - Dictation

equal(DictationPolicy.parseSignal(#"dictation:{"op":"start"}"#), .start(locale: nil), "dictation: start")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":null}"#), .start(locale: nil), "dictation: a null language is the Mac's")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":""}"#), .start(locale: nil), "dictation: an empty language is the Mac's")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":"fr-FR"}"#), .start(locale: "fr-FR"), "dictation: start in French")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":"zh-Hans-CN"}"#), .start(locale: "zh-Hans-CN"), "dictation: start in simplified Chinese")
for bad in ["f", "fr_FR", "fr-", "-FR", "fr--FR", "français", "fr-FR; rm", "x y", "frfr-FR", "fr-123456789", String(repeating: "a", count: 40)] {
    check(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":"\#(bad)"}"#) == nil, "dictation: refuses the language \(bad.prefix(20))")
}
check(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":5}"#) == nil, "dictation: a language that is not text is refused")
check(DictationPolicy.parseSignal(#"dictation:{"op":"start","locale":["fr"]}"#) == nil, "dictation: a list of languages is refused")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"locales"}"#), .locales, "dictation: the list of languages")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"stop","pane":null}"#), .stop, "dictation: stop")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"cancel"}"#), .cancel, "dictation: cancel")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"settings","pane":"microphone"}"#), .settings(.microphone), "dictation: the microphone's settings")
equal(DictationPolicy.parseSignal(#"dictation:{"op":"settings","pane":"speech"}"#), .settings(.speech), "dictation: speech recognition's settings")
for bad in [#"dictation:{"op":"settings","pane":"camera"}"#, #"dictation:{"op":"settings"}"#, #"dictation:{"op":"record"}"#, "dictation:start", #"browser:{"op":"start"}"#, "dictation:{\"op\":\"start\",\"x\":\"\(String(repeating: "a", count: 300))\"}"] {
    check(DictationPolicy.parseSignal(bad) == nil, "dictation: refuses \(bad.prefix(60))")
}
check(DictationPolicy.attested(now: 100.5, lastInput: 100), "dictation: right after the person's click")
check(!DictationPolicy.attested(now: 102, lastInput: 100), "dictation: too long after it")
check(!DictationPolicy.attested(now: 100, lastInput: nil), "dictation: no input at all")
check(!DictationPolicy.attested(now: 99, lastInput: 100), "dictation: an input from the future")
equal(DictationPolicy.clean("  Bonjour\u{1B}[31m\u{202E} à tous\nla suite\u{7}  "), "Bonjour[31m à tous\nla suite", "dictation: controls and direction marks removed, line breaks kept")
equal(DictationPolicy.clean(String(repeating: "a", count: 5000)).count, DictationPolicy.maxText, "dictation: a long text is cut")
equal(DictationPolicy.clean("می\u{200C}خواهم 👨\u{200D}👩\u{200D}👧"), "می\u{200C}خواهم 👨\u{200D}👩\u{200D}👧", "dictation: the joiners of a dictated word and of an emoji stay")
equal(BrowserPolicy.clean("a\u{200C}b\u{200D}c", max: 10), "abc", "browser: a page's text keeps no joiner")
equal(DictationPolicy.level(rms: 0), 0, "dictation: silence")
equal(DictationPolicy.level(rms: 1), 1, "dictation: full scale")
check(DictationPolicy.level(rms: 0.01) > 0.15 && DictationPolicy.level(rms: 0.01) < 0.25, "dictation: −40 dBFS is low")
equal(DictationPolicy.level(rms: .nan), 0, "dictation: not a number")
let heard = DictationPolicy.event(.listening, text: "salut\u{0}", level: 0.456)
check(heard["type"] as? String == "dictation" && heard["state"] as? String == "listening", "dictation event: type and state")
equal(heard["text"] as? String, "salut", "dictation event: the text, cleaned")
equal(heard["level"] as? Double, 0.46, "dictation event: the level, rounded")
check(DictationPolicy.event(.denied, reason: "microphone")["text"] == nil, "dictation event: no text when none")
let withLanguage = DictationPolicy.event(.preparing, reason: "download", locale: "fr-FR", progress: 0.456)
equal(withLanguage["locale"] as? String, "fr-FR", "dictation event: the language in use")
equal(withLanguage["progress"] as? Double, 0.46, "dictation event: the download's progress, rounded")
check(DictationPolicy.event(.preparing, locale: "not a tag")["locale"] == nil, "dictation event: a language that is not a tag is not passed on")
equal(DictationPolicy.event(.preparing, progress: 7)["progress"] as? Double, 1, "dictation event: progress capped at 1")
let languages = DictationPolicy.localesEvent([(id: "fr-FR", installed: true), (id: "en-US", installed: false), (id: "fr-FR", installed: false), (id: "bad tag", installed: true)])
equal(languages["type"] as? String, "dictation-locales", "dictation languages: event type")
let dictationLanguages = (languages["locales"] as? [[String: Any]]) ?? []
equal(dictationLanguages.map { $0["id"] as? String ?? "" }, ["en-US", "fr-FR"], "dictation languages: sorted, without duplicates or invalid tags")
equal(dictationLanguages.map { $0["installed"] as? Bool ?? false }, [false, true], "dictation languages: which have their model")
equal(((DictationPolicy.localesEvent([])["locales"]) as? [[String: Any]])?.count, 0, "dictation languages: none before macOS 26")
equal(DictationPolicy.settingsURL(.microphone).absoluteString, "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone", "dictation: the microphone's settings page")
// The microphone goes away under a dictation (another input device, the Mac goes to sleep): the page never stays at "listening".
equal(DictationPolicy.reaction(to: .listening), .finish, "dictation interrupted while listening: what was heard is handed over")
equal(DictationPolicy.reaction(to: .preparing), .cancel, "dictation interrupted while preparing: it ends without a word")
for quiet in [DictationPolicy.State.idle, .finishing, .done, .denied, .unavailable, .failed] {
    equal(DictationPolicy.reaction(to: quiet), .none, "dictation interrupted while \(quiet.rawValue): nothing to do")
}
// The input device changes as the capture starts (headphones switching to their microphone profile): it starts again, once.
equal(DictationPolicy.deviceChanged(state: .preparing, sinceCaptureStart: 0.2, restartedBefore: false), .restart, "dictation, device changed while preparing: the capture starts again")
equal(DictationPolicy.deviceChanged(state: .listening, sinceCaptureStart: 1, restartedBefore: false), .restart, "dictation, device changed right after it began: the capture starts again")
equal(DictationPolicy.deviceChanged(state: .listening, sinceCaptureStart: 1.5, restartedBefore: true), .end(.finish), "dictation, a second change: it ends with what was heard")
equal(DictationPolicy.deviceChanged(state: .preparing, sinceCaptureStart: 0.5, restartedBefore: true), .end(.cancel), "dictation, a second change while preparing: it ends without a word")
equal(DictationPolicy.deviceChanged(state: .listening, sinceCaptureStart: DictationPolicy.settleSeconds + 1, restartedBefore: false), .end(.finish), "dictation, a change later on: it ends with what was heard")
equal(DictationPolicy.deviceChanged(state: .listening, sinceCaptureStart: -1, restartedBefore: false), .end(.finish), "dictation, a clock that went back: it ends")
equal(DictationPolicy.deviceChanged(state: .finishing, sinceCaptureStart: 0.5, restartedBefore: false), .end(.none), "dictation, a change while finishing: nothing more")

// MARK: - The dock's simulator

let udid = "2917A0E2-BDC7-4175-A005-021F5D832871"
equal(SimulatorPolicy.parseSignal(#"simulator:{"op":"refresh"}"#), .refresh, "simulator: refresh")
equal(SimulatorPolicy.parseSignal(#"simulator:{"op":"open-app","udid":null}"#), .openApp, "simulator: open the app")
equal(SimulatorPolicy.parseSignal(#"simulator:{"op":"boot","udid":"\#(udid)"}"#), .boot(udid), "simulator: boot")
equal(SimulatorPolicy.parseSignal(#"simulator:{"op":"shutdown","udid":"\#(udid)"}"#), .shutdown(udid), "simulator: shut down")
equal(SimulatorPolicy.parseSignal(#"simulator:{"op":"select","udid":"\#(udid)"}"#), .select(udid), "simulator: show one")
equal(SimulatorPolicy.parseSignal(#"simulator:{"op":"select","udid":null}"#), .select(nil), "simulator: show none")
for bad in [#"simulator:{"op":"boot","udid":"booted"}"#, #"simulator:{"op":"boot","udid":"2917a0e2-bdc7-4175-a005-021f5d832871"}"#, #"simulator:{"op":"boot","udid":"\#(udid) --set"}"#,
            #"simulator:{"op":"boot"}"#, #"simulator:{"op":"erase","udid":"\#(udid)"}"#, #"simulator:{"op":"tap","x":1}"#, "simulator:boot", #"browser:{"op":"refresh"}"#] {
    check(SimulatorPolicy.parseSignal(bad) == nil, "simulator: refuses \(bad.prefix(70))")
}
check(SimulatorPolicy.validUDID(udid) && !SimulatorPolicy.validUDID("") && !SimulatorPolicy.validUDID("2917A0E2-BDC7-4175-A005-021F5D83287") && !SimulatorPolicy.validUDID("-" + udid), "simulator: UDIDs")
equal(SimulatorPolicy.runtimeName("com.apple.CoreSimulator.SimRuntime.iOS-27-2"), "iOS 27.2", "simulator: runtime")
equal(SimulatorPolicy.runtimeName("com.apple.CoreSimulator.SimRuntime.iOS-27-2-iPhone19-4"), "iOS 27.2", "simulator: runtime of a device's own build")
equal(SimulatorPolicy.runtimeName("com.apple.CoreSimulator.SimRuntime.watchOS-12-0"), "watchOS 12.0", "simulator: another platform")
let listJSON = #"""
{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-26-1":[{"udid":"11111111-2222-3333-4444-555555555555","name":"iPhone 17","state":"Shutdown","isAvailable":true,"dataPath":"/Users/someone/Library/x"}],
 "com.apple.CoreSimulator.SimRuntime.iOS-27-2":[{"udid":"\#(udid)","name":"iPhone 18 Pro‮","state":"Shutdown","isAvailable":true},{"udid":"AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE","name":"iPad","state":"Booted","isAvailable":true},{"udid":"bad","name":"x","state":"Booted"}]}}
"""#
let simDevices = SimulatorPolicy.devices(fromList: Data(listJSON.utf8)) ?? []
equal(simDevices.map(\.name), ["iPad", "iPhone 18 Pro", "iPhone 17"], "simulator: booted first, then the newest runtime, an invalid UDID dropped")
check(simDevices.first?.booted == true && simDevices[1].runtime == "iOS 27.2", "simulator: state and runtime")
check(SimulatorPolicy.devices(fromList: Data("not json".utf8)) == nil, "simulator: unreadable list")
let simState = SimulatorPolicy.stateEvent(devices: simDevices, current: udid, busy: false, failure: nil)
check(simState["type"] as? String == "simulator" && simState["available"] as? Bool == true && simState["current"] as? String == udid, "simulator state: flags")
check(!"\(simState)".contains("/Users/"), "simulator state: never a path")
check(SimulatorPolicy.stateEvent(devices: nil, current: nil, busy: false, failure: "unavailable")["available"] as? Bool == false, "simulator state: no Xcode")
// Which Xcode `simctl` runs from: never /usr/bin/xcrun on its own (no developer tools: macOS's install dialog; the Command Line
// Tools: no simctl).
let installed: Set<String> = ["/Applications/Xcode.app/Contents/Developer", "/Applications/Xcode-beta.app/Contents/Developer", "/Volumes/X/Xcode 27.app/Contents/Developer"]
let exists: (String) -> Bool = { installed.contains($0) }
let allTrusted: (String) -> Bool = { _ in true }
func devDir(_ selected: String?, _ apps: [String], exists: (String) -> Bool = exists, trusted: (String) -> Bool = allTrusted) -> String? {
    SimulatorPolicy.developerDirectory(selected: selected, xcodeApps: apps, exists: exists, trusted: trusted)
}
equal(devDir("/Applications/Xcode-beta.app/Contents/Developer", ["/Applications/Xcode.app"]),
      "/Applications/Xcode-beta.app/Contents/Developer", "simulator: the Xcode xcode-select chose")
equal(devDir("/Library/Developer/CommandLineTools", ["/Volumes/X/Xcode 27.app", "/Applications/Xcode.app"]),
      "/Applications/Xcode.app/Contents/Developer", "simulator: the Command Line Tools chosen, Xcode installed: Xcode, /Applications first")
equal(devDir(nil, ["/Volumes/X/Xcode 27.app"]),
      "/Volumes/X/Xcode 27.app/Contents/Developer", "simulator: a signed Xcode found by its identifier elsewhere")
equal(devDir("/Applications/Gone.app/Contents/Developer", ["/Applications/Xcode-beta.app"]),
      "/Applications/Xcode-beta.app/Contents/Developer", "simulator: a chosen Xcode that is gone")
check(devDir("/Library/Developer/CommandLineTools", [], exists: { _ in true }) == nil, "simulator: the Command Line Tools alone: unavailable")
check(devDir(nil, [], exists: { _ in true }) == nil, "simulator: no developer tools: unavailable, nothing runs")
check(devDir("Xcode.app/Contents/Developer", ["relative/Xcode.app", "/Applications/Xcode.app/x"], exists: { _ in true }) == nil, "simulator: only absolute app paths")
// Any app can register itself under Xcode's bundle identifier: only an Xcode whose signature holds is ever run.
let onlyApple: (String) -> Bool = { $0 == "/Applications/Xcode.app" }
check(devDir(nil, ["/Volumes/X/Xcode 27.app"], trusted: onlyApple) == nil, "simulator: an app that only says it is Xcode is not run")
equal(devDir(nil, ["/Volumes/X/Xcode 27.app", "/Applications/Xcode.app"], trusted: onlyApple),
      "/Applications/Xcode.app/Contents/Developer", "simulator: the signed Xcode, not the one that only says it is")
equal(devDir("/Volumes/X/Xcode 27.app/Contents/Developer", ["/Applications/Xcode.app"], trusted: onlyApple),
      "/Applications/Xcode.app/Contents/Developer", "simulator: an unsigned Xcode chosen by xcode-select is passed over")
check(devDir("/Volumes/X/Xcode 27.app/Contents/Developer", [], trusted: onlyApple) == nil, "simulator: an unsigned Xcode chosen by xcode-select alone: unavailable")
var askedTrust: [String] = []
_ = devDir("/Applications/Xcode-beta.app/Contents/Developer", [], trusted: { askedTrust.append($0); return true })
equal(askedTrust, ["/Applications/Xcode-beta.app"], "simulator: the signature checked is the .app bundle's")
let xcodeRequirement = SimulatorPolicy.xcodeRequirement
check(xcodeRequirement.hasPrefix(#"identifier "com.apple.dt.Xcode" and ("#) && xcodeRequirement.contains("anchor apple or anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9] exists"),
      "simulator: Xcode's identifier, signed by Apple or the Mac App Store")
// A screen that cannot be read.
check(SimulatorPolicy.afterScreenFailure(1) == (true, false), "simulator: a first failed screen reads the list again")
check(SimulatorPolicy.afterScreenFailure(2) == (false, false), "simulator: a second one tries again")
check(SimulatorPolicy.afterScreenFailure(SimulatorPolicy.maxScreenFailures).stop, "simulator: a few in a row stop the reads")
check(SimulatorPolicy.afterScreenFailure(SimulatorPolicy.probeFailures + 1) == (false, true), "simulator: a try while stopped that fails stops the reads again")
check(SimulatorPolicy.stoppedPollInterval > SimulatorPolicy.frameInterval * 10, "simulator: stopped, the list is read slowly")

// MARK: - Settings description

func settingsDoc(_ rows: [[String: Any]]) -> [String: Any] { ["version": 1, "panes": [["id": "general", "title": "General", "symbol": "gearshape", "rows": rows]]] }
let sectioned = SettingsSchema.parse(settingsDoc([
    ["kind": "section", "key": "sec.claude", "label": "Claude Code"],
    ["kind": "switch", "key": "claude.focusView", "label": "Focus view", "help": "Starts in /focus.", "value": true],
]))
equal(sectioned?.first?.rows, [.section(key: "sec.claude", label: "Claude Code"), .toggle(key: "claude.focusView", label: "Focus view", help: "Starts in /focus.", value: true)], "settings: a section heads the rows after it")
check(sectioned?.first?.rows.first?.help == nil && sectioned?.first?.rows.first?.label == "Claude Code", "settings: a section has its label and no help")
check(SettingsSchema.parse(settingsDoc([["kind": "section", "key": "sec", "label": "A", "help": "no"]])) == nil, "settings: a section with a help is refused whole")
check(SettingsSchema.parse(settingsDoc([["kind": "section", "key": "sec", "label": String(repeating: "x", count: 121)]])) == nil, "settings: a section's label is bounded")
check(SettingsSchema.parse(settingsDoc([["kind": "heading", "key": "sec", "label": "A"]])) == nil, "settings: an unknown kind is refused whole")
check(SettingsSchema.parse(settingsDoc(Array(repeating: ["kind": "section", "key": "s", "label": "A"], count: 25))) == nil, "settings: 24 rows a pane at most")
let slider = ["kind": "slider", "key": "volume", "label": "Volume", "value": 0.5, "min": 0, "max": 1, "step": 0.1] as [String: Any]
check(SettingsSchema.parse(settingsDoc([slider]))?.first?.rows.count == 1, "settings: a slider")
check(SettingsSchema.parse(settingsDoc([slider.merging(["max": true]) { $1 }])) == nil, "settings: a slider's bound that is a boolean is refused whole")

// MARK: - Strict values, the host's own requests

check(StrictValue.number(2.5) == 2.5 && StrictValue.number(-3) == -3, "strict: a number")
check(StrictValue.number(true) == nil && StrictValue.number(NSNumber(value: false)) == nil, "strict: a JSON boolean is no number")
check(StrictValue.number("1") == nil && StrictValue.number(nil) == nil && StrictValue.number(NSNull()) == nil, "strict: a text or null is no number")
check(StrictValue.number(Double.infinity) == nil && StrictValue.number(Double.nan) == nil, "strict: a number that is not finite is refused")
check(StrictValue.matches("abc", "[a-c]+"), "strict: the whole text matches")
check(!StrictValue.matches("abcd", "[a-c]+") && !StrictValue.matches("xabc", "abc") && !StrictValue.matches("abc\n", "abc"), "strict: a part or a line is no match")
check(!StrictValue.matches("ab", "a|b"), "strict: an alternation is anchored as a whole")

do {
    let configuration = URLSessionConfiguration.privateEphemeral(timeout: 15, resource: 20)
    check(configuration.httpCookieStorage == nil && !configuration.httpShouldSetCookies && configuration.urlCache == nil
          && configuration.urlCredentialStorage == nil && configuration.requestCachePolicy == .reloadIgnoringLocalAndRemoteCacheData,
          "request: no cookie, cache or stored credential")
    check(configuration.timeoutIntervalForRequest == 15 && configuration.timeoutIntervalForResource == 20, "request: its two timeouts")

    final class NoSender: NSObject, URLAuthenticationChallengeSender {
        func use(_ credential: URLCredential, for challenge: URLAuthenticationChallenge) {}
        func continueWithoutCredential(for challenge: URLAuthenticationChallenge) {}
        func cancel(_ challenge: URLAuthenticationChallenge) {}
    }
    func challenge(_ method: String) -> URLAuthenticationChallenge {
        URLAuthenticationChallenge(protectionSpace: URLProtectionSpace(host: "api.met.no", port: 443, protocol: NSURLProtectionSpaceHTTPS, realm: nil,
                                                                      authenticationMethod: method),
                                   proposedCredential: nil, previousFailureCount: 0, failureResponse: nil, error: nil, sender: NoSender())
    }
    equal(URLSession.AuthChallengeDisposition.serverTrustOnly(challenge(NSURLAuthenticationMethodServerTrust)), .performDefaultHandling,
          "request: the server's certificate is checked as usual")
    for method in [NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodDefault,
                   NSURLAuthenticationMethodClientCertificate, NSURLAuthenticationMethodNTLM] {
        equal(URLSession.AuthChallengeDisposition.serverTrustOnly(challenge(method)), .cancelAuthenticationChallenge, "request: \(method) refused")
    }
}

// The interface's text size: only the sizes offered, and the page's rectangles put in points at its zoom.
equal(TextZoom.parseSignal("zoom:120"), 1.2, "zoom: a size offered")
equal(TextZoom.parseSignal("zoom:100"), 1, "zoom: the default")
for refused in ["zoom:115", "zoom:400", "zoom:-100", "zoom:", "zoom:1e2", "zoomx:100", "holes:[]"] { check(TextZoom.parseSignal(refused) == nil, "zoom refused: \(refused)") }
equal(TextZoom.toPoints(CGRect(x: 10, y: 20, width: 30, height: 40), zoom: 1.5), CGRect(x: 15, y: 30, width: 45, height: 60), "zoom: a page rectangle in points")
equal(TextZoom.toPage(CGSize(width: 1200, height: 800), zoom: 1.2), CGSize(width: 1000, height: 666.6666666666667), "zoom: the window in page pixels")
equal(KeepAwake.parseSignal("awake:1"), true, "awake: on")
equal(KeepAwake.parseSignal("awake:0"), false, "awake: off")
for refused in ["awake:", "awake:2", "awake:true", "awake", "zoom:100", "awake:1 "] { check(KeepAwake.parseSignal(refused) == nil, "awake refused: \(refused)") }

// MARK: - The Manhattan view's clock and weather

do {
    // The Mac's 12/24-hour choice, from its time format: an H or a k outside quoted text.
    for (format, h24) in [("HH", true), ("H", true), ("HH:mm", true), ("k", true), ("HH 'h' mm", true), ("h a", false), ("a h", false),
                          ("K a", false), ("h 'H'", false), ("B h", false), ("", false)] {
        equal(ClockPreference.uses24Hours(format: format), h24, "clock: \(format)")
    }
    check(ClockPreference.celsius(temperatureUnit: "Celsius", usesUSMeasurement: true), "clock: the person's Celsius wins over US units")
    check(!ClockPreference.celsius(temperatureUnit: "Fahrenheit", usesUSMeasurement: false), "clock: the person's Fahrenheit wins")
    check(ClockPreference.celsius(temperatureUnit: nil, usesUSMeasurement: false) && !ClockPreference.celsius(temperatureUnit: nil, usesUSMeasurement: true),
          "clock: without a choice, the region's units")
    check(!ClockPreference.celsius(temperatureUnit: "Kelvin", usesUSMeasurement: true), "clock: an unknown unit is no choice")
    let clock = ClockPreference.current
    check(clock["type"] as? String == "clock" && clock["h24"] is Bool && clock["celsius"] is Bool && clock.count == 3, "clock: the host event's shape")

    // The typed city and the place found: visible characters only, bounded; nothing left is no city.
    equal(WeatherPolicy.cleanCity("  Paris  "), "Paris", "weather: city trimmed")
    equal(WeatherPolicy.cleanCity("São   Paulo"), "São Paulo", "weather: spaces collapsed")
    equal(WeatherPolicy.cleanCity("New\nYork\t"), "New York", "weather: a line break is a space")
    equal(WeatherPolicy.cleanCity("\u{202E}Pa\u{200B}ris\u{0007}\u{E000}"), "Paris", "weather: control, format and private-use characters dropped")
    equal(WeatherPolicy.cleanCity("東京"), "東京", "weather: any script")
    equal(WeatherPolicy.cleanCity(String(repeating: "a", count: 200))?.count, WeatherPolicy.maxCity, "weather: city bounded")
    check(WeatherPolicy.cleanCity("") == nil && WeatherPolicy.cleanCity(" \n ") == nil && WeatherPolicy.cleanCity("\u{0}\u{200E}") == nil, "weather: nothing left, no city")
    equal(WeatherPolicy.cleanPlace(locality: " Lyon ", name: "Place Bellecour"), "Lyon", "weather: the locality first")
    equal(WeatherPolicy.cleanPlace(locality: "\u{200B}", name: "Monaco"), "Monaco", "weather: else the name")
    check(WeatherPolicy.cleanPlace(locality: nil, name: nil) == nil, "weather: no name, no place")
    equal(WeatherPolicy.cleanPlace(locality: String(repeating: "b", count: 100), name: nil)?.count, WeatherPolicy.maxPlace, "weather: place bounded")
    // The place's name reaches the page: the host's one filter of untrusted text (BrowserPolicy.clean), word by word.
    equal(WeatherPolicy.cleanPlace(locality: "Z\u{0300}\u{0301}\u{0302}\u{0303}\u{0304}u\u{0308}rich", name: nil)?.unicodeScalars.map(\.value),
          "Z\u{0300}\u{0301}u\u{0308}rich".unicodeScalars.map(\.value), "weather: a place's tall stack of combining marks is cut, its accents kept")
    equal(WeatherPolicy.cleanPlace(locality: "Saint \u{200B} \u{2066}Malo\u{2069} \u{E000}", name: nil), "Saint Malo",
          "weather: a place's hidden characters dropped, no double space where a word of them was")
    equal(WeatherPolicy.cleanPlace(locality: "\u{202E}\u{FEFF} \u{2028}", name: "Ni\u{00AD}ce"), "Nice", "weather: a locality of hidden characters only is none")

    // The position sent: rounded to 0.1° (about 11 km), on Earth, one decimal in the address.
    equal(WeatherPolicy.coarse(latitude: 48.8566, longitude: 2.3522), WeatherPolicy.Coordinate(latitude: 48.9, longitude: 2.4), "weather: Paris rounded")
    equal(WeatherPolicy.coarse(latitude: -33.8688, longitude: 151.2093), WeatherPolicy.Coordinate(latitude: -33.9, longitude: 151.2), "weather: Sydney rounded")
    check(WeatherPolicy.coarse(latitude: 91, longitude: 0) == nil && WeatherPolicy.coarse(latitude: 0, longitude: -180.5) == nil
          && WeatherPolicy.coarse(latitude: .nan, longitude: 0) == nil && WeatherPolicy.coarse(latitude: 0, longitude: .infinity) == nil, "weather: not on Earth, refused")
    equal(WeatherPolicy.coarse(latitude: 48.8566, longitude: 2.3522).flatMap(WeatherPolicy.forecastURL)?.absoluteString,
          "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat=48.9&lon=2.4", "weather: the forecast's address")
    equal(WeatherPolicy.forecastURL(WeatherPolicy.Coordinate(latitude: -33.8688, longitude: 151.2093))?.absoluteString,
          "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat=-33.9&lon=151.2", "weather: a precise position is rounded again")
    equal(WeatherPolicy.coarse(latitude: -0.04, longitude: -0.04).flatMap(WeatherPolicy.forecastURL)?.query, "lat=0.0&lon=0.0", "weather: no -0.0")
    check(WeatherPolicy.forecastURL(WeatherPolicy.Coordinate(latitude: 95, longitude: 0)) == nil, "weather: no address off Earth")

    // What is sent besides: the identifying User-Agent MET Norway asks for, English, and the last answer's date.
    equal(WeatherPolicy.userAgent(version: "1.0.0", repository: "https://github.com/brazillierjo/shelltown"), "Shelltown/1.0.0 https://github.com/brazillierjo/shelltown", "weather: the User-Agent")
    equal(WeatherPolicy.userAgent(version: "1.0\r\nX: y", repository: "javascript:x"), "Shelltown/0 https://github.com/brazillierjo/shelltown", "weather: an odd version or address is not sent")
    let headers = WeatherPolicy.requestHeaders(version: "1.2.3", repository: "https://github.com/brazillierjo/shelltown", lastModified: nil)
    equal(headers, ["User-Agent": "Shelltown/1.2.3 https://github.com/brazillierjo/shelltown", "Accept-Language": "en"], "weather: the headers, nothing else")
    equal(WeatherPolicy.requestHeaders(version: "1", repository: "https://github.com/brazillierjo/shelltown", lastModified: "Sat, 21 Nov 2026 12:34:56 GMT")["If-Modified-Since"],
          "Sat, 21 Nov 2026 12:34:56 GMT", "weather: If-Modified-Since from the last Last-Modified")
    check(WeatherPolicy.requestHeaders(version: "1", repository: "https://github.com/brazillierjo/shelltown", lastModified: "Sat, 21 Nov 2026 12:34:56 GMT\r\nX: y")["If-Modified-Since"] == nil,
          "weather: a header that is not a date is never sent back")
    check(WeatherPolicy.mayFollow(url("https://api.met.no/weatherapi/locationforecast/2.0/compact?lat=1.0&lon=2.0")), "weather: a redirect within MET Norway's API")
    check(!WeatherPolicy.mayFollow(url("http://api.met.no/x")) && !WeatherPolicy.mayFollow(url("https://example.com/x"))
          && !WeatherPolicy.mayFollow(url("https://api.met.no:8443/x")) && !WeatherPolicy.mayFollow(nil), "weather: no other redirect")

    // When to ask: every 30 minutes at most, never before Expires (waited 6 hours at most); a failure waits as long.
    let t0: TimeInterval = 1_794_787_200
    check(WeatherPolicy.isDue(now: t0, lastAttempt: nil, expires: nil), "weather: the first request is due")
    check(!WeatherPolicy.isDue(now: t0 + 29 * 60, lastAttempt: t0, expires: nil), "weather: not twice in 30 minutes, whatever the answer")
    check(WeatherPolicy.isDue(now: t0 + 30 * 60, lastAttempt: t0, expires: nil), "weather: due again after 30 minutes")
    check(!WeatherPolicy.isDue(now: t0 + 30 * 60, lastAttempt: t0, expires: t0 + 45 * 60), "weather: not before Expires")
    check(WeatherPolicy.isDue(now: t0 + 45 * 60, lastAttempt: t0, expires: t0 + 45 * 60), "weather: due at Expires")
    check(!WeatherPolicy.isDue(now: t0 + 29 * 60, lastAttempt: t0, expires: t0 + 60), "weather: an early Expires still waits 30 minutes")
    check(!WeatherPolicy.isDue(now: t0 + 5 * 3600, lastAttempt: t0, expires: t0 + 40 * 3600) && WeatherPolicy.isDue(now: t0 + 6 * 3600, lastAttempt: t0, expires: t0 + 40 * 3600),
          "weather: a far Expires is waited for 6 hours")
    check(WeatherPolicy.isDue(now: t0 - 3600, lastAttempt: t0, expires: t0 + 3600), "weather: a clock that went back makes it due once")
    check(WeatherPolicy.isDue(now: t0 + 60, lastAttempt: t0, expires: t0 + 3600, samePlace: false), "weather: a new place is asked at once")

    equal(WeatherPolicy.httpDate("Sat, 21 Nov 2026 12:34:56 GMT")?.timeIntervalSince1970, 1_795_264_496, "weather: an HTTP date")
    check(WeatherPolicy.httpDate("2026-11-21T12:34:56Z") == nil && WeatherPolicy.httpDate("Sat, 21 Nov 2026 12:34:56 CET") == nil && WeatherPolicy.httpDate(nil) == nil,
          "weather: anything else is no date")
    equal([200, 203, 304, 404, 429, 500, 301].map { WeatherPolicy.answer(status: $0) }, [.fresh, .fresh, .notModified, .failed, .failed, .failed, .failed], "weather: what an answer means")
    equal(WeatherPolicy.answer(status: nil), .failed, "weather: no answer, a failure")

    // MET Norway's symbols in the closed list.
    let symbols: [(String, WeatherPolicy.Condition, Bool)] = [
        ("clearsky_day", .clear, false), ("clearsky_night", .clear, true), ("clearsky_polartwilight", .clear, false), ("fair_night", .partly, true),
        ("partlycloudy_day", .partly, false), ("cloudy", .cloudy, false), ("fog", .fog, false), ("lightrain", .rain, false),
        ("heavyrainshowers_night", .rain, true), ("rainshowersandthunder_day", .thunder, false), ("lightrainshowersandthunder_night", .thunder, true),
        ("heavysnow", .snow, false), ("snowshowers_polartwilight", .snow, false), ("lightssnowshowersandthunder_day", .thunder, false),
        ("sleet", .sleet, false), ("lightsleetshowers_night", .sleet, true), ("lightssleetshowersandthunder_night", .thunder, true),
        ("heavysleetandthunder", .thunder, false), ("heavysnowshowersandthunder_day", .thunder, false),
    ]
    for (symbol, condition, night) in symbols {
        let read = WeatherPolicy.condition(symbol: symbol)
        check(read?.condition == condition && read?.night == night, "weather: \(symbol) is \(condition) \(night ? "at night" : "")")
    }
    for odd in ["", "sunny", "Cloudy", "rain_", "clearsky_evening", "rain-day", String(repeating: "a", count: 41), "cloudy_day_night", "fog\n"] {
        check(WeatherPolicy.condition(symbol: odd) == nil, "weather: \(odd.debugDescription) is not a known sky")
    }
    let every = ["clearsky", "cloudy", "fair", "fog", "heavyrain", "heavyrainandthunder", "heavyrainshowers", "heavyrainshowersandthunder", "heavysleet",
                 "heavysleetandthunder", "heavysleetshowers", "heavysleetshowersandthunder", "heavysnow", "heavysnowandthunder", "heavysnowshowers",
                 "heavysnowshowersandthunder", "lightrain", "lightrainandthunder", "lightrainshowers", "lightrainshowersandthunder", "lightsleet",
                 "lightsleetandthunder", "lightsleetshowers", "lightsnow", "lightsnowandthunder", "lightsnowshowers", "lightssleetshowersandthunder",
                 "lightssnowshowersandthunder", "partlycloudy", "rain", "rainandthunder", "rainshowers", "rainshowersandthunder", "sleet",
                 "sleetandthunder", "sleetshowers", "sleetshowersandthunder", "snow", "snowandthunder", "snowshowers", "snowshowersandthunder"]
    check(every.allSatisfy { WeatherPolicy.condition(symbol: $0) != nil }, "weather: every symbol MET Norway documents is known")

    // The answer, read strictly.
    func hour(_ time: String, _ temperature: Any, next1: String? = nil, next6: String? = nil) -> [String: Any] {
        var data: [String: Any] = ["instant": ["details": ["air_temperature": temperature, "wind_speed": 3.2]]]
        if let next1 { data["next_1_hours"] = ["summary": ["symbol_code": next1], "details": ["precipitation_amount": 0]] }
        if let next6 { data["next_6_hours"] = ["summary": ["symbol_code": next6]] }
        return ["time": time, "data": data]
    }
    func body(_ series: [Any]) -> Data {
        (try? JSONSerialization.data(withJSONObject: ["type": "Feature", "properties": ["meta": ["updated_at": "2026-11-21T11:00:00Z"], "timeseries": series]])) ?? Data()
    }
    let read = WeatherPolicy.parseForecast(body([
        hour("2026-11-21T13:00:00Z", 7.6, next1: "rain"), hour("2026-11-21T12:00:00Z", -0.4, next1: "partlycloudy_day"),
        hour("2026-11-21T14:00:00Z", 8, next6: "heavysnow"), hour("2026-11-21T15:00:00Z", "8", next1: "rain"),
        hour("2026-11-21T16:00:00Z", true, next1: "rain"), hour("2026-11-21T17:00:00Z", 100, next1: "rain"), hour("2026-11-21 18:00", 5, next1: "rain"),
        hour("2026-11-21T19:00:00Z", 5, next1: "sunny"), hour("2026-11-21T20:00:00Z", 5), hour("2026-11-21T12:00:00Z", 30, next1: "fog"),
        hour("2026-11-21T21:00:00Z", 4.5, next1: "sunny", next6: "clearsky_night"), "not an hour",
    ]))
    equal(read, [
        WeatherPolicy.Entry(time: 1_795_262_400, tempC: 0, condition: .partly, night: false),
        WeatherPolicy.Entry(time: 1_795_266_000, tempC: 8, condition: .rain, night: false),
        WeatherPolicy.Entry(time: 1_795_269_600, tempC: 8, condition: .snow, night: false),
        WeatherPolicy.Entry(time: 1_795_294_800, tempC: 5, condition: .clear, night: true),
    ], "weather: the hours read in order; an odd temperature, time or sky skipped; the next 6 hours' sky as a fallback")
    let iso = ISO8601DateFormatter()
    let many = (0..<30).map { hour(iso.string(from: Date(timeIntervalSince1970: t0 + Double($0) * 3600)), 1, next1: "cloudy") }
    equal(WeatherPolicy.parseForecast(body(many))?.count, WeatherPolicy.maxEntries, "weather: 12 hours kept at most")
    check(WeatherPolicy.parseForecast(Data("not json".utf8)) == nil && WeatherPolicy.parseForecast(body([])) == nil
          && WeatherPolicy.parseForecast(Data("{\"properties\":{}}".utf8)) == nil && WeatherPolicy.parseForecast(Data("[1]".utf8)) == nil,
          "weather: no forecast, refused")
    var huge = body([hour("2026-11-21T12:00:00Z", 1, next1: "fog")])
    huge.append(Data(repeating: 0x20, count: WeatherPolicy.maxBody))
    check(WeatherPolicy.parseForecast(huge) == nil, "weather: an answer over 1 MB is refused")

    // The hour shown, and what the page is told.
    let hours = [WeatherPolicy.Entry(time: t0, tempC: 3, condition: .cloudy, night: true), WeatherPolicy.Entry(time: t0 + 3600, tempC: 4, condition: .rain, night: false),
                 WeatherPolicy.Entry(time: t0 + 7200, tempC: 5, condition: .clear, night: false)]
    equal(WeatherPolicy.current(hours, now: t0 + 1800)?.tempC, 3, "weather: the hour begun")
    equal(WeatherPolicy.current(hours, now: t0 + 3700)?.tempC, 4, "weather: the next hour, without asking again")
    equal(WeatherPolicy.current(hours, now: t0 - 600)?.tempC, 3, "weather: the first hour, if it begins within the hour")
    check(WeatherPolicy.current(hours, now: t0 - 4000) == nil, "weather: nothing that far ahead")
    check(WeatherPolicy.current(hours, now: t0 + 7200 + 3 * 3600 + 1) == nil, "weather: the kept hours ran out, nothing stale")
    let line = { (o: [String: Any]) in String(data: (try? JSONSerialization.data(withJSONObject: o, options: [.sortedKeys])) ?? Data(), encoding: .utf8) ?? "" }
    equal(line(WeatherPolicy.hostEvent(WeatherPolicy.shown(on: false, place: "Paris", entries: hours, confirmedAt: t0, now: t0 + 60))),
          "{\"state\":\"off\",\"type\":\"weather\"}", "weather: off")
    for (place, confirmed, when, why) in [(nil, t0, t0 + 60, "no place"), ("Paris", nil, t0 + 60, "never answered"), ("Paris", t0 - 3 * 3600 - 60, t0 + 60, "not confirmed for 3 hours"),
                                          ("Paris", t0 + 7200 + 3 * 3600 - 60, t0 + 7200 + 3 * 3600 + 1, "the hours ran out")] as [(String?, TimeInterval?, TimeInterval, String)] {
        equal(line(WeatherPolicy.hostEvent(WeatherPolicy.shown(on: true, place: place, entries: hours, confirmedAt: confirmed, now: when))),
              "{\"state\":\"error\",\"type\":\"weather\"}", "weather: on, nothing to show (\(why))")
    }
    equal(line(WeatherPolicy.hostEvent(WeatherPolicy.shown(on: true, place: "Paris", entries: [], confirmedAt: t0, now: t0 + 60))),
          "{\"state\":\"error\",\"type\":\"weather\"}", "weather: on, no reading yet")
    equal(line(WeatherPolicy.hostEvent(WeatherPolicy.shown(on: true, place: "Paris", entries: hours, confirmedAt: t0, now: t0 + 3700))),
          "{\"at\":1794790800000,\"city\":\"Paris\",\"condition\":\"rain\",\"night\":false,\"state\":\"on\",\"tempC\":4,\"type\":\"weather\"}", "weather: on, the reading")
    let shown = WeatherPolicy.hostEvent(.on(place: "Paris", entry: hours[0]))
    check(shown["night"] is Bool && shown["tempC"] is Int && shown["at"] is Double && shown.count == 7, "weather: the event's types")

    // The rows are the host's: the page's are dropped, the host's go at the end of the office pane.
    let described = [SettingsPane(id: "general", title: "General", symbol: "gearshape", rows: [.toggle(key: "weather.on", label: "W", help: nil, value: true)]),
                     SettingsPane(id: "office", title: "Office", symbol: "building.2", rows: [
                        .popup(key: "ambiance", label: "A", help: nil, value: "auto", options: [SettingsOption(value: "auto", label: "Auto")]),
                        .field(key: "weather.city", label: "C", help: nil, value: "x", placeholder: "", secure: false)])]
    let own = WeatherPolicy.withRows([.section(key: "weather.section", label: "Weather"), .toggle(key: "weather.on", label: "On", help: nil, value: false)],
                                     in: described.withoutRows(prefixes: ["weather."]))
    equal(own.map { $0.rows.map(\.key) }, [[], ["ambiance", "weather.section", "weather.on"]], "weather: the page describes no weather row; the host's end the office pane")
}

print("\(checks) checks, \(failures) failure(s)")
exit(failures == 0 ? 0 : 1)
