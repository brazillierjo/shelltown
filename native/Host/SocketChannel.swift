// Input and output on the engine's socket, off the main thread, never blocking.
// Reading: splits into NDJSON lines. Writing: bounded buffer, drained when the socket accepts.
import Darwin
import Foundation

final class SocketChannel {
    /// Maximum write buffer: beyond it, the engine is no longer read and the line is dropped, counted, never blocking.
    static let maxWriteBuffer = 64 * 1024 * 1024
    private static let readChunk = 256 * 1024

    private let fd: Int32
    private let queue: DispatchQueue
    private var readSource: DispatchSourceRead?
    private var writeSource: DispatchSourceWrite?
    private var framer = LineFramer(maxLineBytes: BridgePolicy.maxIncomingLineBytes)
    private let readBuffer = UnsafeMutableRawBufferPointer.allocate(byteCount: SocketChannel.readChunk, alignment: 1)
    private var outgoing = [Data]()
    private var outgoingHead = 0
    private var outgoingOffset = 0
    private var outgoingBytes = 0
    private var writeArmed = false
    private var readPaused = false
    private var closed = false

    /// Called on the channel's queue. `onLines` receives complete lines, without line ending.
    var onLines: (([String]) -> Void)?
    var onClose: (() -> Void)?

    private(set) var droppedOutgoing = 0

    /// `fd` now belongs to this channel, which will close it.
    init(fd: Int32, label: String) {
        self.fd = fd
        queue = DispatchQueue(label: label, qos: .userInitiated)
    }

    deinit {
        readBuffer.deallocate()
    }

    func start() {
        queue.async { [self] in
            let read = DispatchSource.makeReadSource(fileDescriptor: fd, queue: queue)
            read.setEventHandler { [weak self] in self?.handleRead() }
            let write = DispatchSource.makeWriteSource(fileDescriptor: fd, queue: queue)
            write.setEventHandler { [weak self] in self?.flush() }

            // The descriptor only closes once both sources are cancelled.
            let group = DispatchGroup()
            group.enter()
            group.enter()
            read.setCancelHandler { group.leave() }
            write.setCancelHandler { group.leave() }
            let fd = self.fd
            group.notify(queue: queue) { Darwin.close(fd) }

            readSource = read
            writeSource = write
            read.resume()
            // The write source stays suspended as long as there is nothing to write.
        }
    }

    // MARK: Writing

    /// From any thread. The content is already a validated line, without line ending.
    func send(line: Data) {
        queue.async { [self] in
            guard !closed else {
                droppedOutgoing += 1
                return
            }
            guard outgoingBytes + line.count + 1 <= Self.maxWriteBuffer else {
                droppedOutgoing += 1
                return
            }
            var framed = line
            framed.append(0x0A)
            outgoing.append(framed)
            outgoingBytes += framed.count
            flush()
        }
    }

    private func flush() {
        while outgoingHead < outgoing.count {
            let head = outgoing[outgoingHead]
            let remaining = head.count - outgoingOffset
            let n = head.withUnsafeBytes { raw -> Int in
                Darwin.write(fd, raw.baseAddress! + outgoingOffset, remaining)
            }
            if n < 0 {
                if errno == EINTR { continue }
                if errno == EAGAIN {
                    arm(true)
                    return
                }
                terminate()
                return
            }
            outgoingBytes -= n
            if n == remaining {
                outgoingHead += 1
                outgoingOffset = 0
            } else {
                outgoingOffset += n
            }
        }
        outgoing.removeAll(keepingCapacity: true)
        outgoingHead = 0
        arm(false)
    }

    private func arm(_ on: Bool) {
        guard on != writeArmed, let writeSource else { return }
        writeArmed = on
        if on { writeSource.resume() } else { writeSource.suspend() }
    }

    // MARK: Reading

    private func handleRead() {
        guard !closed else { return }
        let n = Darwin.read(fd, readBuffer.baseAddress!, readBuffer.count)
        if n > 0 {
            var lines = [String]()
            framer.feed(UnsafeRawBufferPointer(rebasing: readBuffer[0..<n])) { lines.append($0) }
            if !lines.isEmpty { onLines?(lines) }
            return
        }
        if n < 0 && (errno == EAGAIN || errno == EINTR) { return }
        terminate()
    }

    /// Backpressure: the page does not keep up, we stop reading, the engine ends up seeing its socket full.
    func setReadingPaused(_ paused: Bool) {
        queue.async { [self] in
            guard !closed, paused != readPaused, let readSource else { return }
            readPaused = paused
            if paused { readSource.suspend() } else { readSource.resume() }
        }
    }

    // MARK: Closing

    /// End of the descriptor: the engine sees end-of-file as soon as this end is closed.
    func close() {
        queue.async { [self] in terminate() }
    }

    /// The engine is gone: what it wrote just before, a `goodbye` for example, is still waiting in the socket.
    /// End-of-file closes the channel. If a descendant of the engine kept the descriptor, it never comes: hence the delay.
    func closeAfterDraining(timeout: TimeInterval) {
        queue.asyncAfter(deadline: .now() + timeout) { [self] in terminate() }
    }

    private func terminate() {
        guard !closed else { return }
        closed = true
        // A suspended source must be resumed for its cancellation to complete.
        if readPaused { readSource?.resume(); readPaused = false }
        if !writeArmed { writeSource?.resume(); writeArmed = true }
        readSource?.cancel()
        writeSource?.cancel()
        outgoing.removeAll()
        outgoingBytes = 0
        onClose?()
    }
}
