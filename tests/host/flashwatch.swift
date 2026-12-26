// Watches a window frame by frame through ScreenCaptureKit and counts nearly white pixels, to prove there is no
// white flash on load. Frames are never kept: only statistics come out.
// Usage: flashwatch <window number> <seconds>
import AppKit
import CoreMedia
import CoreVideo
import ScreenCaptureKit

// ScreenCaptureKit needs a connection to the graphical session, which NSApplication establishes.
_ = NSApplication.shared

guard CommandLine.arguments.count >= 3, let windowID = UInt32(CommandLine.arguments[1]), let seconds = Double(CommandLine.arguments[2]) else {
    FileHandle.standardError.write(Data("usage: flashwatch <window> <seconds>\n".utf8))
    exit(2)
}

final class Watcher: NSObject, SCStreamOutput, SCStreamDelegate {
    struct Frame {
        let t: Double
        let white: Double
        let mean: Double
    }

    let lock = NSLock()
    var frames = [Frame]()
    let start = Date()

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, sample.isValid, let buffer = sample.imageBuffer else { return }
        // Only complete frames count; an "unchanged" frame brings nothing.
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
           let raw = attachments.first?[.status] as? Int, let status = SCFrameStatus(rawValue: raw), status != .complete {
            return
        }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(buffer) else { return }
        let width = CVPixelBufferGetWidth(buffer), height = CVPixelBufferGetHeight(buffer), row = CVPixelBufferGetBytesPerRow(buffer)
        var white = 0, sum = 0.0
        for y in 0..<height {
            let line = base.advanced(by: y * row).assumingMemoryBound(to: UInt8.self)
            for x in 0..<width {
                let b = line[x * 4], g = line[x * 4 + 1], r = line[x * 4 + 2]
                sum += (Double(r) + Double(g) + Double(b)) / 3
                if r > 200 && g > 200 && b > 200 { white += 1 }
            }
        }
        let total = Double(width * height)
        lock.lock()
        frames.append(Frame(t: Date().timeIntervalSince(start), white: Double(white) / total, mean: sum / total))
        lock.unlock()
    }
}

let watcher = Watcher()
let done = DispatchSemaphore(value: 0)
var failure: String?

Task {
    do {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: { $0.windowID == windowID }) else {
            failure = "window \(windowID) not found"
            done.signal()
            return
        }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let configuration = SCStreamConfiguration()
        configuration.width = 320
        configuration.height = 180
        configuration.pixelFormat = kCVPixelFormatType_32BGRA
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 120)
        configuration.showsCursor = false
        configuration.queueDepth = 8
        let stream = SCStream(filter: filter, configuration: configuration, delegate: watcher)
        try stream.addStreamOutput(watcher, type: .screen, sampleHandlerQueue: DispatchQueue(label: "images"))
        try await stream.startCapture()
        try await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
        try await stream.stopCapture()
    } catch {
        failure = String(describing: error)
    }
    done.signal()
}
done.wait()

watcher.lock.lock()
let frames = watcher.frames
watcher.lock.unlock()
var out: [String: Any] = [
    "frames": frames.count,
    "maxWhiteFraction": frames.map(\.white).max() ?? -1,
    "maxMean": frames.map(\.mean).max() ?? -1,
    "firstFrameAt": frames.first?.t ?? -1,
    "lastFrameAt": frames.last?.t ?? -1,
    // Abridged timeline: every frame where the mean really changes.
    "timeline": { () -> [[String: Double]] in
        var kept = [[String: Double]]()
        var last = -100.0
        for f in frames where abs(f.mean - last) > 1 || f.white > 0.01 {
            kept.append(["t": (f.t * 1000).rounded() / 1000, "mean": (f.mean * 10).rounded() / 10, "white": (f.white * 10000).rounded() / 10000])
            last = f.mean
            if kept.count >= 60 { break }
        }
        return kept
    }(),
]
if let failure { out["error"] = failure }
let data = try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys, .prettyPrinted])
print(String(decoding: data, as: UTF8.self))
exit(failure == nil ? 0 : 1)
