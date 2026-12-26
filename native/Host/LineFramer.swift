// Splits a byte stream into NDJSON lines: pure logic, tested by tests/host/unit.
// A line that is too long is dropped whole, without ever growing memory beyond the bound.
// A byte sequence that is not valid UTF-8 becomes U+FFFD: the line handed to the page remains a valid string.
import Darwin
import Foundation

struct LineFramer {
    let maxLineBytes: Int
    private var partial = [UInt8]()
    private var discarding = false
    private(set) var droppedLines = 0

    init(maxLineBytes: Int) {
        self.maxLineBytes = maxLineBytes
    }

    /// Forgets the line in progress, for example after an engine ends.
    mutating func reset() {
        partial.removeAll(keepingCapacity: false)
        discarding = false
    }

    mutating func feed(_ bytes: UnsafeRawBufferPointer, emit: (String) -> Void) {
        guard let base = bytes.baseAddress else { return }
        var offset = 0
        let count = bytes.count
        while offset < count {
            let rest = count - offset
            guard let hit = memchr(base + offset, 0x0A, rest) else {
                append(UnsafeRawBufferPointer(start: base + offset, count: rest))
                return
            }
            let length = base.distance(to: UnsafeRawPointer(hit)) - offset
            finishLine(UnsafeRawBufferPointer(start: base + offset, count: length), emit: emit)
            offset += length + 1
        }
    }

    private mutating func append(_ piece: UnsafeRawBufferPointer) {
        if discarding { return }
        if partial.count + piece.count > maxLineBytes {
            partial.removeAll(keepingCapacity: false)
            discarding = true
            droppedLines += 1
            return
        }
        partial.append(contentsOf: piece)
    }

    private mutating func finishLine(_ piece: UnsafeRawBufferPointer, emit: (String) -> Void) {
        if discarding {
            discarding = false
            return
        }
        if partial.isEmpty {
            if piece.count > maxLineBytes {
                droppedLines += 1
                return
            }
            let trimmed = Self.withoutCarriageReturn(piece)
            if trimmed.isEmpty { return }
            emit(String(decoding: trimmed, as: UTF8.self))
            return
        }
        if partial.count + piece.count > maxLineBytes {
            partial.removeAll(keepingCapacity: false)
            droppedLines += 1
            return
        }
        partial.append(contentsOf: piece)
        partial.withUnsafeBytes { all in
            let trimmed = Self.withoutCarriageReturn(all)
            if !trimmed.isEmpty { emit(String(decoding: trimmed, as: UTF8.self)) }
        }
        partial.removeAll(keepingCapacity: true)
    }

    private static func withoutCarriageReturn(_ piece: UnsafeRawBufferPointer) -> UnsafeRawBufferPointer {
        if piece.last == 0x0D { return UnsafeRawBufferPointer(rebasing: piece[0..<(piece.count - 1)]) }
        return piece
    }
}
