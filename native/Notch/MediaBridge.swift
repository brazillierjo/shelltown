// The helper's only way to what the Mac is playing: one fixed script, run by /usr/bin/osascript with an empty environment, and
// only while someone looks (`watched`: the pointer rests on the notch, or its summary is open).
//
// Since macOS 15.4 the system answers "now playing" to Apple's own binaries only, so the question is asked by one of them. The
// helper itself links nothing private: it reads one bounded line of JSON back (NowPlaying.parse) and sends one of three commands,
// the ones of the keyboard's media keys. If a later macOS closes this, the bridge answers nothing and the player does not show.
// Nothing of what is read goes to the engine or to a log.
import Foundation

/// MediaRemote's numbers for the keyboard's media keys.
enum MediaCommand: Int {
    case toggle = 2, next = 4, previous = 5
}

final class MediaBridge {
    /// Every answer, on the main queue: what plays, or nil.
    var onRead: ((NowPlaying?) -> Void)?
    /// Whether anyone will show an answer. Nothing is read otherwise.
    var watched = false
    private var state: NowPlaying?
    private var readAt: TimeInterval = -.infinity
    private var reading = false
    private var sent = 0
    private let queue = DispatchQueue(label: "shelltown.notch.media")
    private static let tool = "/usr/bin/osascript"
    private static let timeout = 3.0

    /// The last answer while it is still true enough to show at once (the summary then follows every read).
    var fresh: NowPlaying? { ProcessInfo.processInfo.systemUptime - readAt < 3 ? state : nil }

    func refresh() {
        guard watched, !reading else { return }
        reading = true
        let before = sent
        run([]) { [weak self] data in
            guard let self else { return }
            self.reading = false
            // An answer older than a command would undo what the command just showed: the read after the command tells.
            if self.sent == before { self.publish(data.flatMap { NowPlaying.parse($0) }) }
        }
    }

    func send(_ command: MediaCommand) {
        sent += 1
        // Play/pause shows at once; the read that follows the command says what the player really did.
        // It is a guess, not an answer: it does not count as fresh.
        if command == .toggle, let track = state {
            state = track.toggled(now: Date().timeIntervalSince1970)
            readAt = -.infinity
            onRead?(state)
        }
        run(["send", String(command.rawValue)]) { [weak self] _ in
            // The player takes a moment to say its new state: read now, and once more.
            self?.refresh()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { self?.refresh() }
        }
    }

    private func publish(_ track: NowPlaying?) {
        state = track
        readAt = ProcessInfo.processInfo.systemUptime
        onRead?(state)
    }

    #if SHELLTOWN_TEST_BUILD
    /// Test build only: an invented track (the fields of the bridge's own line, in SHELLTOWN_TEST_MEDIA) answers in place of the
    /// child process, so that a trial or a screenshot never shows, nor pauses, what the person is listening to.
    private var invented = ProcessInfo.processInfo.environment["SHELLTOWN_TEST_MEDIA"].flatMap { (try? JSONSerialization.jsonObject(with: Data($0.utf8))) as? [String: Any] }
    #endif

    /// One child at a time.
    private func run(_ arguments: [String], completion: @escaping (Data?) -> Void) {
        #if SHELLTOWN_TEST_BUILD
        let command = arguments.first == "send" ? arguments.last.flatMap { Int($0) } : nil
        if let command { Log.event("media-commande", ["commande": command]) }
        if var track = invented {
            // The invented track only knows how to pause: enough to see the button change.
            if command == MediaCommand.toggle.rawValue { track["playing"] = !(track["playing"] as? Bool ?? false) }
            invented = track
            let line = command == nil ? (try? JSONSerialization.data(withJSONObject: track)) : nil
            return DispatchQueue.main.async { completion(line) }
        }
        #endif
        queue.async {
            let data = MediaBridge.capture(MediaBridge.tool, ["-l", "JavaScript", "-e", MediaBridge.script] + arguments)
            DispatchQueue.main.async { completion(data) }
        }
    }

    /// Runs a tool to its end and returns what it printed; nil if it could not start, was killed (too slow, too long) or failed.
    /// The child gets an empty environment, the root folder, /dev/null on its input and error, and none of the helper's
    /// descriptors (`Process` closes them all by default; the self-test checks it, the decision channel being one of them).
    static func capture(_ tool: String, _ arguments: [String]) -> Data? {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: tool)
        process.arguments = arguments
        process.environment = [:]
        process.currentDirectoryURL = URL(fileURLWithPath: "/")
        process.standardInput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        let pipe = Pipe()
        process.standardOutput = pipe
        guard (try? process.run()) != nil else { return nil }
        let pid = process.processIdentifier
        let late = DispatchWorkItem { if process.isRunning { kill(pid, SIGKILL) } }
        DispatchQueue.global().asyncAfter(deadline: .now() + timeout, execute: late)
        var output = Data()
        while let chunk = try? pipe.fileHandleForReading.read(upToCount: 4096), !chunk.isEmpty {
            output.append(chunk)
            if output.count > NowPlaying.maxOutput { kill(pid, SIGKILL); break }
        }
        process.waitUntilExit()
        late.cancel()
        return process.terminationReason == .exit && process.terminationStatus == 0 && output.count <= NowPlaying.maxOutput ? output : nil
    }

    /// JavaScript for Automation. No argument: prints what plays. `send N`: sends one command. Texts are cut here already, so the
    /// line stays short whatever a player claims.
    private static let script = #"""
    ObjC.import('Foundation');
    function run(argv) {
      $.NSBundle.bundleWithPath('/System/Library/PrivateFrameworks/MediaRemote.framework/').load;
      if (argv.length === 2 && argv[0] === 'send') {
        ObjC.bindFunction('MRMediaRemoteSendCommand', ['bool', ['unsigned int', 'id']]);
        $.MRMediaRemoteSendCommand(parseInt(argv[1], 10), $());
        // The command leaves on another thread: a process that exits at once takes it with it.
        $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(0.25));
        return;
      }
      const out = { v: 1 };
      const request = $.NSClassFromString('MRNowPlayingRequest');
      if (request.isNil()) return JSON.stringify(out);
      // Whole characters only: half of a pair, cut or sent as is, would make the line unreadable.
      const whole = (s) => Array.from(s.slice(0, 300)).filter((c) => c.length === 2 || c < '\uD800' || c > '\uDFFF').join('');
      const text = (o) => { try { const s = ObjC.unwrap(o); return typeof s === 'string' ? whole(s) : null; } catch (e) { return null; } };
      const number = (o) => { try { const n = ObjC.unwrap(o); return typeof n === 'number' && isFinite(n) ? n : null; } catch (e) { return null; } };
      try { const path = request.localNowPlayingPlayerPath; if (!path.isNil() && !path.client.isNil()) out.app = text(path.client.displayName); } catch (e) {}
      try { out.playing = !!request.localIsPlaying; } catch (e) {}
      try {
        const item = request.localNowPlayingItem;
        if (!item.isNil()) {
          const info = item.nowPlayingInfo;
          const get = (key) => info.objectForKey('kMRMediaRemoteNowPlayingInfo' + key);
          out.title = text(get('Title'));
          out.artist = text(get('Artist'));
          out.duration = number(get('Duration'));
          out.elapsed = number(get('ElapsedTime'));
          out.rate = number(get('PlaybackRate'));
          const at = get('Timestamp');
          out.at = at.isNil() ? null : at.timeIntervalSince1970;
        }
      } catch (e) {}
      return JSON.stringify(out);
    }
    """#
}
