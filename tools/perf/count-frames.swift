// Counts the complete frames of a window via ScreenCaptureKit. No image is kept.
import Foundation
import AppKit
import ScreenCaptureKit
import CoreMedia
final class Counter: NSObject, SCStreamOutput {
    var complete = 0, idle = 0, other = 0
    var pts: [Double] = []
    func stream(_ s: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of t: SCStreamOutputType) {
        guard t == .screen else { return }
        guard let arr = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let a = arr.first, let raw = a[.status] as? Int, let st = SCFrameStatus(rawValue: raw) else { other += 1; return }
        switch st {
        case .complete: complete += 1; pts.append(CMSampleBufferGetPresentationTimeStamp(sb).seconds)
        case .idle: idle += 1
        default: other += 1
        }
    }
}
let bundle = CommandLine.arguments[1]
let seconds = Double(CommandLine.arguments[2]) ?? 6
_ = NSApplication.shared
let sem = DispatchSemaphore(value: 0)
let counter = Counter()
Task {
    do {
        let c = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let w = c.windows.filter({ $0.owningApplication?.bundleIdentifier.contains(bundle) == true && $0.frame.width > 300 }).first else { print("window not found"); exit(2) }
        print("window", Int(w.frame.width), "x", Int(w.frame.height))
        let f = SCContentFilter(desktopIndependentWindow: w)
        let cfg = SCStreamConfiguration()
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: 240)
        cfg.width = 320; cfg.height = 180; cfg.queueDepth = 6; cfg.showsCursor = false
        let s = SCStream(filter: f, configuration: cfg, delegate: nil)
        try s.addStreamOutput(counter, type: .screen, sampleHandlerQueue: DispatchQueue(label: "q"))
        try await s.startCapture()
        try await Task.sleep(nanoseconds: UInt64(seconds * 1e9))
        try await s.stopCapture()
        let ints = zip(counter.pts.dropFirst(), counter.pts).map { ($0 - $1) * 1000 }.sorted()
        let med = ints.isEmpty ? 0 : ints[ints.count / 2]
        let p1 = ints.isEmpty ? 0 : ints[ints.count / 100]
        let p99 = ints.isEmpty ? 0 : ints[min(ints.count - 1, ints.count * 99 / 100)]
        print(String(format: "complete %d (%.1f/s) idle %d other %d interval ms median %.2f p1 %.2f p99 %.2f", counter.complete, Double(counter.complete) / seconds, counter.idle, counter.other, med, p1, p99))
    } catch { print("error", error) }
    sem.signal()
}
sem.wait()
