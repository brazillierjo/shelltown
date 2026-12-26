// Pure renderer shared with the page through shared/sounds.json. No audio playback in this file.
import Foundation

struct SoundBank: Decodable {
    struct Recipe: Decodable {
        let category: String
        let seconds: Double
        let gain: Double
        let notes: [[Double]]
    }
    let sampleRate: Int
    let globalGapMs: Double
    let categoryGapMs: [String: Double]
    let partials: [[Double]]
    let attackSeconds: Double
    let releaseSeconds: Double
    let sounds: [String: Recipe]

    func samples(_ name: String) -> [Int16] {
        guard let recipe = sounds[name] else { return [] }
        let count = Int(ceil(recipe.seconds * Double(sampleRate)))
        return (0..<count).map { i in
            let time = Double(i) / Double(sampleRate)
            var sample = 0.0
            for note in recipe.notes {
                let t = time - note[1]
                if t < 0 { continue }
                for part in partials {
                    sample += note[2] * part[1] * exp(-t / part[2]) * sin(2 * .pi * note[0] * part[0] * t)
                        * min(1, t / attackSeconds)
                }
            }
            sample *= recipe.gain * min(1, Double(count - 1 - i) / (Double(sampleRate) * releaseSeconds))
            return Int16(max(-1, min(1, sample)) * 32767)
        }
    }

    func wav(_ name: String) -> Data {
        let samples = samples(name)
        var data = Data()
        func u32(_ value: UInt32) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        func u16(_ value: UInt16) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        data.append(contentsOf: "RIFF".utf8); u32(UInt32(36 + samples.count * 2)); data.append(contentsOf: "WAVEfmt ".utf8)
        u32(16); u16(1); u16(1); u32(UInt32(sampleRate)); u32(UInt32(sampleRate * 2)); u16(2); u16(16)
        data.append(contentsOf: "data".utf8); u32(UInt32(samples.count * 2))
        for sample in samples { u16(UInt16(bitPattern: sample)) }
        return data
    }
}

struct SoundPolicy {
    private var lastAny = -Double.infinity
    private var last: [String: Double] = [:]

    /// `ownAction`: the cue answers a gesture the person just made (a notch confirmation): it is neither "looking" nor "background".
    /// A request is never dropped by the global gap (only by its own category gap): another cue must not hide a wait. Interface
    /// feedback answers the person's own gesture: it neither waits for another cue nor holds one back, only its own gap applies.
    mutating func allow(category: String, now: Double, foreground: Bool, looking: Bool, bank: SoundBank, preview: Bool = false, ownAction: Bool = false) -> Bool {
        if preview { return true }
        if !ownAction { guard !looking, foreground || category == "needsYou" else { return false } }
        let own = category == "interface"
        guard category == "needsYou" || own || now - lastAny >= bank.globalGapMs,
              now - (last[category] ?? -Double.infinity) >= (bank.categoryGapMs[category] ?? 5000) else { return false }
        if !own { lastAny = now }
        last[category] = now
        return true
    }
}
