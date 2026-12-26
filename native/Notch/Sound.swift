// Original Brass Night sounds. Definitions and envelopes: shared/sounds.json and SoundBank.swift.
// No file in a shared temporary directory, no fallback to a helper-only preference.
import AppKit
import CoreAudio
import Intents

enum Sound {
    static var engineEnabled: Bool? { didSet { if engineEnabled != true { cache.values.forEach { $0.stop() } } } }
    static var needsYou = true
    static var finished = true
    static var interface = true
    static var volume = 0.4 { didSet { cache.values.forEach { $0.volume = Float(min(1, max(0, volume))) } } }
    private static var cache: [String: NSSound] = [:]
    private static var policy = SoundPolicy()
    static let bank: SoundBank? = {
        guard let url = Bundle.main.url(forResource: "sounds", withExtension: "json"),
              let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(SoundBank.self, from: data)
    }()

    /// True if the user has turned off the system sounds. When in doubt, we stay quiet.
    static func userMuted() -> Bool {
        // Public Focus sharing only, if it is already authorized. Never request a permission for a chime.
        let focus = INFocusStatusCenter.default
        if focus.authorizationStatus == .authorized, focus.focusStatus.isFocused == true { return true }
        // "Play user interface sound effects" setting (read-only).
        if let defaults = UserDefaults(suiteName: "com.apple.systemsound"),
           let value = defaults.object(forKey: "com.apple.sound.uiaudio.enabled") as? NSNumber, !value.boolValue {
            return true
        }
        var device = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device) == noErr, device != kAudioObjectUnknown else { return true }
        var mute: UInt32 = 0
        size = UInt32(MemoryLayout<UInt32>.size)
        address = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyMute, mScope: kAudioDevicePropertyScopeOutput, mElement: kAudioObjectPropertyElementMain)
        if AudioObjectHasProperty(device, &address), AudioObjectGetPropertyData(device, &address, 0, nil, &size, &mute) == noErr, mute != 0 { return true }
        var volume: Float32 = 1
        size = UInt32(MemoryLayout<Float32>.size)
        address = AudioObjectPropertyAddress(mSelector: 0x766D7663 /* vmvc: virtual main volume */, mScope: kAudioDevicePropertyScopeOutput, mElement: kAudioObjectPropertyElementMain)
        if AudioObjectHasProperty(device, &address), AudioObjectGetPropertyData(device, &address, 0, nil, &size, &volume) == noErr, volume <= 0.001 { return true }
        return false
    }


    static func play(name: String, looking: Bool = false, preview: Bool = false, ownAction: Bool = false) {
        Log.event("son-demande", ["nom": name, "regarde": looking, "essai": preview])
        guard engineEnabled == true, volume > 0, let bank,
              let recipe = bank.sounds[name] else { return }
        let category = recipe.category
        let enabled = category == "needsYou" ? needsYou : (category == "finished" ? finished : interface)
        guard preview || enabled else { return }
        let host = Bundle.main.bundleIdentifier?.replacingOccurrences(of: ".notch", with: "")
        let foreground = host != nil && NSWorkspace.shared.frontmostApplication?.bundleIdentifier == host
        // A foreground Shelltown window already shows the wait; never interrupt someone reading it.
        guard policy.allow(category: category, now: ProcessInfo.processInfo.systemUptime * 1000,
                           foreground: foreground, looking: looking || (category == "needsYou" && foreground),
                           bank: bank, preview: preview, ownAction: ownAction) else { return }
        // System state is read last: it is the costly check, and most cues are dropped before it.
        guard !userMuted() else { return }
        // Repeated preview clicks replace the current cue; they cannot stack a loud chord.
        if preview { cache.values.forEach { $0.stop() } }
        if cache[name] == nil { cache[name] = NSSound(data: bank.wav(name)) }
        cache[name]?.stop()
        cache[name]?.volume = Float(min(1, max(0, volume)))
        cache[name]?.play()
        Log.event("son-joue", ["nom": name])
    }
}
