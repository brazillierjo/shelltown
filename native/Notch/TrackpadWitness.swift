// Layer 3 for Force Touch trackpads (issue #158). A Mac's built-in trackpad sends IOHID nothing another program can hear: no
// button report, not even its touch frames (measured with Input Monitoring granted), so `HIDWitness` refused
// every Accept pressed on it. Its frames reach the multitouch framework, which the trackpad's driver feeds and no CGEvent
// reaches: a finger's force there says that someone pressed. Measured on fifteen real clicks (click pressure "Medium"): macOS
// clicks as the force crosses about 110, and it was 120 or more at every press, while a finger at rest stays under 70.
// MultitouchSupport is private: loaded at run time, and if anything is missing the witness hears nothing (clicks refused, as
// before). Reading frames needs no permission. It listens only while a panel is open, like the tap watcher.
import Foundation
import QuartzCore

final class TrackpadWitness {
    static let shared = TrackpadWitness()
    private let lock = NSLock()
    /// Under `lock`: when a frame showed a finger pressing (force at `threshold`) and a finger touching, on the clock of the clicks
    /// (`CACurrentMediaTime`), in order. Trimmed to the last `kept` seconds now and then.
    private var presses: [TimeInterval] = []
    private var touches: [TimeInterval] = []
    private var lastPress: TimeInterval?
    /// Under `lock`: from the click pressure of System Settings, read again at each `listen`.
    private var threshold = TrackpadWitness.threshold(forSetting: nil)
    private static let kept: TimeInterval = 3

    /// One frame's finger, as MultitouchSupport lays it out: 96 bytes (24 words), the state at word 5 (4 while it touches), the
    /// force, a float, at word 13.
    private static let fingerWords = 24, stateWord = 5, forceWord = 13
    private static let touching: Int32 = 4

    private typealias CreateList = @convention(c) () -> Unmanaged<CFArray>?
    private typealias DeviceTest = @convention(c) (UnsafeMutableRawPointer) -> Bool
    private typealias Start = @convention(c) (UnsafeMutableRawPointer, Int32) -> Int32
    private typealias Stop = @convention(c) (UnsafeMutableRawPointer) -> Void
    private typealias FrameCallback = @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, Int32, Double, Int32) -> Int32
    private typealias Register = @convention(c) (UnsafeMutableRawPointer, FrameCallback) -> Void

    /// Main thread only. The framework's functions, loaded at the first `listen` (nil if it is missing), and the devices that
    /// measure force (the built-in trackpad, a Magic Trackpad) listed again at each `listen`: one paired since, or after a sleep.
    private struct Framework {
        let createList: CreateList, register: Register, unregister: Register, start: Start, stop: Stop, supportsForce: DeviceTest
    }
    private static let callback: FrameCallback = { _, fingers, count, _, _ in
        TrackpadWitness.shared.record(fingers, count: Int(count))
        return 0
    }
    private lazy var framework: Framework? = {
        guard let handle = dlopen("/System/Library/PrivateFrameworks/MultitouchSupport.framework/MultitouchSupport", RTLD_NOW),
              let createList = dlsym(handle, "MTDeviceCreateList"), let register = dlsym(handle, "MTRegisterContactFrameCallback"),
              let unregister = dlsym(handle, "MTUnregisterContactFrameCallback"),
              let start = dlsym(handle, "MTDeviceStart"), let stop = dlsym(handle, "MTDeviceStop"),
              let supportsForce = dlsym(handle, "MTDeviceSupportsForce") else { return nil }
        return Framework(createList: unsafeBitCast(createList, to: CreateList.self), register: unsafeBitCast(register, to: Register.self),
                         unregister: unsafeBitCast(unregister, to: Register.self),
                         start: unsafeBitCast(start, to: Start.self), stop: unsafeBitCast(stop, to: Stop.self),
                         supportsForce: unsafeBitCast(supportsForce, to: DeviceTest.self))
    }()
    private var devices: [AnyObject] = []

    /// The force a frame must reach to count as a press, for the click pressure of System Settings (`FirstClickThreshold`: 0 light,
    /// 1 medium, 2 firm; macOS's own default is medium). Under the force macOS clicks at, above a finger at rest (up to about 70).
    /// Light is not measured: it keeps medium's, never under a finger at rest. Firm is scaled from medium. Pure: checked by the
    /// helper's self-test.
    static func threshold(forSetting setting: Int?) -> Float {
        setting == 2 ? 110 : 90
    }

    /// The panel opened: frames are read until `stopListening`.
    func listen() {
        stopListening()
        let setting = UserDefaults(suiteName: "com.apple.AppleMultitouchTrackpad")?.object(forKey: "FirstClickThreshold") as? Int
        lock.lock()
        threshold = Self.threshold(forSetting: setting)
        lock.unlock()
        guard let framework, let list = framework.createList()?.takeRetainedValue() as? [AnyObject] else {
            return Log.event("trackpad-temoin", ["appareils": 0])
        }
        for device in list {
            let pointer = Unmanaged.passUnretained(device).toOpaque()
            guard framework.supportsForce(pointer) else { continue }
            framework.register(pointer, Self.callback)
            if framework.start(pointer, 0) == 0 { devices.append(device) }
        }
        Log.event("trackpad-temoin", ["appareils": devices.count, "reglage": setting ?? -1])
    }

    /// The panel closed: the devices stop sending, and what they said is forgotten.
    func stopListening() {
        for device in devices {
            let pointer = Unmanaged.passUnretained(device).toOpaque()
            framework?.stop(pointer)
            framework?.unregister(pointer, Self.callback)
        }
        devices = []
        lock.lock()
        presses = []
        touches = []
        lock.unlock()
    }

    /// On the framework's thread, for each frame.
    private func record(_ fingers: UnsafeMutableRawPointer?, count: Int) {
        guard let fingers, count > 0, count <= 20 else { return }
        let words = fingers.assumingMemoryBound(to: Int32.self)
        let floats = fingers.assumingMemoryBound(to: Float.self)
        var touched = false
        var force: Float = 0
        for finger in 0..<count {
            let base = finger * Self.fingerWords
            guard words[base + Self.stateWord] == Self.touching else { continue }
            touched = true
            let f = floats[base + Self.forceWord]
            if f.isFinite, f >= 0, f < 100_000 { force = max(force, f) }
        }
        guard touched else { return }
        let now = CACurrentMediaTime()
        lock.lock()
        defer { lock.unlock() }
        touches.append(now)
        if force >= threshold {
            presses.append(now)
            lastPress = now
        }
        // Trimmed once the oldest is twice as old as kept: amortized, not at every frame.
        if let first = touches.first, now - first > 2 * Self.kept {
            touches.removeFirst(touches.firstIndex { now - $0 <= Self.kept } ?? touches.count)
            presses.removeFirst(presses.firstIndex { now - $0 <= Self.kept } ?? presses.count)
        }
    }

    /// When a finger last pressed (`CACurrentMediaTime`'s clock), nil if never: a click it heard needs no new IOHID manager.
    var lastPressAt: TimeInterval? {
        lock.lock()
        defer { lock.unlock() }
        return lastPress
    }

    /// A finger pressing near the click's press, and a finger still touching near its release (the trackpad releases while the
    /// finger stays on it). Each press is used once. Same times and tolerance as `HIDWitness.confirmClick`.
    func confirmClick(downAt: [TimeInterval], upAt: [TimeInterval], tolerance: TimeInterval = HIDWitness.tolerance) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard let index = Self.matched(presses: presses, touches: touches, downAt: downAt, upAt: upAt, tolerance: tolerance) else { return false }
        presses.removeSubrange(0...index)
        return true
    }

    /// The index of the press that matches, if a finger also touched at the release. Pure: checked by the helper's self-test.
    static func matched(presses: [TimeInterval], touches: [TimeInterval], downAt: [TimeInterval], upAt: [TimeInterval], tolerance: TimeInterval) -> Int? {
        guard HIDWitness.match(touches, near: upAt, tolerance: tolerance) != nil else { return nil }
        return HIDWitness.match(presses, near: downAt, tolerance: tolerance)
    }
}
