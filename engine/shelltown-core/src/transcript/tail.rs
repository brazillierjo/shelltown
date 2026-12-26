//! Incremental reading of a file that grows: complete lines only, from a persisted offset. A truncated or replaced file is
//! read again from zero; a line too long is counted and skipped without being held in memory.
use std::fs::File;
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};

/// Longer line: counted and ignored. A real line reached 156 KB, an inline image a few MB.
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const READ_CHUNK: usize = 64 * 1024;

/// Outcome of a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOutcome {
    CaughtUp,
    /// The budget is used up, there is still more to read.
    More,
    /// The file was truncated or replaced: reading restarted from zero.
    Restarted,
}

/// Counters (`DiagStats.transcripts`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TailStats {
    pub bytes_read: u64,
    pub full_rereads: u64,
    pub longest_line: u64,
    pub lines_too_long: u64,
}

/// Read cursor of a file that grows.
#[derive(Debug)]
pub struct TailReader {
    consumed: u64,
    pos: u64,
    buf: Vec<u8>,
    skipping: bool,
    skipped: u64,
    identity: Option<(u64, u64)>,
    pub stats: TailStats,
}

impl TailReader {
    pub fn new(offset: u64) -> TailReader {
        TailReader {
            consumed: offset,
            pos: offset,
            buf: Vec::new(),
            skipping: false,
            skipped: 0,
            identity: None,
            stats: TailStats::default(),
        }
    }

    /// Resumes after a restart. A file replaced in the meantime will be detected.
    pub fn resume(offset: u64, identity: Option<(u64, u64)>) -> TailReader {
        let mut t = TailReader::new(offset);
        t.identity = identity;
        t
    }

    /// Position after the last complete line. This is the one that gets persisted.
    pub fn consumed(&self) -> u64 {
        self.consumed
    }

    /// Device and inode of the file read.
    pub fn identity(&self) -> Option<(u64, u64)> {
        self.identity
    }

    pub fn buffer_capacity(&self) -> usize {
        self.buf.capacity()
    }

    /// Reads at most `budget` bytes and returns each complete line. Assumes nothing about the content.
    pub fn read_some(
        &mut self,
        file: &File,
        budget: usize,
        on_line: &mut dyn FnMut(&[u8]),
    ) -> io::Result<ReadOutcome> {
        let meta = file.metadata()?;
        let id = (meta.dev(), meta.ino());
        let size = meta.len();
        let mut restarted = false;
        if self.identity.is_some_and(|known| known != id) || size < self.consumed {
            self.consumed = 0;
            self.pos = 0;
            self.buf.clear();
            self.skipping = false;
            self.skipped = 0;
            self.stats.full_rereads += 1;
            restarted = true;
        }
        self.identity = Some(id);
        let mut left = budget;
        let mut chunk = vec![0u8; READ_CHUNK.min(budget.max(1))];
        while left > 0 && self.pos < size {
            let want = chunk
                .len()
                .min(left)
                .min((size - self.pos).min(usize::MAX as u64) as usize);
            let n = file.read_at(&mut chunk[..want], self.pos)?;
            if n == 0 {
                break;
            }
            self.pos += n as u64;
            self.stats.bytes_read += n as u64;
            left -= n;
            self.absorb(&chunk[..n], on_line);
        }
        if restarted {
            return Ok(ReadOutcome::Restarted);
        }
        Ok(if self.pos < size {
            ReadOutcome::More
        } else {
            ReadOutcome::CaughtUp
        })
    }

    fn absorb(&mut self, data: &[u8], on_line: &mut dyn FnMut(&[u8])) {
        let end_pos = self.pos;
        let mut start = 0;
        for (i, b) in data.iter().enumerate() {
            if *b != b'\n' {
                continue;
            }
            let after = end_pos - (data.len() - i - 1) as u64;
            if self.skipping {
                self.stats.longest_line = self.stats.longest_line.max(self.skipped + i as u64);
                self.skipping = false;
                self.skipped = 0;
            } else if self.buf.is_empty() {
                self.deliver(&data[start..i], on_line);
            } else {
                let mut joined = std::mem::take(&mut self.buf);
                joined.extend_from_slice(&data[start..i]);
                self.deliver(&joined, on_line);
                joined.clear();
                // A long line leaves nothing behind it: one buffer per followed transcript, across hundreds.
                if joined.capacity() > 64 * 1024 {
                    joined = Vec::new();
                }
                self.buf = joined;
            }
            self.consumed = after;
            start = i + 1;
        }
        if start < data.len() {
            if self.skipping {
                self.skipped += (data.len() - start) as u64;
            } else if self.buf.len() + (data.len() - start) > MAX_LINE_BYTES {
                self.skipped = self.buf.len() as u64 + (data.len() - start) as u64;
                self.skipping = true;
                self.stats.lines_too_long += 1;
                self.buf = Vec::new();
            } else {
                self.buf.extend_from_slice(&data[start..]);
            }
        }
    }

    fn deliver(&mut self, line: &[u8], on_line: &mut dyn FnMut(&[u8])) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        self.stats.longest_line = self.stats.longest_line.max(line.len() as u64);
        if !line.is_empty() {
            on_line(line);
        }
    }
}
