//! Bounded read of an observed file: never follows a link, never blocks on a FIFO, never exceeds a cap (F24).
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Test only: opening blocks on a FIFO, the way `open` stays pending when macOS (TCC) has not received an
/// answer to its access request. Absent from every other build.
#[cfg(feature = "test-hooks")]
pub static BLOCKING_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn open_flags() -> i32 {
    #[cfg(feature = "test-hooks")]
    if BLOCKING_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
        return libc::O_NOFOLLOW | libc::O_CLOEXEC;
    }
    libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC
}

/// Opens a regular file. Refuses a link, FIFO, socket or device.
pub fn open_regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(open_flags())
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(invalid("not a regular file"));
    }
    Ok(file)
}

/// Opens a directory in order to watch it. A FIFO put in its place does not block: immediate refusal. Also refuses a link.
pub fn open_dir(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

/// Like `open_dir`, but follows a link: `~/.claude` is sometimes a link set up by the user.
pub fn open_dir_follow(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

/// Like `open_regular`, and the file must belong to this user.
pub fn open_regular_owned(path: &Path, uid: u32) -> io::Result<File> {
    let file = open_regular(path)?;
    if file.metadata()?.uid() != uid {
        return Err(invalid("unexpected owner"));
    }
    Ok(file)
}

/// Reads the whole file, if it fits in `max` bytes.
pub fn read_regular(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = open_regular(path)?;
    if file.metadata()?.len() > max {
        return Err(invalid("file too large"));
    }
    let mut out = Vec::new();
    // The file may grow between the check and the read: the bound still holds.
    file.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(invalid("file too large"));
    }
    Ok(out)
}

/// Message of the error `open_regular_single` gives for a file with several names.
pub const SEVERAL_NAMES: &str = "several names";

/// Like `open_regular`, and the file has a single name: a second hard link could be a name for a file elsewhere.
pub fn open_regular_single(path: &Path) -> io::Result<File> {
    let file = open_regular(path)?;
    if file.metadata()?.nlink() > 1 {
        return Err(invalid(SEVERAL_NAMES));
    }
    Ok(file)
}

/// The first `max` bytes of a regular file read as text (a cut character becomes U+FFFD), enough for a header. Refuses a link, FIFO,
/// device and a file with more than one hard link (it could be a name for a file elsewhere); `None` on any refusal.
pub fn read_head(path: &Path, max: usize) -> Option<String> {
    let file = open_regular_single(path).ok()?;
    let mut buf = Vec::with_capacity(max.min(16 * 1024));
    file.take(max as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}
