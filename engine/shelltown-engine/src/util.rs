//! Small engine tools: clock, error log, system information.
use shelltown_core::neutralize::{mask_secrets, neutralize_line};
use std::ffi::CStr;
use std::sync::{Mutex, MutexGuard};

/// UTC milliseconds.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Last modification of a file, UTC milliseconds (0 when unknown).
pub fn mtime_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// A lock that a dead thread is not allowed to condemn: the protected state stays readable after a panic.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Constant-time comparison (length included): a token or a signature cannot be guessed byte by byte.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A line on stderr. Never any conversation content: a code and a short detail, neutralized and masked.
pub fn log(code: &str, detail: &str) {
    let clean = mask_secrets(&neutralize_line(detail, 300)).text;
    eprintln!("shelltown-engine: {code} {clean}");
}

/// Home folder, from the user database: `$HOME` can be forged.
pub fn home_from_passwd() -> Option<String> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    let rc = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };
    if rc != 0 || result.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    let dir = unsafe { CStr::from_ptr(entry.pw_dir) }
        .to_string_lossy()
        .into_owned();
    (!dir.is_empty()).then_some(dir)
}

/// `USER`, `LOGNAME` and `SHELL` from the user database, `TMPDIR` from the system. The host passes the engine
/// only `HOME`, `PATH` and `LANG`; yet, without `USER`, `claude` cannot find its credentials in the keychain and answers
/// "Not logged in".
pub fn user_env() -> Vec<(String, String)> {
    let mut env = Vec::new();
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    let rc = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() {
        let text = |p: *const libc::c_char| {
            (!p.is_null())
                .then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
        };
        if let Some(name) = text(entry.pw_name) {
            env.push(("USER".to_string(), name.clone()));
            env.push(("LOGNAME".to_string(), name));
        }
        if let Some(shell) = text(entry.pw_shell) {
            env.push(("SHELL".to_string(), shell));
        }
    }
    let mut tmp = vec![0 as libc::c_char; 1024];
    let n = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, tmp.as_mut_ptr(), tmp.len()) };
    if n > 1 && n <= tmp.len() {
        let dir = unsafe { CStr::from_ptr(tmp.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        env.push(("TMPDIR".to_string(), dir));
    }
    env
}

/// An app launched by launchd is allowed 256 descriptors. Each tracked session keeps several of them open, for kqueue.
pub fn raise_open_file_limit() {
    const WANTED: libc::rlim_t = 10_240;
    let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return;
    }
    if limit.rlim_cur < WANTED {
        limit.rlim_cur = WANTED.min(limit.rlim_max);
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) };
    }
}

/// Local date `YYYY-MM-DD` and the start of that local day, in UTC milliseconds.
pub fn local_day(ms: u64) -> (String, u64) {
    let secs = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    let key = format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    );
    tm.tm_hour = 0;
    tm.tm_min = 0;
    tm.tm_sec = 0;
    tm.tm_isdst = -1;
    let start = unsafe { libc::mktime(&mut tm) };
    (key, (start.max(0) as u64) * 1000)
}

/// Next local midnight, in UTC milliseconds.
pub fn next_local_midnight(ms: u64) -> u64 {
    let (_, start) = local_day(ms);
    // A day lasts 23 to 25 hours: we aim for the middle of the next day, then go back to its start.
    local_day(start + 30 * 3_600_000).1
}

#[repr(C)]
struct MachTimebase {
    numer: u32,
    denom: u32,
}

extern "C" {
    fn mach_timebase_info(info: *mut MachTimebase) -> libc::c_int;
}

/// Cumulated CPU time and physical footprint of this process.
pub fn process_usage() -> (u64, u64) {
    let mut info: libc::rusage_info_v0 = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V0,
            (&mut info as *mut libc::rusage_info_v0).cast(),
        )
    };
    if rc != 0 {
        return (0, 0);
    }
    // Durations are in mach_absolute_time units.
    let mut timebase = MachTimebase { numer: 0, denom: 0 };
    unsafe { mach_timebase_info(&mut timebase) };
    let ticks = info.ri_user_time + info.ri_system_time;
    let nanos = if timebase.denom == 0 {
        ticks
    } else {
        ticks.saturating_mul(u64::from(timebase.numer)) / u64::from(timebase.denom)
    };
    (nanos / 1_000_000, info.ri_phys_footprint)
}

/// Start time of a process, in UTC milliseconds. `None` if it does not exist or is not readable.
pub fn process_started_at(pid: i32) -> Option<u64> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if got != size {
        return None;
    }
    Some(info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000)
}

/// Is `pid` a Claude Code of this user: it runs under our own user, and its executable is named `claude` (Claude Desktop's own,
/// Homebrew's) or is a version of the native installer (`…/claude/versions/<version>`). What Shelltown checks before ending a
/// conversation's process in another application: a file in `~/.claude/sessions` proves nothing, anything the person runs can write
/// one naming any process.
pub fn is_own_claude(pid: i32) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if pid <= 1 {
        return false;
    }
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a `proc_bsdinfo` of the size given.
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    // SAFETY: no argument, cannot fail.
    if got != size || info.pbi_uid != unsafe { libc::geteuid() } {
        return false;
    }
    let mut buf = vec![0u8; 4096];
    // SAFETY: the buffer is as long as said.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return false;
    }
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&buf[..n as usize]));
    let name = |p: Option<&std::path::Path>| {
        p.and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
    };
    let parent = path.parent();
    name(Some(path)).as_deref() == Some("claude")
        || (name(parent).as_deref() == Some("versions")
            && name(parent.and_then(|p| p.parent())).as_deref() == Some("claude"))
}

/// Does the process exist, without sending it a real signal?
pub fn process_exists(pid: i32) -> bool {
    let rc = unsafe { libc::kill(pid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Standard Base64 encoding (RFC 4648).
pub fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Strict Base64 decoding: any unexpected character rejects everything.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &c in text.as_bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Writes a small file readable by its owner only, replacing any previous one.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_env_names_the_account_without_reading_the_environment() {
        let env = user_env();
        let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        let user = get("USER").expect("USER");
        assert!(!user.is_empty());
        assert_eq!(get("LOGNAME").as_deref(), Some(user.as_str()));
        assert!(get("TMPDIR").is_some_and(|t| t.starts_with('/')));
        assert!(get("SHELL").is_some_and(|s| s.starts_with('/')));
    }

    #[test]
    fn local_day_starts_at_midnight_and_next_midnight_is_after() {
        let now = now_ms();
        let (key, start) = local_day(now);
        assert_eq!(key.len(), 10);
        assert!(start <= now);
        assert!(now - start < 25 * 3_600_000);
        let next = next_local_midnight(now);
        assert!(next > now);
        assert!(next - start >= 23 * 3_600_000 && next - start <= 25 * 3_600_000);
    }

    #[test]
    fn this_process_exists_and_has_a_start_time_and_a_footprint() {
        let me = unsafe { libc::getpid() };
        assert!(process_exists(me));
        let started = process_started_at(me).unwrap();
        assert!(started <= now_ms());
        assert!(now_ms() - started < 3_600_000);
        assert!(!process_exists(9_999_999));
        assert!(process_started_at(9_999_999).is_none());
        let (_, footprint) = process_usage();
        assert!(footprint > 0);
    }

    #[test]
    fn base64_round_trip_and_refusal() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(base64_decode(&base64_encode(bytes)).unwrap(), bytes);
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert!(base64_decode("Zm9v!").is_none());
    }

    #[test]
    fn home_comes_from_the_user_database() {
        assert!(home_from_passwd().unwrap().starts_with('/'));
    }

    #[test]
    fn comparison_needs_the_exact_value() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
