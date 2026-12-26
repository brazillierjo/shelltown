// Test build only: CPU, memory and GPU of this app's processes.
// responsibility_get_pid_responsible_for_pid is a private function: it never exists in the final build.
#if SHELLTOWN_TEST_BUILD
import Darwin
import Foundation
import QuartzCore

@_silgen_name("proc_listallpids") private func c_listallpids(_ buffer: UnsafeMutableRawPointer?, _ size: Int32) -> Int32
@_silgen_name("proc_name") private func c_procname(_ pid: Int32, _ buffer: UnsafeMutableRawPointer?, _ size: UInt32) -> Int32
@_silgen_name("proc_pid_rusage") private func c_rusage(_ pid: Int32, _ flavor: Int32, _ buffer: UnsafeMutableRawPointer?) -> Int32

final class ProcessSampler {
    private struct Sample {
        var rssKB: Double
        var cpuTimeSec: Double
        var footprintMB: Double
    }

    private typealias ResponsibleFn = @convention(c) (pid_t) -> pid_t
    private let responsible: ResponsibleFn? = {
        guard let handle = dlopen(nil, RTLD_NOW), let symbol = dlsym(handle, "responsibility_get_pid_responsible_for_pid") else { return nil }
        return unsafeBitCast(symbol, to: ResponsibleFn.self)
    }()
    private let me = getpid()
    private let queue = DispatchQueue(label: "app.shelltown.host.sampler")
    private var timer: DispatchSourceTimer?
    private var startedAt: Double = 0
    private var series: [String: [Sample]] = [:]
    private var pids: [String: Int32] = [:]
    private var gpuDevice: [Double] = []

    /// Role to pid: host, this app's WebKit processes, plus the extra pids (engine, helper).
    func discover(extra: [String: Int32] = [:]) -> [String: Int32] {
        var out: [String: Int32] = ["host": me]
        for (role, pid) in extra where pid > 0 { out[role] = pid }
        var buffer = [Int32](repeating: 0, count: 8192)
        let count = c_listallpids(&buffer, Int32(buffer.count * MemoryLayout<Int32>.size))
        for pid in buffer.prefix(Int(max(0, count))) where pid > 0 {
            var nameBuffer = [CChar](repeating: 0, count: 256)
            _ = c_procname(pid, &nameBuffer, 256)
            let name = String(cString: nameBuffer)
            guard name.hasPrefix("com.apple.WebKit"), let responsible, responsible(pid) == me else { continue }
            if name.contains("WebContent") {
                out["webcontent"] = pid
            } else if name.contains("GPU") {
                out["gpu"] = pid
            } else if name.contains("Networking") {
                out["network"] = pid
            }
        }
        return out
    }

    private func run(_ path: String, _ arguments: [String]) -> String {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: path)
        process.arguments = arguments
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { return "" }
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        return String(decoding: data, as: UTF8.self)
    }

    private static func parseTime(_ text: String) -> Double {
        var total = 0.0
        for part in text.split(separator: ":") { total = total * 60 + (Double(part) ?? 0) }
        return total
    }

    private func footprintMB(_ pid: Int32) -> Double {
        var info = rusage_info_v4()
        let status = withUnsafeMutablePointer(to: &info) { c_rusage(pid, 4, UnsafeMutableRawPointer($0)) }
        return status == 0 ? Double(info.ri_phys_footprint) / 1_048_576 : -1
    }

    private func tick(extra: [String: Int32]) {
        pids = discover(extra: extra)
        let list = pids.values.map(String.init).joined(separator: ",")
        let text = run("/bin/ps", ["-o", "pid=,rss=,time=", "-p", list])
        var byPid: [Int32: Sample] = [:]
        for line in text.split(separator: "\n") {
            let columns = line.split(separator: " ", omittingEmptySubsequences: true)
            guard columns.count >= 3, let pid = Int32(columns[0]) else { continue }
            byPid[pid] = Sample(rssKB: Double(columns[1]) ?? 0,
                                cpuTimeSec: Self.parseTime(columns[2].replacingOccurrences(of: ",", with: ".")), footprintMB: 0)
        }
        for (role, pid) in pids {
            guard var sample = byPid[pid] else { continue }
            sample.footprintMB = footprintMB(pid)
            series[role, default: []].append(sample)
        }
        let registry = run("/usr/sbin/ioreg", ["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"])
        if let range = registry.range(of: "\"Device Utilization %\"="),
           let value = Double(registry[range.upperBound...].prefix { $0.isNumber }) {
            gpuDevice.append(value)
        }
    }

    func start(interval: Double, extra: [String: Int32]) {
        queue.async {
            self.series = [:]
            self.gpuDevice = []
            self.startedAt = CACurrentMediaTime()
            self.tick(extra: extra)
        }
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + interval, repeating: interval)
        timer.setEventHandler { [weak self] in self?.tick(extra: extra) }
        timer.resume()
        self.timer = timer
    }

    /// Stops and returns the report, a last sample included.
    func stop(extra: [String: Int32]) -> [String: Any] {
        timer?.cancel()
        timer = nil
        return queue.sync {
            tick(extra: extra)
            let duration = CACurrentMediaTime() - startedAt
            var out: [String: Any] = ["durationSec": duration]
            for (role, samples) in series {
                guard let first = samples.first, let last = samples.last else { continue }
                let footprints = samples.map(\.footprintMB).filter { $0 >= 0 }
                out[role] = [
                    "pid": Int(pids[role] ?? 0),
                    "samples": samples.count,
                    "cpuPct": duration > 0 ? (last.cpuTimeSec - first.cpuTimeSec) / duration * 100 : 0,
                    "rssMB": last.rssKB / 1024,
                    "footprintMB": footprints.last ?? -1,
                    "footprintMaxMB": footprints.max() ?? -1,
                ] as [String: Any]
            }
            out["gpuDeviceUtilPct"] = gpuDevice.isEmpty ? -1 : gpuDevice.reduce(0, +) / Double(gpuDevice.count)
            return out
        }
    }
}
#endif
